//! Plan before unlinking. Probes and offers never evict anything. The writer
//! rechecks and reserves its bytes under the store lock at admission.
use super::Core;
use crate::{
    i18n::{MISSING_ERRORS, event, text},
    model::{Media, PERSIST, Status},
    paths::available_bytes,
    store::Store,
};
use anyhow::{Result, ensure};
use std::io::ErrorKind;

impl Store {
    pub(super) fn idle(&self, m: &Media) -> bool {
        matches!(m.status, Status::Complete | Status::Paused | Status::Failed)
            && !self.active(&m.id)
            && !self.flights.contains_key(&m.id)
    }

    fn eviction_plan(&self, id: &str, required: u64) -> Result<Vec<String>> {
        let limit = u64::from(self.prefs.quota_gb) * 1_000_000_000;
        ensure!(required <= limit, text::quota_low());
        let mut deficit = self.reserved_except(id).saturating_sub(limit - required);
        if deficit == 0 {
            return Ok(Vec::new());
        }
        let mut candidates: Vec<_> = self
            .media
            .values()
            .filter(|m| m.id != id && m.saved > 0 && self.idle(m))
            .collect();
        candidates.sort_unstable_by_key(|m| {
            (
                m.policy == PERSIST,
                m.played.max(m.created),
                m.created,
                &m.id,
            )
        });
        let mut victims = Vec::new();
        for m in candidates {
            victims.push(m.id.clone());
            deficit = deficit.saturating_sub(m.saved);
            if deficit == 0 {
                return Ok(victims);
            }
        }
        // A large request or other active writers can make admission impossible.
        anyhow::bail!(text::quota_low())
    }
}

impl Core {
    pub(super) fn remove_media(&self, store: &mut Store, id: &str) -> Result<()> {
        store.remove(&self.paths, id)?;
        store.priority.remove(id);
        self.sessions.lock().retain(|_, v| v.id != id);
        self.recovery.remove(id);
        self.offers.take(id);
        Ok(())
    }

    pub(super) fn plan_download(
        &self,
        s: &Store,
        id: &str,
        size: u64,
        saved: u64,
    ) -> Result<Vec<String>> {
        let victims = s.eviction_plan(id, size.max(saved))?;
        let base = s.media.get(id).map_or(&s.prefs.cache_dir, |m| &m.base);
        let root = self.paths.cache(base)?;
        if let Some(free) = available_bytes(&root) {
            let reclaimable = victims
                .iter()
                .filter_map(|k| s.media.get(k))
                .filter(|m| &m.base == base)
                .fold(0u64, |sum, m| sum.saturating_add(m.saved));
            ensure!(
                size.saturating_sub(saved) <= free.saturating_add(reclaimable),
                text::disk_full()
            );
        }
        Ok(victims)
    }

    pub(super) fn evict(&self, s: &mut Store, ids: Vec<String>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut bytes = 0;
        for id in &ids {
            bytes += s.get(id)?.saved;
            self.remove_media(s, id)?;
        }
        self.logs.info("storage", event::evicted(ids.len(), bytes));
        Ok(())
    }

    /// Reducing the limit can leave already-saved bytes over budget. If
    /// readers prevent a complete plan, retry on the next maintenance pass.
    pub(super) fn trim_overage(&self, s: &mut Store) {
        let saved = s
            .media
            .values()
            .fold(0u64, |sum, m| sum.saturating_add(m.saved));
        if saved > u64::from(s.prefs.quota_gb) * 1_000_000_000
            && let Ok(victims) = s.eviction_plan("", 0)
            && let Err(e) = self.evict(s, victims)
        {
            self.logs.warn("storage", event::cleanup_error(e));
        }
    }

    pub(super) fn reserve_stream(&self, id: &str, end: u64) -> Result<()> {
        let mut s = self.store.lock();
        let m = s.get(id)?;
        ensure!(m.status == Status::Downloading, text::job_paused());
        if end <= m.reserved {
            return Ok(());
        }
        let ids = s.eviction_plan(id, end)?;
        self.evict(&mut s, ids)?;
        if let Some(m) = s.media.get_mut(id) {
            m.reserved = end;
        }
        Ok(())
    }

