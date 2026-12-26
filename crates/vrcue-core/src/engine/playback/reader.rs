//! A lease protects a cache entry from removal or relocation during playback.
//! Reader cancellation automatically releases the lease when the body drops.
use super::Core;
use crate::i18n::{event, text};
use crate::model::{BLOCK, PlaybackVersion, Status};
use anyhow::{Context, Result, bail, ensure};
use axum::body::Body;
use std::{
    io::SeekFrom,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};
use uuid::Uuid;

pub(super) enum ReadTarget {
    Document {
        mime: String,
        body: String,
    },
    Media {
        offset: u64,
        size: u64,
        mime: String,
        hit: bool,
        part: bool,
    },
}
pub(super) struct Lease {
    reader: Uuid,
    core: Arc<Core>,
    version: Arc<PlaybackVersion>,
    id: String,
    kind: String,
    access: Option<Arc<vrcue_bridge::protocol::Access>>,
}
pub(super) struct Reader {
    file: File,
    start: u64,
    cursor: u64,
    stop: Option<u64>,
    size: u64,
    buf: Vec<u8>,
    first: usize,
}

impl Lease {
    pub(super) fn new(
        core: Arc<Core>,
        id: String,
        kind: String,
        access: Option<Arc<vrcue_bridge::protocol::Access>>,
    ) -> Result<Self> {
        let version = {
            let mut s = core.store.lock();
            let m = s.get(&id)?;
            ensure!(
                !m.private || (access.is_none() && s.private_access(&kind)),
                text::private_denied()
            );
            // AVPro may issue immediate GET/HEAD retries for the same URL.
            // A failed YouTube stream needs a new extraction via the bridge.
            ensure!(
                !(m.youtube && m.status == Status::Failed && kind == "vrchat"),
                text::video_unavailable()
            );
            if matches!(m.status, Status::Paused | Status::Failed) {
                s.update(&id, |m| {
                    m.status = Status::Queued;
                    m.error.clear()
                })?;
            }
            let version = s.get(&id)?.playback.clone();
            *s.leases.entry(id.clone()).or_default() += 1;
            version
        };
        core.wake.notify_one();
        Ok(Self {
            reader: Uuid::new_v4(),
            core,
            version,
            id,
            kind,
            access,
        })
    }
    fn schedule(&self, byte: u64, stop: u64) {
        let mut s = self.core.store.lock();
        if !s.media.get(&self.id).is_some_and(|m| {
            m.status == Status::Downloading && !m.validator.is_empty() && m.playlist.is_none()
        }) {
            return;
        }
        s.reads
            .entry(self.id.clone())
            .or_default()
            .insert(self.reader, byte / BLOCK..stop.div_ceil(BLOCK));
        drop(s);
        self.core.read_changed.send_replace(());
    }
    pub(super) fn etag(&self) -> String {
        self.version.etag()
    }

    pub(super) async fn ready(&mut self, name: &str) -> Result<ReadTarget> {
        let mut changed = self.core.changed.subscribe();
        loop {
            {
                let mut s = self.core.store.lock();
                let m = s.get(&self.id)?;
                ensure!(
                    !m.private || (self.access.is_none() && s.private_access(&self.kind)),
                    text::access_revoked()
                );
                match m.status {
                    Status::Complete | Status::Downloading => {
                        ensure!(
                            self.access.as_ref().is_none_or(|a| m.permitted(a)),
                            text::public_only()
                        );
                        let hit = m.status == Status::Complete;
                        self.version = m.playback.clone();
                        let Some(index) = &m.playlist else {
                            ensure!(
                                vrcue_bridge::protocol::media_file(name),
                                text::playback_path()
                            );
                            return Ok(ReadTarget::Media {
                                offset: 0,
                                size: m.size,
                                mime: m.mime.clone(),
                                hit,
                                part: false,
                            });
                        };
                        if let Some(doc) = index.docs.get(name) {
                            return Ok(ReadTarget::Document {
                                mime: index.kind().1.into(),
                                body: doc.clone(),
                            });
                        }
                        let n = index.part_number(name).context(text::playback_path())?;
                        let p = &index.parts[n];
                        if p.len > 0 {
                            return Ok(ReadTarget::Media {
                                offset: p.start,
                                size: p.len,
                                mime: p.mime().into(),
                                hit,
                                part: true,
                            });
                        }
                        ensure!(!hit, text::no_segment());
                        let queue = s.priority.entry(self.id.clone()).or_default();
                        if !queue.contains(&(n as u64)) {
                            queue.push_front(n as u64);
                            queue.truncate(32);
                        }
                    }
                    Status::Failed | Status::Paused => bail!(text::video_unavailable()),
                    _ => {}
                }
            }
            tokio::select! {_=changed.changed()=>{},_=self.core.shutdown.cancelled()=>bail!(text::server_closed())}
        }
    }
    // None means the representation changed, not EOF or a network failure.
    async fn available(&self, pos: u64) -> Result<Option<u64>> {
        let mut changed = self.core.changed.subscribe();
        loop {
            {
                let s = self.core.store.lock();
                if self.version.common_prefix.get().is_some() {
                    return Ok(None);
                }
                let m = s.get(&self.id)?;
                ensure!(
                    !m.private || (self.access.is_none() && s.private_access(&self.kind)),
                    text::access_revoked()
                );
                if m.status == Status::Complete {
                    return Ok(Some(m.size.saturating_sub(pos)));
                }
                ensure!(m.status == Status::Downloading, text::interrupted());
                if m.validator.is_empty() && m.saved > pos {
                    return Ok(Some(m.saved - pos));
                }
                if m.has_block(pos / BLOCK) {
                    return Ok(Some(((pos / BLOCK + 1) * BLOCK).min(m.size) - pos));
                }
            }
            tokio::select! {_=changed.changed()=>{},_=self.core.shutdown.cancelled()=>bail!(text::server_closed())}
        }
    }
    fn account_first_read(&self, hit: bool, start: u64) {
        if self.kind == "cover" {
            return;
        }
        if let Err(e) = self
            .core
            .store
            .lock()
            .record_play(&self.id, hit, &self.kind)
        {
            self.core.logs.warn("stats", e.to_string())
        }
        let Ok(label) = self.core.store.lock().get(&self.id).map(|m| m.log_label()) else {
            return;
        };
        let message = match (self.kind.as_str(), hit) {
            ("preview", true) => event::preview_full(label, start),
            ("preview", false) => event::preview_stream(label, start),
            ("vrchat", true) => event::proxy_full(label, start),
            ("vrchat", false) => event::proxy_stream(label, start),
            (_, true) => event::local_full(label, start),
            (_, false) => event::local_stream(label, start),
        };
        self.core.logs.info("playback", message);
    }
    /// Fetch the first buffer before committing headers. A version change here
    /// can still re-evaluate even a suffix range against the new file length.
    pub(super) async fn open(
        &self,
        start: u64,
        stop: Option<u64>,
        size: u64,
    ) -> Result<Option<Reader>> {
        let path = {
            let s = self.core.store.lock();
            let m = s.get(&self.id)?;
            self.core.paths.file(&m.base, &m.relative, &self.id)?
        };
        let mut file = File::open(path).await.context(text::local_read())?;
        file.seek(SeekFrom::Start(start)).await?;
        let mut reader = Reader {
            file,
            start,
            cursor: start,
            stop,
            size,
            buf: Vec::new(),
            first: 0,
        };
        let Some(n) = reader.read(self).await? else {
            return Ok(None);
        };
        ensure!(n > 0, text::segment_read());
        reader.first = n;
        Ok(Some(reader))
    }
}

