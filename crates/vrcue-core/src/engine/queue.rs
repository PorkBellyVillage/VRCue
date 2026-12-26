//! Queue ingestion shares the persisted media index and the normal scheduler.
//! The chunk size bounds time under the SQLite write lock, not queue length.
use super::Core;
use crate::{
    i18n::event,
    model::{Media, RECORD_ONLY, Source},
    secrets,
    store::{put, save},
};
use anyhow::Result;
use std::sync::atomic::Ordering;

impl Core {
    pub(crate) async fn enqueue_public(&self, entries: Vec<Source>) -> Result<()> {
        for chunk in entries.chunks(32) {
            if self.shutdown.is_cancelled() {
                break;
            }
            self.queue_batch(chunk)?;
            tokio::task::yield_now().await;
        }
        Ok(())
    }

    fn queue_batch(&self, entries: &[Source]) -> Result<()> {
        let pending = {
            let mut s = self.store.lock();
            if !s.prefs.preload {
                return Ok(());
            }
            // The bridge can create the item before the room publishes its
            // queue. Only replace the generated dance label, never a user title.
            for src in entries {
                if src.named_dance()
                    && s.media
                        .get(&src.id)
                        .is_some_and(|m| !m.private && m.title == src.kind && (m.vrchat || m.auto))
                {
                    s.update(&src.id, |m| m.title.clone_from(&src.title))?;
                }
            }
            entries
                .iter()
                .filter(|v| !s.media.contains_key(&v.id))
                .collect::<Vec<_>>()
        };
        if pending.is_empty() {
            return Ok(());
        }
        let mut prepared = Vec::new();
        for src in pending {
            match secrets::protect(src.url.as_str()) {
                Ok(data) => prepared.push((src, data)),
                Err(e) => self.logs.warn("sources", event::watch_entry(e)),
            }
        }
        let mut s = self.store.lock();
        if !s.prefs.preload {
            return Ok(());
        }
        let mut catalog = s.catalog.clone();
        let mut added = Vec::new();
        let mut order = s.last_queue_order;
        let mut seen = std::collections::HashSet::new();
        for (src, origin) in prepared {
            if !seen.insert(&src.id)
                || s.media.contains_key(&src.id)
                || self.offers.is_private(&src.id)
            {
                continue;
            }
            catalog.observe(&src.host)?;
            let policy = catalog.classify(&src.host).1;
            if policy == RECORD_ONLY {
                continue;
            }
            let mut item = Media::new(src, policy, s.prefs.cache_dir.clone(), origin, true);
            order = order.saturating_add(1);
            item.queue_order = order;
            added.push((src, item));
        }
        let tx = s.db.transaction()?;
        put(&tx, "catalog", &catalog)?;
        for (_, item) in &added {
            save(&tx, item)?;
        }
        tx.commit()?;
        s.catalog = catalog;
        s.last_queue_order = order;
        let mut sources = Vec::with_capacity(added.len());
        for (src, item) in added {
            s.media.insert(src.id.clone(), item);
            sources.push(src);
        }
        s.revision += 1;
        drop(s);
        self.observed.store(true, Ordering::Release);
        for src in sources {
            let label = crate::logs::video_label(&src.id, &src.title, &src.host, false);
            self.logs.info("download", event::preload(&src.host, label));
            let mut recent = self.recent.lock();
            if recent.len() >= 256 {
                recent.clear();
            }
            recent.insert(src.host.clone(), src.url.to_string());
        }
        self.wake.notify_one();
        self.signal();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Status, paths::Layout};
    #[tokio::test]
    async fn late_titles_do_not_resume_or_rename_existing_songs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let c = Core::open(Layout::at(dir.path())?)?;
        let url = "http://api.pypy.dance/video?id=99";
        let id = c.enqueue(Source::parse(url, "")?, super::super::Intake::Player, None)?;
        c.task(&id, "pause")?;
        for title in ["Room song", "Different song"] {
            c.enqueue_public(vec![Source::parse(url, title)?]).await?;
        }
        assert_eq!(c.item(&id)?.status, Status::Paused);
        c.task(&id, "resume")?;
        let filter = crate::logs::Filter {
            q: "Room song".into(),
            ..Default::default()
        };
        assert!(c.logs.selection(&filter, false)?.text.contains(&id[..8]));
        drop(c);
        let c = Core::open(Layout::at(dir.path())?)?;
        assert_eq!(c.item(&id)?.title, "Room song");
        Ok(())
    }

    #[tokio::test]
    async fn cold_room_handoff_limits_preloads_until_contiguous_data_is_ready() -> Result<()> {
        use crate::model::BLOCK;
        use vrcue_bridge::protocol::{Reply, Request};
        let dir = tempfile::tempdir()?;
        let c = Core::open(Layout::at(dir.path())?)?;
        c.listen(0).await?;
        let url = "http://api.pypy.dance/video?id=33";
        let current = Source::parse(url, "Room song")?;
        let next = Source::parse("http://api.pypy.dance/video?id=44", "Next song")?;
        c.enqueue_public(vec![next.clone(), current.clone()])
            .await?;
        let filter = crate::logs::Filter {
            q: "Room song".into(),
            ..Default::default()
        };
        assert!(
            c.logs
                .selection(&filter, false)?
                .text
                .contains(&current.id[..8])
        );
        let reply = c
            .prepare_vrchat(Request {
                input: url.into(),
                resolved: None,
                access: Default::default(),
                login_required: false,
            })
            .await;
        assert!(matches!(reply, Reply::Local(_)));
        let mut s = c.store.lock();
        let id = current.id;
        assert_eq!(s.range_limit(&id)?, 1);
        assert_eq!(s.range_limit(&next.id)?, 1);
        s.update(&id, |m| {
            m.status = Status::Downloading;
            m.validator = "tag".into();
            m.size = BLOCK * 20;
        })?;
        s.leases.insert(id.clone(), 1);
        s.reads
            .entry(id.clone())
            .or_default()
            .insert(uuid::Uuid::new_v4(), 9..20);
        s.commit_block(&id, 0, BLOCK, false)?;
        assert_eq!(s.range_limit(&id)?, s.prefs.threads as usize);
        for i in [9, 11, 10] {
            assert_eq!(s.range_limit(&next.id)?, 1);
            s.commit_block(&id, i, BLOCK, false)?;
        }
        assert_eq!(s.range_limit(&next.id)?, s.prefs.threads as usize);
        drop(s);
        c.stop();
        Ok(())
    }

    #[tokio::test]
    async fn whole_queue_is_durable_and_duplicate_entries_do_not_resume_paused_tasks() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let c = Core::open(Layout::at(dir.path())?)?;
        let mut entries = (1..=68)
            .map(|id| Source::parse(&format!("https://example.org/{id}.mp4"), ""))
            .collect::<Result<Vec<_>>>()?;
        entries.push(Source::parse("https://youtu.be/AAAAAAAAAAA", "video")?);
        entries.push(Source::parse(
            "https://www.youtube.com/watch?v=AAAAAAAAAAA",
            "",
        )?);
        entries.push(Source::parse("https://record.test/1.mp4", "")?);
        let id = entries[0].id.clone();
        {
            let mut s = c.store.lock();
            s.catalog.observe("record.test")?;
            s.catalog.domains.get_mut("record.test").unwrap().policy = Some(RECORD_ONLY);
            s.pause_preload = true;
        }
        c.enqueue_public(entries.clone()).await?;
        {
            let mut s = c.store.lock();
            assert_eq!(s.media.len(), 69);
            assert!(
                s.media
                    .values()
                    .all(|m| m.auto && m.status == Status::Queued)
            );
            assert_eq!(s.get(&id)?.queue_order, 1);
            s.update(&id, |m| m.status = Status::Paused)?;
        }
        c.enqueue_public(entries).await?;
        drop(c);
        let c = Core::open(Layout::at(dir.path())?)?;
        let s = c.store.lock();
        assert_eq!(s.media.len(), 69);
        assert_eq!(s.get(&id)?.status, Status::Paused);
        assert_eq!(
            s.media
                .values()
                .filter(|m| m.status == Status::Queued)
                .count(),
            68
        );
        Ok(())
    }
}
