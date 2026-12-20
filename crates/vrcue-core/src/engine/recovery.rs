//! Public game sessions survive a worker crash. The journal stores a hash of
//! the random playback token, never the token itself. DPAPI protects the
//! original request, including any expiring delivery URL. Private sessions,
//! app previews and thumbnails never enter this journal.
use super::{Core, Session};
use crate::{
    i18n::text,
    model::{Source, Status, hash, now},
    paths::{Layout, media_id},
    secrets,
};
use anyhow::{Context, Result, ensure};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use std::time::{Duration, Instant};
use vrcue_bridge::protocol::{Reply, Request, public_http};

const LIFE_MS: i64 = 30 * 60 * 1000;
pub(super) struct Recovery(Mutex<Connection>);
impl Recovery {
    pub fn open(paths: &Layout) -> Result<Self> {
        Connection::open(paths.runtime.join("Playback.sqlite3"))
            .and_then(Self::new)
            .or_else(|_| Self::new(Connection::open_in_memory()?))
            .map_err(Into::into)
    }
    fn new(db: Connection) -> rusqlite::Result<Self> {
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS routes(
                token TEXT PRIMARY KEY, video TEXT NOT NULL, port INTEGER NOT NULL,
                expires INTEGER NOT NULL, request TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS expires_at ON routes(expires);",
        )?;
        let journal = Self(Mutex::new(db));
        journal.prune();
        Ok(journal)
    }
    pub fn prune(&self) {
        let _ = self.0.lock().execute(
            "DELETE FROM routes WHERE expires<=?1 OR expires>?2",
            params![now(), now() + LIFE_MS + 5000],
        );
    }
    pub fn forget(&self, key: &str) {
        let _ = self
            .0
            .lock()
            .execute("DELETE FROM routes WHERE token=?1", [hash(key)]);
    }
    pub fn remove(&self, id: &str) {
        let _ = self
            .0
            .lock()
            .execute("DELETE FROM routes WHERE video=?1", [id]);
    }
    pub fn touch(&self, key: &str) {
        let now = now();
        let _ = self.0.lock().execute(
            "UPDATE routes SET expires=?1 WHERE token=?2 AND expires<?3",
            params![now + LIFE_MS, hash(key), now + LIFE_MS - 60_000],
        );
    }
    fn lookup(&self, key: &str, port: u16) -> Result<Request> {
        ensure!(media_id(key), text::session_invalid());
        let sealed = self
            .0
            .lock()
            .query_row(
                "SELECT request FROM routes WHERE token=?1 AND port=?2 AND expires>?3",
                params![hash(key), port, now()],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .context(text::session_expired())?;
        let request: Request = serde_json::from_str(&secrets::reveal(&sealed)?)?;
        ensure!(
            !request.login_required && request.access.permits_local(),
            text::private_denied()
        );
        Ok(request)
    }
}
pub(super) fn token(link: &str) -> Option<&str> {
    link.split_once("/media/")?
        .1
        .split('/')
        .next()
        .filter(|v| media_id(v))
}
impl Core {
    pub(super) fn remember(&self, link: &str, id: &str, req: &Request) -> Result<()> {
        if req.login_required
            || self.store.lock().media.get(id).is_some_and(|m| m.private)
            || self.offers.is_private(id)
        {
            return Ok(());
        }
        let Some(key) = token(link) else {
            return Ok(());
        };
        let ttl = self
            .sessions
            .lock()
            .get(key)
            .map(|s| s.expires.saturating_duration_since(Instant::now()))
            .unwrap_or_default();
        let encoded = secrets::protect(&serde_json::to_string(req)?)?;
        self.recovery.0.lock().execute(
            "INSERT OR REPLACE INTO routes VALUES(?1,?2,?3,?4,?5)",
            params![
                hash(key),
                id,
                self.listen_port(),
                now() + ttl.as_millis() as i64,
                encoded
            ],
        )?;
        Ok(())
    }
    pub(super) async fn recover(&self, key: &str, host: &str) -> Result<()> {
        let req = self.recovery.lookup(key, self.listen_port())?;
        let endpoint = req
            .access
            .endpoint()
            .filter(|v| *v == host)
            .context(text::local_host())?;
        let src = Source::parse(&req.input, "")?;
        let id = src.id.clone();
        let _one = self.offers.gate(&id).await;
        if self.sessions.lock().contains_key(key) {
            return Ok(());
        }
        ensure!(
            !self.store.lock().media.get(&id).is_some_and(|m| m.private),
            text::private_denied()
        );
        let reply =
            tokio::time::timeout(Duration::from_secs(10), self.prepare_entry(src, &req)).await??;
        let Reply::Local(u) = reply else {
            anyhow::bail!(text::video_unavailable())
        };
        let issued = token(&u).context(text::session_invalid())?;
        let mut sessions = self.sessions.lock();
        sessions.remove(issued);
        sessions.insert(
            key.to_owned(),
            Session {
                host: endpoint,
                access: req
                    .access
                    .restricted
                    .then(|| std::sync::Arc::new(req.access)),
                id,
                kind: "vrchat".into(),
                expires: Instant::now() + Duration::from_secs(30 * 60),
            },
        );
        Ok(())
    }
    /// Before the first byte only. An unsuccessful handoff must not cause
    /// simultaneous direct playback and a background transfer.
    pub(super) fn direct_fallback(&self, key: &str, id: &str) -> Option<String> {
        {
            let store = self.store.lock();
            if store.flights.contains_key(id)
                || store.media.get(id).is_some_and(|m| {
                    m.private || m.saved != 0 || !matches!(m.status, Status::Failed)
                })
            {
                return None;
            }
        }
        let req = self.recovery.lookup(key, self.listen_port()).ok()?;
        if req.access.restricted {
            return None;
        }
        let source = Source::parse(&req.input, "").ok()?;
        if source.id != id || (source.youtube && req.resolved.is_none()) {
            return None;
        }
        let url = req.resolved.unwrap_or(req.input);
        public_http(&url).map(|v| v.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn private_media_needs_separate_permission_and_never_enters_recovery() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let core = Core::open(Layout::at(temp.path())?)?;
        core.listen(0).await?;
        let mut p = core.preferences();
        p.youtube_playback = true;
        assert!(core.configure(p.clone()).is_err());
        core.set_login(Some(
            ".youtube.com\tTRUE\t/\tTRUE\t2000000000\tKEY\tTEST-ONLY",
        ))?;
        let url = "https://youtu.be/BaW_jenozKc";
        let id = core.add(url, "", None)?;
        core.store.lock().update(&id, |m| m.private = true)?;
        let request = || Request {
            input: url.into(),
            access: Default::default(),
            resolved: None,
            login_required: false,
        };
        assert!(core.session(&id, true).is_ok());
        assert!(core.session(&id, false).is_err());
        assert!(matches!(
            core.prepare_vrchat(request()).await,
            Reply::Original
        ));
        core.configure(p.clone())?;
        let Reply::Local(link) = core.prepare_vrchat(request()).await else {
            panic!("expected access for the game")
        };
        let key = token(&link).unwrap();
        assert!(core.sessions.lock().contains_key(key));
        assert!(core.recovery.lookup(key, core.listen_port()).is_err());
        assert!(core.session(&id, false).is_err());
        assert!(core.thumbnail_session(&id).is_err());
        p.youtube_playback = false;
        core.configure(p.clone())?;
        assert!(!core.sessions.lock().contains_key(key));
        assert!(matches!(
            core.prepare_vrchat(request()).await,
            Reply::Original
        ));
        p.youtube_playback = true;
        core.configure(p)?;
        core.set_login(None)?;
        assert!(!core.preferences().youtube_playback);
        assert!(core.item(&id).is_err());
        assert!(core.sessions.lock().is_empty());
        core.stop();
        Ok(())
    }
}
