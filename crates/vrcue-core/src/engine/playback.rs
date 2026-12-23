//! Only media requests are accepted on this listener. Management uses desktop IPC.
use crate::i18n::{event, text};
mod reader;
use super::{Core, Session};
use crate::model::Status;
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use reader::{Lease, ReadTarget};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use tokio::net::TcpListener;
use uuid::Uuid;
use vrcue_bridge::protocol::{Access, LEGACY, LOOPBACK};

const SESSION_LIFE: Duration = Duration::from_secs(30 * 60);

impl Core {
    pub async fn listen(self: &Arc<Self>, port: u16) -> Result<u16> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
        let actual = listener.local_addr()?.port();
        self.port.store(actual, Ordering::Release);
        let core = self.clone();
        let routes = Router::new().fallback(serve).with_state(self.clone());
        self.logs.info("playback", event::listening(actual));
        tokio::spawn(async move {
            let end = core.shutdown.clone().cancelled_owned();
            if let Err(e) = axum::serve(listener, routes)
                .with_graceful_shutdown(end)
                .await
            {
                core.logs.error("playback", event::server_error(e));
            }
            core.port.store(0, Ordering::Release);
        });
        Ok(actual)
    }

    pub fn session(&self, id: &str, preview: bool) -> Result<String> {
        self.issue_session(id, if preview { "preview" } else { "player" })
    }
    pub fn thumbnail_session(&self, id: &str) -> Result<String> {
        self.issue_session(id, "cover")
    }
    pub(super) fn issue_session(&self, id: &str, kind: &str) -> Result<String> {
        let port = self.listen_port();
        ensure!(port != 0, text::server_not_ready());
        let s = self.store.lock();
        let m = s.get(id)?;
        ensure!(!m.private || s.cookies.is_some(), text::login_revoked());
        ensure!(
            !m.private || s.private_access(kind),
            text::private_preview()
        );
        ensure!(
            kind != "cover" || m.status == Status::Complete,
            text::preview_incomplete()
        );
        self.make_link(id, kind, &m.ext, SESSION_LIFE)
    }
    pub(super) fn make_link(
        &self,
        id: &str,
        kind: &str,
        ext: &str,
        life: Duration,
    ) -> Result<String> {
        let port = self.listen_port();
        ensure!(port != 0, text::server_not_ready());
        let token = Uuid::new_v4().simple().to_string();
        let mut sessions = self.sessions.lock();
        sessions.retain(|_, v| v.expires > Instant::now());
        ensure!(sessions.len() < 2048, text::preview_limit());
        sessions.insert(
            token.clone(),
            Session {
                host: LOOPBACK,
                access: None,
                id: id.into(),
                expires: Instant::now() + life,
                kind: kind.into(),
            },
        );
        Ok(format!("http://127.0.0.1:{port}/media/{token}/video.{ext}"))
    }
    pub fn revoke(&self, link: &str) {
        if let Some(key) = super::recovery::token(link) {
            self.sessions.lock().remove(key);
            self.recovery.forget(key);
        }
    }
    async fn playback_id(
        self: &Arc<Self>,
        uri: &Uri,
        headers: &HeaderMap,
    ) -> Result<(String, String, Option<Arc<Access>>)> {
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default();
        ensure!(uri.authority().is_none(), text::endpoint_denied());
        let host = host
            .strip_suffix(&format!(":{}", self.listen_port()))
            .context(text::local_host())?;
        ensure!(
            matches!(host, LOOPBACK | "localhost" | LEGACY),
            text::local_host()
        );
        if host != LOOPBACK {
            ensure!(
                ![header::ORIGIN, header::AUTHORIZATION, header::COOKIE]
                    .iter()
                    .any(|h| headers.contains_key(h)),
                text::local_host()
            );
        }
        let mut pieces = uri.path().split('/');
        ensure!(
            pieces.next() == Some("") && pieces.next() == Some("media"),
            text::endpoint_denied()
        );
        let key = pieces.next().context(text::session_missing())?;
        ensure!(
            pieces
                .next()
                .is_some_and(|name| vrcue_bridge::protocol::media_file(name)
                    || matches!(name, "main.m3u8" | "audio.m3u8")
                    || (name.starts_with("part-") && name.len() < 32))
                && pieces.next().is_none(),
            text::playback_path()
        );
        if !self.sessions.lock().contains_key(key) {
            self.recover(key, host).await?;
        }
        let mut sessions = self.sessions.lock();
        let entry = sessions.get_mut(key).context(text::session_invalid())?;
        ensure!(entry.host == host, text::local_host());
        ensure!(entry.expires > Instant::now(), text::session_expired());
        entry.expires = Instant::now() + SESSION_LIFE;
        if entry.kind == "vrchat" {
            *self.last_game_read.lock() = Some(Instant::now());
            self.recovery.touch(key);
        }
        Ok((entry.id.clone(), entry.kind.clone(), entry.access.clone()))
    }
}

pub(super) fn document(method: &Method, mime: &str, data: &str) -> Result<Response> {
    let doc = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "private, no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CONTENT_LENGTH, data.len());
    Ok(doc.body(if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(data.to_owned())
    })?)
}

fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let (a, b) = value.strip_prefix("bytes=")?.split_once('-')?;
    if a.is_empty() {
        let n = b.parse::<u64>().ok()?;
        return (n > 0).then(|| (size.saturating_sub(n), size));
    }
    let low = a.parse().ok()?;
    let high = if b.is_empty() {
        size
    } else {
        b.parse::<u64>().ok()?.saturating_add(1).min(size)
    };
    (low < high).then_some((low, high))
}

