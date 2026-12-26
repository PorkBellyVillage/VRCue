//! Parse and normalise a media entry once, before applying a retention rule.
//! Keep identity independent of transient redirect targets and signed media URLs.
use crate::i18n::text;
use crate::model::{hash, normalize_host};
use anyhow::{Context, Result, ensure};
use url::Url;

pub(crate) mod dance;
pub(crate) mod queue;
pub(crate) mod youtube;

pub(crate) struct Resolved {
    pub url: Url,
    pub title: Option<String>,
    pub agent: Option<String>,
    pub private: bool,
}

/// New resolvers belong here. The downloader consumes a single public or
/// account-bound file and never needs to know an extractor's CLI or output.
pub(crate) async fn resolve(
    source: &Source,
    p: &crate::model::Preferences,
    paths: &crate::paths::Layout,
    port: u16,
) -> Result<Resolved> {
    if source.youtube {
        return youtube::resolve(source, p, paths, port, None)
            .await
            .map(|(resolved, _)| resolved);
    }
    Ok(Resolved {
        url: source.url.clone(),
        title: None,
        agent: None,
        private: false,
    })
}

#[derive(Clone)]
pub struct Source {
    pub url: Url,
    pub id: String,
    pub host: String,
    pub title: String,
    pub youtube: bool,
    pub kind: String,
}
impl Source {
    pub(crate) fn named_dance(&self) -> bool {
        !self.youtube
            && !self.kind.is_empty()
            && self.title != self.kind
            && !self.title.trim().is_empty()
    }

    pub fn parse(raw: &str, title: &str) -> Result<Self> {
        ensure!(raw.len() <= 8192, text::url_too_long());
        let mut url = Url::parse(raw.trim()).context(text::url_complete())?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none(),
            text::url_no_login()
        );
        let host = normalize_host(url.host_str().context(text::url_host())?)?;
        url.set_host(Some(&host))?;
        url.set_fragment(None);
        let param = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let mut label = String::new();
        let mut identity = url.to_string();
        let youtube = matches!(
            host.as_str(),
            "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com" | "youtu.be"
        );
        if youtube {
            let parts = url
                .path()
                .trim_start_matches('/')
                .split('/')
                .collect::<Vec<_>>();
            let video = if host == "youtu.be" {
                parts.first().map(|s| s.to_string())
            } else if parts.first() == Some(&"watch") {
                param("v")
            } else if matches!(parts.first(), Some(&"shorts" | &"live" | &"embed")) {
                parts.get(1).map(|s| s.to_string())
            } else {
                None
            }
            .context(text::youtube_link())?;
            ensure!(
                video.len() == 11
                    && video
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
                text::youtube_id()
            );
            identity = format!("youtube/{video}");
            label = format!("YT-{video}");
            url = Url::parse(&format!("https://www.youtube.com/watch?v={video}"))?;
        } else if let Some((provider, n)) = dance::identify(&url) {
            label = format!("{provider}-{n}");
            if let Some(key) = dance::song_identity(&url, &n) {
                identity = key;
            }
        }
        let id = hash(&identity);
        let display = if !title.trim().is_empty() {
            title.trim().to_owned()
        } else if !label.is_empty() {
            label.clone()
        } else {
            let end = url
                .path_segments()
                .and_then(|mut s| s.next_back())
                .unwrap_or("");
            if (1..=80).contains(&end.len()) && end.contains('.') {
                end.to_string()
            } else {
                format!("{host} · {}", &id[..8])
            }
        };
        let title = display
            .chars()
            .filter(|c| !c.is_control())
            .take(140)
            .collect();
        Ok(Self {
            url,
            host,
            title,
            id,
            youtube,
            kind: label,
        })
    }
}
