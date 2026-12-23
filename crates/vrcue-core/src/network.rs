//! HTTP media probes, validation and download requests.
use crate::i18n::text;
mod proxy;
use crate::model::{Preferences, Source};
use anyhow::{Context, Result, bail, ensure};
use proxy::is_loopback;
pub(crate) use proxy::is_loopback as local_url;
pub use proxy::route;
use reqwest::{Client, Response, header};
use std::net::IpAddr;
use std::time::Duration;
use url::Url;
use vrcue_bridge::protocol::{Access, media_extension};

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            a.is_private()
                || a.is_loopback()
                || a.is_unspecified()
                || a.is_link_local()
                || a.is_broadcast()
                || a.is_multicast()
                || a.octets()[0] == 0
                || (a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]))
        }
        IpAddr::V6(a) => {
            a.is_loopback()
                || a.is_unspecified()
                || a.is_unique_local()
                || a.is_unicast_link_local()
                || a.is_multicast()
                || a.to_ipv4_mapped().is_some_and(|ip| private(ip.into()))
        }
    }
}

#[derive(Clone)]
pub struct Target {
    pub client: Client,
    pub url: Url,
    pub agent: Option<String>,
}
pub struct Probe {
    pub origins: Vec<String>,
    pub target: Target,
    pub first: Option<Response>,
    pub size: u64,
    pub etag: String,
    pub mime: String,
    pub ext: String,
    pub ranged: bool,
    pub plan: Option<crate::playlist::Plan>,
}

/// Only failed transfers can be retried. Policy, validation and local IO
/// errors must still stop the writer immediately.
#[derive(Debug)]
pub(crate) struct Transient(pub String);
impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Transient {}

fn network_error(e: reqwest::Error) -> anyhow::Error {
    let msg = if e.is_timeout() {
        text::connection_timeout()
    } else if e.is_connect() {
        text::connection_failed()
    } else {
        text::transfer_failed()
    };
    let e = e.without_url();
    if e.is_builder() {
        return anyhow::anyhow!("{msg} · {e}");
    }
    Transient(format!("{msg} · {e}")).into()
}
pub fn check_status(status: u16) -> Result<()> {
    match status {
        200 | 206 => Ok(()),
        401 | 403 => bail!(text::http_denied(status)),
        429 => bail!(text::http_limited()),
        407 => bail!(text::http_auth()),
        500..=599 => bail!(Transient(text::http_no_video(status))),
        _ => bail!(text::http_no_video(status)),
    }
}

