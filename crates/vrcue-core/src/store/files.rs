//! Reconcile database records and managed files. Move only known filenames.
//! In-use files stay at their existing paths until the last reader releases them.
use super::Store;
use crate::i18n::{event, text};
use crate::{
    logs::Logs,
    model::{Catalog, Status},
    paths::{Layout, ensure_parents, remove_if_present},
};
use anyhow::{Result, ensure};
use std::{fs, path::Path};

const BINS: [&str; 3] = ["Temporary", "Persistent", "Incomplete"];
const LEGACY_BINS: [&str; 3] = ["临时", "持久", "未完成"];

/// Remove only empty, recognized children. Unindexed items and reparse points stay put.
fn prune_empty(group: &Path, bins: &[&str], remove_group: bool) {
    if crate::paths::ensure_regular_dir(group).is_err() {
        return;
    }
    let mut matched = false;
    for bin in bins {
        let path = group.join(bin);
        if crate::paths::ensure_regular_dir(&path).is_ok() && fs::remove_dir(&path).is_ok() {
            matched = true;
        }
    }
    if matched && remove_group {
        let _ = fs::remove_dir(group);
    }
}

/// Windows rename normally replaces a destination created concurrently.
/// Publish with a no-clobber move even when another process races the check.
fn move_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (a, b) = (wide(src), wide(dest));
    // SAFETY: both owned NUL-terminated buffers live for the complete OS call.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

impl Store {
    pub fn classify_files(&self, paths: &Layout) -> Result<()> {
        Self::prepare_folders(&self.catalog, paths, &self.prefs.cache_dir)
    }
    pub(super) fn prepare_folders(
        catalog: &Catalog,
        paths: &Layout,
        cache_dir: &str,
    ) -> Result<()> {
        let root = paths.cache(cache_dir)?;
        crate::paths::ensure_managed_dir(&root)?;
        for g in &catalog.groups {
            let group = root.join(g.folder());
            crate::paths::ensure_managed_dir(&group)?;
            for sub in BINS {
                crate::paths::ensure_managed_dir(&group.join(sub))?;
            }
        }
        Ok(())
    }
    pub(super) fn prune_deleted(&self, previous: &Catalog, paths: &Layout) {
        let Ok(root) = paths.cache(&self.prefs.cache_dir) else {
            return;
        };
        if crate::paths::ensure_regular_dir(&root).is_err() {
            return;
        }
        for g in &previous.groups {
            if self.catalog.group(&g.key).is_err() {
                prune_empty(&root.join(g.folder()), &BINS, true);
            }
        }
    }
    // Only operate on names recorded for this entry. No recursive deletion.
    pub fn relocate(&mut self, id: &str, paths: &Layout) -> Result<()> {
        let m = self.get(id)?;
        if m.relative.is_empty() || self.active(id) {
            return Ok(());
        }
        let new = m.filename(&self.catalog);
        if new == m.relative {
            return Ok(());
        }
        let src = paths.file(&m.base, &m.relative, id)?;
        let dest = paths.file(&m.base, &new, id)?;
        if src == dest {
            return Ok(());
        }
        if src.is_file() {
            ensure_parents(&dest)?;
            if dest.exists() {
                ensure!(
                    src.canonicalize()? == dest.canonicalize()?,
                    text::destination_exists()
                );
            } else {
                move_file(&src, &dest)?;
            }
        } else {
            ensure!(dest.is_file(), text::unexpected_location());
        }
        if let Err(e) = self.update(id, |i| i.relative = new) {
            if !src.exists() {
                let _ = move_file(&dest, &src);
            }
            return Err(e);
        }
        if let Some(old) = src.parent().and_then(Path::parent) {
            let current = self
                .catalog
                .groups
                .iter()
                .any(|g| old.file_name() == Some(g.folder().as_ref()));
            if src
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|s| !s.is_ascii())
            {
                prune_empty(old, &LEGACY_BINS, !current);
            } else if !current {
                prune_empty(old, &BINS, true);
            }
        }
        Ok(())
    }
    pub fn tidy(&mut self, paths: &Layout, logs: &Logs) -> Result<usize> {
        self.classify_files(paths)?;
        let ids = self
            .media
            .values()
            .filter(|m| !m.relative.is_empty() && m.relative != m.filename(&self.catalog))
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        let mut deferred = 0;
        for id in ids {
            if self.active(&id)
                || self.flights.contains_key(&id)
                || matches!(
                    self.get(&id)?.status,
                    Status::Downloading | Status::Resolving
                )
            {
                deferred += 1;
                continue;
            }
            if let Err(e) = self.relocate(&id, paths) {
                deferred += 1;
                logs.warn("storage", event::move_error(self.get(&id)?.log_label(), e));
            }
        }
        let root = paths.cache(&self.prefs.cache_dir)?;
        for g in &self.catalog.groups {
            if let Ok(name) = crate::paths::folder_name(&g.name) {
                let old = root.join(name);
                if LEGACY_BINS.iter().all(|bin| old.join(bin).is_dir()) {
                    prune_empty(&old, &LEGACY_BINS, true);
                }
            }
        }
        Ok(deferred)
    }
    pub fn remove(&mut self, paths: &Layout, id: &str) -> Result<()> {
        let m = self.get(id)?;
        ensure!(
            !self.active(id)
                && !self.flights.contains_key(id)
                && !matches!(m.status, Status::Downloading | Status::Resolving),
            text::file_busy()
        );
        if !m.relative.is_empty() {
            remove_if_present(&paths.file(&m.base, &m.relative, id)?)?;
        }
        remove_if_present(&paths.data.join("Covers").join(format!("{id}.jpg")))?;
        self.db.execute("DELETE FROM media WHERE id=?1", [id])?;
        self.media.remove(id);
        self.revision += 1;
        Ok(())
    }
}
