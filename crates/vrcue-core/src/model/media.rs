use super::{BLOCK, Catalog, PERSIST, Source, now};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock},
};
use uuid::Uuid;

/// Shared by the writer and all responses opened against this representation.
/// A completed comparison publishes the common prefix exactly once, before
/// the writer can truncate the file. The next version has its own HTTP tag.
#[derive(Default)]
pub(crate) struct PlaybackVersion {
    pub revision: u64,
    tag: OnceLock<Uuid>,
    pub common_prefix: OnceLock<u64>,
}

impl PlaybackVersion {
    pub fn etag(&self) -> String {
        format!("\"{}\"", self.tag.get_or_init(Uuid::new_v4).simple())
    }

    pub fn next(&self) -> Arc<Self> {
        Arc::new(Self {
            revision: self.revision + 1,
            ..Self::default()
        })
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Queued,
    Resolving,
    Downloading,
    Paused,
    Complete,
    Failed,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: String,
    pub title: String,
    pub host: String,
    pub policy: i32,
    pub created: i64,
    pub played: i64,
    pub size: u64,
    pub saved: u64,
    /// Stream bytes reserved before a write, including unpublished segments.
    #[serde(skip)]
    pub(crate) reserved: u64,
    #[serde(skip)]
    pub(crate) playback: Arc<PlaybackVersion>,
    pub status: Status,
    pub error: String,
    pub ext: String,
    pub mime: String,
    pub relative: String,
    pub base: String,
    pub origin: String,
    pub validator: String,
    pub blocks: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub origins: Vec<String>,
    pub private: bool,
    pub auto: bool,
    #[serde(default)]
    pub queue_order: u64,
    #[serde(default)]
    pub vrchat: bool,
    pub youtube: bool,
    /// Transient challenge from an anonymous attempt, never an authorization.
    #[serde(skip)]
    pub(crate) login_required: bool,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) playlist: Option<crate::playlist::Index>,
}

impl Media {
    pub(crate) fn log_label(&self) -> String {
        crate::logs::video_label(&self.id, &self.title, &self.host, self.private)
    }

    pub fn new(input: &Source, policy: i32, base: String, origin: String, auto: bool) -> Self {
        Self {
            id: input.id.clone(),
            playlist: None,
            title: input.title.clone(),
            host: input.host.clone(),
            policy,
            created: now(),
            played: 0,
            size: 0,
            saved: 0,
            reserved: 0,
            playback: Default::default(),
            status: Status::Queued,
            error: String::new(),
            ext: "mp4".into(),
            mime: "video/mp4".into(),
            relative: String::new(),
            base,
            origin,
            validator: String::new(),
            blocks: BTreeSet::new(),
            origins: Vec::new(),
            private: false,
            auto,
            queue_order: 0,
            vrchat: false,
            youtube: input.youtube,
            login_required: false,
            kind: input.kind.clone(),
        }
    }
    pub(crate) fn pending_youtube_preload(&self) -> bool {
        self.youtube
            && self.auto
            && self.saved == 0
            && !self.private
            && matches!(self.status, Status::Queued | Status::Resolving)
    }
    pub(crate) fn permitted(&self, access: &vrcue_bridge::protocol::Access) -> bool {
        !access.restricted
            || (!self.private
                && !self.origins.is_empty()
                && self.origins.iter().all(|h| access.allows(h)))
    }
    pub fn expires(&self) -> Option<i64> {
        (self.policy > 0)
            .then(|| self.played.max(self.created) + i64::from(self.policy) * 3_600_000)
    }
    pub fn expired(&self) -> bool {
        self.expires().is_some_and(|t| t <= now())
    }
    pub fn filename(&self, catalog: &Catalog) -> String {
        let g = catalog.classify(&self.host).0;
        let sub = if self.status != Status::Complete {
            "Incomplete"
        } else if self.policy == PERSIST {
            "Persistent"
        } else {
            "Temporary"
        };
        let ext = if self.status == Status::Complete {
            if self.playlist.is_some() {
                "vrcpack"
            } else {
                self.ext.as_str()
            }
        } else {
            "part"
        };
        let prefix: String = self
            .kind
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(32)
            .collect();
        format!(
            "{}/{}/{}_{}.{}",
            g.folder(),
            sub,
            if prefix.is_empty() { "video" } else { &prefix },
            self.id,
            ext
        )
    }
    pub fn has_block(&self, index: u64) -> bool {
        self.status == Status::Complete || self.blocks.contains(&index)
    }
    /// Never authorise a stale sparse block by looking only at the sum of bytes.
    pub fn checkpoint_valid(&self, len: u64) -> bool {
        if self.saved > len || (self.size > 0 && len > self.size) {
            return false;
        }
        if self.validator.is_empty() {
            return self.blocks.is_empty();
        }
        let mut bytes = 0u64;
        for &i in &self.blocks {
            let start = i.saturating_mul(BLOCK);
            let stop = start.saturating_add(BLOCK).min(self.size);
            if start >= stop || stop > len {
                return false;
            }
            bytes = bytes.saturating_add(stop - start);
        }
        bytes == self.saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_resume_checks_last_byte_and_saved_total() {
        let source = Source::parse("https://example.test/a.mp4", "").unwrap();
        let mut m = Media::new(&source, 0, String::new(), String::new(), false);
        m.validator = "\"v1\"".into();
        m.size = BLOCK * 9 + 320;
        m.blocks.insert(9);
        m.saved = 320;
        assert!(!m.checkpoint_valid(m.size - 1));
        assert!(m.checkpoint_valid(m.size));
        m.blocks.insert(0);
        assert!(!m.checkpoint_valid(m.size));
        m.saved += BLOCK;
        assert!(m.checkpoint_valid(m.size));
        m.blocks.insert(u64::MAX);
        assert!(!m.checkpoint_valid(m.size));
    }
}
