use crate::i18n::text;
use anyhow::{Context, Result, bail, ensure};
use std::path::{Component, Path, PathBuf};
use std::{env, fs, io::Write};
use uuid::Uuid;

pub(crate) fn media_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Clone)]
pub struct Layout {
    pub root: PathBuf,
    pub data: PathBuf,
    pub logs: PathBuf,
    pub exports: PathBuf,
    pub tools: PathBuf,
    pub runtime: PathBuf,
}

impl Layout {
    pub fn portable() -> Result<Self> {
        Self::at(env::current_exe()?.parent().context(text::root_missing())?)
    }
    pub fn at(folder: &Path) -> Result<Self> {
        ensure!(folder.is_absolute(), text::root_absolute());
        check_writable(folder).context(text::root_denied())?;
        let root = folder.to_owned();
        let layout = Self {
            data: root.join("Data"),
            logs: root.join("Logs"),
            exports: root.join("Exports"),
            tools: root.join("Tools"),
            runtime: root.join("Runtime"),
            root,
        };
        for sub in [
            &layout.data,
            &layout.logs,
            &layout.exports,
            &layout.tools,
            &layout.runtime,
        ] {
            fs::create_dir_all(sub)?;
        }
        Ok(layout)
    }
    pub fn cache(&self, override_path: &str) -> Result<PathBuf> {
        if override_path.is_empty() {
            return Ok(self.root.join("Cache"));
        }
        let p = PathBuf::from(override_path);
        ensure!(
            p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir)),
            text::cache_absolute()
        );
        #[cfg(windows)]
        ensure!(
            matches!(p.components().next(),Some(Component::Prefix(x)) if matches!(x.kind(),std::path::Prefix::Disk(_))),
            text::local_drive()
        );
        ensure!(
            p.file_name().is_some() && p != self.root,
            text::cache_separate()
        );
        Ok(p)
    }
    pub fn file(&self, base: &str, relative: &str, id: &str) -> Result<PathBuf> {
        let path = Path::new(relative);
        ensure!(
            !relative.is_empty()
                && path.components().all(|c| matches!(c, Component::Normal(_)))
                && !relative.contains(':'),
            text::cache_invalid()
        );
        ensure!(media_id(id), text::cache_id());
        let parts = relative.split('/').collect::<Vec<_>>();
        ensure!(
            parts.len() == 3
                && matches!(
                    parts[1],
                    "Temporary" | "Persistent" | "Incomplete" | "临时" | "持久" | "未完成"
                ),
            text::cache_outside()
        );
        // Accept previous display-name folders only for indexed legacy files.
        folder_name(parts[0])?;
        if parts[1].is_ascii() {
            ensure!(parts[0].is_ascii(), text::cache_outside());
        }
        let (stem, ext) = parts[2].rsplit_once('.').context(text::cache_extension())?;
        let prefix = stem
            .strip_suffix(id)
            .and_then(|s| s.strip_suffix('_'))
            .context(text::cache_mismatch())?;
        ensure!(
            !prefix.is_empty()
                && prefix.len() <= 32
                && prefix
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            text::cache_name()
        );
        ensure!(
            if matches!(parts[1], "Incomplete" | "未完成") {
                ext == "part"
            } else {
                vrcue_bridge::protocol::media_extension(ext) || ext == "vrcpack"
            },
            text::category_mismatch()
        );
        let root = self.cache(base)?;
        ensure_regular_dir(&root)?;
        let mut current = root.clone();
        for part in path.components() {
            current.push(part);
            if let Ok(meta) = fs::symlink_metadata(&current) {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(meta.file_attributes() & 0x400 == 0, text::path_reparse());
                }
                ensure!(!meta.is_symlink(), text::path_symlink());
            }
        }
        Ok(current)
    }
}

/// Query the volume hosting this task, which may differ from the EXE volume.
pub fn available_bytes(dir: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
        let name = dir.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let mut available = 0_u64;
        // SAFETY: name is NUL terminated. Available points to a writable u64.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                name.as_ptr(),
                &mut available,
                null_mut(),
                null_mut(),
            )
        };
        if ok != 0 {
            return Some(available);
        }
    }
    #[cfg(not(windows))]
    let _ = dir;
    None
}

pub(crate) fn ensure_regular_dir(path: &Path) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(meta.is_dir() && !meta.is_symlink(), text::category_exists());
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                text::category_reparse()
            );
        }
    }
    Ok(())
}
pub(crate) fn ensure_managed_dir(path: &Path) -> Result<()> {
    ensure_regular_dir(path)?;
    fs::create_dir_all(path)?;
    ensure_regular_dir(path)
}

pub fn check_writable(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!(".vrcue-{}.tmp", Uuid::new_v4().simple()));
    let mut f = fs::File::create_new(&path)?;
    let check = f.write_all(b"VRCue").and_then(|_| f.sync_data());
    drop(f);
    fs::remove_file(&path)?;
    Ok(check?)
}

pub fn folder_name(s: &str) -> Result<&str> {
    let v = s.trim();
    let stem = v
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if v.is_empty()
        || v.chars().count() > 40
        || v.ends_with('.')
        || v.starts_with('.')
        || v.chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || ((stem.starts_with("LPT") || stem.starts_with("COM"))
            && stem.chars().count() == 4
            && stem.ends_with([
                '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
            ]))
    {
        bail!(text::group_invalid());
    }
    Ok(v)
}

pub fn ensure_parents(file: &Path) -> Result<()> {
    fs::create_dir_all(file.parent().context(text::parent_missing())?)?;
    Ok(())
}

pub fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_names() {
        for n in [
            "..",
            r"bad\path",
            "..//",
            "CON.mp4",
            "Lpt1",
            "COM¹",
            "x.",
            "x:y",
            "aux  .exe",
        ] {
            assert!(folder_name(n).is_err(), "{n}");
        }
        assert_eq!(folder_name(" 我的来源 ").unwrap(), "我的来源");
    }
    #[test]
    fn only_owned_files() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout::at(d.path()).unwrap();
        assert_eq!(layout.cache("").unwrap(), d.path().join("Cache"));
        assert!(layout.file("", "../x.sqlite", "x").is_err());
        assert!(layout.file("", "Data/config", "ab").is_err());
        let id = "f".repeat(32);
        for bad in [
            "../临时/video_@.mp4",
            "Data/持久/file_@.exe",
            "来源/临时/dir/video_@.mp4",
            "来源/未完成/video_@.mp4",
            "来源/持久/video_@.part",
            "来源/持久/video_@a.mp4",
        ] {
            assert!(layout.file("", &bad.replace('@', &id), &id).is_err());
        }
        assert!(
            layout
                .file("", &format!("来源/持久/YT-example_{id}.mp4"), &id)
                .is_ok()
        );
    }
}
