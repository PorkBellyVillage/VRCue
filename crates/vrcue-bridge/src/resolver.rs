//! Accept the URL-only part of VRChat's CLI. Preserve every argument for the
//! original binary on unknown syntax, disallowed routes, timeouts and failures.
mod extraction;
use crate::{
    install::{Game, Original},
    pipe::{self, Channel},
    protocol::{Access, LIMIT, Reply, Request, public_http},
};
use anyhow::{Context, Result};
use std::{
    ffi::OsString,
    io::{Write, stderr, stdout},
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    time::Duration,
};
use tokio::io::AsyncWriteExt;

fn parse(args: &[OsString]) -> Option<Request> {
    let mut args = args.iter();
    let mut input = None;
    let mut get = false;
    let mut access = Access::default();
    while let Some(arg) = args.next() {
        let flag = arg.to_str()?;
        match flag {
            "-g" | "--get-url" if !get => get = true,
            "--no-cache-dir" | "--rm-cache-dir" | "--no-playlist" | "--no-warnings"
            | "--no-progress" | "--quiet" | "-q" | "--no-color" => (),
            "-f" | "--format" => {
                let v = args.next()?.to_str()?;
                if v.is_empty()
                    || v.contains('+')
                    || v.contains(',')
                    || v.contains("audio")
                    || v.contains("bestaudio")
                {
                    return None;
                }
            }
            "--exp-allow" | "--explicit-allow-list" | "--wild-allow" | "--wildcard-allow-list" => {
                access.restricted = true;
                let wild = flag.starts_with("--wild");
                let target = if wild {
                    &mut access.suffix
                } else {
                    &mut access.explicit
                };
                if !target.is_empty() {
                    return None;
                }
                for domain in args
                    .next()?
                    .to_str()?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let domain = domain.to_ascii_lowercase();
                    if !domain
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.'))
                        || wild != domain.starts_with('.')
                        || domain.len() < 3
                    {
                        return None;
                    }
                    target.push(domain);
                }
            }
            "--" if args.len() == 1 => (),
            _ if input.is_none() && public_http(flag).is_some() => input = Some(flag.to_owned()),
            _ => return None,
        }
    }
    get.then_some(Request {
        input: input?,
        access,
        resolved: None,
        login_required: false,
    })
}

async fn ask(root: &Path, request: &Request) -> Result<Reply> {
    let mut client = pipe::open(root, Channel::Player)
        .await
        .context("IPC connect")?;
    pipe::send(&mut client, request, LIMIT)
        .await
        .context("IPC send")?;
    let result = pipe::receive(&mut client, LIMIT)
        .await
        .context("IPC receive")?;
    let _ = client.write_u8(1).await;
    Ok(result)
}

