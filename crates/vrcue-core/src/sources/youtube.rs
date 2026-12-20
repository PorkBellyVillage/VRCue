//! Independent extractor for manual YouTube entries and explicitly authorized
//! login retries. Game-side anonymous resolution uses the signed VRChat tool.
use crate::i18n::text;
use crate::{
    model::{Preferences, Source},
    network,
    paths::{Layout, remove_if_present},
    secrets,
};
use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;
use std::time::Duration;
use std::{fs, io::Write, process::Stdio};
use tokio::process::Command;
use url::Url;
use uuid::Uuid;

use super::Resolved;

#[derive(Debug)]
pub struct LoginRequired;
impl std::fmt::Display for LoginRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(text::youtube_auth())
    }
}
impl std::error::Error for LoginRequired {}
#[derive(Debug)]
pub struct InvalidSession;
impl std::fmt::Display for InvalidSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(text::youtube_verify())
    }
}
impl std::error::Error for InvalidSession {}

/// Accept a Netscape file or a Cookie request-header copied by the user.
pub fn normalize_import(raw: &str) -> Result<String> {
    let raw = raw.trim().trim_start_matches('\u{feff}');
    ensure!(raw.len() < 256 * 1024, text::cookies_size());
    if raw.contains('\t') || raw.starts_with('#') {
        return validate_cookies(raw);
    }
    let raw = if raw
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("cookie:"))
    {
        raw[7..].trim()
    } else {
        raw
    };
    ensure!(!raw.contains(['\n', '\r', '\0']), text::cookies_format());
    let mut jar = String::new();
    let mut names = std::collections::BTreeSet::new();
    for pair in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!(text::cookies_format()))?;
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
                && !value.bytes().any(|c| c.is_ascii_control() || c == b' '),
            text::cookies_line()
        );
        ensure!(names.insert(name), text::cookies_line());
        jar.push_str(&format!(
            ".youtube.com\tTRUE\t/\tTRUE\t0\t{name}\t{value}\n"
        ));
    }
    validate_cookies(&jar)
}
pub fn validate_cookies(raw: &str) -> Result<String> {
    ensure!(raw.len() < 256 * 1024, text::cookies_size());
    let mut result = "# Netscape HTTP Cookie File\n".to_string();
    let mut count = 0;
    let mut expired = false;
    let now = chrono::Utc::now().timestamp();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || (line.starts_with('#') && !line.starts_with("#HttpOnly_")) {
            continue;
        }
        let parts = line.split('\t').collect::<Vec<_>>();
        ensure!(parts.len() == 7, text::cookies_format());
        let host = parts[0]
            .trim_start_matches("#HttpOnly_")
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if !(host == "youtube.com" || host.ends_with(".youtube.com")) {
            continue;
        }
        ensure!(
            matches!(parts[1], "TRUE" | "FALSE")
                && matches!(parts[3], "TRUE" | "FALSE")
                && (parts[4].is_empty() || parts[4].parse::<u64>().is_ok())
                && !parts[5].is_empty()
                && !line.contains(['\r', '\0']),
            text::cookies_line()
        );
        if let Ok(until) = parts[4].parse::<u64>()
            && until != 0
            && until <= now as u64
        {
            expired = true;
            continue;
        }
        result.push_str(line);
        result.push('\n');
        count += 1;
    }
    ensure!(count > 0 || !expired, text::cookies_expired());
    ensure!(count > 0, text::cookies_empty());
    Ok(result)
}
// An age check, a network failure or a generic sign-in challenge alone
// cannot establish that the account session has expired.
fn invalid_session_warning(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr).lines().any(|line| {
        line.starts_with("WARNING:")
            && line.contains("The provided YouTube account cookies are no longer valid")
    })
}

