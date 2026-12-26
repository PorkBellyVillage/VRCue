use super::Core;
use crate::i18n::{event, text};
use crate::{model::*, secrets};
use anyhow::{Result, bail, ensure};
use std::sync::Arc;

/// Automatic playback and explicit additions use the same writer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Intake {
    Manual,
    Player,
}
impl Core {
    pub fn add(self: &Arc<Self>, raw: &str, title: &str, policy: Option<i32>) -> Result<String> {
        self.enqueue(Source::parse(raw, title)?, Intake::Manual, policy)
    }
    pub(crate) fn enqueue(
        self: &Arc<Self>,
        input: Source,
        intake: Intake,
        policy: Option<i32>,
    ) -> Result<String> {
        let player = intake == Intake::Player;
        let id = input.id.clone();
        let host = input.host.clone();
        let mut s = self.store.lock();
        if s.observe(&host)? {
            self.logs.info("sources", event::new_domain(&host));
        }
        let (_, default) = s.catalog.classify(&host);
        let policy = policy.unwrap_or(default);
        validate_policy(policy)?;
        if policy == RECORD_ONLY {
            bail!(text::log_only())
        }
        if intake == Intake::Player
            && !s.private_access("vrchat")
            && s.media.get(&id).is_some_and(|m| m.private)
        {
            bail!(text::private_preview());
        }
        if let Some(m) = s.media.get(&id) {
            if m.status == Status::Complete {
                let path = self.paths.file(&m.base, &m.relative, &id)?;
                if path.metadata().is_ok_and(|f| f.len() == m.size) {
                    self.logs
                        .info("cache", event::cache_hit(&host, m.log_label()));
                    return Ok(id);
                }
                ensure!(!s.active(&id), text::video_in_use());
            } else if s.flights.contains_key(&id) || m.status == Status::Queued {
                if m.auto {
                    s.update(&id, |m| {
                        m.auto = false;
                        m.vrchat |= player;
                    })?;
                    drop(s);
                    self.wake.notify_one();
                }
                return Ok(id);
            }
            let encrypted = secrets::protect(input.url.as_str())?;
            s.update(&id, |m| {
                if m.status == Status::Complete {
                    m.saved = 0;
                    m.size = 0;
                    m.blocks.clear();
                    m.validator.clear();
                    m.relative.clear();
                    m.playlist = None;
                    m.ext = "mp4".into();
                }
                m.origin = encrypted;
                m.status = Status::Queued;
                m.auto = false;
                m.vrchat = player;
                m.error.clear();
            })?;
        } else {
            let mut media = Media::new(
                &input,
                policy,
                s.prefs.cache_dir.clone(),
                secrets::protect(input.url.as_str())?,
                false,
            );
            media.vrchat = player;
            s.insert(media)?;
        }
        let label = s.get(&id)?.log_label();
        drop(s);
        self.logs.info("download", event::download(&host, label));
        self.wake.notify_one();
        self.signal();
        Ok(id)
    }
    pub fn task(&self, id: &str, act: &str) -> Result<()> {
        let mut s = self.store.lock();
        let state = s.get(id)?.status;
        let label = s.get(id)?.log_label();
        let msg = match act {
            "pause" => {
                ensure!(!s.active(id), text::stop_playback());
                ensure!(
                    matches!(
                        state,
                        Status::Queued | Status::Resolving | Status::Downloading
                    ),
                    text::pause_unavailable()
                );
                s.update(id, |m| m.status = Status::Paused)?;
                if let Some(c) = s.flights.get(id) {
                    c.cancel()
                }
                event::pause(label)
            }
            "resume" => {
                ensure!(
                    matches!(state, Status::Paused | Status::Failed),
                    text::job_running()
                );
                s.update(id, |m| {
                    m.status = Status::Queued;
                    m.auto = false;
                    m.error.clear()
                })?;
                event::retry(label)
            }
            "delete" => {
                self.remove_media(&mut s, id)?;
                event::delete(label)
            }
            _ => bail!(text::job_action()),
        };
        self.logs.info("cache", msg);
        drop(s);
        self.signal();
        self.wake.notify_one();
        Ok(())
    }
    pub fn set_policy(&self, id: &str, policy: i32) -> Result<()> {
        validate_policy(policy)?;
        ensure!(policy != RECORD_ONLY, text::video_retention());
        let mut s = self.store.lock();
        let old = s.get(id)?.policy;
        s.update(id, |m| m.policy = policy)?;
        if !s.flights.contains_key(id)
            && let Err(e) = s.relocate(id, &self.paths)
        {
            s.update(id, |m| m.policy = old)?;
            return Err(e);
        }
        self.logs
            .info("storage", event::retention(s.get(id)?.log_label()));
        Ok(())
    }
    pub fn pause_background(&self, pause: bool) {
        let mut s = self.store.lock();
        s.pause_preload = pause;
        if pause {
            for (id, c) in &s.flights {
                if !s.active(id) && s.media.get(id).is_some_and(|m| m.auto) {
                    c.cancel()
                }
            }
        }
        self.logs.info(
            "download",
            if pause {
                event::preload_paused()
            } else {
                event::preload_resumed()
            },
        );
        drop(s);
        self.wake.notify_one();
    }
    pub fn clean(&self, dry: bool) -> Result<(usize, u64)> {
        let mut s = self.store.lock();
        let items: Vec<_> = s
            .media
            .values()
            .filter(|m| m.expired() && s.idle(m))
            .map(|m| (m.id.clone(), m.saved))
            .collect();
        let bytes = items.iter().map(|(_, n)| *n).sum();
        if !dry {
            for (id, _) in &items {
                self.remove_media(&mut s, id)?;
            }
            if !items.is_empty() {
                self.logs
                    .info("storage", event::cleaned(items.len(), bytes));
            }
        }
        Ok((items.len(), bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Layout;
    #[test]
    fn legacy_media_migration_preserves_data_and_respects_moves_after_rename() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("Cache");
        let c = Core::open(Layout::at(dir.path())?)?;
        let id = c.add("https://a.example.org/1.mp4", "", Some(1))?;
        let old = format!("待标注/临时/video_{id}.mp4");
        let foreign = root.join("待标注/临时/mine.txt");
        std::fs::create_dir_all(root.join("待标注/临时"))?;
        std::fs::write(&foreign, b"preserve")?;
        std::fs::write(root.join(&old), b"data")?;
        c.store.lock().update(&id, |m| {
            m.status = Status::Complete;
            m.relative = old.clone();
            m.saved = 4;
            m.size = 4;
        })?;
        drop(c);
        let c = Core::open(Layout::at(dir.path())?)?;
        let path = || c.store.lock().get(&id).unwrap().relative.clone();
        let initial = path();
        assert!(initial.starts_with("Pending/Temporary/"));
        assert!(!root.join(old).exists());
        assert_eq!(std::fs::read(foreign)?, b"preserve");
        c.store.lock().leases.insert(id.clone(), 1);
        let key = c
            .change_group(GroupChange {
                action: "create".into(),
                hosts: vec!["a.example.org".into()],
                name: "测试舞蹈房".into(),
                policy: Some(0),
                ..Default::default()
            })?
            .key;
        assert_eq!(path(), initial);
        {
            let mut s = c.store.lock();
            s.leases.clear();
            let target = root.join(s.get(&id)?.filename(&s.catalog));
            std::fs::write(&target, b"unowned")?;
            assert!(s.relocate(&id, &c.paths).is_err());
            assert_eq!(std::fs::read(&target)?, b"unowned");
            std::fs::remove_file(target)?;
            s.relocate(&id, &c.paths)?;
        }
        let moved = path();
        assert!(moved.starts_with(&format!("Group-{key}/Temporary/")));
        c.change_group(GroupChange {
            action: "rename".into(),
            key,
            name: "测试二".into(),
            ..Default::default()
        })?;
        assert_eq!(path(), moved);
        assert_eq!(std::fs::read(root.join(moved))?, b"data");
        Ok(())
    }
    #[test]
    fn expiration_protects_active_and_persistent_files_and_keeps_source_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let c = Core::open(Layout::at(dir.path())?)?;
        let mut ids = Vec::new();
        for n in 0..4 {
            let id = c.add(
                &format!("https://test.example.org/{n}.mp4"),
                "",
                Some(if n == 0 { 0 } else { 1 }),
            )?;
            let mut s = c.store.lock();
            let cat = s.catalog.clone();
            s.update(&id, |m| {
                m.status = Status::Complete;
                m.size = 4;
                m.saved = 4;
                m.created = now() - 7_200_000;
                if n == 3 {
                    m.played = now();
                }
                m.relative = m.filename(&cat);
            })?;
            let item = s.get(&id)?;
            let p = c.paths.file(&item.base, &item.relative, &id)?;
            std::fs::write(p, b"data")?;
            ids.push(id);
        }
        c.store.lock().leases.insert(ids[1].clone(), 1);
        assert_eq!(c.clean(true)?, (1, 4));
        assert!(c.item(&ids[2]).is_ok());
        assert_eq!(c.clean(false)?, (1, 4));
        assert!(
            c.item(&ids[0]).is_ok()
                && c.item(&ids[1]).is_ok()
                && c.item(&ids[2]).is_err()
                && c.item(&ids[3]).is_ok()
        );
        c.store.lock().leases.clear();
        assert_eq!(c.clean(false)?, (1, 4));
        assert_eq!(c.snapshot()?.pending, 1);
        Ok(())
    }
}
