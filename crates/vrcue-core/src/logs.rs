use crate::i18n::text;
use crate::i18n::{self, Event};
use anyhow::{Result, ensure};
use chrono::{DateTime, Local};
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use uuid::Uuid;
const MAX_ROWS: usize = 10_000;
const LOG_SIZE: u64 = 4 * 1024 * 1024;
static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(?:https?|socks5h?)://[^\s"'<>]+"#).unwrap());
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:cookie|set-cookie|authorization|token|password|signature|secret|api[-_]?key|proxy-authorization)\s*[:=]\s*.*").unwrap()
});

pub fn redact(text: &str) -> String {
    let line: String = text
        .chars()
        .take(1024)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = SECRET.replace_all(&line, text::hidden_secret());
    URL.replace_all(&line, text::hidden_link()).into_owned()
}

// Retain the short key for correlation and for legacy event templates.
// Sanitize the title separately so redacting a secret cannot swallow the key.
pub(crate) fn video_label(id: &str, title: &str, host: &str, private: bool) -> String {
    let key = &id[..8];
    let title = title.trim();
    if private || title.is_empty() || title == format!("{host} · {key}") {
        return key.to_owned();
    }
    format!("{} · {key}", redact(title))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub ts: i64,
    pub level: String,
    pub area: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    event: Option<Event>,
}
pub enum LogMessage {
    Text(String),
    Event(Event),
}
impl From<Event> for LogMessage {
    fn from(value: Event) -> Self {
        Self::Event(value)
    }
}
impl From<String> for LogMessage {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<&str> for LogMessage {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}
impl Entry {
    fn maintenance_warning(&self) -> bool {
        self.area == "resolver"
            && self.level == "WARN"
            && self.event.as_ref().is_some_and(|e| {
                matches!(
                    e.key(),
                    "auto_review" | "auto_package" | "auto_proxy" | "auto_invalid" | "auto_retry"
                )
            })
    }
    fn maintenance_resolved(&self) -> bool {
        self.area == "resolver"
            && self.level == "INFO"
            && self.event.as_ref().is_some_and(|e| {
                matches!(
                    e.key(),
                    "auto_reconnected"
                        | "auto_recovered"
                        | "auto_connected"
                        | "auto_upgraded"
                        | "bridge_enabled"
                        | "bridge_disabled"
                        | "update_adopted"
                        | "update_same"
                )
            })
    }

    fn localize(&mut self, language: &str) {
        if let Some(message) = self.event.as_ref().and_then(|event| event.render(language)) {
            self.message = redact(&message);
        }
    }

    fn area_label(&self, language: &str) -> &str {
        let label = i18n::area_name(i18n::area_id(&self.area), language);
        if label.is_empty() { &self.area } else { label }
    }

    fn visible(&self, language: &str) -> Self {
        Self {
            area: self.area_label(language).into(),
            message: self.message.clone(),
            event: None,
            id: self.id.clone(),
            ts: self.ts,
            level: self.level.clone(),
        }
    }
    pub fn format(&self) -> String {
        let date = DateTime::from_timestamp_millis(self.ts)
            .unwrap_or_default()
            .with_timezone(&Local);
        format!(
            "{}  {:<5}  [{}]  {}",
            date.format("%Y-%m-%d %H:%M:%S%.3f"),
            self.level,
            self.area,
            self.message
        )
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    pub q: String,
    pub level: String,
    pub area: String,
    pub ids: HashSet<String>,
    pub before: i64,
    pub since: i64,
    pub offset: usize,
}
#[derive(Serialize, Deserialize)]
pub struct Page {
    pub rows: Vec<Entry>,
    pub total: usize,
    pub retained: usize,
    pub failures: u64,
}
#[derive(Serialize, Deserialize)]
pub struct Export {
    pub path: PathBuf,
    pub count: usize,
}
#[derive(Serialize, Deserialize)]
pub struct Selection {
    pub text: String,
    pub count: usize,
}
fn is_alert(level: &str) -> bool {
    matches!(level, "ERROR" | "WARN")
}

#[derive(Default)]
struct Journal {
    language: &'static str,
    rows: VecDeque<Entry>,
    failures: u64,
    last_alert: String,
    sequence: u32,
    day: String,
}
pub struct Logs {
    folder: PathBuf,
    book: Mutex<Journal>,
}

impl Logs {
    // Upgrade the in-memory view only. Never rewrite old journal files, and
    // never attribute an ambiguous short ID to one of several possible videos.
    pub(crate) fn restore_titles<'a>(&self, media: impl Iterator<Item = &'a crate::model::Media>) {
        let mut names = HashMap::new();
        for m in media {
            let key = &m.id[..8];
            names
                .entry(key)
                .and_modify(|name| *name = None)
                .or_insert_with(|| (!m.private).then(|| m.log_label()));
        }
        let mut book = self.book.lock();
        for row in &mut book.rows {
            if let Some(key) = row.event.as_mut().and_then(Event::legacy_video_id)
                && let Some(Some(label)) = names.get(key.as_str())
            {
                key.clone_from(label);
            }
        }
        book.language = "";
    }

