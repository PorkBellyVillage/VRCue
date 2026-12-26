//! Read new playback markers only. Never copy player names, chat or signed URLs to application logs.
use crate::i18n::event;
use crate::{Core, model::Source, sources::queue};
use std::collections::HashMap;
use std::fs::{File, read_dir};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const MAX_LINE: u64 = MAX_BATCH;
const MAX_BATCH: u64 = 2 * 1024 * 1024;

fn latest(dir: &Path) -> Option<PathBuf> {
    read_dir(dir)
        .ok()?
        .flatten()
        .filter(|v| {
            let name = v.file_name();
            let n = name.to_string_lossy();
            n.starts_with("output_log") && n.ends_with(".txt")
        })
        .max_by_key(|e| e.file_name())
        .map(|e| e.path())
}
fn payload(line: &str) -> &str {
    let line = line.trim();
    if line.starts_with('[') || line.starts_with("<color=") {
        return line;
    }
    // An ordinary message quoting a marker is not a player event.
    let Some((prefix, body)) = line.split_once(" - ") else {
        return "";
    };
    if matches!(
        prefix.split_whitespace().next_back(),
        Some("Debug" | "Log" | "Info")
    ) {
        body.trim_start()
    } else {
        ""
    }
}
fn original(line: &str) -> Option<&str> {
    let url = payload(line).strip_prefix("[Video Playback] Attempting to resolve URL")?;
    let raw = url
        .trim()
        .trim_start_matches(['\'', '"'])
        .split(['\'', '"', ' ', '\r', '\n'])
        .next()?;
    (raw.starts_with("https://") || raw.starts_with("http://")).then_some(raw)
}

