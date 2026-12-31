use super::Core;
use crate::i18n::event;
use crate::{
    logs::redact,
    model::{Media, Status},
    store::Store,
};
use std::{collections::HashMap, sync::Arc};
use tokio_util::sync::CancellationToken;

impl Store {
    // Reserve capacity for existing players first, then waiting players, then
    // unattended transfers. Rebuild the counts from the current catalog so
    // moving a domain or undoing a change also updates running jobs.
    fn next_download(&self) -> Option<&Media> {
        let starting = self.starting_id();
        let priority = |m: &Media| (m.auto, starting != Some(&m.id), m.created, m.queue_order);
        let mut candidates = self
            .flights
            .iter()
            .filter(|(_, stop)| !stop.is_cancelled())
            .filter_map(|(id, stop)| Some((self.media.get(id)?, Some(stop))))
            .collect::<Vec<_>>();
        for id in self.leases.keys() {
            if !self.flights.contains_key(id)
                && let Some(m) = self.media.get(id)
                && m.status == Status::Queued
            {
                candidates.push((m, None));
            }
        }
        candidates.sort_by_key(|(m, stop)| (!self.active(&m.id), stop.is_none(), priority(m)));

        let mut free = self.prefs.jobs;
        let mut remaining = HashMap::new();
        let mut player = None;
        let preload = self.prefs.preload && !self.pause_preload;
        for (m, stop) in candidates {
            let group = self.catalog.classify(&m.host).0;
            let slots = remaining
                .entry(group.key.as_str())
                .or_insert_with(|| group.download.map_or(self.prefs.jobs, |d| d.jobs));
            let active = self.active(&m.id);
            let blocked = free == 0 || *slots == 0;
            if let Some(stop) = stop {
                if !active && (blocked || (m.auto && !preload)) {
                    stop.cancel();
                    continue;
                }
            } else if blocked {
                continue;
            } else {
                player.get_or_insert(m);
            }
            free = free.saturating_sub(1);
            *slots = slots.saturating_sub(1);
        }
        // A cancelled transfer still owns its writer and connections until
        // the worker exits and wakes the scheduler.
        if self.flights.values().any(CancellationToken::is_cancelled) {
            return None;
        }
        if player.is_some() || free == 0 {
            return player;
        }
        let any_full = remaining.values().any(|&slots| slots == 0);
        self.media
            .values()
            .filter(|m| m.status == Status::Queued && !self.flights.contains_key(&m.id))
            .filter(|m| !m.auto || preload)
            .filter(|m| {
                !any_full
                    || remaining.get(self.catalog.classify(&m.host).0.key.as_str()) != Some(&0)
            })
            .min_by_key(|m| priority(m))
    }
}

impl Core {
    pub(super) async fn schedule(self: Arc<Self>) {
        loop {
            while let Some((id, cancel)) = self.reserve_next() {
                let core = self.clone();
                tokio::spawn(async move {
                    let result = tokio::select! {
                        biased;
                        _=core.shutdown.cancelled()=>None,
                        _=cancel.cancelled()=>None,
                        result=core.clone().transfer(&id)=>Some(result),
                    };
                    let mut store = core.store.lock();
                    store.flights.remove(&id);
                    let status = store.media.get(&id).map(|m| m.status);
                    if matches!(status, Some(Status::Downloading | Status::Resolving)) {
                        let outcome = match result {
                            Some(Err(e)) => {
                                let error = redact(&format!("{e:#}"));
                                let login_required =
                                    e.is::<crate::sources::youtube::LoginRequired>();
                                let label = store.media[&id].log_label();
                                if login_required {
                                    core.logs.error("download", event::youtube_auth(label));
                                } else {
                                    core.logs.error("download", format!("{label} · {error}"));
                                }
                                store.update(&id, |m| {
                                    m.status = Status::Failed;
                                    m.login_required = login_required;
                                    m.error = error;
                                })
                            }
                            Some(Ok(_)) => Ok(()),
                            None => store.update(&id, |m| m.status = Status::Queued),
                        };
                        if let Err(e) = outcome {
                            core.logs.error("storage", event::update_error(e))
                        }
                    }
                    if store.media.contains_key(&id)
                        && let Err(e) = store.relocate(&id, &core.paths)
                    {
                        core.logs.warn("storage", event::deferred(e));
                    }
                    drop(store);
                    core.signal();
                    core.wake.notify_one();
                });
            }
            tokio::select! {_=self.shutdown.cancelled()=>return,_=self.wake.notified()=>{}}
        }
    }

