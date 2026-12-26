use super::Core;
use crate::i18n::event;
use crate::{logs::redact, model::Status};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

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
        let starting = s.starting_id();
        let best = s
            .media
            .values()
            .filter(|m| m.status == Status::Queued && !s.flights.contains_key(&m.id))
            .filter(|m| !m.auto || s.active(&m.id) || (!s.pause_preload && s.prefs.preload))
            .min_by_key(|m| {
                (
                    !s.active(&m.id),
                    m.auto,
                    starting != Some(m.id.as_str()),
                    m.created,
                    m.queue_order,
                )
            })?;
        let id = best.id.clone();
        if s.flights.len() >= s.prefs.jobs as usize {
            // A player waiting for data may borrow a slot from an unattended background job.
            if s.active(&id)
                && let Some((_, stop)) = s
                    .flights
                    .iter()
                    .filter(|(k, _)| !s.active(k))
                    .max_by_key(|(k, _)| s.media.get(*k).is_some_and(|m| m.auto))
            {
                stop.cancel();
            }
            return None;
        }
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
