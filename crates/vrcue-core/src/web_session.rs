//! Browser session synchronization over the existing authenticated manager pipe.
//! A ticket binds each reply to the login revision that requested it.
use crate::{Core, i18n::event, secrets, sources::youtube, store::fetch, youtube_login::Login};
use anyhow::Result;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::{Notify, oneshot};
pub(crate) fn stamp(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

#[derive(Default)]
pub(crate) struct Sync {
    serial: tokio::sync::Mutex<()>,
    pending: Mutex<Option<Pending>>,
    ready: Notify,
}
struct Pending {
    ticket: String,
    used: Login,
    delivered: bool,
    done: oneshot::Sender<()>,
}
impl Core {
    pub fn web_eligible(&self) -> bool {
        let s = self.store.lock();
        s.cookies.as_ref().map_or_else(
            || {
                !fetch::<bool>(&s.db, "youtubeWebDisabled")
                    .ok()
                    .flatten()
                    .unwrap_or(false)
            },
            |c| c.web,
        )
    }
    pub fn import_web_login(&self, raw: &str, explicit: bool) -> Result<()> {
        if !explicit && !self.web_eligible() {
            return Ok(());
        }
        let jar = youtube::validate_cookies(raw)?;
        if !has_login(&jar) {
            return Ok(());
        }
        let current = self.store.lock().cookies.clone();
        if let Some(used) = current.filter(|s| s.web && (!explicit || s.web_stamp == stamp(&jar))) {
            self.apply_web(&used, &jar)?;
        } else {
            self.set_login_kind(Some(&jar), true)?;
        }
        Ok(())
    }
    pub fn extension_connection(&self) -> Option<String> {
        self.store
            .lock()
            .cookies
            .as_ref()
            .filter(|s| s.extension)
            .map(|s| s.id.clone())
    }
    pub fn extension_enabled(&self) -> bool {
        fetch::<bool>(&self.store.lock().db, "youtubeExtensionAllowed")
            .ok()
            .flatten()
            .unwrap_or(false)
    }
    pub fn enable_extension(&self) -> Result<()> {
        crate::store::put(&self.store.lock().db, "youtubeExtensionAllowed", &true)
    }
    pub fn import_extension(&self, raw: &str, initial: bool, connection: &str) -> Result<()> {
        anyhow::ensure!(self.extension_enabled(), "Extension disconnected");
        let current = self.store.lock().cookies.clone();
        if !initial {
            anyhow::ensure!(
                current
                    .as_ref()
                    .is_some_and(|c| c.extension && c.id == connection),
                "Extension disconnected"
            );
        }
        if !initial
            || current
                .as_ref()
                .is_some_and(|s| s.extension && s.web_stamp == stamp(raw))
        {
            let used = current
                .filter(|c| c.extension)
                .ok_or_else(|| anyhow::anyhow!("Extension disconnected"))?;
            return self.apply_web(&used, raw);
        }
        anyhow::ensure!(has_login(raw), "Sign in to YouTube in this browser first");
        self.set_login_kind(Some(raw), false)?;
        let mut s = self.store.lock();
        let mut login = s.cookies.as_ref().unwrap().clone();
        login.extension = true;
        login.web_stamp = stamp(&youtube::validate_cookies(raw)?);
        s.save_login(Some(login))?;
        crate::store::put(&s.db, "youtubeExtensionAllowed", &true)?;
        let mut prefs = s.prefs.clone();
        prefs.youtube_playback = true;
        s.preferences(prefs)?;
        Ok(())
    }
    fn apply_web(&self, used: &Login, raw: &str) -> Result<()> {
        if !has_login(raw) {
            if self.store.lock().update_login(used, None, true)? {
                self.logs.warn("resolver", event::login_verify());
            }
            return Ok(());
        }
        let jar = youtube::validate_cookies(raw)?;
        let fingerprint = stamp(&jar);
        // Keep newer Set-Cookie results from yt-dlp while the browser jar
        // has not changed. Only an actual browser change replaces them.
        if fingerprint == used.web_stamp {
            return Ok(());
        }
        let mut s = self.store.lock();
        if s.update_login(used, Some(secrets::protect(&jar)?), false)? {
            let mut next = s.cookies.as_ref().unwrap().clone();
            next.web_stamp = fingerprint;
            s.save_login(Some(next))?;
            self.logs.info("resolver", event::login_refreshed());
        }
        Ok(())
    }
    pub(crate) async fn sync_web_login(&self, requested: &Login) {
        let _one = self.web_sync.serial.lock().await;
        let used = self
            .store
            .lock()
            .cookies
            .as_ref()
            .filter(|s| s.web && s.id == requested.id)
            .cloned();
        let Some(used) = used else { return };
        let (done, receive) = oneshot::channel();
        let ticket = uuid::Uuid::new_v4().to_string();
        *self.web_sync.pending.lock() = Some(Pending {
            ticket,
            used,
            delivered: false,
            done,
        });
        self.web_sync.ready.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(12), receive).await;
        self.web_sync.pending.lock().take();
        if result.is_err() {
            self.logs.warn("resolver", event::login_refresh_failed());
        }
    }
    pub async fn next_web_sync(&self) -> Option<(String, bool)> {
        let ready = self.web_sync.ready.notified();
        if !self
            .web_sync
            .pending
            .lock()
            .as_ref()
            .is_some_and(|p| !p.delivered)
        {
            let _ = tokio::time::timeout(Duration::from_secs(2), ready).await;
        }
        let mut pending = self.web_sync.pending.lock();
        let p = pending.as_mut().filter(|p| !p.delivered)?;
        p.delivered = true;
        Some((p.ticket.clone(), p.used.verify))
    }
    pub fn finish_web_sync(&self, ticket: &str, raw: Option<&str>) -> Result<()> {
        let mut queue = self.web_sync.pending.lock();
        if !queue.as_ref().is_some_and(|p| p.ticket == ticket) {
            return Ok(());
        }
        let p = queue.take().unwrap();
        drop(queue);
        let result = if let Some(raw) = raw {
            self.apply_web(&p.used, raw)
        } else {
            self.logs.warn("resolver", event::login_refresh_failed());
            Ok(())
        };
        let _ = p.done.send(());
        result
    }
}
pub fn has_login(jar: &str) -> bool {
    jar.lines().any(|line| {
        let row: Vec<_> = line.split('\t').collect();
        row.len() == 7
            && !row[6].is_empty()
            && matches!(row[5], "SID" | "__Secure-1PSID" | "__Secure-3PSID")
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    fn jar(value: &str) -> String {
        format!(".youtube.com\tTRUE\t/\tTRUE\t0\tSID\t{value}")
    }
    #[tokio::test]
    async fn web_sync_is_versioned_and_removal_survives_restart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = crate::paths::Layout::at(temp.path())?;
        let c = Core::open(root.clone())?;
        c.import_web_login(&jar("fixture-old"), true)?;
        assert!(c.snapshot()?.login_web && c.preferences().youtube_playback);
        let used = c.store.lock().cookies.clone().unwrap();
        let worker = c.clone();
        let first = used.clone();
        let task = tokio::spawn(async move { worker.sync_web_login(&first).await });
        let (ticket, refresh) = c.next_web_sync().await.unwrap();
        assert!(!refresh);
        c.finish_web_sync(&ticket, Some(&jar("fixture-new")))?;
        task.await?;
        let next = c.store.lock().cookies.clone().unwrap();
        assert_eq!(next.id, used.id);
        assert!(secrets::reveal(&next.encrypted)?.contains("fixture-new"));
        c.finish_web_sync(&ticket, Some(&jar("late")))?;
        // A downloader rotation must survive a stale, unchanged browser snapshot.
        c.store.lock().update_login(
            &next,
            Some(secrets::protect(&jar("fixture-server"))?),
            false,
        )?;
        let rotated = c.store.lock().cookies.clone().unwrap();
        c.apply_web(&rotated, &jar("fixture-new"))?;
        assert!(
            secrets::reveal(&c.store.lock().cookies.as_ref().unwrap().encrypted)?
                .contains("fixture-server")
        );
        c.apply_web(&rotated, "# Netscape HTTP Cookie File\n")?;
        assert!(c.snapshot()?.login_needs_verification);
        c.set_login(None)?;
        c.apply_web(&rotated, &jar("late"))?;
        assert!(!c.snapshot()?.logged_in);
        c.import_web_login(&jar("startup"), false)?;
        assert!(!c.snapshot()?.logged_in && !c.web_eligible());
        drop(c);
        assert!(!Core::open(root)?.web_eligible());
        Ok(())
    }
    #[test]
    fn extension_changes_preserve_identity_and_revocation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = crate::paths::Layout::at(temp.path())?;
        let c = Core::open(root.clone())?;
        assert!(c.import_extension(&jar("one"), true, "").is_err());
        c.enable_extension()?;
        c.import_extension(&jar("one"), true, "")?;
        let id = c.extension_connection().unwrap();
        drop(c);
        let c = Core::open(root)?;
        assert_eq!(c.extension_connection().as_deref(), Some(id.as_str()));
        c.import_extension(&jar("two"), false, &id)?;
        assert_eq!(c.extension_connection().unwrap(), id);
        assert!(c.snapshot()?.login_extension && !c.snapshot()?.login_web);
        assert!(
            c.import_extension(&jar("foreign"), false, "other-browser")
                .is_err()
        );
        c.set_login(None)?;
        assert!(!c.extension_enabled());
        assert!(c.import_extension(&jar("late"), false, &id).is_err());
        Ok(())
    }
    #[test]
    fn header_import_validates_input_and_scopes_to_youtube() -> Result<()> {
        let parsed = youtube::normalize_import("Cookie: SID=fixture==; __Secure-3PSID=sample")?;
        assert!(parsed.contains(".youtube.com\tTRUE\t/\tTRUE\t0\tSID\tfixture=="));
        for invalid in [
            "SID=first\r\nAuthorization: secret",
            "SID=a; SID=b",
            "Set-Cookie: x=a",
            "https://example.test",
            "SID=hello world",
        ] {
            assert!(youtube::normalize_import(invalid).is_err());
        }
        assert!(has_login(&parsed));
        assert!(!has_login("# Netscape HTTP Cookie File\n"));
        Ok(())
    }
}
