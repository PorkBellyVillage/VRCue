//! An explicit import creates a new local login. Rotating server cookies keeps
//! that identity stable for active playback and never grants VRChat access.
use crate::{
    Core,
    i18n::{event, text},
    model::{Preferences, Source, now},
    secrets,
    sources::{Resolved, youtube},
    store::{Store, fetch, put},
};
use anyhow::{Result, ensure};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Login {
    pub id: String,
    pub(crate) encrypted: Arc<str>,
    pub refreshed: i64,
    pub verify: bool,
    pub web: bool,
    pub extension: bool,
    pub web_stamp: String,
}

impl Login {
    fn new(encrypted: String) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            encrypted: encrypted.into(),
            refreshed: 0,
            verify: false,
            web: false,
            extension: false,
            web_stamp: String::new(),
        }
    }
    pub fn import(contents: &str) -> Result<Self> {
        Ok(Self::new(secrets::protect(contents)?))
    }
    pub fn load(db: &rusqlite::Connection) -> Result<Option<Self>> {
        let Some(cipher) = fetch::<Option<String>>(db, "youtube")?.flatten() else {
            return Ok(None);
        };
        // 0.3.4 profile references are not imported credentials. Never open
        // their directories or present a browser link as a working login.
        if !cipher.bytes().all(|b| b.is_ascii_hexdigit()) || cipher.is_empty() {
            return Ok(None);
        }
        let mut login = Self::new(cipher);
        if let Some(id) = fetch::<Option<String>>(db, "youtubeIdentity")?.flatten() {
            login.id = id;
        }
        (login.refreshed, login.verify) = fetch(db, "youtubeRefresh")?.unwrap_or_default();
        login.web = fetch(db, "youtubeWeb")?.unwrap_or(false);
        login.extension = fetch(db, "youtubeExtension")?.unwrap_or(false);
        login.web_stamp = fetch(db, "youtubeWebStamp")?.unwrap_or_default();
        Ok(Some(login))
    }
}

impl Store {
    pub(crate) fn save_login(&mut self, next: Option<Login>) -> Result<()> {
        let tx = self.db.transaction()?;
        put(
            &tx,
            "youtube",
            &next.as_ref().map(|value| &*value.encrypted),
        )?;
        let status = next
            .as_ref()
            .map(|s| (s.refreshed, s.verify))
            .unwrap_or_default();
        put(&tx, "youtubeRefresh", &status)?;
        put(
            &tx,
            "youtubeIdentity",
            &next.as_ref().map(|s| s.id.as_str()),
        )?;
        put(
            &tx,
            "youtubeExtension",
            &next.as_ref().is_some_and(|s| s.extension),
        )?;
        put(&tx, "youtubeWeb", &next.as_ref().is_some_and(|s| s.web))?;
        put(
            &tx,
            "youtubeWebStamp",
            &next
                .as_ref()
                .map(|s| s.web_stamp.as_str())
                .unwrap_or_default(),
        )?;
        tx.commit()?;
        self.cookies = next;
        Ok(())
    }

    pub(crate) fn update_login(
        &mut self,
        used: &Login,
        new_cipher: Option<String>,
        verify: bool,
    ) -> Result<bool> {
        // A concurrent successful refresh, removal or replacement wins over
        // any result produced using an older copy of the session.
        let Some(current) = self.cookies.as_ref() else {
            return Ok(false);
        };
        if current.id != used.id || !Arc::ptr_eq(&current.encrypted, &used.encrypted) {
            return Ok(false);
        }
        if new_cipher.is_none() && current.verify == verify {
            return Ok(false);
        }
        let mut next = current.clone();
        if let Some(cipher) = new_cipher {
            next.encrypted = cipher.into();
            next.refreshed = now();
        }
        next.verify = verify;
        self.save_login(Some(next))?;
        Ok(true)
    }
}

