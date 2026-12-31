//! Explicit, reversible migration of VRChat's URL resolver. Files staged on the
//! destination volume are checked before a single write-through rename. Neither
//! an unknown executable nor an old third-party stub is ever used for fallback.
mod activation;
pub(crate) use activation::pin_image;
pub(crate) mod windows;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ};

const LEGACY: &str = "77ed2d572b9676d86b6b3c67048c637a7814778a40b581018ebb5805b10d0f79";
// Released images from before cross-directory upgrades were supported. Only
// a verified byte-for-byte match can substitute for this folder's approval.
// Keep unknown read-only executables protected even with a forged binding.
const RELEASED: &[&str] = &[
    "e262e4850a53d2c62a67ef410b8313efdec0cccc64301592d7a2dac90999d6fa", // 0.3.1
    "4f02887411dbcbbcb74576c4bacad9b27d102fb655ed9e2ac83c2d628ad885fd", // 0.3.2
    "f1ca9221c539f8aaabfdb5eda3b0b01974757b1d72219638160ea68eb092a0d8", // 0.3.3
    "c588af1b98d15b67a6b80d6270d0a9a456075c750365e602a6132ceb330ee58a", // 0.3.4
    "832bd1a9fb4bfdcb7f6fe640d4edc3c22be7574ff9914c7b86aaac5775d3d9ab", // 0.3.5
    "6b11cb65acc56900fc5f286ce6589f1234b9339f8bb47d6baa833b0094c8fb06", // 0.3.6
];
const EXE: &str = "yt-dlp.exe";
const LIMIT: u64 = 160 * 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Game {
    pub tools: PathBuf,
    pub target: PathBuf,
    vault: PathBuf,
    activation: PathBuf,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub root: PathBuf,
    pub bridge: String,
    original: String,
    version: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub state: String,
    pub verified: bool,
    pub read_only: bool,
    pub version: Option<String>,
}
pub fn product_bridge(root: &Path) -> PathBuf {
    let packaged = root.join("Tools/VRCueBridge.exe");
    if cfg!(debug_assertions) && !packaged.is_file() {
        return root.join("VRCueBridge.exe");
    }
    packaged
}
fn checked(path: &Path, dir: bool) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if dir {
                m.is_dir()
            } else {
                m.is_file() && m.len() > 0 && m.len() <= LIMIT
            },
        "unsafePath"
    );
    Ok(m)
}
fn safe_digest(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}
pub(crate) fn digest(p: &Path) -> Result<String> {
    checked(p, false)?;
    let mut f = File::open(p)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}
