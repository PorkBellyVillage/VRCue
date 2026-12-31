use super::{DownloadLimits, now, validate_policy};
use crate::i18n::text;
use crate::paths::folder_name;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub fn normalize_host(input: &str) -> Result<String> {
    let s = input.trim().trim_end_matches('.').to_ascii_lowercase();
    ensure!(
        !s.is_empty()
            && s.len() <= 253
            && !s
                .chars()
                .any(|c| c.is_whitespace() || "/\\:@?#%[]".contains(c)),
        text::host_domain()
    );
    let host = url::Host::parse(&s)
        .context(text::host_invalid())?
        .to_string();
    ensure!(
        host.split('.').all(|p| !p.is_empty()
            && p.len() <= 63
            && !p.starts_with('-')
            && !p.ends_with('-')
            && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')),
        text::host_format()
    );
    Ok(host)
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Group {
    pub key: String,
    pub name: String,
    pub policy: i32,
    #[serde(default)]
    pub download: Option<DownloadLimits>,
}
impl Group {
    /// Display names are localized and editable. Physical folders never depend on them.
    pub fn folder(&self) -> String {
        match self.key.as_str() {
            "pending" => "Pending".into(),
            "pypy" => "PyPyDance".into(),
            "wanna" => "WannaDance".into(),
            "dudufit" => "DuDuFit".into(),
            "yt" => "YouTube".into(),
            key if crate::paths::media_id(key) => format!("Group-{key}"),
            key => format!("Group-{}", super::hash(key)),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Domain {
    pub host: String,
    pub group: String,
    pub first: i64,
    pub last: i64,
    pub seen: u64,
    pub policy: Option<i32>,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Catalog {
    #[serde(default)]
    version: u64,
    pub groups: Vec<Group>,
    pub domains: BTreeMap<String, Domain>,
}
impl Default for Catalog {
    fn default() -> Self {
        let rules: serde_json::Value =
            serde_json::from_str(include_str!("../../resources/retention.json"))
                .expect("built-in rules");
        let mut c = Catalog {
            version: rules["version"].as_u64().expect("built-in rules version"),
            groups: vec![Group {
                key: "pending".into(),
                name: "待标注".into(),
                download: None,
                policy: rules["unknown"]["retention"]["hours"]
                    .as_i64()
                    .expect("default retention for unassigned domains")
                    as i32,
            }],
            domains: BTreeMap::new(),
        };
        for g in rules["groups"].as_array().unwrap() {
            let key = g["key"].as_str().unwrap();
            c.groups.push(Group {
                key: key.into(),
                name: g["label"].as_str().unwrap().into(),
                download: serde_json::from_value(g["download"].clone())
                    .expect("built-in download limits"),
                policy: g["retention"]["hours"].as_i64().unwrap_or(0) as i32,
            });
            for h in g["hosts"].as_array().unwrap() {
                c.assign(h.as_str().unwrap(), key).unwrap();
            }
        }
        c
    }
}
impl Catalog {
    /// Apply each new default once. Future launches must respect user edits,
    /// including moving a built-in domain back to Pending or deleting its group.
    pub(crate) fn upgrade(&mut self) -> Result<bool> {
        if self.version >= 3 {
            return Ok(false);
        }
        let defaults = Self::default();
        if self.version < 2 {
            self.add_dudufit(&defaults)?;
        }
        if let Some(group) = self.groups.iter_mut().find(|g| g.key == "pypy")
            && group.download.is_none()
        {
            group.download = defaults.group("pypy")?.download;
        }
        self.version = 3;
        Ok(true)
    }
    fn add_dudufit(&mut self, defaults: &Self) -> Result<()> {
        let group = defaults.group("dudufit")?;
        let key = if let Some(old) = self
            .groups
            .iter()
            .find(|g| g.key == group.key || g.name.eq_ignore_ascii_case(&group.name))
        {
            old.key.clone()
        } else {
            let at = self
                .groups
                .iter()
                .position(|g| g.key == "wanna")
                .map(|i| i + 1)
                .unwrap_or(self.groups.len());
            self.groups.insert(at, group.clone());
            group.key.clone()
        };
        for d in defaults.domains.values().filter(|d| d.group == group.key) {
            if self
                .domains
                .get(&d.host)
                .is_none_or(|old| old.group == "pending")
            {
                self.assign(&d.host, &key)?;
            }
        }
        Ok(())
    }
    pub fn group(&self, key: &str) -> Result<&Group> {
        self.groups
            .iter()
            .find(|g| g.key == key)
            .context(text::group_missing())
    }
    pub fn assign(&mut self, host: &str, key: &str) -> Result<()> {
        self.group(key)?;
        let host = normalize_host(host)?;
        let d = self.domains.entry(host.clone()).or_insert_with(|| Domain {
            host,
            group: String::new(),
            seen: 0,
            first: 0,
            last: 0,
            policy: None,
        });
        d.group = key.into();
        Ok(())
    }
    pub fn observe(&mut self, host: &str) -> Result<bool> {
        let fresh = !self.domains.contains_key(host);
        if fresh {
            self.assign(host, "pending")?;
        }
        let d = self
            .domains
            .get_mut(host)
            .context(text::host_unassigned())?;
        d.seen += 1;
        d.last = now();
        if d.first == 0 {
            d.first = d.last;
        }
        Ok(fresh)
    }
    pub fn classify(&self, host: &str) -> (&Group, i32) {
        let d = self.domains.get(host);
        let g = d
            .and_then(|d| self.group(&d.group).ok())
            .unwrap_or(&self.groups[0]);
        (g, d.and_then(|d| d.policy).unwrap_or(g.policy))
    }
    pub fn edit(&mut self, change: &GroupChange) -> Result<String> {
        let mut key = change.key.clone();
        match change.action.as_str() {
            "create" | "rename" => {
                let name = folder_name(&change.name)?;
                ensure!(
                    self.groups
                        .iter()
                        .all(|g| g.name.to_lowercase() != name.to_lowercase()
                            || (change.action == "rename" && g.key == key)),
                    text::group_duplicate()
                );
                if change.action == "create" {
                    key = uuid::Uuid::new_v4().simple().to_string();
                    let p = change.policy.unwrap_or(24);
                    validate_policy(p)?;
                    self.groups.push(Group {
                        key: key.clone(),
                        name: name.into(),
                        policy: p,
                        download: None,
                    });
                } else {
                    ensure!(key != "pending", text::group_reserved());
                    self.groups
                        .iter_mut()
                        .find(|g| g.key == key)
                        .context(text::group_missing())?
                        .name = name.into();
                }
            }
            "policy" => {
                let p = change.policy.context(text::group_select_policy())?;
                validate_policy(p)?;
                self.groups
                    .iter_mut()
                    .find(|g| g.key == key)
                    .context(text::group_missing())?
                    .policy = p;
            }
            "download" => {
                if let Some(limits) = change.download {
                    limits.validate()?;
                }
                self.groups
                    .iter_mut()
                    .find(|g| g.key == key)
                    .context(text::group_missing())?
                    .download = change.download;
            }
            "domainPolicy" => {
                if let Some(p) = change.policy {
                    validate_policy(p)?;
                }
                for h in &change.hosts {
                    self.domains
                        .get_mut(h)
                        .context(text::host_missing())?
                        .policy = change.policy;
                }
            }
            "move" => {
                self.group(&key)?;
                ensure!(!change.hosts.is_empty(), text::host_select());
            }
            "delete" => {
                self.group(&key)?;
                ensure!(key != "pending", text::group_protected());
                ensure!(
                    !self.domains.values().any(|d| d.group == key),
                    text::group_not_empty()
                );
                self.groups.retain(|g| g.key != key);
                key = "pending".into();
            }
            _ => bail!(text::group_action()),
        }
        if matches!(change.action.as_str(), "move" | "create") {
            for h in &change.hosts {
                self.assign(h, &key)?;
            }
        }
        Ok(key)
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupChange {
    pub action: String,
    pub key: String,
    pub name: String,
    pub policy: Option<i32>,
    pub download: Option<DownloadLimits>,
    pub hosts: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pypy_default_is_applied_once_and_can_be_reset() -> Result<()> {
        let preset = Some(DownloadLimits {
            jobs: 3,
            threads: 4,
        });
        let fresh = Catalog::default();
        assert_eq!(fresh.group("pypy")?.download, preset);
        assert!(
            fresh
                .groups
                .iter()
                .filter(|g| g.key != "pypy")
                .all(|g| g.download.is_none())
        );
        let mut old = serde_json::to_value(Catalog::default())?;
        old["version"] = 2.into();
        for group in old["groups"].as_array_mut().unwrap() {
            group.as_object_mut().unwrap().remove("download");
        }
        let mut catalog: Catalog = serde_json::from_value(old)?;
        assert!(catalog.upgrade()?);
        assert_eq!(catalog.group("pypy")?.download, preset);
        catalog.edit(&GroupChange {
            action: "download".into(),
            key: "pypy".into(),
            download: None,
            ..Default::default()
        })?;
        let mut reopened: Catalog = serde_json::from_value(serde_json::to_value(catalog)?)?;
        assert!(!reopened.upgrade()?);
        assert!(reopened.groups.iter().all(|g| g.download.is_none()));
        Ok(())
    }

    #[test]
    fn pypy_upgrade_preserves_custom_limits_and_deleted_groups() -> Result<()> {
        let mut catalog = Catalog {
            version: 2,
            ..Catalog::default()
        };
        let custom = Some(DownloadLimits {
            jobs: 1,
            threads: 2,
        });
        catalog.edit(&GroupChange {
            action: "download".into(),
            key: "pypy".into(),
            download: custom,
            ..Default::default()
        })?;
        assert!(catalog.upgrade()?);
        assert_eq!(catalog.group("pypy")?.download, custom);
        catalog.version = 2;
        catalog.groups.retain(|g| g.key != "pypy");
        catalog.domains.retain(|_, d| d.group != "pypy");
        assert!(catalog.upgrade()?);
        assert!(catalog.group("pypy").is_err());
        Ok(())
    }

    #[test]
    fn dudufit_migrates_once_without_resetting_manual_choices() -> Result<()> {
        let host = "api.dudufit.dance";
        let built_in = Catalog::default();
        let (group, policy) = built_in.classify(host);
        assert_eq!((group.folder(), policy), ("DuDuFit".to_owned(), 0));
        let mut old = serde_json::to_value(&built_in)?;
        old.as_object_mut().unwrap().remove("version");
        old["groups"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v["key"] != "dudufit");
        old["domains"].as_object_mut().unwrap().remove(host);
        for key in ["pending", "yt"] {
            let mut catalog: Catalog = serde_json::from_value(old.clone())?;
            catalog.observe(host)?;
            catalog.assign(host, key)?;
            catalog.domains.get_mut(host).unwrap().policy = Some(12);
            assert!(catalog.upgrade()?);
            assert_eq!(catalog.domains[host].seen, 1);
            assert_eq!(catalog.classify(host).1, 12);
            assert_eq!(
                catalog.classify(host).0.key,
                if key == "pending" { "dudufit" } else { key }
            );
            assert_eq!(catalog.groups[3].key, "dudufit");
            catalog.assign(host, "pending")?;
            assert!(!catalog.upgrade()?);
            assert_eq!(catalog.classify(host).0.key, "pending");
        }
        let mut untouched: Catalog = serde_json::from_value(old)?;
        assert!(untouched.upgrade()?);
        assert_eq!(untouched.classify(host).0.key, "dudufit");
        Ok(())
    }
}