impl Core {
    pub(crate) async fn resolve_authorized(
        &self,
        source: &Source,
        prefs: &Preferences,
        requested: &Login,
        vrchat: bool,
    ) -> Result<Resolved> {
        ensure!(source.youtube, text::private_denied());
        if requested.web {
            self.sync_web_login(requested).await;
        }
        let mut login = {
            let store = self.store.lock();
            ensure!(
                !vrchat || store.prefs.youtube_playback,
                text::private_denied()
            );
            store
                .cookies
                .as_ref()
                .filter(|c| c.id == requested.id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!(text::login_changed()))?
        };
        ensure!(!login.verify, youtube::InvalidSession);
        self.logs.info("resolver", event::login_needed());
        let mut result = youtube::resolve(
            source,
            prefs,
            &self.paths,
            self.listen_port(),
            Some(&login.encrypted),
        )
        .await;
        let expired = matches!(&result, Ok((_, youtube::CookieUpdate::InvalidSession)))
            || result
                .as_ref()
                .err()
                .is_some_and(|e| e.is::<youtube::InvalidSession>());
        if login.web && expired {
            self.store.lock().update_login(&login, None, true)?;
            self.sync_web_login(&login).await;
            let newer = self
                .store
                .lock()
                .cookies
                .as_ref()
                .filter(|c| c.id == login.id && !c.verify)
                .cloned();
            if let Some(newer) = newer {
                login = newer;
                result = youtube::resolve(
                    source,
                    prefs,
                    &self.paths,
                    self.listen_port(),
                    Some(&login.encrypted),
                )
                .await;
            }
        }
        if login.web
            && expired
            && (matches!(&result, Ok((_, youtube::CookieUpdate::InvalidSession)))
                || result
                    .as_ref()
                    .err()
                    .is_some_and(|e| e.is::<youtube::InvalidSession>()))
        {
            self.logs.warn("resolver", event::login_verify());
        }
        let (media, cipher, verify) = match result {
            Ok((media, youtube::CookieUpdate::InvalidSession)) => (Ok(media), None, true),
            Ok((media, youtube::CookieUpdate::Rotated(updated))) => {
                (Ok(media), Some(updated), false)
            }
            Ok((media, youtube::CookieUpdate::Unchanged)) => (Ok(media), None, false),
            Ok((media, youtube::CookieUpdate::Invalid)) => {
                self.logs.warn("resolver", event::login_refresh_failed());
                (Ok(media), None, false)
            }
            Err(err) if err.is::<youtube::InvalidSession>() => (Err(err), None, true),
            Err(err) => return Err(err),
        };
        // Persisting a rotation must not interrupt a valid playback response.
        let rotated = cipher.is_some();
        let saved = self.store.lock().update_login(&login, cipher, verify);
        match saved {
            Ok(true) if verify => self.logs.warn("resolver", event::login_verify()),
            Ok(true) if rotated => self.logs.info("resolver", event::login_refreshed()),
            Err(_) => self.logs.warn("resolver", event::login_refresh_failed()),
            _ => (),
        }
        media
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::paths::Layout;

    #[test]
    fn rotation_preserves_permission_and_rejects_late_updates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = Layout::at(temp.path())?;
        let core = Core::open(root.clone())?;
        let sample = ".youtube.com\tTRUE\t/\tTRUE\t0\tDEMO\tfirst";
        core.set_login(Some(sample))?;
        let mut prefs = core.preferences();
        prefs.youtube_playback = true;
        core.configure(prefs)?;
        let first = core.store.lock().cookies.clone().unwrap();
        let newer = secrets::protect(&sample.replace("first", "fixture-rotated"))?;
        {
            let mut store = core.store.lock();
            assert!(store.update_login(&first, Some(newer), false)?);
            assert!(!store.update_login(&first, Some("stale".into()), false)?);
            assert!(!store.update_login(&first, None, true)?);
            assert_eq!(store.cookies.as_ref().unwrap().id, first.id);
        }
        let snapshot = core.snapshot()?;
        assert!(snapshot.login_refreshed > 0 && snapshot.prefs.youtube_playback);
        assert!(!serde_json::to_string(&snapshot)?.contains("fixture-rotated"));
        drop(core);
        let reopened = Core::open(root)?;
        let current = reopened.store.lock().cookies.clone().unwrap();
        assert!(secrets::reveal(&current.encrypted)?.contains("fixture-rotated"));
        assert_eq!(current.refreshed, snapshot.login_refreshed);
        assert!(reopened.store.lock().update_login(&current, None, true)?);
        assert!(reopened.snapshot()?.login_needs_verification);
        reopened.set_login(None)?;
        assert!(
            !reopened
                .store
                .lock()
                .update_login(&current, Some("late".into()), false)?
        );
        assert!(!reopened.snapshot()?.logged_in);
        assert!(!reopened.preferences().youtube_playback);
        Ok(())
    }

    #[test]
    fn retired_browser_link_cannot_grant_access() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = Layout::at(temp.path())?;
        {
            let store = Store::open(&root)?;
            put(&store.db, "youtube", &"firefox:old-profile")?;
            let mut prefs = store.prefs.clone();
            prefs.youtube_playback = true;
            put(&store.db, "prefs", &prefs)?;
        }
        let core = Core::open(root)?;
        assert!(!core.snapshot()?.logged_in);
        assert!(!core.preferences().youtube_playback);
        Ok(())
    }
}