pub(crate) enum CookieUpdate {
    InvalidSession,
    Unchanged,
    Rotated(String),
    Invalid,
}
struct TempJar(PathBuf);
impl TempJar {
    // The only input here is the jar yt-dlp rewrote during a successful,
    // authorized request. Never read or overwrite the user's import file.
    fn update(&self, previous: &str) -> Result<Option<String>> {
        ensure!(self.0.metadata()?.len() < 256 * 1024, text::cookies_size());
        let next = validate_cookies(&fs::read_to_string(&self.0)?)?;
        if next == previous {
            return Ok(None);
        }
        // A truncated/anonymous jar must not replace the only working copy.
        let names = |s: &str| {
            s.lines()
                .filter_map(|line| line.split('\t').nth(5))
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>()
        };
        ensure!(
            names(&validate_cookies(previous)?).is_subset(&names(&next)),
            text::cookies_line()
        );
        Ok(Some(secrets::protect(&next)?))
    }
}
impl Drop for TempJar {
    fn drop(&mut self) {
        let _ = remove_if_present(&self.0);
    }
}
pub fn clear_stale(paths: &Layout) -> Result<()> {
    for item in fs::read_dir(&paths.runtime)?.flatten() {
        let name = item.file_name();
        let n = name.to_string_lossy();
        if let Some(key) = n
            .strip_prefix("yt-session-")
            .and_then(|v| v.strip_suffix(".txt"))
            && key.len() == 32
            && key.bytes().all(|b| b.is_ascii_hexdigit())
            && item.file_type()?.is_file()
        {
            remove_if_present(&item.path())?;
        }
    }
    Ok(())
}

