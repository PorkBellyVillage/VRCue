//! Strong-validator byte-range fetching. The only writer commits each verified
//! block, while any number of playback leases can read the flushed ranges.
use super::{Core, MAX_ATTEMPTS, Stream};
use crate::i18n::{event, text};
use crate::{
    model::BLOCK,
    network::{self, Probe, Target},
};
use anyhow::{Result, bail, ensure};
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use reqwest::Response;
use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, poll_fn};
use std::io::SeekFrom;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Poll;
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

enum Block {
    Verified(u64, Bytes),
    Unusable(Box<Response>),
}

// Only the blocks under a live read cursor may displace in-flight work.
// Values own the futures so removing a speculative block cancels it in place.
fn fill_slots<T>(
    pending: &mut BTreeMap<u64, T>,
    done: &BTreeSet<u64>,
    cursor: &mut u64,
    total: u64,
    max: usize,
    reads: &[std::ops::Range<u64>],
    fetch: impl Fn(u64) -> T,
) {
    for read in reads {
        let index = read.start;
        if index >= total || done.contains(&index) || pending.contains_key(&index) {
            continue;
        }
        if pending.len() >= max {
            let Some(victim) = pending
                .keys()
                .copied()
                .filter(|i| !reads.iter().any(|r| r.start == *i))
                .max_by_key(|i| i.abs_diff(index))
            else {
                break;
            };
            pending.remove(&victim);
            // Revisit the displaced block after the player has buffered.
            *cursor = (*cursor).min(victim);
        }
        pending.insert(index, fetch(index));
    }

    // Interleave readers, respecting short ranges and skipping cached blocks.
    for n in 1..=max as u64 {
        for read in reads {
            if pending.len() >= max {
                return;
            }
            let i = read.start + n;
            if i < read.end && i < total && !done.contains(&i) {
                pending.entry(i).or_insert_with(|| fetch(i));
            }
        }
    }
    while pending.len() < max && *cursor < total {
        let i = *cursor;
        *cursor += 1;
        if !done.contains(&i) {
            pending.entry(i).or_insert_with(|| fetch(i));
        }
    }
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
        let retries = AtomicU64::new(0);
        let mut pending = BTreeMap::<u64, _>::new();
        let mut requests = self.read_changed.subscribe();
        let mut cursor = 0;
        let mut last_checkpoint = Instant::now();
        while (done.len() as u64) < total {
            let (max, reads) = {
                let s = self.store.lock();
                let reads = s
                    .reads
                    .get(id)
                    .map(|r| r.values().cloned().collect::<Vec<_>>())
                    .unwrap_or_default();
                (s.range_limit(id)?, reads)
            };
            fill_slots(
                &mut pending,
                &done,
                &mut cursor,
                total,
                max,
                &reads,
                |index| {
                    Box::pin(self.fetch_block(
                        id,
                        &probe.target,
                        index,
                        probe.size,
                        &probe.etag,
                        &retries,
                    ))
                },
            );
            ensure!(!pending.is_empty(), text::no_segment());
            // At most 16 futures. Poll in place so a seek can drop one
            // speculative request immediately without detaching a writer.
            let next = poll_fn(|cx| {
                for f in pending.values_mut() {
                    if let Poll::Ready(result) = f.as_mut().poll(cx) {
                        return Poll::Ready(result);
                    }
                }
                Poll::Pending
            });
            let result = tokio::select! {
                biased;
                result = next => result?,
                _ = requests.changed() => continue,
            };
            let (index, chunk) = match result {
                Block::Verified(index, chunk) => (index, chunk),
                Block::Unusable(response) => {
                    drop(pending);
                    // A partial 206 cannot supply a replacement video.
                    probe.ranged = false;
                    probe.etag.clear();
                    let label = self.store.lock().get(id)?.log_label();
                    let message = if response.status() == 200 {
                        probe.first = Some(*response);
                        event::range_ignored(label)
                    } else {
                        drop(response);
                        event::range_unverified(label)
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
            pending.remove(&index);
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
        let count = retries.load(Ordering::Relaxed);
        if count > 0 {
            let label = self.store.lock().get(id)?.log_label();
            self.logs
                .info("download", event::range_recovered(label, count));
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
        retries: &AtomicU64,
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
            if attempt < MAX_ATTEMPTS && retries.fetch_add(1, Ordering::Relaxed) == 0 {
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
            if attempt < MAX_ATTEMPTS {
                tokio::time::sleep(Duration::from_millis(350 * attempt)).await;
            }
        }
        bail!(text::segment_failed(index + 1))
    }
}