    pub fn open(folder: &Path, days: u32) -> Result<Self> {
        let mut book = Journal::default();
        for path in Self::prune(folder, days)?.into_iter().rev() {
            if book.rows.len() >= MAX_ROWS {
                break;
            }
            if let Some((date, seq)) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.rsplit_once('_'))
                && book.day.is_empty()
            {
                book.day = date.to_owned();
                book.sequence = seq.parse().unwrap_or_default();
            }
            if let Ok(f) = File::open(&path) {
                let mut entries: Vec<Entry> = BufReader::new(f)
                    .lines()
                    .map_while(Result::ok)
                    .filter_map(|line| serde_json::from_str::<Entry>(&line).ok())
                    .collect();
                for mut row in entries.drain(..).rev().take(MAX_ROWS - book.rows.len()) {
                    row.message = redact(&row.message);
                    if is_alert(&row.level) && book.last_alert.is_empty() {
                        book.last_alert.clone_from(&row.id);
                    }
                    book.rows.push_back(row);
                }
            }
        }
        Ok(Self {
            folder: folder.into(),
            book: Mutex::new(book),
        })
    }

    pub fn prune(folder: &Path, days: u32) -> Result<Vec<PathBuf>> {
        let pattern = Regex::new(r"^vrcue-\d{4}-\d\d-\d\d_\d{4,}\.log$")?;
        let threshold = std::time::Duration::from_secs(u64::from(days.max(1)) * 86400);
        let mut kept = Vec::new();
        for item in fs::read_dir(folder)?.flatten() {
            if !pattern.is_match(&item.file_name().to_string_lossy()) {
                continue;
            }
            if !item.file_type()?.is_file() {
                continue;
            }
            if item
                .metadata()?
                .modified()?
                .elapsed()
                .is_ok_and(|age| age > threshold)
            {
                let _ = fs::remove_file(item.path());
            } else {
                kept.push(item.path())
            }
        }
        kept.sort();
        Ok(kept)
    }

    pub fn push(&self, level: &str, area: &str, msg: impl Into<LogMessage>) {
        let now = Local::now();
        let date = now.format("vrcue-%Y-%m-%d").to_string();
        let language = i18n::active();
        let (message, event) = match msg.into() {
            LogMessage::Text(raw) => (redact(&raw), None),
            LogMessage::Event(data) => (
                redact(&data.render(language).unwrap_or_default()),
                Some(data),
            ),
        };
        let entry = Entry {
            id: Uuid::new_v4().simple().to_string(),
            ts: now.timestamp_millis(),
            level: level.into(),
            area: area.into(),
            message,
            event,
        };
        let mut b = self.book.lock();
        if b.language != language {
            b.language = "";
        }
        if date != b.day {
            b.day = date;
            b.sequence = 0
        }
        let result = (|| -> Result<()> {
            let path = loop {
                let p = self.folder.join(format!("{}_{:04}.log", b.day, b.sequence));
                if !p.metadata().is_ok_and(|m| m.len() >= LOG_SIZE) {
                    break p;
                }
                b.sequence += 1;
            };
            let mut f = OpenOptions::new().create(true).append(true).open(path)?;
            let mut line = serde_json::to_vec(&entry)?;
            line.push(b'\n');
            f.write_all(&line)?;
            Ok(())
        })();
        if result.is_err() {
            b.failures += 1
        }
        if is_alert(level)
            || (!b.last_alert.is_empty()
                && (entry.maintenance_resolved()
                    || entry.event.as_ref().is_some_and(|e| e.key() == "complete")))
        {
            b.last_alert.clone_from(&entry.id);
        }
        b.rows.push_front(entry);
        b.rows.truncate(MAX_ROWS);
    }
    // Snapshot polling only needs a cursor. Details use the same redacted, localized
    // log page as the viewer, and are requested only when the cursor changes.
    pub fn alert_stamp(&self) -> String {
        self.book.lock().last_alert.clone()
    }
    pub fn info(&self, area: &str, msg: impl Into<LogMessage>) {
        self.push("INFO", area, msg)
    }
    pub fn warn(&self, area: &str, msg: impl Into<LogMessage>) {
        self.push("WARN", area, msg)
    }
    pub fn error(&self, area: &str, msg: impl Into<LogMessage>) {
        self.push("ERROR", area, msg)
    }

