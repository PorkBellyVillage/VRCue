//! Windows per-user manual proxy exceptions. Never change proxy endpoints,
//! scripts, proxy enablement or any proxy application's own configuration.
use crate::protocol::LEGACY;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Networking::WinInet::{
    INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
};

const INTERNET: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const LIST: &str = "ProxyOverride";
const NAMES: [&str; 1] = [LEGACY];

#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Owned {
    added: Vec<String>,
    created: bool,
}
impl Owned {
    pub fn any(&self) -> bool {
        !self.added.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Settings {
    raw: Option<String>,
    manual: bool,
    script: bool,
}
fn read_string(key: &RegKey, name: &str) -> Result<Option<String>> {
    match key.get_raw_value(name) {
        Ok(v) => {
            ensure!(v.vtype == winreg::enums::REG_SZ, "proxy");
            Ok(Some(key.get_value(name)?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub(super) fn read() -> Result<Settings> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(INTERNET)?;
    let raw = read_string(&key, LIST)?;
    Ok(Settings {
        raw,
        manual: key.get_value::<u32, _>("ProxyEnable").unwrap_or(0) != 0,
        script: read_string(&key, "AutoConfigURL")?.is_some_and(|s| !s.trim().is_empty()),
    })
}
fn contains(raw: &str, value: &str) -> bool {
    raw.split(';').any(|v| v.trim().eq_ignore_ascii_case(value))
}
impl Settings {
    pub fn direct(&self, host: &str) -> bool {
        let list = self.raw.as_deref().unwrap_or_default();
        !self.script
            && (!self.manual
                || contains(list, host)
                || (host != LEGACY && !contains(list, "<-loopback>")))
    }
    pub fn scripted(&self) -> bool {
        self.script
    }
    pub fn plan(&self, old: &Owned, enable: bool) -> (Option<String>, Owned) {
        let raw = self.raw.as_deref().unwrap_or_default();
        let mut next = raw.to_owned();
        if enable {
            let mut owned = old.clone();
            owned.added.retain(|v| NAMES.contains(&v.as_str()));
            if self.raw.is_none() {
                owned.created = true;
            }
            for name in NAMES {
                if !contains(&next, name) {
                    if !next.is_empty() {
                        next.push(';');
                    }
                    next.push_str(name);
                    if !owned.added.iter().any(|v| v == name) {
                        owned.added.push(name.into());
                    }
                }
            }
            return (Some(next), owned);
        }
        // Remove one exact occurrence of an approved name only, preserving
        // unrelated tokens and any edits made while VRCue was running.
        let mut tokens = raw.split(';').collect::<Vec<_>>();
        for name in &old.added {
            if NAMES.contains(&name.as_str())
                && let Some(i) = tokens.iter().rposition(|v| *v == name)
            {
                tokens.remove(i);
            }
        }
        next = tokens.join(";");
        let absent = self.raw.is_none() || (old.created && next.is_empty());
        ((!absent).then_some(next), Owned::default())
    }
    pub fn commit(&self, value: &Option<String>) -> Result<bool> {
        if *value == self.raw {
            return Ok(false);
        }
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(INTERNET, KEY_SET_VALUE | KEY_READ)
            .context("proxy")?;
        ensure!(read_string(&key, LIST)? == self.raw, "changed");
        match value {
            Some(data) => key.set_value(LIST, data),
            None => key.delete_value(LIST),
        }
        .context("proxy")?;
        // SAFETY: process-wide notifications take no payload.
        unsafe {
            InternetSetOptionW(
                std::ptr::null(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                std::ptr::null(),
                0,
            );
            InternetSetOptionW(
                std::ptr::null(),
                INTERNET_OPTION_REFRESH,
                std::ptr::null(),
                0,
            );
        }
        ensure!(read_string(&key, LIST)? == *value, "proxy");
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_proxy_ownership_and_repairs_resets() {
        let mut cfg = Settings {
            manual: true,
            raw: Some("LOCALHOST;127.0.0.1;example.org;".into()),
            ..Default::default()
        };
        assert!(!cfg.direct(LEGACY));
        let (after, owned) = cfg.plan(&Owned::default(), true);
        assert_eq!(owned.added, [LEGACY]);
        cfg.raw = after;
        assert!(cfg.direct(LEGACY));
        assert_eq!(cfg.plan(&owned, true).0, cfg.raw);
        cfg.raw = Some("LOCALHOST;127.0.0.1;later.test".into());
        let (next, owned) = cfg.plan(&owned, true);
        let before = cfg.raw.clone();
        cfg.raw = next;
        assert_eq!(cfg.plan(&owned, false).0, before);
        cfg.script = true;
        assert!(!cfg.direct(LEGACY));
    }
    #[test]
    fn never_consume_foreign_proxy_entries() {
        let cfg = Settings {
            raw: Some(format!("{};some.lan", LEGACY)),
            ..Default::default()
        };
        let (value, owned) = cfg.plan(&Owned::default(), true);
        assert_eq!(
            Settings {
                raw: value,
                ..Default::default()
            }
            .plan(&owned, false)
            .0,
            cfg.raw
        );
        let (value, owned) = Settings::default().plan(&Owned::default(), true);
        assert!(
            Settings {
                raw: value,
                ..Default::default()
            }
            .plan(&owned, false)
            .0
            .is_none()
        );
    }
}
