use crate::i18n::text;
use crate::model::*;
mod files;
use crate::paths::Layout;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::ops::Range;
use std::time::Instant;
use uuid::Uuid;

pub struct Store {
    pub db: Connection,
    pub prefs: Preferences,
    pub catalog: Catalog,
    pub media: BTreeMap<String, Media>,
    pub undo: Option<Catalog>,
    pub leases: HashMap<String, u32>,
    pub cookies: Option<crate::youtube_login::Login>,
    pub revision: u64,
    pub flights: HashMap<String, tokio_util::sync::CancellationToken>,
    pub priority: HashMap<String, std::collections::VecDeque<u64>>,
    // One live range per reader. A seek replaces the old demand when its body drops.
    pub reads: HashMap<String, HashMap<Uuid, Range<u64>>>,
    pub starting: Option<(String, Instant)>,
    pub pause_preload: bool,
    pub last_queue_order: u64,
}
pub(crate) fn fetch<T: serde::de::DeserializeOwned>(
    db: &Connection,
    key: &str,
) -> Result<Option<T>> {
    let raw: Option<String> = db
        .query_row("SELECT value FROM config WHERE key=?1", [key], |r| r.get(0))
        .optional()?;
    Ok(raw.map(|s| serde_json::from_str::<T>(&s)).transpose()?)
}
pub fn put(db: &Connection, key: &str, data: &impl Serialize) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO config VALUES(?1,?2)",
        params![key, serde_json::to_string(data)?],
    )?;
    Ok(())
}
pub fn save(db: &Connection, m: &Media) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO media VALUES(?1,?2)",
        params![m.id, serde_json::to_string(m)?],
    )?;
    Ok(())
}

