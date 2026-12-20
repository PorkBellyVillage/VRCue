//! Public commands. No credential, signed URL or SQLite record crosses the desktop boundary.
use super::Core;
use super::views::GroupResult;
use crate::i18n::{event, text};
use crate::{model::*, paths::check_writable, sources::youtube, youtube_login::Login};
use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;
use std::sync::Arc;

impl Core {
    pub fn preferences(&self) -> Preferences {
        self.store.lock().prefs.clone()
    }
    pub fn configure(&self, prefs: Preferences) -> Result<bool> {
        prefs.validate()?;
        let root = self.paths.cache(&prefs.cache_dir)?;
        check_writable(&root).context(text::cache_denied())?;
        let mut s = self.store.lock();
        ensure!(
            !prefs.youtube_playback || s.cookies.is_some(),
            text::login_revoked()
        );
        let was = s.prefs.clone();
        let restart = prefs.media_port != self.listen_port();
        s.preferences(prefs.clone())?;
        if let Err(e) = s.classify_files(&self.paths) {
            s.preferences(was)?;
            return Err(e);
        }
        if prefs.quota_gb < was.quota_gb {
            self.trim_overage(&mut s);
        }
        if prefs.proxy != was.proxy
            || prefs.protocol != was.protocol
            || prefs.port != was.port
            || prefs.host != was.host
        {
            self.logs.info(
                "proxy",
                match prefs.proxy.as_str() {
                    "manual" => event::proxy_manual(),
                    "direct" => event::proxy_direct(),
                    _ => event::proxy_system(),
                },
            );
        }
        if was.youtube_playback && !prefs.youtube_playback {
            let revoked = self.offers.revoke_private();
            self.sessions.lock().retain(|_, session| {
                session.kind != "vrchat"
                    || !(revoked.contains(&session.id)
                        || s.media.get(&session.id).is_some_and(|m| m.private))
            });
        }
        let count = s.flights.len().saturating_sub(prefs.jobs as usize);
        let mut cancel = 0;
        for (id, job) in &s.flights {
            if !s.active(id) && (cancel < count || (!prefs.preload && s.get(id)?.auto)) {
                cancel += 1;
                job.cancel()
            }
        }
        drop(s);
        self.wake.notify_one();
        self.logs
            .info("system", event::settings(prefs.jobs, prefs.threads));
        Ok(restart)
    }
    pub fn change_group(&self, change: GroupChange) -> Result<GroupResult> {
        let mut s = self.store.lock();
        let key = s.change_group(change, &self.paths)?;
        self.recent
            .lock()
            .retain(|host, _| s.catalog.classify(host).1 != RECORD_ONLY);
        let deferred = s.tidy(&self.paths, &self.logs)?;
        self.logs
            .info("sources", event::sources(s.catalog.groups.len(), deferred));
        Ok(GroupResult { key, deferred })
    }
    pub fn set_login(&self, value: Option<&str>) -> Result<()> {
        self.set_login_kind(value, false)
    }
    pub(crate) fn set_login_kind(&self, value: Option<&str>, web: bool) -> Result<()> {
        let mut next = value
            .map(|s| youtube::normalize_import(s).and_then(|v| Login::import(&v)))
            .transpose()?;
        if let Some(login) = next.as_mut() {
            login.web = web;
            login.refreshed = now();
            if web {
                login.web_stamp =
                    crate::web_session::stamp(&youtube::validate_cookies(value.unwrap())?);
            }
        }
        let mut s = self.store.lock();
        ensure!(
            s.cookies.is_none()
                || !s
                    .media
                    .values()
                    .any(|m| m.youtube && m.status == Status::Resolving),
            text::wait_for_resolver()
        );
        let private = s
            .media
            .values()
            .filter(|m| m.private)
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        ensure!(
            private
                .iter()
                .all(|id| !s.active(id) && !s.flights.contains_key(id)),
            text::wait_for_playback()
        );
        for id in &private {
            s.remove(&self.paths, id)?;
            self.sessions.lock().retain(|_, session| session.id != *id);
        }
        let revoked = self.offers.revoke_private();
        self.sessions
            .lock()
            .retain(|_, session| !revoked.contains(&session.id));
        if s.prefs.youtube_playback {
            let mut prefs = s.prefs.clone();
            prefs.youtube_playback = false;
            s.preferences(prefs)?;
        }
        s.save_login(next)?;
        crate::store::put(&s.db, "youtubeWebDisabled", &!web)?;
        crate::store::put(&s.db, "youtubeExtensionAllowed", &false)?;
        if web {
            let mut prefs = s.prefs.clone();
            prefs.youtube_playback = true;
            s.preferences(prefs)?;
        }
        self.logs.info(
            "resolver",
            if s.cookies.is_some() {
                event::login_saved()
            } else {
                event::login_removed()
            },
        );
        Ok(())
    }
    pub fn folder(&self, what: &str, id: &str) -> Result<PathBuf> {
        let path = match what {
            "root" => self.paths.root.clone(),
            "cache" => self.paths.cache(&self.store.lock().prefs.cache_dir)?,
            "logs" => self.paths.logs.clone(),
            "exports" => self.paths.exports.clone(),
            "tools" => self.paths.tools.clone(),
            "group" => {
                let s = self.store.lock();
                let g = s.catalog.group(id)?;
                self.paths.cache(&s.prefs.cache_dir)?.join(g.folder())
            }
            "item" => {
                let s = self.store.lock();
                let m = s.get(id)?;
                self.paths
                    .file(&m.base, &m.relative, id)?
                    .parent()
                    .context(text::no_parent())?
                    .to_owned()
            }
            _ => bail!(text::folder_invalid()),
        };
        ensure!(path.is_dir(), text::folder_missing());
        Ok(path)
    }
    pub fn add_recent(self: &Arc<Self>, host: &str) -> Result<String> {
        let value = self
            .recent
            .lock()
            .get(host)
            .cloned()
            .context(text::recent_missing())?;
        self.add(&value, "", None)
    }
    fn cover_path(&self, id: &str) -> Result<PathBuf> {
        let s = self.store.lock();
        let m = s.get(id)?;
        ensure!(
            m.status == Status::Complete && !m.private,
            text::cover_unavailable()
        );
        Ok(self.paths.data.join("Covers").join(format!("{id}.jpg")))
    }
    pub fn get_cover(&self, id: &str) -> Result<Vec<u8>> {
        let path = self.cover_path(id)?;
        if path.metadata().is_ok_and(|v| v.len() <= 150000) {
            return Ok(std::fs::read(path).unwrap_or_default());
        }
        Ok(vec![])
    }
    pub fn save_cover(&self, id: &str, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= 150000 && bytes.starts_with(&[0xff, 0xd8, 0xff]),
            text::cover_invalid()
        );
        let p = self.cover_path(id)?;
        std::fs::write(p, bytes).context(text::cover_write())
    }
    pub async fn route_info(&self, prefs: Preferences) -> Result<Option<String>> {
        prefs.validate()?;
        let url = url::Url::parse("https://www.youtube.com/")?;
        crate::network::route(&prefs, &url, self.listen_port()).await
    }
}
