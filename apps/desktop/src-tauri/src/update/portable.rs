//! Windows keeps the running desktop and host images locked. A temporary copy
//! of the current desktop finishes the swap after both processes exit.
use super::Issue;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::Path,
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use vrcue_bridge::pipe;
use vrcue_core::{i18n::text, paths::ensure_regular_dir};

const FILES: &str = include_str!("../../../../../scripts/release/portable-files.txt");
const PREFIX: &str = ".vrcue-update-";
const ID_LENGTH: usize = 12;
const HELPER: &str = "VRCueUpdate.exe";
const APP: &str = "VRCue.exe";

pub(super) fn packaged(root: &Path) -> bool {
    env::current_exe().is_ok_and(|exe| pipe::same_path(&exe, &root.join(APP)))
        && root.join("Tools/VRCueHost.exe").is_file()
}

fn check_paths(root: &Path) -> Result<()> {
    for dir in ["Tools", "Licenses", "Extensions", "Extensions/YouTube"] {
        ensure_regular_dir(&root.join(dir))?;
    }
    for name in FILES.lines() {
        let path = root.join(name);
        if path.try_exists()? {
            let meta = fs::symlink_metadata(path)?;
            ensure!(meta.is_file() && meta.file_attributes() & 0x400 == 0);
        }
    }
    Ok(())
}

pub(super) fn prepare(root: &Path, file: fs::File) -> Result<TempDir, Issue> {
    check_paths(root).map_err(|_| Issue::Disk)?;
    let stage = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(ID_LENGTH)
        .tempdir_in(root)
        .map_err(|_| Issue::Disk)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| Issue::Package)?;
    if zip.len() != FILES.lines().count() {
        return Err(Issue::Package);
    }
    // Never use an archive member name as a filesystem path. The release
    // script enforces the same list, excluding all user and runtime data.
    let mut remaining = 1024 * 1024 * 1024;
    for name in FILES.lines() {
        let mut entry = zip
            .by_name(&format!("VRCue/{name}"))
            .map_err(|_| Issue::Package)?;
        let size = entry.size();
        if !entry.is_file() || size == 0 || size > remaining {
            return Err(Issue::Package);
        }
        let dest = stage.path().join("new").join(name);
        fs::create_dir_all(dest.parent().unwrap()).map_err(|_| Issue::Disk)?;
        let mut out = fs::File::create_new(dest).map_err(|_| Issue::Disk)?;
        if io::copy(&mut entry.by_ref().take(size + 1), &mut out).map_err(|_| Issue::Disk)? != size
        {
            return Err(Issue::Package);
        }
        remaining -= size;
    }
    fs::copy(root.join(APP), stage.path().join(HELPER)).map_err(|_| Issue::Disk)?;
    Ok(stage)
}

pub(super) fn launch(stage: TempDir, host: u32, language: &str) -> Result<(), Issue> {
    Command::new(stage.path().join(HELPER))
        .arg("--apply-update")
        .arg(std::process::id().to_string())
        .arg(host.to_string())
        .arg(language)
        .spawn()
        .map_err(|_| Issue::Disk)?;
    let _ = stage.keep();
    Ok(())
}

// Move the main EXE away first and publish it last. No whole-directory
// replacement: user-added files, including those under Tools, stay intact.
fn replace(root: &Path, stage: &Path, restart: impl FnOnce() -> Result<()>) -> Result<()> {
    let new = stage.join("new");
    let old = stage.join("old");
    check_paths(root)?;
    check_paths(&new)?;
    let mut saved = Vec::new();
    let mut installed = Vec::new();
    let result = (|| {
        for name in FILES.lines() {
            let dest = root.join(name);
            let backup = old.join(name);
            fs::create_dir_all(dest.parent().unwrap())?;
            if dest.try_exists()? {
                fs::create_dir_all(backup.parent().unwrap())?;
                fs::rename(&dest, backup)?;
                saved.push(name);
            }
        }
        for name in FILES.lines().rev() {
            fs::rename(new.join(name), root.join(name))?;
            installed.push(name);
        }
        restart()
    })();
    if result.is_err() {
        for name in installed.into_iter().rev() {
            fs::rename(root.join(name), new.join(name))?;
        }
        for name in saved.into_iter().rev() {
            fs::rename(old.join(name), root.join(name))?;
        }
    }
    result
}

fn valid_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|id| id.len() == ID_LENGTH && id.bytes().all(|c| c.is_ascii_alphanumeric()))
}

// Run before Tauri's single-instance plugin. Derive the target exclusively
// from this helper's location, never from a caller-provided directory.
pub fn apply() -> Result<()> {
    let exe = env::current_exe()?;
    let stage = exe.parent().context("missing stage")?;
    let root = stage.parent().context("missing installation")?;
    let name = stage
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    ensure!(exe.ends_with(HELPER) && valid_name(name));
    ensure_regular_dir(stage)?;
    ensure!(!stage.join("old").try_exists()?);
    let mut args = env::args().skip(2);
    let desktop = args.next().context("desktop")?.parse()?;
    let host = args.next().context("host")?.parse()?;
    vrcue_core::i18n::set_language(
        &args.next().unwrap_or_default(),
        crate::system::system_language(),
    );
    let running =
        |pid, name: &str| pipe::image(pid).is_ok_and(|p| pipe::same_path(&p, &root.join(name)));
    let restart = || -> Result<()> {
        Command::new(root.join(APP))
            .current_dir(root)
            .args(["--cleanup-update", name])
            .spawn()?;
        Ok(())
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let result = (|| {
        while running(desktop, APP) || running(host, "Tools/VRCueHost.exe") {
            ensure!(Instant::now() < deadline, "busy");
            sleep(Duration::from_millis(150));
        }
        ensure!(packaged_files(root, stage)?);
        replace(root, stage, restart)
    })();
    if result.is_err() {
        // If recovery itself failed, keep both folders for manual recovery.
        if !root.join(APP).is_file() || stage.join("old").join(APP).exists() {
            crate::system::fatal(&format!("{}\n{}", text::update_recovery(), stage.display()));
            return Ok(());
        }
        crate::system::fatal(text::update_failed());
        restart()?;
    }
    let _ = fs::remove_dir_all(stage.join("old"));
    let _ = fs::remove_dir_all(stage.join("new"));
    Ok(())
}

fn packaged_files(root: &Path, stage: &Path) -> Result<bool> {
    ensure_regular_dir(&stage.join("new"))?;
    Ok(root.join(APP).is_file()
        && FILES
            .lines()
            .all(|name| stage.join("new").join(name).is_file()))
}

pub fn cleanup(root: &Path, name: &str) {
    if !valid_name(name) {
        return;
    }
    let stage = root.join(name);
    if ensure_regular_dir(&stage).is_err() {
        return;
    }
    // The helper may still be releasing its image as the new UI starts.
    std::thread::spawn(move || {
        for _ in 0..50 {
            if fs::remove_file(stage.join(HELPER)).is_ok() {
                let _ = fs::remove_dir(stage);
                break;
            }
            sleep(Duration::from_millis(100));
        }
    });
}

#[cfg(test)]
mod tests;