async fn serve(
    State(core): State<Arc<Core>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let allowed = headers
        .get(header::ORIGIN)
        .filter(|origin| {
            matches!(
                origin.to_str().unwrap_or_default(),
                "http://tauri.localhost" | "https://tauri.localhost" | "tauri://localhost"
            )
        })
        .cloned();
    let mut res = if method == Method::OPTIONS
        && allowed.is_some()
        && core.playback_id(&uri, &headers).await.is_ok()
    {
        let mut res = StatusCode::NO_CONTENT.into_response();
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            header::HeaderValue::from_static("Range, If-Range, Content-Type"),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            header::HeaderValue::from_static("GET, HEAD"),
        );
        res
    } else {
        serve_media(core, method, uri, headers).await
    };
    if let Some(origin) = allowed {
        res.headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        res.headers_mut().insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            header::HeaderValue::from_static("Content-Range, Accept-Ranges, Content-Length, ETag"),
        );
    }
    res
}
async fn serve_media(core: Arc<Core>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if !matches!(method, Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Ok((id, kind, access)) = core.playback_id(&uri, &headers).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let name = uri.path().rsplit('/').next().unwrap_or_default();
    let retry = || {
        if kind == "vrchat"
            && vrcue_bridge::protocol::media_file(name)
            && let Some(key) = super::recovery::token(uri.path())
            && let Some(url) = core.direct_fallback(key, &id)
            && let Ok(location) = header::HeaderValue::from_str(&url)
        {
            let mut response = StatusCode::TEMPORARY_REDIRECT.into_response();
            response.headers_mut().insert(header::LOCATION, location);
            return response;
        }
        StatusCode::SERVICE_UNAVAILABLE.into_response()
    };
    if kind == "vrchat" {
        match core.claim(&id, &method, name) {
            Ok(Some(head)) => return head,
            Ok(None) => (),
            Err(e) => {
                core.logs
                    .warn("playback", crate::logs::redact(&e.to_string()));
                return retry();
            }
        }
    }
    let Ok(mut lease) = Lease::new(core.clone(), id.clone(), kind.clone(), access) else {
        if kind == "vrchat"
            && core
                .store
                .lock()
                .media
                .get(&id)
                .is_some_and(|m| m.youtube && m.status == Status::Failed)
        {
            return retry();
        }
        return StatusCode::FORBIDDEN.into_response();
    };
    // Keep the same authorized lease and one deadline across a replacement.
    // A changed file can invalidate both a suffix offset and Content-Length.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(85);
    for _ in 0..2 {
        let Ok(Ok(target)) = tokio::time::timeout_at(deadline, lease.ready(name)).await else {
            return retry();
        };
        let (offset, size, mime, hit, part) = match target {
            ReadTarget::Document { mime, body } => {
                return document(&method, &mime, &body)
                    .unwrap_or_else(|_| StatusCode::SERVICE_UNAVAILABLE.into_response());
            }
            ReadTarget::Media {
                offset,
                size,
                mime,
                hit,
                part,
            } => (offset, size, mime, hit, part),
        };
        let mut res = Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, no-store")
            .header("X-Content-Type-Options", "nosniff");
        let mut start = 0;
        let mut stop = None;
        if size > 0 {
            res = res.header(header::ACCEPT_RANGES, "bytes");
            let etag = (!part).then(|| lease.etag());
            if let Some(tag) = &etag {
                res = res.header(header::ETAG, tag);
            }
            // If a player retries a stale If-Range, restart it with a full 200.
            let range_valid = part
                || headers.get(header::IF_RANGE).is_none_or(|value| {
                    etag.as_ref()
                        .is_some_and(|tag| value.as_bytes() == tag.as_bytes())
                });
            let mut end = size;
            if method == Method::GET
                && range_valid
                && let Some(h) = headers.get(header::RANGE)
            {
                let Some((a, b)) = parse_range(h.to_str().unwrap_or(""), size) else {
                    return res
                        .status(416)
                        .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                        .body(Body::empty())
                        .unwrap();
                };
                start = a;
                end = b;
                res = res
                    .status(206)
                    .header(header::CONTENT_RANGE, format!("bytes {a}-{}/{size}", b - 1));
            }
            res = res.header(header::CONTENT_LENGTH, end - start);
            stop = Some(end);
        } else {
            res = res.header(header::ACCEPT_RANGES, "none");
        }
        if method == Method::HEAD {
            return res.body(Body::empty()).unwrap();
        }
        if !part {
            lease.schedule(start);
        }
        match tokio::time::timeout_at(
            deadline,
            lease.open(
                start.saturating_add(offset),
                stop.map(|end| end.saturating_add(offset)),
                size,
            ),
        )
        .await
        {
            Ok(Ok(Some(reader))) => return res.body(reader.stream(lease, hit)).unwrap(),
            Ok(Ok(None)) => continue,
            Ok(Err(e)) => {
                core.logs.error("playback", e.to_string());
                return if hit {
                    StatusCode::GONE.into_response()
                } else {
                    retry()
                };
            }
            Err(_) => return retry(),
        }
    }
    retry()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ranges() {
        assert_eq!(super::parse_range("bytes=10-90", 60), Some((10, 60)));
        assert_eq!(super::parse_range("bytes=-12", 60), Some((48, 60)));
        assert_eq!(super::parse_range("bytes=3-", 4), Some((3, 4)));
        for s in [
            "bytes=4-",
            "bytes=1-0",
            "bytes=-0",
            "bytes=0-1,2-3",
            "bytes=-",
            "bytes=x",
        ] {
            assert_eq!(super::parse_range(s, 4), None);
        }
    }
}
