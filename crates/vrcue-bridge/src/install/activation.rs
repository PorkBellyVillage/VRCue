//! A binding in LocalLow alone must never select an executable to start.
//! Remember the approved installation outside the game directory, per user.
use super::{Binding, Game, Stage, checked, digest, product_bridge, windows};
use crate::pipe::{host_path, same_path};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Activation {
    root: PathBuf,
    bridge: String,
    host: String,
}

impl Game {
    fn activation(&self) -> Result<Activation> {
        checked(self.activation.parent().context("missing")?, true)?;
        ensure!(checked(&self.activation, false)?.len() <= 16384, "metadata");
        Ok(serde_json::from_slice(&fs::read(&self.activation)?)?)
    }

    pub(crate) fn register_host(&self, root: &Path, bridge: &str) -> Result<()> {
        let dir = self.activation.parent().context("missing")?;
        fs::create_dir_all(dir)?;
        checked(dir, true)?;
        let record = Activation {
            root: root.into(),
            bridge: bridge.into(),
            host: digest(&host_path(root))?,
        };
        if self.activation().is_ok_and(|old| old == record) {
            return Ok(());
        }
        let part = Stage::create(dir, "tmp", serde_json::to_vec(&record)?.as_slice())?;
        windows::replace(&part.0, &self.activation)?;
        Ok(())
    }

    pub(super) fn remove_activation(&self) {
        if self.activation().is_ok() {
            let _ = fs::remove_file(&self.activation);
        }
    }

    fn verified_host(&self, binding: &Binding) -> Result<(PathBuf, File)> {
        let approved = self.activation()?;
        let root = &approved.root;
        ensure!(
            root == &binding.root
                && approved.bridge == binding.bridge
                && matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))),
            "Unrecognized installation"
        );
        let host = host_path(root);
        checked(root, true)?;
        checked(host.parent().context("missing")?, true)?;
        checked(&host, false)?;
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&host)?;
        ensure!(
            digest(&host)? == approved.host && digest(&product_bridge(root))? == binding.bridge,
            "Package changed"
        );
        Ok((host, guard))
    }

    /// The caller holds the install lock until the playback pipe is available.
    pub(crate) fn start_host(&self, binding: &Binding) -> Result<()> {
        ensure!(
            same_path(&std::env::current_exe()?, &self.target),
            "Resolver mismatch"
        );
        let (host, _guard) = self.verified_host(binding)?;
        windows::start_player_host(&host, &binding.root)?;
        Ok(())
    }
}

#[test]
fn activation_requires_the_approved_directory_and_both_images() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let game = Game::for_profile(temp.path());
    let root = temp.path().join("app");
    let other = temp.path().join("other");
    for dir in [&root, &other] {
        fs::create_dir_all(dir.join("Tools"))?;
        fs::write(dir.join("Tools/VRCueHost.exe"), b"service")?;
        fs::write(dir.join("Tools/VRCueBridge.exe"), b"resolver")?;
    }
    let mut binding = Binding {
        root: root.clone(),
        bridge: digest(&product_bridge(&root))?,
        original: String::new(),
        version: String::new(),
    };
    assert!(game.verified_host(&binding).is_err());
    game.register_host(&root, &binding.bridge)?;
    let (host, guard) = game.verified_host(&binding)?;
    assert!(fs::write(&host, b"substituted").is_err());
    drop(guard);
    binding.root = other;
    assert!(game.verified_host(&binding).is_err());
    binding.root = root.clone();
    fs::write(product_bridge(&root), b"changed")?;
    assert!(game.verified_host(&binding).is_err());
    fs::write(product_bridge(&root), b"resolver")?;
    fs::write(host, b"changed")?;
    assert!(game.verified_host(&binding).is_err());
    game.remove_activation();
    assert!(!game.activation.exists());
    Ok(())
}