pub(crate) async fn target(
    url: &Url,
    p: &Preferences,
    listen: u16,
    local_ok: bool,
    agent: Option<String>,
) -> Result<Target> {
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none(),
        text::bad_redirect()
    );
    let host = url.host_str().context(text::missing_host())?;
    let port = url.port_or_known_default().context(text::missing_port())?;
    let proxy = route(p, url, listen).await?;
    let mut b = Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(22))
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(Duration::from_secs(25))
        .user_agent("VRCue/0.2 (Windows; Media Cache)");
    if !local_ok {
        ensure!(
            !is_loopback(url)
                && !host.ends_with(".localhost")
                && !host.ends_with(".local")
                && host.contains('.'),
            text::public_only()
        );
        if let Ok(ip) = host.parse::<IpAddr>() {
            ensure!(!private(ip), text::local_blocked());
        }
        if proxy.is_none() {
            let ips = tokio::net::lookup_host((host, port))
                .await?
                .collect::<Vec<_>>();
            ensure!(
                !ips.is_empty() && ips.iter().all(|a| !private(a.ip())),
                text::reserved_address()
            );
            b = b.resolve_to_addrs(host, &ips);
        }
    }
    if let Some(s) = proxy {
        b = b.proxy(reqwest::Proxy::all(s).map_err(network_error)?)
    }
    Ok(Target {
        client: b.build().map_err(network_error)?,
        url: url.clone(),
        agent,
    })
}
impl Target {
    pub(crate) async fn metadata(&self) -> Result<Response> {
        let mut r = self
            .client
            .head(self.url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(agent) = &self.agent {
            r = r.header(header::USER_AGENT, agent);
        }
        r.send().await.map_err(network_error)
    }
    pub(crate) async fn whole(&self) -> Result<Response> {
        let mut r = self
            .client
            .get(self.url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(agent) = &self.agent {
            r = r.header(header::USER_AGENT, agent);
        }
        r.send().await.map_err(network_error)
    }

    pub async fn request(&self, start: u64, end: u64, etag: &str) -> Result<Response> {
        let mut req = self
            .client
            .get(self.url.clone())
            .header(header::RANGE, format!("bytes={start}-{end}"))
            .header(header::ACCEPT_ENCODING, "identity");
        if !etag.is_empty() {
            req = req.header(header::IF_RANGE, etag);
        }
        if let Some(agent) = &self.agent {
            req = req.header(header::USER_AGENT, agent);
        }
        req.send().await.map_err(network_error)
    }
}
pub(crate) fn value(r: &Response, key: header::HeaderName) -> &str {
    r.headers()
        .get(key)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}
pub fn strong_etag(r: &Response) -> String {
    let tag = value(r, header::ETAG);
    if tag.starts_with('"') && tag.ends_with('"') && tag.len() > 1 {
        tag.into()
    } else {
        String::new()
    }
}
pub fn range_details(r: &Response) -> Result<(u64, u64, u64)> {
    let Some((pair, total)) = value(r, header::CONTENT_RANGE)
        .strip_prefix("bytes ")
        .and_then(|s| s.split_once('/'))
    else {
        bail!(text::missing_range())
    };
    let (a, b) = pair.split_once('-').context(text::range_format())?;
    let (a, b, total) = (a.parse()?, b.parse()?, total.parse()?);
    ensure!(a <= b && b < total, text::range_invalid());
    Ok((a, b, total))
}
pub struct ProbeRules<'a> {
    pub local: bool,
    pub access: &'a Access,
}
fn format(resp: &Response, url: &Url) -> Result<(&'static str, &'static str)> {
    let mime = value(resp, header::CONTENT_TYPE)
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or("");
    ensure!(
        !matches!(ext, "m3u8" | "mpd" | "m3u")
            && !mime.contains("mpegurl")
            && !mime.contains("dash+xml"),
        text::need_muxed()
    );
    let by_name = match ext {
        "mpg" => "mpeg",
        "m2ts" => "ts",
        v => v,
    };
    let ext = match mime.as_str() {
        "video/mp4" | "application/mp4" => "mp4",
        "video/x-m4v" => "m4v",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/quicktime" => "mov",
        "video/mp2t" => "ts",
        "video/avi" | "video/x-msvideo" => "avi",
        "video/x-flv" => "flv",
        "video/mpeg" => "mpeg",
        "video/ogg" => "ogv",
        "video/x-ms-wmv" => "wmv",
        "" | "application/octet-stream" | "binary/octet-stream" | "application/force-download"
            if media_extension(by_name) =>
        {
            by_name
        }
        "application/octet-stream" | "binary/octet-stream" | "application/force-download" => "mp4",
        "" => bail!(text::missing_content_type()),
        _ => bail!(text::unsupported_video()),
    };
    Ok(match ext {
        "m4v" => ("m4v", "video/x-m4v"),
        "webm" => ("webm", "video/webm"),
        "mkv" => ("mkv", "video/x-matroska"),
        "mov" => ("mov", "video/quicktime"),
        "ts" => ("ts", "video/mp2t"),
        "avi" => ("avi", "video/x-msvideo"),
        "flv" => ("flv", "video/x-flv"),
        "mpeg" => ("mpeg", "video/mpeg"),
        "ogv" => ("ogv", "video/ogg"),
        "wmv" => ("wmv", "video/x-ms-wmv"),
        _ => ("mp4", "video/mp4"),
    })
}
impl Probe {
    fn whole_size(&self, response: &Response) -> Result<Option<u64>> {
        check_status(response.status().as_u16())?;
        let (ext, _) = format(response, &self.target.url)?;
        ensure!(self.ext == ext, text::video_size_changed());
        let len = if response.status() == 206 {
            let (a, b, len) = range_details(response)?;
            ensure!(a == 0 && b + 1 == len, text::range_changed());
            ensure!(
                response.content_length().is_none_or(|n| n == len),
                text::video_size_changed()
            );
            Some(len)
        } else {
            ensure!(
                !response.headers().contains_key(header::CONTENT_RANGE),
                text::range_changed()
            );
            response.content_length()
        };
        ensure!(
            len.is_none_or(|n| n > 0 && n <= 2 * 1024u64.pow(4)),
            text::video_size_changed()
        );
        Ok(len)
    }

    /// A 200 returned to Range with a different length might just be a
    /// mislabelled slice. Confirm with a plain GET before replacing anything.
    pub(crate) async fn replay(&mut self) -> Result<Response> {
        if let Some(response) = self.first.take()
            && self.whole_size(&response)?.is_none_or(|n| n == self.size)
        {
            return Ok(response);
        }
        let response = self.target.whole().await?;
        self.whole_size(&response)?;
        Ok(response)
    }

