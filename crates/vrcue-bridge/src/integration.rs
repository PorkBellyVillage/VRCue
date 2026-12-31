//! User-authorized connection maintenance. No resident elevated process.
//! Stop maintaining before restoring, including when restore is run via CLI.
pub mod hosts;
mod proxy;
#[cfg(test)]
pub(crate) use hosts::has_mapping;

use crate::install::{self, Audit, Game};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub fn alias_ready() -> bool {
    hosts::status() == "local" && proxy::read().is_ok_and(|s| s.direct(crate::protocol::LEGACY))
}
#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Consent {
    root: PathBuf,
    target: PathBuf,
    image: String,
    auto: bool,
    network: bool,
    owned: proxy::Owned,
    mapping: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    update: Option<Update>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Update {
    baseline: String,
    saw_game: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub audit: Audit,
    original_version: Option<String>,
    blocker: Option<&'static str>,
    auto: bool,
    network: bool,
    cleanup: bool,
    hosts: &'static str,
    direct: bool,
    alias_direct: bool,
    scripted: bool,
    managed: bool,
    needs_approval: bool,
    other_install: bool,
    updating: bool,
    saw_game: bool,
}
fn verify_path(path: &Path, dir: bool) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if dir {
                m.is_dir()
            } else {
                m.is_file() && m.len() <= 16384
            },
        "unsafePath"
    );
    Ok(())
}
pub fn location(root: &Path) -> PathBuf {
    root.join("Data/Connection.json")
}
fn lock(root: &Path) -> Result<File> {
    let dir = root.join("Data");
    fs::create_dir_all(&dir)?;
    verify_path(&dir, true)?;
    let path = dir.join("Connection.lock");
    if path.try_exists()? {
        verify_path(&path, false)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock().context("busy")?;
    Ok(file)
}
impl Consent {
    fn load(game: &Game, root: &Path) -> Result<Self> {
        let file = location(root);
        let empty = || Self {
            root: root.into(),
            target: game.target.clone(),
            ..Default::default()
        };
        if !file.try_exists()? {
            return Ok(Self {
                auto: true,
                network: true,
                ..empty()
            });
        }
        verify_path(&root.join("Data"), true)?;
        verify_path(&file, false)?;
        let plan: Self = serde_json::from_slice(&fs::read(file)?)?;
        if plan.root != root || plan.target != game.target {
            // A moved installation must be confirmed explicitly.
            return Ok(empty());
        }
        Ok(plan)
    }
    fn save(&self) -> Result<()> {
        let temp = self
            .root
            .join("Data")
            .join(format!(".connection-{}.tmp", Uuid::new_v4()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let result = (|| -> Result<()> {
            f.write_all(&serde_json::to_vec_pretty(self)?)?;
            f.sync_all()?;
            drop(f);
            install::windows::replace(&temp, &location(&self.root))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
    fn mapping_id(&self) -> Option<Uuid> {
        self.mapping
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok())
    }
    fn proxy(&mut self, enable: bool) -> Result<bool> {
        if !enable && !self.owned.any() {
            return Ok(false);
        }
        let settings = proxy::read().context("proxy")?;
        let (next, owned) = settings.plan(&self.owned, enable);
        // Persist ownership before a write, and relinquish it only after cleanup.
        if enable && self.owned != owned {
            self.owned = owned.clone();
            self.save()?;
        }
        let changed = settings.commit(&next)?;
        if !enable {
            self.owned = owned;
            self.save()?;
        }
        Ok(changed)
    }
    fn local_settings(&mut self, enable: bool, prompt: bool) -> Result<()> {
        let exe = install::product_bridge(&self.root);
        if enable {
            match hosts::status() {
                "missing" => {
                    ensure!(prompt, "hosts");
                    let id = Uuid::new_v4();
                    self.mapping = Some(id.to_string());
                    self.save()?;
                    hosts::prompt(&exe, id, true)?;
                }
                "local" | "dns" => (),
                _ => anyhow::bail!("hostsConflict"),
            }
            self.proxy(true)?;
        } else {
            self.proxy(false)?;
            if let Some(id) = self.mapping_id() {
                if hosts::owns(id) {
                    ensure!(prompt, "hosts");
                    hosts::prompt(&exe, id, false)?;
                }
                self.mapping = None;
                self.save()?;
            }
        }
        Ok(())
    }
}
pub fn report(game: &Game, root: &Path) -> Result<Report> {
    let c = Consent::load(game, root)?;
    let settings = proxy::read().ok();
    let direct = |h| settings.as_ref().is_some_and(|p| p.direct(h));
    let hosts = hosts::status();
    let managed = c.mapping_id().is_some_and(hosts::owns);
    let known = c.image.is_empty()
        || install::digest(&install::product_bridge(root))
            .ok()
            .as_ref()
            == Some(&c.image);
    let audit = game.check_playback(root, game.audit(root));
    Ok(Report {
        original_version: game.verified_version(&audit),
        audit,
        blocker: Game::blocker(),
        auto: c.auto,
        network: c.network,
        cleanup: managed || c.owned.any(),
        hosts,
        managed,
        direct: direct(crate::protocol::LOOPBACK) && direct("localhost"),
        alias_direct: direct(crate::protocol::LEGACY),
        scripted: settings.is_none_or(|p| p.scripted()),
        needs_approval: !known,
        other_install: game.binding().is_ok_and(|b| b.root != root),
        updating: c.update.is_some(),
        saw_game: c.update.is_some_and(|u| u.saw_game),
    })
}
/// Save the first-run choice independently of the game file. In particular,
/// closing the WebView while VRChat is running must not lose the pending install.
pub fn welcome(game: &Game, root: &Path, direct: bool) -> Result<()> {
    let _guard = lock(root)?;
    let mut c = Consent::load(game, root)?;
    if !root.join("Data/Welcome.pending").try_exists()? || !c.auto || c.update.is_some() {
        return Ok(());
    }
    if direct {
        ensure!(
            !game
                .binding()
                .is_ok_and(|b| !crate::pipe::same_path(&b.root, root)),
            "changed"
        );
        c.local_settings(true, true)?;
    }
    c.network = direct;
    c.save()
}

/// Only explicit user actions enter this function. Automatic maintenance never
/// prompts, changes hosts, accepts a different installation, or migrates a stub.
pub fn configure(
    game: &Game,
    root: &Path,
    enable: bool,
    auto: bool,
    network: bool,
) -> Result<Audit> {
    configure_plan(game, root, enable, auto, network, true)
}
pub fn connect_existing(game: &Game, root: &Path) -> Result<Audit> {
    ensure!(hosts::status() == "local", "hosts");
    configure_plan(game, root, true, true, true, false)
}
fn configure_plan(
    game: &Game,
    root: &Path,
    enable: bool,
    auto: bool,
    network: bool,
    prompt: bool,
) -> Result<Audit> {
    let _guard = lock(root)?;
    let mut c = Consent::load(game, root)?;
    if !enable {
        ensure!(Game::blocker().is_none(), "busy");
        c.auto = false;
        c.network = false;
        c.update = None;
        c.save()?;
        let previous = install::digest(&game.target)?;
        let packaged = install::digest(&install::product_bridge(root)).context("package")?;
        let state = game.change_checked(root, false, Some((&previous, &packaged)))?;
        c.local_settings(false, true)?;
        c.image.clear();
        c.save()?;
        return Ok(state);
    }
    ensure!(Game::blocker().is_none(), "busy");
    let previous = install::digest(&game.target)?;
    let before = game.audit(root);
    ensure!(before.verified, "unverified");
    let hash = install::digest(&install::product_bridge(root)).context("package")?;
    let old = c.clone();
    c.auto = false;
    c.network = false;
    c.save()?;
    let result = (|| -> Result<Audit> {
        c.local_settings(network, prompt)?;
        // Changing maintenance settings for an already active bridge needs no
        // executable or binding replacement. Keep the existing read-only file.
        let state = if before.state == "active" && before.read_only {
            ensure!(
                install::digest(&game.target)? == previous && previous == hash,
                "changed"
            );
            game.register_playback(root, &hash)?;
            game.audit(root)
        } else {
            game.change_checked(root, true, Some((&previous, &hash)))?
        };
        c.image = hash.clone();
        c.update = None;
        c.auto = auto;
        c.network = network;
        c.save()?;
        Ok(state)
    })();
    if result.is_err() {
        if !old.network && network {
            c.auto = false;
            c.network = false;
            c.save()?;
            if c.local_settings(false, prompt).is_err() {
                anyhow::bail!("cleanup");
            }
        }
        if before.state == "original" && game.audit(root).state == "active" {
            game.change_checked(root, false, Some((&hash, &hash)))?;
        }
        if old.network == network || !old.network {
            old.save()?;
        }
    }
    result
}
/// Only a previous approval in the application directory can identify an
/// older protected bridge. Never trust a LocalLow manifest on its own.
pub(crate) fn approved_image(game: &Game, root: &Path, hash: &str) -> bool {
    Consent::load(game, root).is_ok_and(|c| c.image == hash)
}

/// Leave a writable, signed resolver in place for one VRChat session. Persist
/// the pause before publishing it, including across a tray restart.
pub fn begin_update(game: &Game, root: &Path) -> Result<Audit> {
    let _guard = lock(root)?;
    let mut c = Consent::load(game, root)?;
    ensure!(Game::blocker().is_none() && c.update.is_none(), "busy");
    let image = install::digest(&install::product_bridge(root)).context("package")?;
    let audit = game.audit(root);
    ensure!(audit.state == "active" && audit.verified, "unverified");
    let binding = game.binding()?;
    let baseline = install::digest(&game.original(Some(&binding))?.path)?;
    let old = c.clone();
    c.image = image.clone();
    c.update = Some(Update {
        baseline,
        saw_game: false,
    });
    c.save()?;
    match game.change_checked(root, false, Some((&image, &image))) {
        Ok(state) => {
            ensure!(
                state.verified && state.state == "original" && !state.read_only,
                "unverified"
            );
            Ok(state)
        }
        Err(e) => {
            // If publication already happened, keep the pause until reviewed.
            if install::digest(&game.target).ok().as_ref() == Some(&image) {
                old.save()?;
            }
            Err(e)
        }
    }
}

impl Update {
    fn ready(&self, current: &str) -> bool {
        self.saw_game || self.baseline != current
    }
}

fn maintain_update(game: &Game, c: &mut Consent, inspect: bool) -> Result<&'static str> {
    let update = c.update.as_mut().context("missing")?;
    match Game::blocker() {
        Some("game") => {
            if !update.saw_game {
                update.saw_game = true;
                c.save()?;
            }
            return Ok("updating");
        }
        Some(_) => return Ok("waiting"),
        None => (),
    }
    // With no session and no change in metadata, do not hash a large executable
    // on every poll. The watcher also schedules periodic full inspections.
    if !inspect && !update.saw_game {
        return Ok("updating");
    }
    let previous = install::digest(&game.target)?;
    let state = game.audit(&c.root);
    if state.verified && state.state == "active" && state.read_only {
        // Interrupted immediately before the swap or after reconnection.
        c.update = None;
        c.save()?;
        return Ok("idle");
    }
    if !state.verified || state.state != "original" || state.read_only {
        return Ok("review");
    }
    if !update.ready(&previous) {
        return Ok("updating");
    }
    let changed = update.baseline != previous;
    game.change_checked(&c.root, true, Some((&previous, &c.image)))?;
    c.update = None;
    c.save()?;
    Ok(if changed { "updated" } else { "resumed" })
}

/// The desktop embeds the SHA-256 of the companion produced by its release
/// build. Neither a loose checksum file nor LocalLow metadata can grant
/// permission to publish a new image. A saved opt-out always wins.
fn automatic_change(
    game: &Game,
    c: &mut Consent,
    fresh: bool,
    packaged: &str,
    pin: Option<&str>,
) -> Result<&'static str> {
    if pin != Some(packaged) || (!fresh && (!c.auto || c.image.is_empty())) {
        return Ok("approval");
    }
    if Game::blocker().is_some() {
        if fresh && !location(&c.root).try_exists()? {
            // Keep the image empty until the verified original can be inspected.
            // This is distinct from an explicit restore, which disables auto.
            c.save()?;
        }
        return Ok("waiting");
    }
    if !game.target.try_exists()? {
        return Ok("missing");
    }
    let previous = install::digest(&game.target)?;
    let audit = game.audit(&c.root);
    if !audit.verified {
        return Ok("review");
    }

    let original = audit.state == "original" && !audit.read_only;
    let bound = game
        .binding()
        .is_ok_and(|b| crate::pipe::same_path(&b.root, &c.root));
    let owned = !fresh && bound && audit.state == "repair" && previous == c.image;
    // A previous publication may have completed just before the app quit.
    let published = bound && previous == packaged && audit.state == "active";
    if !(original || owned || published) {
        return Ok("review");
    }
    if c.update.is_some() {
        if !original && !published {
            return Ok("review");
        }
        c.image = packaged.to_owned();
        c.save()?;
        return maintain_update(game, c, true);
    }
    if fresh {
        // Record the default before publication so a failed rename can retry.
        // Retain the user's direct-playback choice, including a welcome skip.
        c.image = packaged.to_owned();
        c.save()?;
    }
    if !published || !audit.read_only {
        game.change_checked(&c.root, true, Some((&previous, packaged)))?;
    } else {
        game.register_playback(&c.root, packaged)?;
    }
    if !fresh {
        c.image = packaged.to_owned();
        c.save()?;
    }
    Ok(if fresh { "connected" } else { "upgraded" })
}

/// Always reread settings inside the lock. A restore writes a disabled plan,
/// so a future start cannot confuse a deliberate restore with a first run.
pub fn reconcile(
    game: &Game,
    root: &Path,
    inspect: bool,
    pins: Option<(&str, &str)>,
) -> Result<&'static str> {
    let _guard = lock(root)?;
    let mut c = Consent::load(game, root)?;
    if !c.auto && !c.network && c.update.is_none() {
        return Ok("off");
    }
    let fresh = c.auto && c.image.is_empty() && c.update.is_none();
    let packaged = install::digest(&install::product_bridge(root)).context("package")?;
    // A release can update the worker or desktop without changing the bridge.
    // Only renew activation for this desktop's own pair of companions.
    let _host = if c.auto
        && (inspect || fresh || packaged != c.image || c.update.is_some())
        && let Some((bridge, host)) = pins
    {
        ensure!(packaged == bridge, "package");
        Some(install::pin_image(&crate::pipe::host_path(root), host).context("package")?)
    } else {
        None
    };
    if fresh || packaged != c.image {
        return automatic_change(game, &mut c, fresh, &packaged, pins.map(|p| p.0));
    }
    if c.update.is_some() {
        return maintain_update(game, &mut c, inspect);
    }
    // A failed proxy check must never prevent repairing a signed resolver.
    if c.auto && inspect {
        let busy = Game::blocker().is_some();
        let previous = install::digest(&game.target);
        if busy && previous.as_ref().ok() != Some(&c.image) {
            return Ok("waiting");
        }
        let previous = previous?;
        let state = game.audit(root);
        if state.state == "active" && state.verified && state.read_only {
            if pins.is_some() {
                game.register_playback(root, &packaged)?;
            }
        } else if busy {
            return Ok("waiting");
        } else if state.verified
            && !state.read_only
            && matches!(state.state.as_str(), "original" | "active")
        {
            game.change_checked(root, true, Some((&previous, &c.image)))?;
            return Ok("reconnected");
        } else {
            return Ok("review");
        }
        if busy {
            return Ok("idle");
        }
    }
    if c.network
        && !root.join("Data/Welcome.pending").try_exists()?
        && hosts::status() == "local"
        && c.proxy(true)?
    {
        return Ok("direct");
    }
    Ok("idle")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_survive_waiting_but_never_override_a_saved_choice() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let game = Game::for_profile(root);
        let c = Consent::load(&game, root)?;
        assert!(c.auto && c.network && c.image.is_empty());
        fs::create_dir(root.join("Data"))?;
        fs::write(root.join("Data/Welcome.pending"), "")?;
        c.save()?;
        welcome(&game, root, false)?;
        let mut pending = Consent::load(&game, root)?;
        assert!(pending.auto && !pending.network && pending.image.is_empty());
        pending.auto = false;
        pending.save()?;
        assert_eq!(reconcile(&game, root, true, None)?, "off");
        let restored = Consent::load(&game, root)?;
        assert!(!restored.auto && !restored.network);
        Ok(())
    }

    #[test]
    fn old_consent_survives_upgrade_and_update_waits_through_restart() -> Result<()> {
        let c = Consent {
            auto: true,
            network: true,
            ..Default::default()
        };
        let old = serde_json::to_string(&c)?;
        assert!(!old.contains("update"));
        let mut plan: Consent = serde_json::from_str(&old)?;
        assert!(plan == c);
        let mut update = Update {
            baseline: "original".into(),
            saw_game: false,
        };
        assert!(!update.ready("original"));
        assert!(update.ready("new"));
        update.saw_game = true;
        plan.update = Some(update);
        let restored: Consent = serde_json::from_slice(&serde_json::to_vec(&plan)?)?;
        assert!(restored.update.unwrap().ready("original"));
        assert!(restored.auto && restored.network);
        Ok(())
    }
}