#[derive(Default)]
struct Tail {
    file: PathBuf,
    offset: u64,
    started: bool,
    skipping: bool,
    // Track whether an ID-only dance entry has acquired its room title.
    snapshots: HashMap<String, HashMap<String, bool>>,
}
#[derive(Default)]
struct Batch {
    playback: Vec<String>,
    queue: Vec<Source>,
}
#[cfg(test)]
impl Batch {
    fn is_empty(&self) -> bool {
        self.playback.is_empty() && self.queue.is_empty()
    }
}
impl Tail {
    fn batch(&mut self, dir: &Path, preload: bool) -> std::io::Result<Batch> {
        let Some(file) = latest(dir) else {
            self.started = true;
            return Ok(Batch::default());
        };
        let mut reader = BufReader::new(File::open(&file)?);
        let len = reader.get_ref().metadata()?.len();
        if self.file != file || len < self.offset {
            self.offset = if self.started { 0 } else { len };
            self.started = true;
            self.skipping = false;
            self.file = file;
            self.snapshots.clear();
        }
        if !preload {
            self.snapshots.clear();
        }
        if len == self.offset {
            return Ok(Batch::default());
        }
        reader.seek(SeekFrom::Start(self.offset))?;
        let start = self.offset;
        let mut result = Batch::default();
        let mut buf = Vec::new();
        let mut seen = HashMap::<String, usize>::new();
        for _ in 0..2000 {
            if self.offset - start >= MAX_BATCH {
                break;
            }
            buf.clear();
            let n = reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut buf)? as u64;
            if n == 0 {
                break;
            }
            if buf.last() != Some(&b'\n') {
                if n < MAX_LINE {
                    break;
                } // Partial line, resume at the previous newline.
                self.offset += n;
                self.skipping = true;
                continue;
            }
            self.offset += n;
            if self.skipping {
                self.skipping = false;
                continue;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Some(url) = original(&line) {
                result.playback.push(url.to_owned());
            } else if preload && let Some((tag, entries)) = queue::parse(payload(&line)) {
                if self.snapshots.len() >= 64 && !self.snapshots.contains_key(&tag) {
                    self.snapshots.clear();
                }
                let previous = self.snapshots.entry(tag).or_default();
                let mut current = HashMap::new();
                for src in entries {
                    let named = src.named_dance();
                    let known = current
                        .entry(src.id.clone())
                        .or_insert_with(|| previous.get(&src.id).copied().unwrap_or_default());
                    let improved = named && !*known;
                    *known |= named;
                    if let Some(&index) = seen.get(&src.id) {
                        if improved && !result.queue[index].named_dance() {
                            result.queue[index].title = src.title;
                        }
                    } else if improved || !previous.contains_key(&src.id) {
                        seen.insert(src.id.clone(), result.queue.len());
                        result.queue.push(src);
                    }
                }
                *previous = current;
            }
        }
        Ok(result)
    }
}
pub async fn observe(core: Arc<Core>) {
    let Some(home) = std::env::var_os("USERPROFILE") else {
        return;
    };
    let dir = PathBuf::from(home).join("AppData/LocalLow/VRChat/VRChat");
    let mut tail = Tail::default();
    let mut enabled = false;
    let mut error = false;
    loop {
        let (watch, preload) = {
            let s = core.store.lock();
            (s.prefs.watch, s.prefs.preload)
        };
        if watch != enabled {
            core.logs.info(
                "sources",
                if watch {
                    event::watching()
                } else {
                    event::watch_off()
                },
            );
            enabled = watch;

            core.observed
                .store(false, std::sync::atomic::Ordering::Release);
        }
        if enabled || preload {
            match tail.batch(&dir, preload) {
                Ok(lines) => {
                    error = false;
                    if let Err(e) = core.enqueue_public(lines.queue).await {
                        core.logs.warn("sources", event::watch_entry(e));
                    }
                    for url in lines.playback.iter().filter(|_| watch) {
                        if let Err(e) = core.observe_url(url) {
                            core.logs.warn("sources", event::watch_entry(e))
                        }
                    }
                }
                Err(_) if !error => {
                    core.logs.warn("sources", event::watch_failed());
                    error = true;
                }
                _ => {}
            }
        } else {
            tail = Tail::default();
        }
        tokio::select! {_=core.shutdown.cancelled()=>return,_=tokio::time::sleep(Duration::from_millis(if preload { 450 } else { 2000 }))=>{}}
    }
}
impl Core {
    pub fn observe_url(self: &Arc<Self>, url: &str) -> anyhow::Result<()> {
        let source = Source::parse(url, "")?;
        if matches!(
            source.host.as_str(),
            "localhost" | "127.0.0.1" | "localhost.youtube.com"
        ) {
            return Ok(());
        }
        self.observed
            .store(true, std::sync::atomic::Ordering::Release);
        // A playback marker alone does not establish a queue or a local handoff.
        let (first, record) = {
            let mut s = self.store.lock();
            (
                s.observe(&source.host)?,
                s.catalog.classify(&source.host).1 < 0,
            )
        };
        self.logs.info(
            "sources",
            if first {
                event::discovered(&source.host)
            } else {
                event::observed(&source.host)
            },
        );
        if !record {
            let mut recent = self.recent.lock();
            if recent.len() >= 256 {
                recent.clear();
            }
            recent.insert(source.host, url.to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::io::Write;
    #[test]
    fn no_history_or_non_media() {
        assert_eq!(original("Someone said http://example.test/a.mp4"), None);
        assert_eq!(
            original("Comment [Video Playback] Attempting to resolve URL 'http://example.test'"),
            None
        );
        assert_eq!(
            original("[Video Playback] URL 'x' resolved to 'http://example.test'"),
            None
        );
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("output_log_001.txt");
        std::fs::write(
            &log,
            "[Video Playback] Attempting to resolve URL 'http://example.test/old'\n",
        )
        .unwrap();
        let mut tail = Tail::default();
        assert!(tail.batch(dir.path(), true).unwrap().is_empty());
        let mut f = std::fs::OpenOptions::new().append(true).open(log).unwrap();
        writeln!(f,"2026.01.01 00:11:22 Debug      -  [Video Playback] Attempting to resolve URL 'http://api.pypy.dance/video?id=1'").unwrap();
        assert_eq!(
            tail.batch(dir.path(), true).unwrap().playback[0],
            "http://api.pypy.dance/video?id=1"
        );
        assert!(tail.batch(dir.path(), true).unwrap().is_empty());
    }
    #[test]
    fn dance_titles_can_arrive_after_the_ids() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut tail = Tail::default();
        tail.batch(dir.path(), true)?;
        let mut f = File::create(dir.path().join("output_log_001.txt"))?;
        let ids = r#"[PyPyDanceQueue] [{"songNum":1},{"songNum":2}]"#;
        let first = r#"[PyPyDanceQueue] [{"songNum":1,"videoName":"One"},{"songNum":2}]"#;
        let both =
            r#"[PyPyDanceQueue] [{"songNum":1,"videoName":"One"},{"songNum":2,"videoName":"Two"}]"#;
        writeln!(f, "{ids}\n{first}")?;
        let batch = tail.batch(dir.path(), true)?;
        assert_eq!(batch.queue.len(), 2);
        assert_eq!(batch.queue[0].title, "One");
        writeln!(f, "{both}")?;
        let batch = tail.batch(dir.path(), true)?;
        assert_eq!(batch.queue.len(), 1);
        assert_eq!(batch.queue[0].title, "Two");
        writeln!(f, "{ids}\n{both}")?;
        assert!(tail.batch(dir.path(), true)?.is_empty());
        Ok(())
    }

    #[test]
    fn handles_split_lines_rotation_and_repeated_queues() {
        let dir = tempfile::tempdir().unwrap();
        let mut tail = Tail::default();
        assert!(tail.batch(dir.path(), true).unwrap().is_empty());
        let log = dir.path().join("output_log_002.txt");
        let mut f = File::create(log).unwrap();
        let queue = r#"[PyPyDanceQueue] [{"songNum":2,"videoName":"Song"},{"songNum":3}]"#;
        write!(f, "{queue}").unwrap();
        assert!(tail.batch(dir.path(), true).unwrap().is_empty());
        writeln!(f).unwrap();
        assert_eq!(tail.batch(dir.path(), true).unwrap().queue.len(), 2);
        writeln!(f, "{queue}").unwrap();
        assert!(tail.batch(dir.path(), true).unwrap().is_empty());
        writeln!(f, r#"[VideoQueue] ["https://a.org/1.mp4"]"#).unwrap();
        writeln!(f, r#"[VideoQueue] ["https://a.org/2.mp4"]"#).unwrap();
        assert_eq!(tail.batch(dir.path(), true).unwrap().queue.len(), 2);
        std::fs::write(dir.path().join("output_log_003.txt"), format!("{queue}\n")).unwrap();
        assert_eq!(tail.batch(dir.path(), true).unwrap().queue.len(), 2);
    }

    #[test]
    fn dance_operations_enter_once_before_playback_and_keep_old_cache_keys() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut tail = Tail::default();
        assert!(tail.batch(dir.path(), true)?.is_empty());
        let mut f = File::create(dir.path().join("output_log_001.txt"))?;
        for id in [5663, 2145, 8956, 2949] {
            writeln!(
                f,
                "2026.01.01 00:11:22 Debug      -  <color=#3EFF00>[VideoQueueManager] [21:24:43] : AddVideoQueueItem: danceId = {id}, player = ignored</color>"
            )?;
        }
        let wanna = tail.batch(dir.path(), true)?;
        assert_eq!(wanna.queue.len(), 4);
        assert!(wanna.playback.is_empty());
        assert_eq!(
            wanna.queue[0].id,
            Source::parse("http://api.udon.dance/Api/Songs/play?node=nya&id=5663", "")?.id
        );
        writeln!(
            f,
            "<color=#3EFF00>[21:27:40] : [VideoQueueHandler.AddVideoQueueItem] dance ID = 2414, player = ignored</color>"
        )?;
        writeln!(
            f,
            "[21:27:40] : [VideoQueueHandler.InstantiateNewQueueItemFromDanceId] instantiate new queue item from dance id 2414, title = 'ignored'"
        )?;
        let list = "[VideoImageHandler] DownloadImageForDanceIds called with danceIds: -1, 2414, 2409, 2410, 2412";
        writeln!(f, "{list}")?;
        let dudu = tail.batch(dir.path(), true)?;
        assert_eq!(dudu.queue.len(), 4);
        assert!(dudu.playback.is_empty());
        let raw = "https://api.dudufit.dance/api/v1/videos/2414?cdn=jpn";
        assert_eq!(dudu.queue[0].id, crate::model::hash(raw));
        assert_eq!(dudu.queue[0].id, Source::parse(raw, "")?.id);
        for variant in ["&token=x", "&quality=high", "&cdn=xyz"] {
            assert_ne!(
                dudu.queue[0].id,
                Source::parse(&format!("{raw}{variant}"), "")?.id
            );
        }
        writeln!(f, "{list}")?;
        writeln!(f, "[Chat] {list}")?;
        writeln!(f, "[VideoQueueManager] AddVideoQueueItem: danceId = -1")?;
        writeln!(
            f,
            "[VideoQueueManager] AddVideoQueueItem: danceId = 24?url=http://localhost"
        )?;
        writeln!(f, "[VideoListManager] CanAddVideoQueueItem: True")?;
        writeln!(
            f,
            "[String Download] Attempting to load String from URL 'https://api.dudufit.dance/api/v1/videos'"
        )?;
        assert!(tail.batch(dir.path(), true)?.is_empty());
        writeln!(f, "{list}")?;
        assert!(tail.batch(dir.path(), false)?.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "optional read-only replay of a local VRChat log"]
    fn replay_public_queues() -> anyhow::Result<()> {
        let file = std::env::var("VRCUE_QUEUE_FIXTURE")?;
        let mut pending = HashSet::new();
        let mut counts = std::collections::BTreeMap::new();
        let mut first_play = HashSet::new();
        for line in BufReader::new(File::open(file)?).lines() {
            let line = line?;
            if let Some((_, entries)) = queue::parse(payload(&line)) {
                for src in entries {
                    if pending.insert(src.id) {
                        counts.entry(src.host).or_insert((0, 0)).0 += 1;
                    }
                }
            } else if let Some(raw) = original(&line)
                && let Ok(src) = Source::parse(raw, "")
                && first_play.insert(src.id.clone())
                && pending.contains(&src.id)
            {
                counts.entry(src.host).or_insert((0, 0)).1 += 1;
            }
        }
        for (host, (added, hit)) in counts {
            println!("{host} queued={added} first_play_matches={hit}");
        }
        Ok(())
    }
}