    /// Reuse a complete GET when HEAD or Range was ignored. A weak validator
    /// never permits joining multiple responses, even when Range is advertised.
    pub async fn sequential(&mut self) -> Result<Response> {
        let response = match self.first.take() {
            Some(r) => r,
            None => self.target.whole().await?,
        };
        let size = self.whole_size(&response)?;
        ensure!(
            self.size == 0 || size.is_none_or(|n| n == self.size),
            text::video_size_changed()
        );
        let tag = strong_etag(&response);
        ensure!(
            self.etag.is_empty() || tag == self.etag,
            text::version_changed()
        );
        self.etag = tag;
        Ok(response)
    }
}
pub async fn probe(
    source: &Source,
    url: &Url,
    p: &Preferences,
    listen: u16,
    rules: ProbeRules<'_>,
    agent: Option<String>,
) -> Result<Probe> {
    let mut current = url.clone();
    let mut origins = std::collections::BTreeSet::new();
    let local_ok = rules.local && is_loopback(&source.url);
    let mut get = false;
    for _ in 0..8 {
        ensure!(
            current.host_str().is_some_and(|h| rules.access.allows(h)),
            text::public_only()
        );
        origins.insert(current.host_str().context(text::missing_host())?.to_owned());
        let dest = target(
            &current,
            p,
            listen,
            local_ok && is_loopback(&current),
            agent.clone(),
        )
        .await?;
        // HEAD avoids fetching byte zero twice, including on resume. A server
        // without HEAD is streamed once using the already open GET response.
        let mut resp = if get {
            dest.whole().await?
        } else {
            match dest.metadata().await {
                Ok(r)
                    if r.status().is_redirection()
                        || (r.status().is_success()
                            && !value(&r, header::CONTENT_TYPE).is_empty()) =>
                {
                    r
                }
                Ok(r) if matches!(r.status().as_u16(), 401 | 407 | 429) => r,
                _ => {
                    get = true;
                    dest.whole().await?
                }
            }
        };
        let code = resp.status().as_u16();
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            let next = value(&resp, header::LOCATION);
            ensure!(!next.is_empty(), text::redirect_missing());
            current = current.join(next).context(text::redirect_invalid())?;
            continue;
        }
        check_status(code)?;
        let media_type = value(&resp, header::CONTENT_TYPE).to_ascii_lowercase();
        let lower = current.path().to_ascii_lowercase();
        if lower.ends_with(".m3u8")
            || lower.ends_with(".mpd")
            || media_type.contains("mpegurl")
            || media_type.contains("dash+xml")
        {
            let doc = if get { resp } else { dest.whole().await? };
            let plan =
                crate::playlist::Plan::open(doc, &dest, p, listen, rules.access, local_ok).await?;
            origins.extend(plan.hosts().map(str::to_owned));
            let (ext, mime) = plan.index.kind();
            return Ok(Probe {
                origins: origins.into_iter().collect(),
                target: dest,
                first: None,
                size: 0,
                etag: String::new(),
                mime: mime.into(),
                ext: ext.into(),
                ranged: false,
                plan: Some(plan),
            });
        }
        let (ext, mime) = format(&resp, &current)?;
        let mut etag = strong_etag(&resp);
        let mut size = value(&resp, header::CONTENT_LENGTH)
            .parse::<u64>()
            .unwrap_or_default();
        if code == 206 {
            let (a, b, total) = range_details(&resp)?;
            ensure!(a == 0 && b + 1 == total, text::range_changed());
            size = total;
        }
        if size == 0 && !get {
            resp = dest.whole().await?;
            check_status(resp.status().as_u16())?;
            ensure!(
                format(&resp, &current)?.0 == ext,
                text::video_size_changed()
            );
            etag = strong_etag(&resp);
            size = resp.content_length().unwrap_or_default();
            get = true;
        }
        ensure!(size <= 2 * 1024u64.pow(4), text::video_too_large());
        let ranged = !get
            && size > 0
            && !etag.is_empty()
            && value(&resp, header::ACCEPT_RANGES).eq_ignore_ascii_case("bytes");
        return Ok(Probe {
            origins: origins.into_iter().collect(),
            target: dest,
            plan: None,
            first: get.then_some(resp),
            size,
            etag,
            mime: mime.into(),
            ext: ext.into(),
            ranged,
        });
    }
    bail!(text::redirect_limit())
}