/// A diagnostic intentionally exercises the same resolver process, client
/// checks and pipe as playback, without probing a website or using a login.
pub fn check(game: &Game) -> Result<i32> {
    let b = game.binding().context("binding")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let request = Request {
        input: crate::protocol::CHECK.to_owned(),
        access: Default::default(),
        resolved: None,
        login_required: false,
    };
    let answer = runtime
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(3), ask(&b.root, &request)).await
        })
        .context("IPC timeout")??;
    match answer {
        Reply::Ready => {
            println!("VRCue {} · OK", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        _ => anyhow::bail!("Service is offline or requires an update"),
    }
}

fn call(root: &Path, request: &Request) -> Reply {
    let wait = if request.access.permits_local() {
        Duration::from_secs(12)
    } else {
        Duration::from_millis(250)
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Reply::Original;
    };
    let answer = runtime.block_on(async { tokio::time::timeout(wait, ask(root, request)).await });
    match answer {
        Ok(Ok(reply)) if request.access.permits_local() => reply,
        _ => Reply::Original,
    }
}
fn fallback(original: &Original, args: &[OsString]) -> Command {
    let mut command = Command::new(&original.path);
    command.creation_flags(0x0800_0000).args(args);
    command
}
fn answer(link: &str) -> Result<i32> {
    writeln!(stdout().lock(), "{link}")?;
    Ok(0)
}
pub fn run(game: Game, args: Vec<OsString>) -> Result<i32> {
    if args.len() == 1 && args[0] == "--vrcue-check" {
        return check(&game);
    }
    let binding = game.binding().ok();
    // Fast path: no fallback process, interpreter, or network activity on a hit.
    if let Some(b) = &binding
        && let Some(mut req) = parse(&args)
    {
        match call(&b.root, &req) {
            Reply::Local(link) if req.access.accepts_link(&link) => return answer(&link),
            Reply::Extract { id, mut route } => {
                let turn = extraction::Turn::acquire(&id);
                if turn.as_ref().is_some_and(|t| t.recheck) {
                    match call(&b.root, &req) {
                        Reply::Local(link) if req.access.accepts_link(&link) => {
                            return answer(&link);
                        }
                        Reply::Extract { route: latest, .. } => route = latest,
                        _ => return run_original(&game, binding.as_ref(), &args),
                    }
                }
                let original = game.original(binding.as_ref())?;
                let mut cmd = fallback(&original, &args);
                if !req.access.restricted {
                    extraction::configure(&mut cmd, &route);
                }
                let output = cmd.output()?;
                if !output.status.success()
                    && matches!(route, crate::protocol::ExtractionRoute::Proxy(_))
                {
                    let error = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
                    if [
                        "unable to connect to proxy",
                        "proxyerror",
                        "proxy connection failed",
                        "connection refused",
                        "winerror 10061",
                    ]
                    .iter()
                    .any(|key| error.contains(key))
                    {
                        // A broken custom proxy must not take away the game's own resolver.
                        return Ok(fallback(&original, &args).status()?.code().unwrap_or(1));
                    }
                }
                if output.status.success()
                    && let Ok(raw) = std::str::from_utf8(&output.stdout)
                    && let Some(media) = public_http(raw.trim())
                    && raw.trim() != req.input
                    && media.host_str().is_some_and(|h| req.access.allows(h))
                {
                    req.resolved = Some(raw.trim().into());
                    if let Reply::Local(link) = call(&b.root, &req)
                        && req.access.accepts_link(&link)
                    {
                        return answer(&link);
                    }
                }
                if !output.status.success() && !req.access.restricted {
                    let msg = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
                    if ["sign in", "login required", "confirm your age"]
                        .iter()
                        .any(|key| msg.contains(key))
                    {
                        req.login_required = true;
                        if let Reply::Local(link) = call(&b.root, &req)
                            && req.access.accepts_link(&link)
                        {
                            return answer(&link);
                        }
                    }
                }
                // Do not execute the extractor twice if the derived stream cannot be cached.
                stdout().write_all(&output.stdout)?;
                stderr().write_all(&output.stderr)?;
                return Ok(output.status.code().unwrap_or(1));
            }
            _ => (),
        }
    }
    run_original(&game, binding.as_ref(), &args)
}

fn run_original(
    game: &Game,
    binding: Option<&crate::install::Binding>,
    args: &[OsString],
) -> Result<i32> {
    let original = game
        .original(binding)
        .context("No verified VRChat resolver")?;
    let status = fallback(&original, args).status()?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn get(args: &[&str]) -> Option<Request> {
        parse(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }
    #[test]
    fn handles_real_cli_without_assuming_a_provider() {
        for raw in [
            "http://api.pypy.dance/video?id=341",
            "https://www.youtube.com/watch?v=abcdefghijk",
            "https://new-example.org/play?q=1",
            "https://example.org/a.m3u8",
        ] {
            let r = get(&[
                "--no-cache-dir",
                "--rm-cache-dir",
                "-f",
                "(mp4/best)[height<=?1080][protocol^=http]",
                "--get-url",
                raw,
            ])
            .unwrap();
            assert!(r.access.permits_local());
            assert_eq!(r.input, raw);
        }
        let r = get(&[
            "-g",
            "https://cdn.example.org/a",
            "--exp-allow",
            "cdn.example.org, www.example.org",
            "--wild-allow",
            ".example.org",
        ])
        .unwrap();
        assert!(r.access.allows("cdn.example.org") && !r.access.permits_local());
    }
    #[test]
    fn never_reinterpret_other_cli_operations() {
        let url = "https://video.example/a";
        for args in [
            &["--version"][..],
            &[url],
            &["-g", url, url],
            &["--dump-json", url],
            &["-g", "--exec", "test", url],
            &["-g", "file:///tmp/x"],
            &["-g", "http://127.0.0.1/a"],
            &["-g", "-f", "bv+ba", url],
        ] {
            assert!(get(args).is_none());
        }
    }
}