impl Store {
    pub fn open(paths: &Layout) -> Result<Self> {
        let mut db = Connection::open(paths.data.join("VRCue.sqlite3"))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA temp_store=MEMORY;",
        )?;
        crate::schema::migrate(&mut db)?;
        let mut prefs: Preferences = fetch(&db, "prefs")?.unwrap_or_default();
        if !crate::i18n::is_supported(&prefs.language) {
            prefs.language = crate::i18n::FALLBACK.to_owned();
        }
        prefs.validate()?;
        let mut catalog: Catalog = fetch(&db, "catalog")?.unwrap_or_default();
        ensure!(
            catalog.groups.first().is_some_and(|g| g.key == "pending"),
            text::store_invalid()
        );
        for limits in catalog.groups.iter().filter_map(|g| g.download) {
            limits.validate()?;
        }
        fs::create_dir_all(paths.cache(&prefs.cache_dir)?)?;
        if catalog.upgrade()? {
            Self::prepare_folders(&catalog, paths, &prefs.cache_dir)?;
            put(&db, "catalog", &catalog)?;
        }
        let mut media = BTreeMap::new();
        {
            let mut query = db.prepare("SELECT id,record FROM media")?;
            for row in
                query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (id, record) = row?;
                let mut m: Media = serde_json::from_str(&record)?;
                ensure!(
                    crate::paths::media_id(&m.id) && id == m.id,
                    text::store_id()
                );
                ensure!(
                    vrcue_bridge::protocol::media_extension(&m.ext),
                    text::store_type()
                );
                ensure!(
                    matches!(m.ext.as_str(), "m3u8" | "mpd") == m.playlist.is_some(),
                    text::store_type()
                );
                if m.status == Status::Complete
                    && let Some(idx) = &m.playlist
                {
                    ensure!(
                        idx.complete(m.size) && idx.kind().0 == m.ext,
                        text::length_mismatch()
                    );
                }
                ensure!(m.policy >= 0, text::store_policy());
                validate_policy(m.policy)?;
                let mut dirty = false;
                // Do not restart speculative media downloads left by the old observer.
                if ((m.auto && m.queue_order == 0) || m.vrchat)
                    && matches!(
                        m.status,
                        Status::Queued | Status::Resolving | Status::Downloading
                    )
                {
                    m.status = Status::Paused;
                    dirty = true;
                }
                if matches!(m.status, Status::Resolving | Status::Downloading) {
                    m.status = Status::Queued;
                    dirty = true;
                }
                if !m.relative.is_empty() {
                    let actual = paths.file(&m.base, &m.relative, &m.id)?;
                    let expected = m.filename(&catalog);
                    // A crash between moving a file and checkpointing its new name.
                    if !actual.exists() {
                        let candidate = paths.file(&m.base, &expected, &m.id)?;
                        if expected != m.relative && candidate.is_file() {
                            m.relative = expected;
                            dirty = true
                        }
                    }
                    let file = paths.file(&m.base, &m.relative, &m.id)?;
                    let len = file.metadata().map_or(0, |v| v.len());
                    if (m.status == Status::Complete && (len != m.size || len == 0))
                        || (m.status != Status::Complete && !m.checkpoint_valid(len))
                    {
                        if m.status == Status::Complete {
                            m.relative.clear();
                        }
                        m.status = Status::Failed;
                        m.error = text::file_missing().into();
                        m.blocks.clear();
                        m.saved = 0;
                        m.validator.clear();
                        dirty = true;
                    }
                }
                if dirty {
                    save(&db, &m)?
                }
                media.insert(m.id.clone(), m);
            }
        }
        let cookies = crate::youtube_login::Login::load(&db)?;
        if cookies.is_none() && prefs.youtube_playback {
            prefs.youtube_playback = false;
            put(&db, "prefs", &prefs)?;
        }
        Ok(Self {
            db,
            prefs,
            catalog,
            last_queue_order: media
                .values()
                .map(|m| m.queue_order)
                .max()
                .unwrap_or_default(),
            media,
            undo: None,
            leases: HashMap::new(),
            cookies,
            revision: 0,
            flights: HashMap::new(),
            priority: HashMap::new(),
            reads: HashMap::new(),
            starting: None,
            pause_preload: false,
        })
    }

    pub fn get(&self, id: &str) -> Result<&Media> {
        self.media.get(id).context(text::cache_missing())
    }
    pub fn insert(&mut self, m: Media) -> Result<()> {
        save(&self.db, &m)?;
        self.media.insert(m.id.clone(), m);
        self.revision += 1;
        Ok(())
    }
    pub fn update(&mut self, id: &str, f: impl FnOnce(&mut Media)) -> Result<()> {
        let mut m = self.get(id)?.clone();
        f(&mut m);
        self.insert(m)
    }
    pub fn preferences(&mut self, p: Preferences) -> Result<()> {
        p.validate()?;
        put(&self.db, "prefs", &p)?;
        self.prefs = p;
        self.revision += 1;
        Ok(())
    }
    pub fn observe(&mut self, host: &str) -> Result<bool> {
        let fresh = self.catalog.observe(host)?;
        put(&self.db, "catalog", &self.catalog)?;
        self.revision += 1;
        Ok(fresh)
    }
    pub fn change_group(&mut self, change: GroupChange, paths: &Layout) -> Result<String> {
        let mut next = self.catalog.clone();
        let k = if change.action == "undo" {
            let original = self.undo.as_ref().context(text::undo_empty())?;
            next = original.clone();
            for (h, d) in &self.catalog.domains {
                if let Some(old) = next.domains.get_mut(h) {
                    old.first = d.first;
                    old.last = d.last;
                    old.seen = d.seen;
                } else if d.seen > 0 {
                    let mut d = d.clone();
                    d.group = "pending".into();
                    next.domains.insert(h.clone(), d);
                }
            }
            "pending".into()
        } else {
            next.edit(&change)?
        };
        // Prepare the whole destination before committing a catalog change.
        // Partial creation may leave empty folders but never an unusable rule.
        Self::prepare_folders(&next, paths, &self.prefs.cache_dir)?;
        put(&self.db, "catalog", &next)?;
        self.undo = if change.action == "undo" {
            None
        } else {
            Some(self.catalog.clone())
        };
        let previous = std::mem::replace(&mut self.catalog, next);
        self.prune_deleted(&previous, paths);
        self.revision += 1;
        Ok(k)
    }
    pub fn private_access(&self, kind: &str) -> bool {
        self.cookies.is_some()
            && (kind == "preview" || (kind == "vrchat" && self.prefs.youtube_playback))
    }
    pub fn active(&self, id: &str) -> bool {
        self.leases.get(id).is_some_and(|n| *n > 0)
    }
    pub fn starting_id(&self) -> Option<&str> {
        self.starting
            .as_ref()
            .and_then(|(id, until)| (Instant::now() < *until).then_some(id.as_str()))
    }
    pub fn download_threads(&self, m: &Media) -> u8 {
        self.catalog
            .classify(&m.host)
            .0
            .download
            .map_or(self.prefs.threads, |limits| limits.threads)
    }
    pub fn range_limit(&self, id: &str) -> Result<usize> {
        let m = self.get(id)?;
        let max = self.download_threads(m) as usize;
        // On a cold VRChat handoff, spend the first request on the header
        // (or initial seek) before competing with our own read-ahead.
        if self.starting_id() == Some(id)
            && m.saved == 0
            && self.reads.get(id).is_none_or(|r| r.len() <= 1)
        {
            return Ok(1);
        }
        if !m.auto || self.active(id) {
            return Ok(max);
        }
        // Let in-flight requests drain. Limit unattended preloads while a
        // different video is starting or lacks three contiguous read blocks.
        let starting = self.starting_id().is_some_and(|next| next != id);
        let buffering = self.reads.iter().any(|(key, readers)| {
            self.media.get(key).is_some_and(|m| {
                m.status == Status::Downloading
                    && !m.validator.is_empty()
                    && readers
                        .values()
                        .any(|r| r.clone().take(3).any(|i| !m.has_block(i)))
            })
        });
        Ok(if starting || buffering { 1 } else { max })
    }
    pub fn reserved_except(&self, id: &str) -> u64 {
        self.media
            .values()
            .filter(|v| v.id != id)
            .map(|v| {
                if v.status == Status::Downloading || self.flights.contains_key(&v.id) {
                    v.size.max(v.saved).max(v.reserved)
                } else {
                    v.saved
                }
            })
            .fold(0, u64::saturating_add)
    }
    pub fn commit_block(&mut self, id: &str, index: u64, n: u64, checkpoint: bool) -> Result<()> {
        let item = self.media.get_mut(id).context(text::job_removed())?;
        ensure!(item.status == Status::Downloading, text::job_paused());
        if item.blocks.insert(index) {
            item.saved += n;
        }
        if checkpoint {
            save(&self.db, item)?
        }
        if self.starting_id() == Some(id) {
            self.starting = None;
        }
        self.revision += 1;
        Ok(())
    }
    pub fn record_play(&mut self, id: &str, hit: bool, kind: &str) -> Result<()> {
        let time = now();
        self.update(id, |m| m.played = time)?;
        self.db.execute(
            "INSERT INTO plays VALUES(?1,?2,?3)",
            params![time, hit, kind],
        )?;
        Ok(())
    }
    pub fn stats(&self) -> Result<(i64, i64, i64, i64)> {
        Ok(self.db.query_row("SELECT count(*),coalesce(sum(hit),0),coalesce(sum(kind='player'),0),coalesce(sum(kind='vrchat'),0) FROM plays WHERE ts>=?1",[now()-86400000],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)))?)
    }
    pub fn drop_old_statistics(&self) -> Result<()> {
        self.db
            .execute("DELETE FROM plays WHERE ts<?1", [now() - 86400000])?;
        Ok(())
    }
}
