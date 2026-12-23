//! Typed data crossing the application boundary. Keep persisted source URLs,
//! validators, secrets, internal block maps and SQL handles out of these types.
use super::Core;
use crate::{model::*, store::Store};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryQuery {
    pub q: String,
    pub group: String,
    pub filter: String,
    pub offset: usize,
    pub task_list: bool,
    pub order: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub prefs: Preferences,
    pub cache: PathBuf,
    pub root: PathBuf,
    pub version: String,
    pub uptime: u64,
    pub revision: u64,
    pub alert_stamp: String,
    pub port: u16,
    pub observed: bool,
    pub downloaded: u64,
    pub delivered: u64,
    pub paused: bool,
    pub logged_in: bool,
    pub login_refreshed: i64,
    pub login_needs_verification: bool,
    pub login_web: bool,
    pub login_extension: bool,
    pub resolver: bool,
    pub deno: bool,
    pub counts: [u64; 4],
    pub bytes: [u64; 4],
    pub active: usize,
    pub failed: usize,
    pub requests: i64,
    pub hits: i64,
    pub players: i64,
    pub vrchat: i64,
    pub rates: Vec<(i64, u64, u64)>,
    pub groups: Vec<Group>,
    pub pending: usize,
    pub can_undo: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupResult {
    pub key: String,
    pub deferred: usize,
}
#[derive(Serialize, Deserialize)]
pub struct DomainView {
    pub info: Domain,
    pub counts: [u64; 4],
    pub bytes: [u64; 4],
    pub recent: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePage {
    pub groups: Vec<Group>,
    pub domains: Vec<DomainView>,
    pub can_undo: bool,
}
#[derive(Serialize, Deserialize)]
pub struct LibraryPage {
    pub total: usize,
    pub items: Vec<MediaView>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaView {
    pub id: String,
    pub title: String,
    pub host: String,
    pub group: String,
    pub source: String,
    pub policy: i32,
    pub size: u64,
    pub saved: u64,
    pub status: Status,
    pub error: String,
    pub relative: String,
    pub expires: Option<i64>,
    pub played: i64,
    pub created: i64,
    pub bucket: usize,
    pub base: String,
    pub active: bool,
    pub private: bool,
    pub auto: bool,
    pub ext: String,
    pub parallel: bool,
    #[serde(default)]
    pub playback_revision: u64,
    pub busy: bool,
}

impl MediaView {
    fn new(m: &Media, s: &Store) -> Self {
        let g = s.catalog.classify(&m.host).0;
        Self {
            id: m.id.clone(),
            title: m.title.clone(),
            host: m.host.clone(),
            group: g.key.clone(),
            source: g.name.clone(),
            policy: m.policy,
            size: m.size,
            saved: m.saved,
            status: m.status,
            error: m.error.clone(),
            relative: m.relative.clone(),
            expires: m.expires(),
            played: m.played,
            created: m.created,
            bucket: bucket(m),
            base: m.base.clone(),
            active: s.active(&m.id),
            private: m.private,
            auto: m.auto,
            ext: m.ext.clone(),
            parallel: !m.validator.is_empty(),
            playback_revision: m.playback.revision,
            busy: s.flights.contains_key(&m.id),
        }
    }
}

impl Core {
    pub fn snapshot(&self) -> Result<Snapshot> {
        let s = self.store.lock();
        let mut counts = [0_u64; 4];
        let mut bytes = [0_u64; 4];
        let mut active = 0;
        let mut failed = 0;
        for m in s.media.values() {
            let index = bucket(m);
            if matches!(
                m.status,
                Status::Queued | Status::Resolving | Status::Downloading
            ) {
                active += 1
            }
            if m.status == Status::Failed {
                failed += 1
            }
            counts[index] += 1;
            bytes[index] += m.saved;
        }
        let (requests, hits, players, vrchat) = s.stats()?;
        Ok(Snapshot {
            prefs: s.prefs.clone(),
            cache: self.paths.cache(&s.prefs.cache_dir)?,
            root: self.paths.root.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            uptime: self.started.elapsed().as_secs(),
            revision: s.revision,
            alert_stamp: self.logs.alert_stamp(),
            port: self.listen_port(),
            observed: self.observed.load(Ordering::Acquire),
            downloaded: self.downloaded.load(Ordering::Relaxed),
            delivered: self.delivered.load(Ordering::Relaxed),
            paused: s.pause_preload,
            logged_in: s.cookies.is_some(),
            login_refreshed: s.cookies.as_ref().map_or(0, |login| login.refreshed),
            login_needs_verification: s.cookies.as_ref().is_some_and(|login| login.verify),
            login_web: s.cookies.as_ref().is_some_and(|login| login.web),
            login_extension: s.cookies.as_ref().is_some_and(|login| login.extension),
            resolver: self.paths.tools.join("yt-dlp.exe").is_file(),
            deno: self.paths.tools.join("deno.exe").is_file(),
            counts,
            bytes,
            active,
            failed,
            requests,
            hits,
            players,
            vrchat,
            rates: self.chart(60),
            groups: s.catalog.groups.clone(),
            pending: s
                .catalog
                .domains
                .values()
                .filter(|d| d.group == "pending")
                .count(),
            can_undo: s.undo.is_some(),
        })
    }
    pub fn sources(&self) -> SourcePage {
        let s = self.store.lock();
        let mut sizes: BTreeMap<&str, ([u64; 4], [u64; 4])> = BTreeMap::new();
        for m in s.media.values() {
            let i = bucket(m);
            let entry = sizes.entry(&m.host).or_default();
            entry.0[i] += 1;
            entry.1[i] += m.saved;
        }
        let recent = self.recent.lock();
        let domains: Vec<_> = s
            .catalog
            .domains
            .values()
            .map(|d| {
                let (counts, bytes) = sizes.get(d.host.as_str()).copied().unwrap_or_default();
                DomainView {
                    info: d.clone(),
                    counts,
                    bytes,
                    recent: recent.contains_key(&d.host),
                }
            })
            .collect();
        SourcePage {
            groups: s.catalog.groups.clone(),
            domains,
            can_undo: s.undo.is_some(),
        }
    }
    pub fn item(&self, id: &str) -> Result<MediaView> {
        let s = self.store.lock();
        Ok(MediaView::new(s.get(id)?, &s))
    }
    pub fn library(&self, query: LibraryQuery) -> LibraryPage {
        let s = self.store.lock();
        let q = query.q.trim().to_lowercase();
        let mut filtered: Vec<_> = s
            .media
            .values()
            .filter(|m| {
                if !query.group.is_empty() && s.catalog.classify(&m.host).0.key != query.group {
                    return false;
                }
                if !(q.is_empty()
                    || m.title.to_lowercase().contains(&q)
                    || m.host.contains(&q)
                    || m.id.contains(&q))
                {
                    return false;
                }
                match query.filter.as_str() {
                    "keep" => bucket(m) == 0,
                    "temp" => bucket(m) == 1,
                    "expired" => bucket(m) == 2,
                    "partial" => bucket(m) == 3,
                    "failed" => m.status == Status::Failed,
                    "complete" => m.status == Status::Complete,
                    "active" => matches!(
                        m.status,
                        Status::Queued | Status::Downloading | Status::Resolving
                    ),
                    _ => true,
                }
            })
            .collect();
        filtered.sort_unstable_by_key(|m| {
            let rank = if !query.task_list {
                0
            } else {
                match m.status {
                    Status::Downloading | Status::Resolving => 0,
                    Status::Queued => 1,
                    Status::Failed => 2,
                    Status::Paused => 3,
                    Status::Complete => 4,
                }
            };
            let score = match query.order.as_str() {
                "size" => m.saved as i64,
                "created" => m.created,
                _ => m.played.max(m.created),
            };
            (rank, std::cmp::Reverse(score), &m.id)
        });
        let total = filtered.len();
        let items = filtered
            .into_iter()
            .skip(query.offset)
            .take(if query.task_list { 20 } else { 50 })
            .map(|m| MediaView::new(m, &s))
            .collect();
        LibraryPage { total, items }
    }
}
fn bucket(m: &Media) -> usize {
    if m.status != Status::Complete {
        3
    } else if m.expired() {
        2
    } else if m.policy == 0 {
        0
    } else {
        1
    }
}