/// Keep a read handle denying writes/deletion alive until the verified image is started.
pub struct Original {
    pub path: PathBuf,
    _guard: File,
}
fn validate(p: &Path) -> Result<Original> {
    checked(p, false)?;
    let guard = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(p)?;
    ensure!(windows::trusted(p), "unverified");
    Ok(Original {
        path: p.into(),
        _guard: guard,
    })
}
struct Stage(PathBuf);
impl Stage {
    fn create(dir: &Path, suffix: &str, mut input: impl Read) -> Result<Self> {
        let part = Self(dir.join(format!(".vrcue-{}.{suffix}", Uuid::new_v4().simple())));
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&part.0)?;
        std::io::copy(&mut input, &mut f)?;
        f.sync_all()?;
        Ok(part)
    }
    fn copy(dir: &Path, origin: &Path, hash: &str) -> Result<Self> {
        let staged = Self::create(dir, "exe", File::open(origin)?)?;
        ensure!(digest(&staged.0)? == hash, "changed");
        Ok(staged)
    }
    fn bridge(dir: &Path, origin: &Path, hash: &str) -> Result<Self> {
        let path = dir.join(format!(".vrcue-{}.exe", Uuid::new_v4().simple()));
        let mut f = windows::create_bridge(&path)?;
        let staged = Self(path);
        std::io::copy(&mut File::open(origin)?, &mut f)?;
        f.sync_all()?;
        drop(f);
        ensure!(digest(&staged.0)? == hash, "changed");
        Ok(staged)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Game {
    pub fn blocker() -> Option<&'static str> {
        windows::blocker().unwrap_or(Some("unavailable"))
    }
    pub fn current() -> Result<Self> {
        let home = PathBuf::from(env::var_os("USERPROFILE").context("missing")?);
        ensure!(home.is_absolute(), "unsafePath");
        Ok(Self::for_profile(&home))
    }
    pub(crate) fn for_profile(home: &Path) -> Self {
        let tools = home.join("AppData/LocalLow/VRChat/VRChat/Tools");
        Self {
            activation: home.join("AppData/Local/VRCue/Playback.json"),
            target: tools.join(EXE),
            vault: tools.join("VRCue"),
            tools,
        }
    }
    fn check(&self) -> Result<()> {
        for parent in self.tools.ancestors().take(3) {
            checked(parent, true)?;
        }
        if self.vault.try_exists()? {
            checked(&self.vault, true)?;
        }
        Ok(())
    }
    fn manifest(&self, h: &str) -> PathBuf {
        self.vault.join(format!("bridge-{h}.json"))
    }
    /// Startup and replacement serialize on the same file. Only the installer
    /// creates it, and a link in LocalLow cannot redirect the lock.
    pub(crate) fn install_lock(&self, create: bool) -> Result<File> {
        let path = self.vault.join("install.lock");
        if path.try_exists()? {
            let m = fs::symlink_metadata(&path)?;
            ensure!(
                m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                "unsafePath"
            );
        }
        Ok(OpenOptions::new()
            .read(true)
            .write(create)
            .create(create)
            .truncate(false)
            .open(path)?)
    }
    fn backup(&self, h: &str) -> PathBuf {
        self.vault.join(format!("original-{h}.exe"))
    }
    fn read_binding(&self, hash: &str) -> Result<Binding> {
        let p = self.manifest(hash);
        ensure!(checked(&p, false)?.len() <= 16384, "metadata");
        let v: Binding = serde_json::from_slice(&fs::read(p)?)?;
        ensure!(
            v.bridge == hash && safe_digest(&v.original) && v.root.is_absolute(),
            "metadata"
        );
        Ok(v)
    }
    /// Executed by the installed resolver, never by a supplied executable path.
    pub fn binding(&self) -> Result<Binding> {
        self.check()?;
        self.read_binding(&digest(&self.target)?)
    }
    pub fn original(&self, known: Option<&Binding>) -> Result<Original> {
        self.check()?;
        if let Some(binding) = known {
            let path = self.backup(&binding.original);
            if let Ok(verified) = validate(&path)
                && digest(&path)? == binding.original
            {
                return Ok(verified);
            }
        }
        // Recover even when the portable app was moved or a binding was damaged.
        if let Ok(entries) = fs::read_dir(&self.vault) {
            let mut candidates = entries
                .flatten()
                .take(128)
                .filter(|e| {
                    let name = e.file_name();
                    let s = name.to_string_lossy();
                    s.strip_prefix("original-")
                        .and_then(|s| s.strip_suffix(".exe"))
                        .is_some_and(safe_digest)
                })
                .collect::<Vec<_>>();
            candidates
                .sort_by_key(|e| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
            for e in candidates {
                if let Ok(v) = validate(&e.path())
                    && e.path() == self.backup(&digest(&e.path())?)
                {
                    return Ok(v);
                }
            }
        }
        validate(&self.tools.join("yt-dlp.exe.bkp")).context("unverified")
    }
    pub(crate) fn verified_version(&self, audit: &Audit) -> Option<String> {
        if !audit.verified {
            return None;
        }
        let original = if audit.state == "original" {
            validate(&self.target).ok()?
        } else {
            self.original(self.binding().ok().as_ref()).ok()?
        };
        windows::file_version(&original.path)
    }
    fn inspect(&self, root: &Path) -> Result<Audit> {
        self.check()?;
        let current = digest(&self.target)?;
        let binding = self.read_binding(&current).ok();
        let packaged = digest(&product_bridge(root)).ok();
        let same = packaged.as_ref() == Some(&current);
        let (state, verified) = if current == LEGACY {
            ("legacy", self.original(None).is_ok())
        } else if same || binding.is_some() {
            let valid = self.original(binding.as_ref()).is_ok();
            if same
                && binding.as_ref().is_some_and(|b| {
                    crate::pipe::same_path(&b.root, root)
                        && validate(&self.backup(&b.original)).is_ok()
                })
            {
                ("active", valid)
            } else {
                ("repair", valid)
            }
        } else if validate(&self.target).is_ok() {
            ("original", true)
        } else {
            ("unknown", false)
        };
        Ok(Audit {
            state: state.into(),
            verified,
            read_only: checked(&self.target, false)?.permissions().readonly(),
            version: binding.map(|b| b.version),
        })
    }
    pub fn audit(&self, root: &Path) -> Audit {
        self.inspect(root).unwrap_or_else(|_| Audit {
            state: if self.target.exists() {
                "unknown"
            } else {
                "missing"
            }
            .into(),
            verified: false,
            read_only: false,
            version: None,
        })
    }
    /// LocalLow is writable by other applications in the same login. A process
    /// merely adopting the resolver filename cannot submit media requests.
    pub fn authenticate_player(&self, image: &Path, root: &Path) -> Result<()> {
        ensure!(
            crate::pipe::same_path(&self.target, image),
            "Resolver mismatch"
        );
        self.check()?;
        ensure!(
            digest(&self.target)? == digest(&product_bridge(root))?,
            "Resolver mismatch"
        );
        Ok(())
    }
    /// An installed file alone does not establish that the LocalLow process
    /// can reach the player pipe. Only run our exact image, never an unknown
    /// resolver. Drop the pin immediately after CreateProcess succeeds.
    fn ping(&self, root: &Path, quiet: bool) -> Result<i32> {
        self.check()?;
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&self.target)?;
        self.authenticate_player(&self.target, root)?;
        let mut command = std::process::Command::new(&self.target);
        command.arg("--vrcue-check");
        if quiet {
            use std::process::Stdio;
            command
                .creation_flags(0x0800_0000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }
        let mut child = command.spawn()?;
        drop(guard);
        Ok(child.wait()?.code().unwrap_or(1))
    }
    pub fn check_link(&self, root: &Path) -> Result<i32> {
        let state = self.inspect(root)?;
        ensure!(
            state.state == "active" && state.verified,
            "Check the resolver binding first"
        );
        self.ping(root, false)
    }
    /// Called only on desktop open, file or service change and explicit checks.
    pub fn check_playback(&self, root: &Path, mut state: Audit) -> Audit {
        if state.verified
            && state.state == "active"
            && Self::blocker().is_none()
            && !matches!(self.ping(root, true), Ok(0))
        {
            state.state = "disconnected".into();
        }
        state
    }
    fn preserve(&self, from: &Path, dest: &Path, hash: &str) -> Result<()> {
        if dest.try_exists()? {
            ensure!(digest(dest)? == hash, "changed");
        } else {
            let part = Stage::copy(&self.vault, from, hash)?;
            fs::rename(&part.0, dest)?;
        }
        Ok(())
    }
    fn publish(&self, part: &Stage, previous: &str, can_unlock: bool) -> Result<()> {
        // A concurrent signature check or resolver ping can briefly deny rename.
        // Leave the original protected between attempts. Never retry a changed file.
        let staged = digest(&part.0).ok();
        for delay in [60, 120, 240, 480] {
            match self.publish_once(part, previous, can_unlock) {
                Err(e)
                    if e.to_string() == "replace"
                        && e.downcast_ref::<std::io::Error>()
                            .is_some_and(|io| matches!(io.raw_os_error(), Some(5 | 32 | 33))) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    ensure!(
                        staged.is_some() && digest(&part.0).ok() == staged,
                        "changed"
                    );
                }
                result => return result,
            }
        }
        self.publish_once(part, previous, can_unlock)
    }
    fn publish_once(&self, part: &Stage, previous: &str, can_unlock: bool) -> Result<()> {
        windows::check_idle()?;
        ensure!(digest(&self.target)? == previous, "changed");
        let meta = checked(&self.target, false)?;
        let perms = meta.permissions();
        if perms.readonly() {
            ensure!(can_unlock, "readOnly");
            windows::unlock_installed(&self.target, meta.file_attributes())?;
        }
        if let Err(e) = windows::replace(&part.0, &self.target) {
            if perms.readonly() && digest(&self.target).ok().as_deref() == Some(previous) {
                fs::set_permissions(&self.target, perms).context("readOnly")?;
            }
            return Err(e).context("replace");
        }
        Ok(())
    }
    /// Changes require an explicit action or prior consent. Always recheck the game before publication.
    pub fn change(&self, root: &Path, enable: bool) -> Result<Audit> {
        self.change_checked(root, enable, None)
    }
    pub(crate) fn change_checked(
        &self,
        root: &Path,
        enable: bool,
        expected: Option<(&str, &str)>,
    ) -> Result<Audit> {
        self.check().context("missing")?;
        windows::check_idle()?;
        let previous = digest(&self.target).context("missing")?;
        let bridge = product_bridge(root);
        let packaged = digest(&bridge).ok();
        if let Some((before, approved)) = expected {
            ensure!(
                before == previous && packaged.as_deref() == Some(approved),
                "changed"
            );
        }
        let known = self.read_binding(&previous).ok();
        let old = previous == LEGACY;
        let identical = packaged.as_ref() == Some(&previous);
        let ours = known.is_some() || identical;
        // A manifest in LocalLow alone must never authorize clearing a file attribute.
        let can_unlock = old
            || identical
            || (known.is_some()
                && (crate::integration::approved_image(self, root, &previous)
                    || (expected.is_some() && RELEASED.contains(&previous.as_str())))
                && validate(&self.target).is_err());
        let original = if old || ours {
            self.original(known.as_ref())?
        } else {
            validate(&self.target).context("unknown")?
        };
        if !enable && !old && !ours {
            return Ok(self.audit(root));
        }
        ensure!(
            can_unlock || !checked(&self.target, false)?.permissions().readonly(),
            "readOnly"
        );
        if enable {
            ensure!(
                packaged.is_some()
                    && crate::pipe::host_path(root).is_file()
                    && root.join("VRCue.exe").is_file(),
                "package"
            );
        }
        if !self.vault.try_exists()? {
            fs::create_dir(&self.vault)?;
        }
        checked(&self.vault, true)?;
        let lock = self.install_lock(true)?;
        lock.try_lock().context("busy")?;
        ensure!(digest(&self.target)? == previous, "changed");
        let hash = digest(&original.path)?;
        let protected = self.backup(&hash);
        self.preserve(&original.path, &protected, &hash)?;
        validate(&protected)?;
        if old {
            self.preserve(
                &self.target,
                &self.vault.join(format!("legacy-{previous}.bin")),
                &previous,
            )?;
        }
        drop(original);
        if !enable {
            let part = Stage::copy(&self.tools, &protected, &hash)?;
            validate(&part.0)?;
            self.publish(&part, &previous, can_unlock)?;
            self.remove_activation();
            ensure!(
                digest(&self.target)? == hash
                    && !checked(&self.target, false)?.permissions().readonly(),
                "changed"
            );
            return Ok(self.audit(root));
        }
        let packaged = packaged.context("package")?;
        let part = Stage::bridge(&self.tools, &bridge, &packaged)?;
        let b = Binding {
            root: root.to_owned(),
            bridge: packaged.clone(),
            original: hash.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let meta = Stage::create(
            &self.vault,
            "json",
            serde_json::to_vec_pretty(&b)?.as_slice(),
        )?;
        let dest = self.manifest(&packaged);
        if dest.try_exists()? {
            checked(&dest, false)?;
        }
        windows::replace(&meta.0, &dest)?;
        self.read_binding(&packaged)?;
        if !identical || !checked(&self.target, false)?.permissions().readonly() {
            // Publish the protected image in a single rename. A failed operation
            // leaves the original in place, and the staging file is disposable.
            let meta = checked(&part.0, false)?;
            let mut attrs = meta.permissions();
            attrs.set_readonly(true);
            fs::set_permissions(&part.0, attrs)?;
            if let Err(e) = self.publish(&part, &previous, can_unlock) {
                if let Ok(m) = checked(&part.0, false) {
                    let _ = windows::unlock_installed(&part.0, m.file_attributes());
                }
                return Err(e);
            }
        }
        if digest(&self.target)? == packaged && self.binding().is_err() {
            let restore = Stage::copy(&self.tools, &protected, &hash)?;
            self.publish(&restore, &packaged, true)?;
            bail!("metadata");
        }
        let state = self.audit(root);
        ensure!(
            state.state == "active" && state.verified && state.read_only,
            "changed"
        );
        self.register_playback(root, &packaged)?;
        Ok(state)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_installed_image_path_and_contents_before_playback() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let game = Game::for_profile(temp.path());
        fs::create_dir_all(&game.tools)?;
        let packaged = temp.path().join("Tools/VRCueBridge.exe");
        fs::create_dir(temp.path().join("Tools"))?;
        fs::write(&packaged, b"packaged")?;
        fs::write(&game.target, b"substituted")?;
        assert!(game.authenticate_player(&game.target, temp.path()).is_err());
        fs::copy(&packaged, &game.target)?;
        assert!(game.authenticate_player(&packaged, temp.path()).is_err());
        game.authenticate_player(&game.target, temp.path())?;
        Ok(())
    }
    #[test]
    fn refuses_unowned_read_only_target_and_restores_attributes_on_swap_failure() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let game = Game::for_profile(temp.path());
        fs::create_dir_all(&game.tools)?;
        fs::write(&game.target, b"unchanged")?;
        let hash = digest(&game.target)?;
        let original = fs::metadata(&game.target)?.permissions();
        let mut protected = original.clone();
        protected.set_readonly(true);
        fs::set_permissions(&game.target, protected)?;
        let missing = Stage(game.tools.join("absent"));
        if Game::blocker().is_none() {
            for (owned, message) in [(false, "readOnly"), (true, "replace")] {
                let err = game.publish(&missing, &hash, owned).unwrap_err();
                assert_eq!(err.to_string(), message);
                assert!(fs::metadata(&game.target)?.permissions().readonly());
                assert_eq!(digest(&game.target)?, hash);
            }
        }
        fs::set_permissions(&game.target, original)?;
        Ok(())
    }
    #[test]
    fn transient_read_lock_does_not_break_a_verified_replacement() -> Result<()> {
        if Game::blocker().is_some() {
            return Ok(());
        }
        let temp = tempfile::tempdir()?;
        let game = Game::for_profile(temp.path());
        fs::create_dir_all(&game.tools)?;
        fs::write(&game.target, b"before")?;
        let previous = digest(&game.target)?;
        let staged = Stage::create(&game.tools, "exe", &b"after"[..])?;
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&game.target)?;
        let reader = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(lock);
        });
        game.publish(&staged, &previous, false)?;
        reader.join().unwrap();
        assert_eq!(fs::read(game.target)?, b"after");
        Ok(())
    }
    #[test]
    fn rejects_unsigned_stub_and_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let g = Game::for_profile(temp.path());
        fs::create_dir_all(&g.tools)?;
        fs::write(&g.target, b"fake resolver")?;
        fs::write(g.tools.join("yt-dlp.exe.bkp"), b"fake signed backup")?;
        assert!(!g.audit(temp.path()).verified);
        assert!(g.original(None).is_err());
        assert!(g.change(temp.path(), true).is_err());
        assert_eq!(fs::read(g.target)?, b"fake resolver");
        assert!(!g.vault.exists());
        Ok(())
    }
}
