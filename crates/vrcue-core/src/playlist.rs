//! Clear VOD manifests are translated into session-relative URLs. The index
//! only contains local document text and offsets. Signed source URLs are held
//! in a short-lived Plan and never serialized. One writer appends each part
//! once to the same classified cache file, even for interleaved audio/video.
mod checkpoint;
mod dash;
mod hls;
use crate::{
    i18n::text,
    model::Preferences,
    network::{self, Target, value},
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Response, header};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use url::Url;
use vrcue_bridge::protocol::Access;

const MAX_DOCUMENT: usize = 2 * 1024 * 1024;
const MAX_PARTS: usize = 20_000;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Part {
    pub ext: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stamp: String,
    pub start: u64,
    pub len: u64,
}
impl Part {
    pub fn mime(&self) -> &'static str {
        match self.ext.as_str() {
            "ts" => "video/mp2t",
            "aac" => "audio/aac",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "webm" => "video/webm",
            "weba" => "audio/webm",
            "mp4" | "m4s" => "video/mp4",
            _ => "application/octet-stream",
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Index {
    pub docs: BTreeMap<String, String>,
    pub parts: Vec<Part>,
}
impl Index {
    pub fn kind(&self) -> (&'static str, &'static str) {
        if self.docs.contains_key("video.mpd") {
            ("mpd", "application/dash+xml")
        } else {
            ("m3u8", "application/vnd.apple.mpegurl")
        }
    }
    pub fn part_number(&self, name: &str) -> Option<usize> {
        let (key, ext) = name.strip_prefix("part-")?.split_once('.')?;
        let i = key.parse::<usize>().ok()?;
        (self.parts.get(i)?.ext == ext).then_some(i)
    }
    pub fn complete(&self, size: u64) -> bool {
        if self.parts.is_empty() || self.parts.len() > MAX_PARTS {
            return false;
        }
        let mut spans = self
            .parts
            .iter()
            .map(|p| (p.start, p.len))
            .collect::<Vec<_>>();
        spans.sort_unstable();
        let mut at = 0;
        for (start, len) in spans {
            if start != at || len == 0 || len > size.saturating_sub(at) {
                return false;
            }
            at += len;
        }
        at == size
    }
}
#[derive(Clone, Eq, PartialEq, Hash)]
pub(crate) struct Resource {
    url: Url,
    range: Option<(u64, u64)>,
}
pub(crate) struct Plan {
    pub index: Index,
    pub requests: Vec<Resource>,
    ids: HashMap<Resource, usize>,
    clients: HashMap<String, Target>,
    access: Access,
    local: Option<String>,
    agent: Option<String>,
}
impl Plan {
    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        self.requests
            .iter()
            .filter_map(|r| r.url.host_str())
            .chain(self.clients.values().filter_map(|t| t.url.host_str()))
    }
    pub fn visited(&self) -> impl Iterator<Item = &str> {
        self.clients.values().filter_map(|t| t.url.host_str())
    }
    pub async fn open(
        response: Response,
        origin: &Target,
        p: &Preferences,
        port: u16,
        access: &Access,
        local: bool,
    ) -> Result<Self> {
        let raw = document(response).await?;
        let mut plan = Self {
            index: Index::default(),
            requests: vec![],
            ids: Default::default(),
            clients: Default::default(),
            access: access.clone(),
            local: local.then(|| origin.url.origin().ascii_serialization()),
            agent: origin.agent.clone(),
        };
        plan.clients
            .insert(origin.url.origin().ascii_serialization(), origin.clone());
        let raw = raw.trim_start_matches('\u{feff}').trim_start();
        if raw.starts_with("#EXTM3U") {
            hls::parse(&mut plan, &origin.url, raw, p, port).await?;
        } else if raw.starts_with('<') {
            dash::parse(&mut plan, &origin.url, raw)?;
        } else {
            bail!(text::need_muxed())
        }
        ensure!(
            !plan.requests.is_empty()
                && plan.index.docs.values().map(String::len).sum::<usize>() <= MAX_DOCUMENT * 2,
            text::need_muxed()
        );
        plan.ids = HashMap::new();
        Ok(plan)
    }
    fn check(&self, url: &Url) -> Result<()> {
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none()
                && url.as_str().len() <= 8192
                && url.host_str().is_some_and(|h| self.access.allows(h)),
            text::public_only()
        );
        if crate::network::local_url(url) {
            ensure!(
                self.local.as_deref() == Some(url.origin().ascii_serialization().as_str()),
                text::public_only()
            );
        }
        Ok(())
    }
    fn add(&mut self, mut url: Url, range: Option<(u64, u64)>, ext: &str) -> Result<String> {
        url.set_fragment(None);
        self.check(&url)?;
        ensure!(
            range.is_none_or(|(a, b)| a <= b && b - a < 2 * 1024u64.pow(4)),
            text::range_invalid()
        );
        let key = Resource { url, range };
        let id = if let Some(&v) = self.ids.get(&key) {
            v
        } else {
            let i = self.requests.len();
            ensure!(i < MAX_PARTS, text::video_too_large());
            self.ids.insert(key.clone(), i);
            self.requests.push(key);
            self.index.parts.push(Part {
                ext: ext.to_owned(),
                stamp: String::new(),
                start: 0,
                len: 0,
            });
            i
        };
        Ok(format!("part-{id}.{}", self.index.parts[id].ext))
    }
    pub async fn fetch(&mut self, n: usize, p: &Preferences, port: u16) -> Result<Response> {
        let key = self.requests.get(n).context(text::no_segment())?.clone();
        self.get(key, p, port).await.map(|(_, r)| r)
    }
    async fn target(&mut self, url: &Url, p: &Preferences, port: u16) -> Result<Target> {
        self.check(url)?;
        let origin = url.origin().ascii_serialization();
        let target = if let Some(t) = self.clients.get(&origin) {
            Target {
                url: url.clone(),
                ..t.clone()
            }
        } else {
            let t = network::target(
                url,
                p,
                port,
                self.local.as_deref() == Some(origin.as_str()),
                self.agent.clone(),
            )
            .await?;
            if self.clients.len() < 12 {
                self.clients.insert(origin, t.clone());
            }
            t
        };
        Ok(target)
    }
    async fn get(&mut self, key: Resource, p: &Preferences, port: u16) -> Result<(Url, Response)> {
        let mut url = key.url;
        for _ in 0..8 {
            let target = self.target(&url, p, port).await?;
            let r = match key.range {
                Some((a, b)) => target.request(a, b, "").await?,
                None => target.whole().await?,
            };
            let code = r.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                let location = value(&r, header::LOCATION);
                ensure!(!location.is_empty(), text::redirect_missing());
                url = url.join(location).context(text::redirect_invalid())?;
                continue;
            }
            network::check_status(code)?;
            if let Some((a, b)) = key.range {
                ensure!(
                    code == 206 && {
                        let (lo, hi, _) = network::range_details(&r)?;
                        lo == a && hi == b
                    },
                    text::wrong_segment()
                );
            } else if code == 206 {
                let (lo, hi, total) = network::range_details(&r)?;
                ensure!(lo == 0 && hi + 1 == total, text::wrong_segment());
            }
            return Ok((url, r));
        }
        bail!(text::redirect_limit())
    }
}
async fn document(mut resp: Response) -> Result<String> {
    ensure!(
        resp.status().as_u16() == 200
            && resp
                .content_length()
                .is_none_or(|n| n <= MAX_DOCUMENT as u64),
        text::need_muxed()
    );
    let mut out = Vec::new();
    while let Some(bytes) = resp.chunk().await.map_err(|e| e.without_url())? {
        ensure!(
            out.len() + bytes.len() <= MAX_DOCUMENT,
            text::video_too_large()
        );
        out.extend_from_slice(&bytes);
    }
    String::from_utf8(out).context(text::need_muxed())
}