    fn invalid(&self, m: &Media) -> Result<bool> {
        if m.relative.is_empty() {
            return Ok(m.status == Status::Failed
                && m.saved == 0
                && MISSING_ERRORS.contains(&m.error.as_str()));
        }
        let file = self.paths.file(&m.base, &m.relative, &m.id)?;
        match file.metadata() {
            Ok(meta) if meta.is_file() => Ok(if m.status == Status::Complete {
                meta.len() != m.size || m.size == 0
            } else {
                !m.checkpoint_valid(meta.len())
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
            Err(e) => Err(e.into()),
            _ => Ok(false),
        }
    }

    pub fn clean_invalid(&self, dry: bool) -> Result<(usize, u64)> {
        let mut s = self.store.lock();
        let mut ids = Vec::new();
        let mut bytes = 0;
        for m in s.media.values().filter(|m| s.idle(m)) {
            if self.invalid(m)? {
                ids.push(m.id.clone());
                bytes += m.saved;
            }
        }
        if !dry {
            for id in &ids {
                self.remove_media(&mut s, id)?;
            }
            self.signal();
        }
        Ok((ids.len(), bytes))
    }

    pub fn delete_selected(&self, ids: Vec<String>) -> (usize, usize) {
        let mut s = self.store.lock();
        let mut deleted = 0;
        for id in &ids {
            if s.media
                .get(id)
                .is_some_and(|m| s.idle(m) || m.status == Status::Queued)
                && self.remove_media(&mut s, id).is_ok()
            {
                deleted += 1;
            }
        }
        self.signal();
        (deleted, ids.len() - deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Source, paths::Layout};
    use std::{fs, sync::Arc};
    fn setup() -> Result<(tempfile::TempDir, Arc<Core>)> {
        let dir = tempfile::tempdir()?;
        let c = Core::open(Layout::at(dir.path())?)?;
        c.store.lock().prefs.quota_gb = 1;
        Ok((dir, c))
    }

    fn seed(c: &Core, created: i64, played: i64, policy: i32) -> Result<String> {
        let source = Source::parse(&format!("https://example.org/{created}.mp4"), "")?;
        let mut m = Media::new(&source, policy, String::new(), String::new(), false);
        m.status = Status::Complete;
        m.size = 4;
        m.saved = 4;
        m.played = played;
        m.created = created;
        let mut s = c.store.lock();
        m.relative = m.filename(&s.catalog);
        fs::write(c.paths.file("", &m.relative, &m.id)?, b"data")?;
        s.insert(m)?;
        Ok(source.id)
    }

    #[test]
    fn exact_deficit_then_oldest_persistent_preserving_recent_plays() -> Result<()> {
        let (_dir, c) = setup()?;
        let recent = seed(&c, 1, 100, 0)?;
        let old = seed(&c, 2, 0, 0)?;
        let temp = seed(&c, 3, 200, 24)?;
        let mut s = c.store.lock();
        assert!(s.eviction_plan("", 999_999_988)?.is_empty());
        assert_eq!(
            s.eviction_plan("", 999_999_989)?,
            std::slice::from_ref(&temp)
        );
        assert!(s.eviction_plan("", 1_000_000_001).is_err());
        let plan = s.eviction_plan("", 999_999_996)?;
        assert_eq!(plan, [temp, old]);
        assert_eq!(s.media.len(), 3);
        c.evict(&mut s, plan)?;
        assert_eq!(s.media.len(), 1);
        assert!(s.get(&recent).is_ok());
        Ok(())
    }

    #[test]
    fn reducing_limit_waits_for_readers_and_stops_at_exact_fit() -> Result<()> {
        let (_dir, c) = setup()?;
        let temp = seed(&c, 1, 0, 24)?;
        let keep = seed(&c, 2, 0, 0)?;
        let mut prefs = c.preferences();
        prefs.quota_gb = 2;
        c.configure(prefs.clone())?;
        {
            let mut s = c.store.lock();
            s.update(&keep, |m| {
                m.size = 1_000_000_000;
                m.saved = m.size;
            })?;
            s.leases.insert(temp.clone(), 1);
            s.leases.insert(keep.clone(), 1);
        }
        prefs.quota_gb = 1;
        c.configure(prefs)?;
        assert!(c.item(&temp).is_ok());
        let mut s = c.store.lock();
        s.leases.clear();
        c.trim_overage(&mut s);
        assert!(s.get(&temp).is_err());
        assert!(s.get(&keep).is_ok());
        Ok(())
    }

    #[test]
    fn busy_and_unpublished_bytes_cannot_be_evicted() -> Result<()> {
        let (_dir, c) = setup()?;
        let player = seed(&c, 1, 0, 24)?;
        let stream = seed(&c, 2, 0, 24)?;
        let idle = seed(&c, 3, 0, 0)?;
        {
            let mut s = c.store.lock();
            s.leases.insert(player.clone(), 1);
            s.update(&stream, |m| {
                m.status = Status::Downloading;
                m.size = 0;
            })?;
        }
        assert!(c.reserve_stream(&stream, 999_999_997).is_err());
        assert!(c.item(&idle).is_ok());
        c.reserve_stream(&stream, 999_999_996)?;
        assert!(c.item(&idle).is_err());
        assert_eq!(c.store.lock().reserved_except(""), 1_000_000_000);
        assert_eq!(c.delete_selected(vec![stream, player]), (0, 2));
        Ok(())
    }

    #[test]
    fn invalid_scan_covers_old_and_live_deletions_only() -> Result<()> {
        let (dir, c) = setup()?;
        let stale = seed(&c, 1, 0, 0)?;
        let live = seed(&c, 2, 0, 24)?;
        let failed = seed(&c, 3, 0, 24)?;
        let good = seed(&c, 4, 0, 24)?;
        let cache = dir.path().join("Cache");
        fs::remove_file(cache.join(c.item(&stale)?.relative))?;
        drop(c);
        let c = Core::open(Layout::at(dir.path())?)?;
        fs::remove_file(cache.join(c.item(&live)?.relative))?;
        c.store.lock().update(&failed, |m| {
            m.status = Status::Failed;
            m.relative.clear();
            m.saved = 0;
            m.error = "timeout".into();
        })?;
        assert_eq!(c.clean_invalid(true)?.0, 2);
        assert!(c.item(&stale).is_ok());
        assert_eq!(c.clean_invalid(false)?.0, 2);
        assert!(c.item(&stale).is_err() && c.item(&live).is_err());
        assert!(c.item(&failed).is_ok() && c.item(&good).is_ok());
        assert_eq!(c.delete_selected(vec![failed, good, live]), (2, 1));
        assert_eq!(c.snapshot()?.failed, 0);
        Ok(())
    }
}
