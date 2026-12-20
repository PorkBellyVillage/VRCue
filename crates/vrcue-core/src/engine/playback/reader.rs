//! A lease protects a cache entry from removal or relocation during playback.
//! Reader cancellation automatically releases the lease when the body drops.
use super::Core;
use crate::i18n::{event, text};
use crate::model::{BLOCK, Status};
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
    core: Arc<Core>,
    id: String,
    kind: String,
    access: Option<Arc<vrcue_bridge::protocol::Access>>,
}
impl Lease {
    pub(super) fn new(
        core: Arc<Core>,
        id: String,
        kind: String,
        access: Option<Arc<vrcue_bridge::protocol::Access>>,
    ) -> Result<Self> {
        {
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
            *s.leases.entry(id.clone()).or_default() += 1;
        }
        core.wake.notify_one();
        Ok(Self {
            core,
            id,
            kind,
            access,
        })
    }
    pub(super) fn schedule(&self, byte: u64) {
        let mut s = self.core.store.lock();
        if !s
            .media
            .get(&self.id)
            .is_some_and(|m| m.playlist.is_some() || m.has_block(byte / BLOCK))
        {
            let queue = s.priority.entry(self.id.clone()).or_default();
            if queue.front() != Some(&(byte / BLOCK)) {
                queue.push_front(byte / BLOCK);
                queue.truncate(32);
            }
        }
    }
    pub(super) async fn ready(&self, name: &str) -> Result<ReadTarget> {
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
    pub(super) async fn available(&self, pos: u64) -> Result<u64> {
        let mut changed = self.core.changed.subscribe();
        loop {
            {
                let s = self.core.store.lock();
                let m = s.get(&self.id)?;
                ensure!(
                    !m.private || (self.access.is_none() && s.private_access(&self.kind)),
                    text::access_revoked()
                );
                if m.status == Status::Complete {
                    return Ok(m.size.saturating_sub(pos));
                }
                ensure!(m.status == Status::Downloading, text::interrupted());
                if m.validator.is_empty() && m.saved > pos {
                    return Ok(m.saved - pos);
                }
                if m.has_block(pos / BLOCK) {
                    return Ok(((pos / BLOCK + 1) * BLOCK).min(m.size) - pos);
                }
            }
            self.schedule(pos);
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
        let id = &self.id[..8];
        let message = match (self.kind.as_str(), hit) {
            ("preview", true) => event::preview_full(id, start),
            ("preview", false) => event::preview_stream(id, start),
            ("vrchat", true) => event::proxy_full(id, start),
            ("vrchat", false) => event::proxy_stream(id, start),
            (_, true) => event::local_full(id, start),
            (_, false) => event::local_stream(id, start),
        };
        self.core.logs.info("playback", message);
    }
    pub(super) async fn stream(self, start: u64, stop: Option<u64>, hit: bool) -> Result<Body> {
        let path = {
            let s = self.core.store.lock();
            let m = s.get(&self.id)?;
            self.core.paths.file(&m.base, &m.relative, &self.id)?
        };
        let mut file = File::open(path).await.context(text::local_read())?;
        file.seek(SeekFrom::Start(start)).await?;
        let stream = async_stream::stream! {
            let lease = self;
            let mut cursor = start;
            let mut buf = vec![0u8; 128 * 1024];
            while stop.is_none_or(|end| cursor < end) {
                let next = tokio::time::timeout(Duration::from_secs(90), lease.available(cursor));
                let cap = match next.await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => n,
                    _ => {
                        yield Err(std::io::Error::other(text::segment_read()));
                        break;
                    }
                };
                let remaining = stop.map_or(u64::MAX, |end| end - cursor);
                let n = cap.min(buf.len() as u64).min(remaining) as usize;
                if let Err(e) = file.read_exact(&mut buf[..n]).await {
                    yield Err(e);
                    break;
                }
                if cursor == start { lease.account_first_read(hit, start) }
                cursor += n as u64;
                lease.core.delivered.fetch_add(n as u64, Ordering::Relaxed);
                yield Ok::<_, std::io::Error>(bytes::Bytes::copy_from_slice(&buf[..n]));
            }
        };
        Ok(Body::from_stream(stream))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut s = self.core.store.lock();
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