impl Reader {
    async fn read(&mut self, lease: &Lease) -> Result<Option<usize>> {
        if (self.cursor == self.start || self.cursor.is_multiple_of(BLOCK))
            && let Some(stop) = self.stop
        {
            lease.schedule(self.cursor, stop);
        }
        let Some(cap) = lease.available(self.cursor).await? else {
            return Ok(None);
        };
        let remaining = self.stop.map_or(u64::MAX, |end| end - self.cursor);
        let n = cap.min(128 * 1024).min(remaining) as usize;
        if self.buf.len() < n {
            self.buf.resize(n, 0);
        }
        let result = self.file.read_exact(&mut self.buf[..n]).await;
        // A concurrent truncation can return EOF or bytes from the new
        // version. Discard either result and re-seek to the unsent cursor.
        if lease.version.common_prefix.get().is_some() {
            return Ok(None);
        }
        result?;
        Ok(Some(n))
    }

    async fn resume(&mut self, lease: &mut Lease) -> Result<usize> {
        {
            let s = lease.core.store.lock();
            let m = s.get(&lease.id)?;
            let prefix = lease
                .version
                .common_prefix
                .get()
                .context(text::interrupted())?;
            // Headers are already on the wire. The entire delivered interval
            // must have been compared equal and the advertised total must hold.
            ensure!(
                m.playback.revision == lease.version.revision + 1
                    && m.size == self.size
                    && self.cursor <= *prefix,
                text::interrupted()
            );
            lease.version = m.playback.clone();
        }
        self.file.seek(SeekFrom::Start(self.cursor)).await?;
        self.read(lease).await?.context(text::interrupted())
    }

    pub(super) fn stream(mut self, mut lease: Lease, hit: bool) -> Body {
        Body::from_stream(async_stream::stream! {
            let mut n = self.first;
            lease.account_first_read(hit, self.start);
            loop {
                self.cursor += n as u64;
                lease.core.delivered.fetch_add(n as u64, Ordering::Relaxed);
                yield Ok::<_, std::io::Error>(bytes::Bytes::copy_from_slice(&self.buf[..n]));
                if self.stop == Some(self.cursor) { break; }
                let next = async {
                    match self.read(&lease).await? {
                        Some(n) => Ok(n),
                        None => self.resume(&mut lease).await,
                    }
                };
                match tokio::time::timeout(Duration::from_secs(90), next).await {
                    Ok(Ok(0)) if self.stop.is_none() => break,
                    Ok(Ok(bytes)) if bytes > 0 => n = bytes,
                    _ => {
                        yield Err(std::io::Error::other(text::segment_read()));
                        break;
                    }
                }
            }
        })
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut s = self.core.store.lock();
        if let Some(readers) = s.reads.get_mut(&self.id) {
            readers.remove(&self.reader);
            if readers.is_empty() {
                s.reads.remove(&self.id);
            }
            self.core.read_changed.send_replace(());
        }
        if let Some(n) = s.leases.get_mut(&self.id) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                s.leases.remove(&self.id);
                s.priority.remove(&self.id);
                if !s.flights.contains_key(&self.id)
                    && let Err(e) = s.relocate(&self.id, &self.core.paths)
                {
                    self.core.logs.warn("storage", event::retry_move(e));
                }
            }
        }
        self.core.wake.notify_one();
    }
}