    fn page_inner(&self, f: &Filter, full: bool) -> Page {
        let q = f.q.to_lowercase();
        let lang = i18n::active();
        let mut b = self.book.lock();
        // Keep one localized message per row. Search and live refresh can then
        // scan borrowed text without reformatting or cloning all 10,000 rows.
        if b.language != lang {
            for row in &mut b.rows {
                row.localize(lang);
            }
            b.language = lang;
        }
        let mut total = 0;
        let mut rows = Vec::new();
        let mut recovered = false;
        let mut completed = HashSet::new();
        for r in &b.rows {
            // Newest first. Only the live alert view hides resolved issues.
            if f.level == "ALERT" {
                recovered |= r.maintenance_resolved();
                if recovered && r.maintenance_warning() {
                    continue;
                }
                if let Some(video) = r.event.as_ref().and_then(Event::range_video) {
                    if r.area == "cache" && r.level == "INFO" {
                        completed.insert(video);
                    } else if r.area == "download"
                        && r.level == "WARN"
                        && completed.contains(&video)
                    {
                        continue;
                    }
                }
            }
            let matches_level = match f.level.as_str() {
                "" => true,
                "ALERT" => is_alert(&r.level),
                level => level == r.level,
            };
            if !matches_level
                || (!f.area.is_empty() && i18n::area_id(&f.area) != i18n::area_id(&r.area))
                || (f.before > 0 && r.ts > f.before)
                || r.ts < f.since
                || (!f.ids.is_empty() && !f.ids.contains(&r.id))
            {
                continue;
            }
            if !q.is_empty()
                && !r.message.to_lowercase().contains(&q)
                && !r.area_label(lang).to_lowercase().contains(&q)
            {
                continue;
            }
            if full || (total >= f.offset && rows.len() < 100) {
                rows.push(r.visible(lang));
            }
            total += 1;
        }
        Page {
            rows,
            total,
            retained: b.rows.len(),
            failures: b.failures,
        }
    }
    pub fn page(&self, f: &Filter) -> Page {
        self.page_inner(f, false)
    }
    pub fn selection(&self, f: &Filter, json: bool) -> Result<Selection> {
        let page = self.page_inner(f, true);
        ensure!(page.total > 0, text::log_no_match());
        let mut body = String::new();
        for row in page.rows {
            if json {
                body.push_str(&serde_json::to_string(&row)?)
            } else {
                body.push_str(&row.format())
            }
            body.push_str("\r\n");
        }
        Ok(Selection {
            text: body,
            count: page.total,
        })
    }
    pub fn export(&self, dir: &Path, f: &Filter, json: bool) -> Result<Export> {
        let Selection { text: body, count } = self.selection(f, json)?;
        let name = format!(
            "VRCue-{}-{}.{}",
            Local::now().format("%Y%m%d-%H%M%S"),
            &Uuid::new_v4().simple().to_string()[..6],
            if json { "jsonl" } else { "txt" }
        );
        let path = dir.join(name);
        let mut output = File::create_new(&path)?;
        if !json {
            output.write_all(b"\xef\xbb\xbf")?
        }
        output.write_all(body.as_bytes())?;
        output.flush()?;
        Ok(Export { path, count })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_and_searchable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let logs = Logs::open(dir.path(), 7)?;
        logs.info(
            "下载",
            "example.org  https://user:pass@site.test/abcd?v=private",
        );
        logs.warn("代理", "abc\nCookie: secret456");
        logs.error("缓存", "空间不足");
        let reopened = Logs::open(dir.path(), 7)?;
        let f = Filter {
            level: "WARN".into(),
            ..Default::default()
        };
        assert_eq!(reopened.page(&f).total, 1);
        let s = fs::read_to_string(reopened.export(dir.path(), &Filter::default(), true)?.path)?;
        assert!(
            !s.contains("secret456")
                && !s.contains("abcd")
                && !s.contains("private")
                && !s.contains("user:pass")
        );
        assert_eq!(s.lines().count(), 3);
        assert!(
            reopened
                .selection(
                    &Filter {
                        q: "EXAMPLE".into(),
                        ..Default::default()
                    },
                    false
                )?
                .text
                .contains(i18n::area_name("download", i18n::active()))
        );
        Ok(())
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;
    #[test]
    fn search_selection_and_export_share_the_same_records() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let log = Logs::open(dir.path(), 7)?;
        for n in 0..105 {
            log.info("播放", format!("回传 {n}"))
        }
        log.warn("下载", "其他模块");
        let mut filter = Filter {
            area: "播放".into(),
            ..Default::default()
        };
        let page = log.page(&filter);
        assert_eq!(page.total, 105);
        assert_eq!(page.rows.len(), 100);
        filter.ids.insert(page.rows[0].id.clone());
        filter.offset = 100;
        let text = log.selection(&filter, false)?;
        assert_eq!(text.count, 1);
        assert!(text.text.contains("回传 104"));
        let export = log.export(dir.path(), &filter, true)?;
        assert_eq!(export.count, 1);
        let entry: Entry = serde_json::from_slice(&fs::read(export.path)?)?;
        assert_eq!(entry.id, page.rows[0].id);
        Ok(())
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;
    #[test]
    fn old_titles_require_a_unique_public_match_and_survive_language_changes() -> Result<()> {
        use crate::model::{Media, Source};
        let dir = tempfile::tempdir()?;
        let logs = Logs::open(dir.path(), 7)?;
        let src = Source::parse("http://api.pypy.dance/video?id=12", "Room song")?;
        let key = &src.id[..8];
        let mut item = Media::new(&src, 1, String::new(), String::new(), true);
        logs.info("download", i18n::event::preload(&src.host, key));
        logs.info("playback", i18n::event::proxy_full(key, 0));
        logs.info("download", key);
        let query = Filter {
            q: "Room song".into(),
            ..Default::default()
        };
        let mut other = item.clone();
        other.id.push('0');
        logs.restore_titles([&item, &other].into_iter());
        assert_eq!(logs.page(&query).total, 0);
        item.private = true;
        logs.restore_titles([&item].into_iter());
        assert_eq!(logs.page(&query).total, 0);
        item.private = false;
        logs.restore_titles([&item].into_iter());
        assert_eq!(logs.selection(&query, false)?.count, 2);
        let mut playback = logs.book.lock().rows[1].clone();
        for lang in ["zh-CN", "en"] {
            playback.localize(lang);
            assert!(playback.message.contains(&format!("Room song · {key}")));
        }
        assert_eq!(Logs::open(dir.path(), 7)?.page(&query).total, 0);
        Ok(())
    }

    #[test]
    fn completion_clears_only_earlier_retries_for_the_same_video() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let log = Logs::open(dir.path(), 7)?;
        let alert = Filter {
            level: "ALERT".into(),
            ..Default::default()
        };
        let retry = |id: &str| i18n::event::range_incomplete("Song", "a.test", id, 3, 7, 1);
        log.warn("download", retry("aaaabbbb"));
        log.warn("download", retry("ccccdddd"));
        log.error("download", "aaaabbbb · failure");
        let stamp = log.alert_stamp();
        log.info(
            "cache",
            i18n::event::complete("Song · aaaabbbb", "a.test", 123),
        );
        assert_ne!(stamp, log.alert_stamp());
        let page = log.page(&alert);
        assert_eq!(page.total, 2);
        assert!(page.rows[1].message.contains("ccccdddd"));
        log.warn("download", retry("aaaabbbb"));
        log.info("cache", i18n::event::complete("ccccdddd", "a.test", 123));
        let reopened = Logs::open(dir.path(), 7)?;
        let page = reopened.page(&alert);
        assert_eq!(page.total, 2);
        assert!(page.rows[0].message.contains("aaaabbbb"));
        assert_eq!(page.rows[1].level, "ERROR");
        assert_eq!(
            reopened
                .page(&Filter {
                    level: "WARN".into(),
                    ..Default::default()
                })
                .total,
            3
        );
        Ok(())
    }
    #[test]
    fn private_and_sensitive_titles_do_not_enter_the_journal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let log = Logs::open(dir.path(), 7)?;
        for (title, private) in [
            ("Login only", true),
            ("Demo https://host.test/signed?q=hide", false),
            ("Clip\ntoken=hide", false),
            ("host.test · 12345678", false),
        ] {
            let label = video_label("123456789", title, "host.test", private);
            log.info("download", i18n::event::connecting(label, "host.test"));
        }
        let raw = fs::read_to_string(fs::read_dir(dir.path())?.next().unwrap()?.path())?;
        assert!(!raw.contains("Login only") && !raw.contains("hide"));
        for row in Logs::open(dir.path(), 7)?.page(&Filter::default()).rows {
            assert_eq!(row.message.matches("12345678").count(), 1);
        }
        Ok(())
    }
    #[test]
    fn reconnect_clears_the_maintenance_alert_but_preserves_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let logs = Logs::open(dir.path(), 7)?;
        logs.warn("resolver", i18n::event::auto_review());
        logs.warn("download", "video warning");
        let before = logs.alert_stamp();
        let filter = Filter {
            level: "ALERT".into(),
            ..Default::default()
        };
        assert_eq!(logs.page(&filter).total, 2);
        logs.info("resolver", i18n::event::bridge_enabled());
        assert_ne!(logs.alert_stamp(), before);
        assert_eq!(logs.page(&filter).total, 1);
        drop(logs);
        let reopened = Logs::open(dir.path(), 7)?;
        assert_eq!(reopened.page(&filter).total, 1);
        assert_eq!(
            reopened
                .page(&Filter {
                    level: "WARN".into(),
                    ..Default::default()
                })
                .total,
            2
        );
        reopened.warn("resolver", i18n::event::auto_invalid());
        assert_eq!(reopened.page(&filter).total, 2);
        Ok(())
    }

    #[test]
    fn last_alert_survives_reload_and_ignores_routine_updates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let logs = Logs::open(dir.path(), 7)?;
        assert!(logs.alert_stamp().is_empty());
        logs.error("download", "Cookie: signed-raw-value");
        let first = logs.alert_stamp();
        assert!(!first.is_empty());
        logs.error("download", "Cookie: signed-raw-value");
        let latest = logs.alert_stamp();
        assert_ne!(first, latest);
        logs.info("download", "connecting");
        assert_eq!(logs.alert_stamp(), latest);
        logs.warn("system", "warning");
        let warning = logs.alert_stamp();
        assert_ne!(warning, latest);
        logs.info("system", "running");
        drop(logs);
        let reopened = Logs::open(dir.path(), 7)?;
        assert_eq!(reopened.alert_stamp(), warning);
        let alerts = reopened.page(&Filter {
            level: "ALERT".into(),
            ..Filter::default()
        });
        assert_eq!(alerts.total, 3);
        assert_eq!(alerts.rows[0].id, warning);
        assert_eq!(alerts.rows[1].id, latest);
        let page = reopened.page(&Filter {
            level: "ERROR".into(),
            ..Filter::default()
        });
        assert_eq!(page.total, 2);
        assert_eq!(page.rows[0].id, latest);
        assert!(!page.rows[0].message.contains("signed-raw-value"));
        Ok(())
    }

    #[test]
    fn log_templates_survive_reload_and_legacy_rows_are_preserved() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let logs = Logs::open(dir.path(), 7)?;
        logs.info("system", i18n::event::settings(2, 8));
        logs.warn(
            "download",
            i18n::event::watch_entry("Cookie: signed-raw-value"),
        );
        drop(logs);
        let reopened = Logs::open(dir.path(), 7)?;
        let book = reopened.book.lock();
        let mut entry = book.rows[1].clone();
        entry.localize("en");
        assert_eq!(entry.visible("en").area, "System");
        assert!(entry.visible("en").message.contains("Download slots 2"));
        entry.localize("zh-CN");
        assert_eq!(entry.visible("zh-CN").area, "系统");
        assert!(entry.visible("zh-CN").message.contains("同时 2 个视频"));
        assert!(!serde_json::to_string(&book.rows[0])?.contains("signed-raw-value"));
        let legacy: Entry = serde_json::from_str(
            r#"{"id":"old","ts":1,"level":"INFO","area":"下载","message":"legacy file"}"#,
        )?;
        assert_eq!(legacy.visible("en").area, "Download");
        assert_eq!(legacy.visible("en").message, "legacy file");
        Ok(())
    }
}