pub async fn resolve(
    source: &Source,
    p: &Preferences,
    paths: &Layout,
    port: u16,
    credentials: Option<&str>,
) -> Result<(Resolved, CookieUpdate)> {
    let exe = paths.tools.join("yt-dlp.exe");
    ensure!(exe.is_file(), text::resolver_missing());
    let deno = paths.tools.join("deno.exe");
    let proxy = network::route(p, &source.url, port).await?;
    let mut command = Command::new(exe);
    command
        .current_dir(&paths.runtime)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .env("TEMP", &paths.runtime)
        .env("TMP", &paths.runtime)
        .env("DENO_DIR", paths.runtime.join("Deno"))
        .env("DENO_NO_UPDATE_CHECK", "1")
        .env("PYINSTALLER_RESET_ENVIRONMENT", "1")
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-cache-dir",
            "--no-playlist",
            "--encoding",
            "utf-8",
            "--no-progress",
            "--no-js-runtimes",
            "--no-remote-components",
            "--socket-timeout",
            "15",
            "--retries",
            "1",
            "--extractor-retries",
            "1",
            "--proxy",
            proxy.as_deref().unwrap_or(""),
            "--format",
            "best[ext=mp4][protocol=https]/best[ext=webm][protocol=https]",
            "--skip-download",
            "--dump-single-json",
        ]);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    if deno.is_file() {
        command
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    // Keep diagnostics in process memory for an authorized attempt only.
    // Never log raw extractor output or expose it to the frontend.
    if credentials.is_none() {
        command.arg("--no-warnings");
    }
    let jar = if let Some(secret) = credentials {
        let contents = secrets::reveal(secret).context(text::cookies_decrypt())?;
        let contents = validate_cookies(&contents).map_err(|_| InvalidSession)?;
        let jar = TempJar(
            paths
                .runtime
                .join(format!("yt-session-{}.txt", Uuid::new_v4().simple())),
        );
        let mut f = fs::File::create_new(&jar.0)?;
        f.write_all(contents.as_bytes())?;
        drop(f);
        command.arg("--cookies").arg(&jar.0);
        Some((jar, contents))
    } else {
        None
    };
    command.arg("--").arg(source.url.as_str());
    let result = tokio::time::timeout(Duration::from_secs(65), command.output())
        .await
        .context(text::resolver_timeout())?
        .context(text::resolver_start())?;
    let invalid = credentials.is_some() && invalid_session_warning(&result.stderr);
    if !result.status.success() {
        if invalid {
            return Err(InvalidSession.into());
        }
        let error = String::from_utf8_lossy(&result.stderr).to_ascii_lowercase();
        if error.contains("sign in")
            || error.contains("login required")
            || error.contains("confirm your age")
        {
            if credentials.is_some() {
                bail!(text::youtube_challenge());
            }
            return Err(LoginRequired.into());
        }
        if error.contains("video is unavailable") || error.contains("video unavailable") {
            bail!(text::youtube_region())
        }
        if error.contains("429") {
            bail!(text::youtube_limited())
        }
        if error.contains("format is not available") {
            bail!(text::youtube_format())
        }
        if error.contains("proxy") || error.contains("timed out") {
            bail!(text::youtube_network())
        }
        bail!(text::youtube_failed())
    }
    let data: serde_json::Value =
        serde_json::from_slice(&result.stdout).context(text::resolver_data())?;
    let url = Url::parse(data["url"].as_str().context(text::resolver_url())?)?;
    ensure!(
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|s| s.ends_with(".googlevideo.com") || s.ends_with(".youtube.com")),
        text::youtube_host()
    );
    // A public video may still resolve after the site rejects a session.
    // Keep that playback result without overwriting the user's saved file.
    let update = if invalid {
        CookieUpdate::InvalidSession
    } else {
        jar.as_ref()
            .map_or(CookieUpdate::Unchanged, |(jar, original)| {
                match jar.update(original) {
                    Ok(Some(encrypted)) => CookieUpdate::Rotated(encrypted),
                    Ok(None) => CookieUpdate::Unchanged,
                    Err(_) => CookieUpdate::Invalid,
                }
            })
    };
    Ok((
        Resolved {
            url,
            title: data["title"]
                .as_str()
                .map(|s| s.chars().filter(|c| !c.is_control()).take(140).collect()),
            agent: data["http_headers"]["User-Agent"]
                .as_str()
                .map(str::to_string),
            private: credentials.is_some(),
        },
        update,
    ))
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_a_specific_session_warning_requests_reauthentication() {
        assert!(super::invalid_session_warning(b"WARNING: [youtube] demo: The provided YouTube account cookies are no longer valid. They have likely been rotated.\r\n"));
        for message in [
            "ERROR: Sign in to confirm your age",
            "ERROR: login required",
            "WARNING: Sign in to confirm you're not a bot",
            "ERROR: HTTP 429",
            "ERROR: timed out",
            "",
        ] {
            assert!(!super::invalid_session_warning(message.as_bytes()));
        }
    }

    #[test]
    fn expired_entries_are_rejected_without_discarding_live_entries() {
        let old = ".youtube.com\tTRUE\t/\tTRUE\t100\tOLD\tdummy";
        let session = ".youtube.com\tTRUE\t/\tTRUE\t0\tCURRENT\tdummy";
        assert!(super::validate_cookies(old).is_err());
        let filtered = super::validate_cookies(&format!("{old}\n{session}")).unwrap();
        assert!(filtered.contains(session));
        assert!(!filtered.contains("OLD"));
    }

    #[cfg(windows)]
    #[test]
    fn rewritten_jar_is_validated_scoped_encrypted_and_removed() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("mock.txt");
        let before = super::validate_cookies(".youtube.com\tTRUE\t/\tTRUE\t0\tDEMO\toriginal")?;
        let jar = super::TempJar(file.clone());
        std::fs::write(&file, &before)?;
        assert!(jar.update(&before)?.is_none());
        std::fs::write(&file, "malformed")?;
        assert!(jar.update(&before).is_err());
        std::fs::write(&file, before.replace("DEMO", "UNRELATED"))?;
        assert!(jar.update(&before).is_err());
        let next = before.replace("original", "changed");
        std::fs::write(
            &file,
            format!("{next}.invalid.example\tTRUE\t/\tTRUE\t0\tOTHER\tignored\n"),
        )?;
        let updated = jar.update(&before)?.unwrap();
        assert!(!updated.contains("changed"));
        assert_eq!(super::secrets::reveal(&updated)?, next);
        drop(jar);
        assert!(!file.exists());
        Ok(())
    }

    #[test]
    fn allowlist_cookie_domains() {
        let sample = ".youtube.com\tTRUE\t/\tTRUE\t2000000000\tKEY\tDEMO";
        let result = super::validate_cookies(&format!(
            "{sample}\n.example.com\tTRUE\t/\tTRUE\t0\tPRIVATE\tSECRET"
        ))
        .unwrap();
        assert!(!result.contains("SECRET"));
        assert!(super::validate_cookies("non-netcape").is_err());
    }
}
