//! Domain objects and policy values. Network and filesystem adapters live outside this module.
use crate::i18n::text;
mod catalog;
mod media;
mod preferences;
pub use crate::sources::Source;
use anyhow::{Result, ensure};
pub use catalog::{Catalog, Domain, Group, GroupChange, normalize_host};
pub(crate) use media::PlaybackVersion;
pub use media::{Media, Status};
pub use preferences::{DownloadLimits, Preferences};
use sha2::{Digest, Sha256};

pub const BLOCK: u64 = 1024 * 1024;
pub const RECORD_ONLY: i32 = -1;
pub const PERSIST: i32 = 0;
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub fn hash(raw: &str) -> String {
    hex::encode(&Sha256::digest(raw.as_bytes())[..16])
}
pub fn validate_policy(hours: i32) -> Result<()> {
    ensure!((-1..=87_600).contains(&hours), text::retention_range());
    Ok(())
}
