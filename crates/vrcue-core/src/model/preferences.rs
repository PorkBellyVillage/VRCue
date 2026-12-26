use super::normalize_host;
use crate::i18n::text;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct DownloadLimits {
    pub jobs: u8,
    pub threads: u8,
}
impl DownloadLimits {
    pub fn validate(self) -> Result<()> {
        ensure!(
            (1..=8).contains(&self.jobs) && (1..=32).contains(&self.threads),
            text::jobs_range()
        );
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub language: String,
    pub theme: String,
    pub accent: bool,
    pub reduced: bool,
    pub cache_dir: String,
    pub quota_gb: u32,
    pub cleanup: bool,
    pub startup: bool,
    pub check_updates: bool,
    pub tray: bool,
    pub jobs: u8,
    pub threads: u8,
    pub limit: f64,
    pub preload: bool,
    pub proxy: String,
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub media_port: u16,
    pub watch: bool,
    pub youtube_playback: bool,
    pub log_days: u32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "system".into(),
            accent: false,
            reduced: false,
            cache_dir: String::new(),
            quota_gb: 100,
            cleanup: true,
            startup: false,
            check_updates: true,
            tray: true,
            jobs: 3,
            threads: 4,
            limit: 0.0,
            preload: true,
            proxy: "system".into(),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 10808,
            media_port: 17860,
            watch: true,
            youtube_playback: false,
            log_days: 7,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            crate::i18n::is_supported(&self.language),
            text::language_invalid()
        );
        ensure!(
            matches!(self.theme.as_str(), "system" | "light" | "dark"),
            text::theme_invalid()
        );
        DownloadLimits {
            jobs: self.jobs,
            threads: self.threads,
        }
        .validate()?;
        ensure!((1..=100_000).contains(&self.quota_gb), text::quota_range());
        ensure!(
            (0.0..=99999.0).contains(&self.limit) && (self.limit == 0.0 || self.limit >= 0.1),
            text::speed_range()
        );
        ensure!((1..=90).contains(&self.log_days), text::retention_days());
        ensure!(
            matches!(self.proxy.as_str(), "system" | "manual" | "direct")
                && matches!(self.protocol.as_str(), "http" | "socks5"),
            text::proxy_mode()
        );
        ensure!(self.media_port >= 1024, text::playback_port());
        if self.proxy == "manual" {
            ensure!(
                self.port > 0 && self.port != self.media_port,
                text::proxy_port()
            );
            normalize_host(&self.host)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_limits_validate_global_and_group_bounds() {
        for (jobs, threads, valid) in [
            (1, 1, true),
            (8, 32, true),
            (0, 1, false),
            (9, 1, false),
            (1, 0, false),
            (1, 33, false),
        ] {
            let p = Preferences {
                jobs,
                threads,
                ..Default::default()
            };
            assert_eq!(p.validate().is_ok(), valid);
            assert_eq!(DownloadLimits { jobs, threads }.validate().is_ok(), valid);
        }
    }

    #[test]
    fn old_preferences_get_auto_and_keep_their_values() {
        let old: Preferences =
            serde_json::from_str(r#"{"theme":"dark","jobs":4,"watch":false}"#).unwrap();
        assert_eq!(old.language, "auto");
        assert!(old.check_updates);
        assert_eq!(old.jobs, 4);
        assert_eq!(old.theme, "dark");
        assert!(!old.watch);
        for code in ["en", "zh-CN", "auto"] {
            let prefs = Preferences {
                language: code.to_string(),
                check_updates: false,
                ..old.clone()
            };
            prefs.validate().unwrap();
            let saved = serde_json::to_string(&prefs).unwrap();
            assert_eq!(serde_json::from_str::<Preferences>(&saved).unwrap(), prefs);
        }
        let wrong = Preferences {
            language: "nonexistent".into(),
            ..old
        };
        assert!(wrong.validate().is_err());
    }
}
