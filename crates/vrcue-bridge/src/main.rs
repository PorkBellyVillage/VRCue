use anyhow::{Context, Result, ensure};
use std::{env, process};
use vrcue_bridge::{install::Game, pipe::same_path, resolver};
fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(e) => {
            eprintln!("VRCue • {e:#}");
            process::exit(1)
        }
    }
}
fn run() -> Result<i32> {
    let exe = env::current_exe()?;
    if exe
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("VRCueBridge.exe"))
        && let Some(action @ ("hosts-add" | "hosts-remove")) = env::args().nth(1).as_deref()
    {
        vrcue_bridge::integration::hosts::elevated(action, &env::args().nth(2).context("id")?)?;
        return Ok(0);
    }
    let game = Game::current()?;
    if same_path(&exe, &game.target) {
        return resolver::run(game, env::args_os().skip(1).collect());
    }
    ensure!(
        exe.file_name()
            .is_some_and(|f| f.eq_ignore_ascii_case("VRCueBridge.exe")),
        "Unexpected resolver location"
    );
    let dir = exe.parent().context("Missing application folder")?;
    let root = if dir.ends_with("Tools") {
        dir.parent().context("Missing application folder")?
    } else {
        dir
    };
    let state = match env::args().nth(1).as_deref() {
        Some("check") => return game.check_link(root),
        Some("install") => game.change(root, true)?,
        Some("connect-existing") => vrcue_bridge::integration::connect_existing(&game, root)?,
        Some("diagnose") => {
            println!(
                "{}",
                serde_json::to_string(&vrcue_bridge::integration::report(&game, root)?)?
            );
            return Ok(0);
        }
        Some("restore") => vrcue_bridge::integration::configure(&game, root, false, false, false)?,
        Some("status") | None => game.audit(root),
        _ => anyhow::bail!(
            "VRCueBridge.exe [status | diagnose | check | install | connect-existing | restore]"
        ),
    };
    println!("{}", serde_json::to_string(&state)?);
    Ok(0)
}
