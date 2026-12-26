use crate::i18n::event;
mod library;
use library::Intake;
mod control;
mod playback;
mod queue;
mod rates;
mod recovery;
mod scheduler;
mod storage;
mod transfer;
pub mod views;
mod vrchat;

use crate::{logs::Logs, model::*, paths::Layout, sources::youtube, store::Store};
use anyhow::Result;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore, watch};
use tokio_util::sync::CancellationToken;

struct Session {
    pub host: &'static str,
    pub access: Option<Arc<vrcue_bridge::protocol::Access>>,
    pub id: String,
    pub expires: Instant,
    pub kind: String,
}
pub struct Core {
    pub(crate) web_sync: crate::web_session::Sync,

    pub paths: Layout,
    pub(crate) store: Mutex<Store>,
    pub logs: Logs,
    port: AtomicU16,
    sessions: Mutex<HashMap<String, Session>>,
    last_game_read: Mutex<Option<Instant>>,
    offers: vrchat::Offers,
    recovery: recovery::Recovery,
    downloaded: AtomicU64,
    delivered: AtomicU64,
    pub(crate) observed: AtomicBool,
    pub(crate) recent: Mutex<HashMap<String, String>>,
    pub(crate) shutdown: CancellationToken,
    changed: watch::Sender<u64>,
    read_changed: watch::Sender<()>,
    wake: Notify,
    throttle: Mutex<Instant>,
    // Bound payload memory even when all eight jobs request sixteen connections.
    block_slots: Semaphore,
    started: Instant,
    rates: Mutex<VecDeque<(i64, u64, u64)>>,
}
impl Core {
    pub fn open(paths: Layout) -> Result<Arc<Self>> {
        let mut store = Store::open(&paths)?;
        let logs = Logs::open(&paths.logs, store.prefs.log_days)?;
        logs.restore_titles(store.media.values());
        youtube::clear_stale(&paths)?;
        store.tidy(&paths, &logs)?;
        std::fs::create_dir_all(paths.data.join("Covers"))?;
        let (changed, _) = watch::channel(0);
        logs.info("system", event::startup(env!("CARGO_PKG_VERSION")));
        logs.info(
            "storage",
            event::loaded(store.media.len(), store.catalog.groups.len()),
        );
        let recovery = recovery::Recovery::open(&paths)?;
        let core = Arc::new(Self {
            recovery,
            web_sync: Default::default(),
            paths,
            store: Mutex::new(store),
            logs,
            port: AtomicU16::new(0),
            sessions: Default::default(),
            last_game_read: Mutex::new(None),
            offers: Default::default(),
            downloaded: AtomicU64::new(0),
            delivered: AtomicU64::new(0),
            observed: AtomicBool::new(false),
            recent: Default::default(),
            shutdown: CancellationToken::new(),
            changed,
            read_changed: watch::channel(()).0,
            wake: Notify::new(),
            throttle: Mutex::new(Instant::now()),
            block_slots: Semaphore::new(32),
            started: Instant::now(),
            rates: Default::default(),
        });
        Ok(core)
    }
    fn signal(&self) {
        self.changed.send_modify(|x| *x = x.wrapping_add(1))
    }
    pub fn listen_port(&self) -> u16 {
        self.port.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        if !self.shutdown.is_cancelled() {
            self.shutdown.cancel();
            self.logs.info("system", event::shutdown());
            self.signal();
        }
    }
    pub fn start_workers(self: &Arc<Self>, watch_logs: bool) {
        tokio::spawn(self.clone().schedule());
        tokio::spawn(self.clone().maintain());
        if watch_logs {
            tokio::spawn(crate::observer::observe(self.clone()));
        }
    }
    async fn maintain(self: Arc<Self>) {
        let mut last_clean = None;
        let mut last = (0, 0);
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {_=self.shutdown.cancelled()=>return,_=interval.tick()=>{}}
            let current = (
                self.downloaded.load(Ordering::Relaxed),
                self.delivered.load(Ordering::Relaxed),
            );
            {
                let mut rates = self.rates.lock();
                if rates.len() >= 3600 {
                    rates.pop_front();
                }
                rates.push_back((now(), current.0 - last.0, current.1 - last.1));
            }
            last = current;
            self.offers.expire();
            self.sessions
                .lock()
                .retain(|_, s| s.expires > Instant::now());
            if last_clean.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(300)) {
                last_clean = Some(Instant::now());
                let prefs = self.store.lock().prefs.clone();
                if prefs.cleanup
                    && let Err(e) = self.clean(false)
                {
                    self.logs.warn("storage", event::cleanup_error(e))
                }
                self.trim_overage(&mut self.store.lock());
                self.recovery.prune();
                let _ = self.store.lock().drop_old_statistics();
                let _ = Logs::prune(&self.paths.logs, prefs.log_days);
            }
        }
    }
}