    fn reserve_next(&self) -> Option<(String, CancellationToken)> {
        if self.shutdown.is_cancelled() {
            return None;
        }
        let mut s = self.store.lock();
        let id = s.next_download()?.id.clone();
        let cancel = CancellationToken::new();
        if let Err(e) = s.update(&id, |m| {
            m.status = Status::Resolving;
            m.reserved = 0;
            m.login_required = false;
            m.error.clear()
        }) {
            self.logs.error("storage", event::save_error(e));
            return None;
        }
        s.flights.insert(id.clone(), cancel.clone());
        Some((id, cancel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{DownloadLimits, GroupChange},
        paths::Layout,
    };
    use anyhow::Result;

    fn limits(key: &str, jobs: u8, threads: u8) -> GroupChange {
        GroupChange {
            action: "download".into(),
            key: key.into(),
            download: Some(DownloadLimits { jobs, threads }),
            ..Default::default()
        }
    }

    #[test]
    fn pypy_defaults_stay_independent_when_global_limits_increase() -> Result<()> {
        let root = tempfile::tempdir()?;
        let c = Core::open(Layout::at(root.path())?)?;
        let mut prefs = c.preferences();
        prefs.jobs = 6;
        prefs.threads = 12;
        c.configure(prefs)?;
        for n in 1..=4 {
            let id = c.add(&format!("https://api.pypy.dance/video?id={n}"), "", None)?;
            assert_eq!(c.store.lock().range_limit(&id)?, 4);
            assert_eq!(c.reserve_next().is_some(), n <= 3);
        }
        let other = c.add("https://api.udon.dance/video?id=5", "", None)?;
        assert_eq!(c.reserve_next().unwrap().0, other);
        assert_eq!(c.store.lock().range_limit(&other)?, 12);
        Ok(())
    }

    #[test]
    fn group_slots_span_hosts_and_do_not_block_other_groups() -> Result<()> {
        let root = tempfile::tempdir()?;
        let c = Core::open(Layout::at(root.path())?)?;
        let mut prefs = c.preferences();
        prefs.jobs = 2;
        prefs.threads = 32;
        c.configure(prefs)?;
        c.change_group(limits("pypy", 1, 2))?;
        let a = c.add("https://api.pypy.dance/video?id=1", "", None)?;
        assert_eq!(c.reserve_next().unwrap().0, a);
        let b = c.add("https://jd.pypy.moe/video?id=2", "", None)?;
        assert!(c.reserve_next().is_none());
        let other = c.add("https://api.udon.dance/video?id=3", "", None)?;
        assert_eq!(c.reserve_next().unwrap().0, other);
        c.add("https://example.org/extra.mp4", "", None)?;
        assert!(c.reserve_next().is_none());
        let s = c.store.lock();
        assert_eq!(s.range_limit(&a)?, 2);
        assert_eq!(s.range_limit(&b)?, 2);
        assert_eq!(s.range_limit(&other)?, 32);
        Ok(())
    }

    #[test]
    fn playback_only_displaces_a_job_that_frees_the_needed_slot() -> Result<()> {
        let root = tempfile::tempdir()?;
        let c = Core::open(Layout::at(root.path())?)?;
        c.change_group(limits("pypy", 1, 1))?;
        let a = c.add("https://api.pypy.dance/video?id=1", "", None)?;
        let (_, first) = c.reserve_next().unwrap();
        let b = c.add("https://jd.pypy.moe/video?id=2", "", None)?;
        {
            let mut s = c.store.lock();
            s.leases.insert(a.clone(), 1);
            s.leases.insert(b.clone(), 1);
        }
        // Both players need the same group. Other groups can still run.
        let other = c.add("https://example.org/other.mp4", "", None)?;
        let (id, unrelated) = c.reserve_next().unwrap();
        assert_eq!(id, other);
        assert!(!first.is_cancelled());
        c.store.lock().leases.remove(&a);
        assert!(c.reserve_next().is_none());
        assert!(first.is_cancelled());
        assert!(!unrelated.is_cancelled());
        {
            let mut s = c.store.lock();
            s.flights.remove(&a);
            s.update(&a, |m| m.status = Status::Queued)?;
        }
        assert_eq!(c.reserve_next().unwrap().0, b);
        Ok(())
    }

    #[test]
    fn changing_a_group_rebalances_background_jobs_and_follows_domain_moves() -> Result<()> {
        let root = tempfile::tempdir()?;
        let c = Core::open(Layout::at(root.path())?)?;
        let a = c.add("https://api.pypy.dance/video?id=1", "", None)?;
        let (_, first) = c.reserve_next().unwrap();
        let b = c.add("https://jd.pypy.moe/video?id=2", "", None)?;
        let (_, second) = c.reserve_next().unwrap();
        c.store.lock().leases.insert(b.clone(), 1);
        c.change_group(limits("pypy", 1, 2))?;
        assert!(c.reserve_next().is_none());
        assert!(first.is_cancelled() && !second.is_cancelled());
        assert_eq!(c.store.lock().range_limit(&b)?, 2);
        c.change_group(GroupChange {
            action: "move".into(),
            key: "wanna".into(),
            hosts: vec!["jd.pypy.moe".into()],
            ..Default::default()
        })?;
        assert_eq!(c.store.lock().range_limit(&b)?, 4);
        assert_eq!(c.store.lock().range_limit(&a)?, 2);
        c.change_group(GroupChange {
            action: "undo".into(),
            ..Default::default()
        })?;
        assert_eq!(c.store.lock().range_limit(&b)?, 2);
        Ok(())
    }
}
