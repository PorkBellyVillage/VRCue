//! One language for the desktop process. Network requests cannot change it.
//! Saved preferences retain "auto" so moving a portable installation to a
//! different Windows account follows that account's display language.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

static LANGUAGE: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn is_supported(pref: &str) -> bool {
    pref == "auto" || LANGUAGES.iter().any(|(code, _)| *code == pref)
}

pub fn resolve(pref: &str, system: &str) -> &'static str {
    let raw = if pref == "auto" { system } else { pref };
    let tag = raw.trim().replace('_', "-");
    if let Some((code, _)) = LANGUAGES
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(&tag))
    {
        return code;
    }
    let base = tag.split('-').next().unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|(_, aliases)| aliases.iter().any(|key| key.eq_ignore_ascii_case(base)))
        .map_or(FALLBACK, |(code, _)| *code)
}

pub fn set_language(preference: &str, system: &str) {
    let code = resolve(preference, system);
    let id = LANGUAGES
        .iter()
        .position(|(tag, _)| *tag == code)
        .unwrap_or(usize::MAX);
    LANGUAGE.store(id, Ordering::Relaxed)
}

pub fn active() -> &'static str {
    LANGUAGES
        .get(LANGUAGE.load(Ordering::Relaxed))
        .map_or(FALLBACK, |(tag, _)| *tag)
}

/// Store the template key and sanitized values with new journal rows. A
/// copied/exported row is rendered in the same language as the search result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    key: String,
    args: Vec<String>,
}

impl Event {
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    // Both old bare IDs and new title-bearing labels end in the short key.
    // Match structured arguments, never the translated message or title.
    pub(crate) fn range_video(&self) -> Option<(&str, &str)> {
        match (self.key(), self.args.as_slice()) {
            ("range_incomplete", [_, host, id, ..]) => Some((host, id)),
            ("complete", [label, host, _]) => Some((host, label.rsplit(" · ").next()?)),
            _ => None,
        }
    }

    // Only these older structured events stored a bare media ID. Do not
    // search arbitrary messages, titles, byte offsets or error strings.
    pub(crate) fn legacy_video_id(&mut self) -> Option<&mut String> {
        let slot = match self.key() {
            "bridge_ready" | "cache_hit" | "download" | "preload" => 1,
            "complete" | "connecting" | "delete" | "local_full" | "local_stream" | "move_error"
            | "part_retry" | "pause" | "preview_full" | "preview_stream" | "proxy_full"
            | "proxy_stream" | "range_ignored" | "range_replaced" | "range_unverified"
            | "ranges" | "retention" | "retry" | "single" | "single_retry" | "youtube_auth" => 0,
            _ => return None,
        };
        self.args.get_mut(slot).filter(|id| id.len() == 8)
    }

    fn new(key: &str, args: Vec<String>) -> Self {
        Self {
            key: key.into(),
            args: args
                .into_iter()
                .map(|value| crate::logs::redact(&value))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_and_explicit_languages() {
        for tag in ["zh", "ZH_cn", "zh-Hans-CN", "zh-TW"] {
            assert_eq!(resolve("auto", tag), "zh-CN");
        }
        for tag in ["", "en-GB", "ja-JP", "fr", "unknown", "zhx"] {
            assert_eq!(resolve("auto", tag), "en");
        }
        assert_eq!(resolve("zh-CN", "fr-FR"), "zh-CN");
        assert_eq!(resolve("en", "zh-Hans"), "en");
        assert!(!is_supported("invalid"));
    }
}
