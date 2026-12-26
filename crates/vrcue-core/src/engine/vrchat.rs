//! Resolution is an offer, not a transfer. Multiple game invocations for an
//! entry share the same probe. A player's first GET admits a single writer.
use super::{Core, Intake};
use crate::{
    i18n::{event, text},
    model::{RECORD_ONLY, Source, Status},
    network::{self, Probe, ProbeRules},
    sources::Resolved,
};
use anyhow::{Context, Result, ensure};
use axum::{
    body::Body,
    http::{Method, header},
    response::Response,
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use vrcue_bridge::protocol::{ExtractionRoute, Reply, Request, public_http};

async fn extract(
    source: &Source,
    req: &Request,
    p: &crate::model::Preferences,
    port: u16,
) -> Reply {
    let route = if req.access.restricted {
        ExtractionRoute::Inherit
    } else if p.proxy == "direct" {
        ExtractionRoute::Direct
    } else {
        match network::route(p, &source.url, port).await {
            Ok(Some(proxy)) => ExtractionRoute::Proxy(proxy),
            _ => ExtractionRoute::Inherit,
        }
    };
    Reply::Extract {
        id: source.id.clone(),
        route,
    }
}

const CLAIM_TIME: Duration = Duration::from_secs(90);
pub(super) struct Offer {
    source: Source,
    pub probe: Probe,
    pub media: Resolved,
    pub account: Option<String>,
    expires: Instant,
}
/// Fixed lock stripes bound memory, including simultaneous resolver launches.
pub(super) struct Offers {
    gates: [tokio::sync::Mutex<()>; 64],
    entries: Mutex<HashMap<String, Offer>>,
}
impl Default for Offers {
    fn default() -> Self {
        Self {
            gates: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
            entries: Default::default(),
        }
    }
}
impl Offers {
    pub async fn gate(&self, id: &str) -> tokio::sync::MutexGuard<'_, ()> {
        let n = u8::from_str_radix(&id[..2], 16).unwrap_or_default() as usize % 64;
        self.gates[n].lock().await
    }
    pub fn take(&self, id: &str) -> Option<Offer> {
        self.entries.lock().remove(id)
    }
    pub(super) fn is_private(&self, id: &str) -> bool {
        self.entries
            .lock()
            .get(id)
            .is_some_and(|o| o.account.is_some())
    }
    pub fn revoke_private(&self) -> Vec<String> {
        let mut removed = Vec::new();
        self.entries.lock().retain(|id, entry| {
            if entry.account.is_some() {
                removed.push(id.clone());
                return false;
            }
            true
        });
        removed
    }
    pub fn expire(&self) {
        let now = Instant::now();
        self.entries.lock().retain(|_, o| o.expires > now);
    }
}
impl Core {
    /// An issued link may be valid for 30 minutes. Only an actual reader,
    /// a recent range request, or a running game needs the detached worker.
    pub fn has_playback(&self, game_running: impl FnOnce() -> bool) -> bool {
        if !self.store.lock().leases.is_empty() {
            return true;
        }
        let recent = self
            .last_game_read
            .lock()
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5));
        let game_session = self
            .sessions
            .lock()
            .values()
            .any(|session| session.kind == "vrchat" && session.expires > Instant::now());
        game_session && (recent || game_running())
    }
    // A speculative YouTube task may already be close to returning a stream.
    // Wait for that result briefly, but never hand the player a URL backed
    // only by an unresolved anonymous attempt. The caller still owns -g.
    async fn join_youtube_preload(&self, id: &str, req: &mut Request) {
        if req.resolved.is_some() || req.login_required {
            return;
        }
        let mut changed = self.changed.subscribe();
        let limit = tokio::time::Instant::now() + Duration::from_millis(2200);
        loop {
            {
                let s = self.store.lock();
                let Some(m) = s.media.get(id) else { return };
                if !m.youtube || !m.auto || m.private || m.saved != 0 {
                    return;
                }
                if m.status != Status::Resolving {
                    // Only an actual, unrestricted player request may upgrade an
                    // anonymous auth challenge to an explicitly authorized retry.
                    req.login_required = m.status == Status::Failed
                        && m.login_required
                        && !req.access.restricted
                        && s.private_access("vrchat");
                    return;
                }
            }
            tokio::select! {
                _ = tokio::time::sleep_until(limit) => return,
                _ = self.shutdown.cancelled() => return,
                _ = changed.changed() => {}
            }
        }
    }

    pub async fn prepare_vrchat(self: &Arc<Self>, mut req: Request) -> Reply {
        let Some(url) = public_http(&req.input) else {
            return Reply::Original;
        };
        let Some(host) = url.host_str() else {
            return Reply::Original;
        };
        let Some(endpoint) = req.access.endpoint().filter(|_| req.access.allows(host)) else {
            self.logs.info("resolver", event::bridge_allow(host));
            return Reply::Original;
        };
        let Ok(source) = Source::parse(&req.input, "") else {
            return Reply::Original;
        };
        let id = source.id.clone();
        let _one = self.offers.gate(&id).await;
        if source.youtube {
            self.join_youtube_preload(&id, &mut req).await;
        }
        match self.prepare_entry(source, &req).await {
            Ok(Reply::Local(link)) => {
                let Some(key) = super::recovery::token(&link) else {
                    return Reply::Original;
                };
                {
                    let mut sessions = self.sessions.lock();
                    let Some(session) = sessions.get_mut(key) else {
                        return Reply::Original;
                    };
                    session.host = endpoint;
                    session.access = req.access.restricted.then(|| Arc::new(req.access.clone()));
                }
                let link = link.replacen("http://127.0.0.1", &format!("http://{endpoint}"), 1);
                if let Err(e) = self.remember(&link, &id, &req) {
                    self.logs
                        .warn("playback", crate::logs::redact(&e.to_string()))
                }
                Reply::Local(link)
            }
            Ok(result) => result,
            Err(e) => {
                self.logs.warn(
                    "resolver",
                    event::bridge_fallback(host, crate::logs::redact(&e.to_string())),
                );
                Reply::Original
            }
        }
    }
    pub(super) async fn prepare_entry(&self, source: Source, req: &Request) -> Result<Reply> {
        ensure!(self.listen_port() > 0, text::server_not_ready());
        let id = &source.id;
        ensure!(
            !req.access.restricted || (!req.login_required && !self.offers.is_private(id)),
            text::private_denied()
        );
        let (p, reuse) = {
            let mut s = self.store.lock();
            if s.observe(&source.host)? {
                self.logs.info("sources", event::new_domain(&source.host));
            }
            let (_, policy) = s.catalog.classify(&source.host);
            ensure!(policy != RECORD_ONLY, text::log_only());
            let mut reuse = false;
            if let Some(m) = s.media.get(id) {
                ensure!(
                    !m.private || (!req.access.restricted && s.private_access("vrchat")),
                    text::private_preview()
                );
                if matches!(m.status, Status::Complete | Status::Downloading) {
                    ensure!(m.permitted(&req.access), text::public_only());
                }
                reuse = match m.status {
                    Status::Complete => self
                        .paths
                        .file(&m.base, &m.relative, id)?
                        .metadata()
                        .is_ok_and(|f| f.is_file() && f.len() == m.size && m.size > 0),
                    Status::Downloading => true,
                    Status::Resolving | Status::Queued => !m.pending_youtube_preload(),
                    _ => false,
                };
            }
            // A room queue can arrive while the resolver is still probing the
            // current track. Prefer that track without admitting a new job.
            if !source.youtube
                && !s
                    .media
                    .get(id)
                    .is_some_and(|m| m.status == Status::Complete)
            {
                s.starting = Some((id.clone(), Instant::now() + Duration::from_secs(10)));
            }
            (s.prefs.clone(), reuse)
        };
        if reuse {
            return Ok(Reply::Local(self.issue_session(id, "vrchat")?));
        }
        let ext = {
            let mut waiting = self.offers.entries.lock();
            waiting.retain(|_, o| o.expires > Instant::now());
            ensure!(
                waiting.len() < 96 || waiting.contains_key(id),
                text::preview_limit()
            );
            if let Some(o) = waiting.get(id) {
                ensure!(
                    o.probe.origins.iter().all(|h| req.access.allows(h)),
                    text::public_only()
                );
            }
            waiting.get_mut(id).map(|o| {
                o.expires = Instant::now() + CLAIM_TIME;
                o.probe.ext.clone()
            })
        };
        if let Some(ext) = ext {
            return Ok(Reply::Local(
                self.make_link(id, "vrchat", &ext, CLAIM_TIME)?,
            ));
        }
        // Keep the game's format selection, allowlist and signed extractor for
        // new YouTube links. A complete item is served before invoking it.
        let use_web = source.youtube
            && req.resolved.is_none()
            && p.youtube_playback
            && !req.access.restricted
            && self
                .store
                .lock()
                .cookies
                .as_ref()
                .is_some_and(|c| c.web || c.extension);
        if source.youtube && req.resolved.is_none() && !req.login_required && !use_web {
            return Ok(extract(&source, req, &p, self.listen_port()).await);
        }
        let (media, account) = if req.login_required || use_web {
            ensure!(
                source.youtube
                    && !req.access.restricted
                    && p.youtube_playback
                    && req.resolved.is_none(),
                text::private_denied()
            );
            let secret = self
                .store
                .lock()
                .cookies
                .clone()
                .context(text::login_revoked())?;
            let result = self.resolve_authorized(&source, &p, &secret, true).await?;
            (result, Some(secret.id))
        } else {
            let target = match &req.resolved {
                Some(link) => public_http(link).context(text::public_only())?,
                None => source.url.clone(),
            };
            (
                Resolved {
                    url: target,
                    title: None,
                    agent: None,
                    private: false,
                },
                None,
            )
        };
        let rules = ProbeRules {
            local: false,
            access: &req.access,
        };
        let probe = match network::probe(
            &source,
            &media.url,
            &p,
            self.listen_port(),
            rules,
            media.agent.clone(),
        )
        .await
        {
            Ok(probe) => probe,
            Err(e) if req.resolved.is_none() && !source.youtube => {
                self.logs.info(
                    "resolver",
                    event::bridge_extract(&source.host, crate::logs::redact(&e.to_string())),
                );
                return Ok(extract(&source, req, &p, self.listen_port()).await);
            }
            Err(e) => return Err(e),
        };
        // A manual download could have been admitted while awaiting metadata.
        let joined = {
            let s = self.store.lock();
            ensure!(
                s.catalog.classify(&source.host).1 != RECORD_ONLY,
                text::log_only()
            );
            let joined = s.media.get(id).is_some_and(|m| {
                !m.pending_youtube_preload()
                    && matches!(
                        m.status,
                        Status::Queued | Status::Resolving | Status::Downloading | Status::Complete
                    )
                    && (m.status != Status::Complete
                        || self
                            .paths
                            .file(&m.base, &m.relative, id)
                            .ok()
                            .is_some_and(|f| f.is_file()))
            });
            if !joined {
                self.plan_download(&s, id, probe.size, 0)?;
            }
            joined
        };
        if joined {
            return Ok(Reply::Local(self.issue_session(id, "vrchat")?));
        }
        let mut s = self.store.lock();
        ensure!(
            account.is_none()
                || (s.private_access("vrchat")
                    && account.as_deref() == s.cookies.as_ref().map(|login| login.id.as_str())),
            text::login_changed()
        );
        // The signed resolver may have won the race. Stop only the pending
        // metadata job, never a writer. This lock is also the commit point
        // where transfer() checks Resolving before opening a file.
        if source.youtube
            && let Some(m) = s.media.get(id)
        {
            if matches!(m.status, Status::Downloading | Status::Complete)
                && self
                    .paths
                    .file(&m.base, &m.relative, id)
                    .is_ok_and(|f| f.is_file())
            {
                ensure!(m.permitted(&req.access), text::public_only());
                drop(s);
                return Ok(Reply::Local(self.issue_session(id, "vrchat")?));
            }
            if m.pending_youtube_preload() && m.status == Status::Resolving {
                s.update(id, |item| item.status = Status::Queued)?;
                if let Some(task) = s.flights.get(id) {
                    task.cancel();
                }
            }
        }
        let link = self.make_link(id, "vrchat", &probe.ext, CLAIM_TIME)?;
        let label = s.media.get(id).map_or_else(
            || crate::logs::video_label(id, &source.title, &source.host, media.private),
            |m| m.log_label(),
        );
        self.logs
            .info("resolver", event::bridge_ready(&source.host, label));
        self.offers.entries.lock().insert(
            id.clone(),
            Offer {
                source,
                probe,
                media,
                account,
                expires: Instant::now() + CLAIM_TIME,
            },
        );
        Ok(Reply::Local(link))
    }
    pub(super) fn claim(
        self: &Arc<Self>,
        id: &str,
        method: &Method,
        name: &str,
    ) -> Result<Option<Response>> {
        let source = {
            let mut pending = self.offers.entries.lock();
            let Some(o) = pending.get_mut(id) else {
                return Ok(None);
            };
            o.expires = Instant::now() + CLAIM_TIME;
            if let Some(plan) = &o.probe.plan {
                if let Some(doc) = plan.index.docs.get(name) {
                    return Ok(Some(super::playback::document(
                        method,
                        plan.index.kind().1,
                        doc,
                    )?));
                }
                ensure!(
                    plan.index.part_number(name).is_some(),
                    text::playback_path()
                );
            } else if *method == Method::HEAD {
                let mut head = Response::builder()
                    .header(header::CONTENT_TYPE, o.probe.mime.as_str())
                    .header(header::CACHE_CONTROL, "private, no-store");
                if o.probe.size > 0 {
                    head = head
                        .header(header::CONTENT_LENGTH, o.probe.size)
                        .header(header::ACCEPT_RANGES, "bytes");
                }
                return Ok(Some(head.body(Body::empty())?));
            }
            o.source.clone()
        };
        self.enqueue(source, Intake::Player, None)?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::Layout;
    fn request() -> Request {
        Request {
            input: "https://youtu.be/BaW_jenozKc".into(),
            access: Default::default(),
            resolved: None,
            login_required: false,
        }
    }

    #[tokio::test]
    async fn detached_host_drains_reads_not_unused_links() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let core = Core::open(Layout::at(temp.path())?)?;
        core.listen(0).await?;
        let id = Source::parse(&request().input, "")?.id;
        core.make_link(&id, "player", "mp4", Duration::from_secs(1800))?;
        assert!(!core.has_playback(|| true));
        core.make_link(&id, "vrchat", "mp4", Duration::from_secs(1800))?;
        assert!(!core.has_playback(|| false));
        assert!(core.has_playback(|| true));
        core.store.lock().leases.insert(id, 1);
        assert!(core.has_playback(|| false));
        core.store.lock().leases.clear();
        *core.last_game_read.lock() = Some(Instant::now());
        assert!(core.has_playback(|| false));
        *core.last_game_read.lock() = Some(Instant::now() - Duration::from_secs(6));
        assert!(!core.has_playback(|| false));
        core.stop();
        Ok(())
    }

    #[tokio::test]
    async fn anonymous_preload_waits_for_metadata_then_reuses_only_ready_streams() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let core = Core::open(Layout::at(temp.path())?)?;
        core.listen(0).await?;
        let src = Source::parse(&request().input, "")?;
        let id = src.id.clone();
        let mut prefs = core.preferences();
        prefs.proxy = "direct".into();
        core.configure(prefs)?;
        core.enqueue_public(vec![src]).await?;
        assert!(matches!(
            core.prepare_vrchat(request()).await,
            Reply::Extract { .. }
        ));
        core.store
            .lock()
            .update(&id, |m| m.status = Status::Resolving)?;
        let (reply, _) = tokio::join!(core.prepare_vrchat(request()), async {
            tokio::time::sleep(Duration::from_millis(12)).await;
            core.store
                .lock()
                .update(&id, |m| m.status = Status::Downloading)
                .unwrap();
            core.signal();
        });
        let Reply::Local(local) = reply else {
            anyhow::bail!("ready stream not shared")
        };
        core.store.lock().update(&id, |m| {
            m.status = Status::Failed;
            m.login_required = true;
        })?;
        let client = reqwest::Client::builder().no_proxy().build()?;
        for _ in 0..3 {
            assert_eq!(client.get(&local).send().await?.status(), 503);
            assert_eq!(core.store.lock().get(&id)?.status, Status::Failed);
        }
        assert!(matches!(
            core.prepare_vrchat(request()).await,
            Reply::Extract { .. }
        ));
        core.stop();
        Ok(())
    }

    #[tokio::test]
    async fn anonymous_auth_failure_can_only_use_explicit_player_permission() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let core = Core::open(Layout::at(temp.path())?)?;
        core.set_login(Some(
            ".youtube.com\tTRUE\t/\tTRUE\t2000000000\tKEY\tTEST-ONLY",
        ))?;
        let src = Source::parse(&request().input, "")?;
        let id = src.id.clone();
        core.enqueue_public(vec![src]).await?;
        core.store.lock().update(&id, |m| {
            m.status = Status::Failed;
            m.login_required = true;
        })?;
        let mut req = request();
        core.join_youtube_preload(&id, &mut req).await;
        assert!(!req.login_required);
        let mut p = core.preferences();
        p.youtube_playback = true;
        core.configure(p)?;
        req.access.restricted = true;
        core.join_youtube_preload(&id, &mut req).await;
        assert!(!req.login_required);
        req.access.restricted = false;
        core.join_youtube_preload(&id, &mut req).await;
        assert!(req.login_required);
        Ok(())
    }

    #[tokio::test]
    async fn signed_result_supersedes_stalled_preload_and_replays_one_file() -> Result<()> {
        use axum::{Router, routing::get};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::net::TcpListener;
        let temp = tempfile::tempdir()?;
        let core = Core::open(Layout::at(temp.path())?)?;
        core.listen(0).await?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut prefs = core.preferences();
        prefs.proxy = "manual".into();
        prefs.host = "127.0.0.1".into();
        prefs.port = listener.local_addr()?.port();
        core.configure(prefs)?;
        let gets = Arc::new(AtomicUsize::new(0));
        let counter = gets.clone();
        let routes = Router::new().fallback(get(move |method: Method| {
            let count = counter.clone();
            async move {
                if method == Method::GET {
                    count.fetch_add(1, Ordering::SeqCst);
                }
                ([(header::CONTENT_TYPE, "video/mp4")], "signed-data")
            }
        }));
        let service = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let src = Source::parse(&request().input, "")?;
        let id = src.id.clone();
        core.enqueue_public(vec![src]).await?;
        let cancel = tokio_util::sync::CancellationToken::new();
        {
            let mut s = core.store.lock();
            s.update(&id, |m| m.status = Status::Resolving)?;
            s.flights.insert(id.clone(), cancel.clone());
        }
        let mut req = request();
        req.resolved = Some("http://cdn.example.net/stream.mp4".into());
        let Reply::Local(link) = core.prepare_vrchat(req).await else {
            anyhow::bail!("signed handoff missing")
        };
        assert!(cancel.is_cancelled());
        core.store.lock().flights.remove(&id);
        core.start_workers(false);
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()?;
        for _ in 0..2 {
            let response = client.get(&link).send().await?;
            assert_eq!(response.status(), 200);
            assert_eq!(response.text().await?, "signed-data");
        }
        assert_eq!(gets.load(Ordering::SeqCst), 1);
        assert!(matches!(
            core.prepare_vrchat(request()).await,
            Reply::Local(_)
        ));
        core.stop();
        service.abort();
        Ok(())
    }
}
