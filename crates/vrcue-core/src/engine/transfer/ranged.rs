//! Strong-validator byte-range fetching. The only writer commits each verified
//! block, while any number of playback leases can read the flushed ranges.
use super::{Core, MAX_ATTEMPTS, Stream};
use crate::i18n::{event, text};
use crate::{
    model::BLOCK,
    network::{self, Probe, Target},
};
use anyhow::{Context, Result, bail, ensure};
use bytes::{Bytes, BytesMut};
use futures_util::{StreamExt, stream::FuturesUnordered};
use reqwest::Response;
use std::collections::{BTreeSet, HashSet};
use std::io::SeekFrom;
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

enum Block {
    Verified(u64, Bytes),
    Unusable(Box<Response>),
}

impl Core {
    pub(super) async fn ranged(
        &self,
        id: &str,
        file: &mut File,
        probe: &mut Probe,
        mut done: BTreeSet<u64>,
    ) -> Result<()> {
        let total = probe.size.div_ceil(BLOCK);
        let mut flight = HashSet::new();
        let mut pending = FuturesUnordered::new();
        let mut cursor = 0;
        let mut last_checkpoint = Instant::now();
        while (done.len() as u64) < total {
            let max = self.store.lock().prefs.threads as usize;
            while flight.len() < max {
                let mut wanted = None;
                if let Some(queue) = self.store.lock().priority.get_mut(id) {
                    while let Some(i) = queue.pop_front() {
                        if i < total && !done.contains(&i) && !flight.contains(&i) {
                            wanted = Some(i);
                            break;
                        }
                    }
                }
                let index = if let Some(i) = wanted {
                    i
                } else {
                    while cursor < total && (done.contains(&cursor) || flight.contains(&cursor)) {
                        cursor += 1;
                    }
                    if cursor >= total {
                        break;
                    }
                    let i = cursor;
                    cursor += 1;
                    i
                };
                flight.insert(index);
                pending.push(self.fetch_block(id, &probe.target, index, probe.size, &probe.etag));
            }
            let (index, chunk) = match pending.next().await.context(text::no_segment())?? {
                Block::Verified(index, chunk) => (index, chunk),
                Block::Unusable(response) => {
                    drop(pending);
                    // A partial 206 cannot supply a replacement video.
                    probe.ranged = false;
                    probe.etag.clear();
                    let message = if response.status() == 200 {
                        probe.first = Some(*response);
                        event::range_ignored(&id[..8])
                    } else {
                        drop(response);
                        event::range_unverified(&id[..8])
                    };
                    self.logs.info("download", message);
                    // A second player joining during fallback must not receive
                    // an unverified old header. Keep the blocks for in-place
                    // comparisons and publish again as the full GET arrives.
                    file.rewind().await?;
                    self.store.lock().update(id, |m| {
                        m.saved = 0;
                        m.blocks.clear();
                        m.validator.clear();
                    })?;
                    self.signal();
                    let source = if done.is_empty() {
                        Stream::Single(probe)
                    } else {
                        Stream::Replay(probe, done)
                    };
                    self.download_stream(id, file, 0, source).await?;
                    return Ok(());
                }
            };
            flight.remove(&index);
            file.seek(SeekFrom::Start(index * BLOCK)).await?;
            file.write_all(&chunk).await?;
            file.flush().await?;
            done.insert(index);
            // Readers can consume flushed bytes immediately. Batch durable SQLite
            // checkpoints so a fast download does not fsync for every MiB.
            let persist = done.len() == 1
                || done.len().is_multiple_of(8)
                || last_checkpoint.elapsed() >= Duration::from_secs(1);
            if persist {
                file.sync_data().await?;
                last_checkpoint = Instant::now();
            }
            self.store
                .lock()
                .commit_block(id, index, chunk.len() as u64, persist)?;
            self.signal();
        }
        Ok(())
    }

    async fn fetch_block(
        &self,
        id: &str,
        dest: &Target,
        index: u64,
        size: u64,
        etag: &str,
    ) -> Result<Block> {
        let _slot = self.block_slots.acquire().await?;
        let start = BLOCK * index;
        let end = (start + BLOCK).min(size) - 1;
        let expected = (end - start + 1) as usize;
        for attempt in 1..=MAX_ATTEMPTS {
            let response = match dest.request(start, end, etag).await {
                Err(_) if attempt < MAX_ATTEMPTS => {
                    tokio::time::sleep(Duration::from_millis(350 * attempt)).await;
                    continue;
                }
                r => r?,
            };
            if response.status().is_server_error() && attempt < MAX_ATTEMPTS {
                tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
                continue;
            }
            network::check_status(response.status().as_u16())?;
            if response.status() != 206 || network::strong_etag(&response) != etag {
                return Ok(Block::Unusable(Box::new(response)));
            }
            ensure!(
                network::range_details(&response)? == (start, end, size),
                text::wrong_segment()
            );
            let mut body = response.bytes_stream();
            let mut chunk = BytesMut::with_capacity(expected);
            while let Some(bytes) = body.next().await {
                let Ok(bytes) = bytes else { break };
                self.meter(bytes.len()).await;
                ensure!(
                    chunk.len() + bytes.len() <= expected,
                    text::segment_too_long()
                );
                chunk.extend_from_slice(&bytes);
            }
            if chunk.len() == expected {
                return Ok(Block::Verified(index, chunk.freeze()));
            }
            if attempt < MAX_ATTEMPTS {
                let warning = {
                    let store = self.store.lock();
                    let media = store.get(id)?;
                    let title = if media.private || media.title.trim().is_empty() {
                        text::unnamed_video()
                    } else {
                        media.title.as_str()
                    };
                    event::range_incomplete(
                        title,
                        &media.host,
                        &id[..8],
                        index + 1,
                        size.div_ceil(BLOCK),
                        attempt,
                    )
                };
                self.logs.warn("download", warning);
            }
        }
        bail!(text::segment_failed(index + 1))
    }
}
