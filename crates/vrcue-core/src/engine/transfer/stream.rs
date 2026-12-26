//! A single HTTP response supplies either the whole video or one playlist part.
//! A retry replays that response from its beginning, never a speculative Range.
use super::{Core, MAX_ATTEMPTS};
use crate::{
    i18n::{event, text},
    model::{BLOCK, Preferences, Status},
    network::{self, Probe, Transient},
    playlist::Plan,
};
use anyhow::{Context, Result, ensure};
use reqwest::{Response, header};
use std::{collections::BTreeSet, io::SeekFrom, time::Duration};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
};

pub(super) enum Stream<'a> {
    Single(&'a mut Probe),
    Replay(&'a mut Probe, BTreeSet<u64>),
    Part {
        plan: &'a mut Plan,
        n: usize,
        prefs: &'a Preferences,
    },
}

impl Stream<'_> {
    async fn open(&mut self, core: &Core, id: &str) -> Result<(Response, String)> {
        match self {
            Self::Single(probe) => Ok((probe.sequential().await?, String::new())),
            Self::Replay(probe, _) => Ok((probe.replay().await?, String::new())),
            Self::Part { plan, n, prefs } => {
                let response = plan.fetch(*n, prefs, core.listen_port()).await?;
                let mut s = core.store.lock();
                let item = s.media.get_mut(id).context(text::cache_missing())?;
                for host in plan.visited() {
                    if !item.origins.iter().any(|h| h == host) {
                        item.origins.push(host.to_owned());
                    }
                }
                let mime = network::value(&response, header::CONTENT_TYPE).to_ascii_lowercase();
                ensure!(
                    !mime.starts_with("text/")
                        && !mime.contains("json")
                        && !mime.contains("xml")
                        && !mime.contains("mpegurl"),
                    text::unsupported_video()
                );
                let stamp = plan.stamp(*n, &response);
                Ok((response, stamp))
            }
        }
    }
}

struct Progress {
    part: Option<usize>,
    start: u64,
    published: u64,
    length: Option<u64>,
    blocks: BTreeSet<u64>,
    can_replace: bool,
    publish_first: bool,
}

impl Core {
    pub(super) async fn download_stream(
        &self,
        id: &str,
        file: &mut File,
        start: u64,
        mut source: Stream<'_>,
    ) -> Result<(u64, String)> {
        let (part, length, blocks) = match &mut source {
            Stream::Single(probe) => (
                None,
                (probe.size > 0).then_some(probe.size),
                BTreeSet::new(),
            ),
            Stream::Replay(probe, blocks) => (None, Some(probe.size), std::mem::take(blocks)),
            Stream::Part { n, .. } => (Some(*n), None, BTreeSet::new()),
        };
        let mut progress = Progress {
            part,
            start,
            published: start,
            length,
            can_replace: !blocks.is_empty(),
            publish_first: part.is_none(),
            blocks,
        };
        let mut attempt = 1;
        loop {
            let result: Result<_> = async {
                let (response, stamp) = source.open(self, id).await?;
                let end = self.write_stream(id, file, &mut progress, response).await?;
                Ok((end, stamp))
            }
            .await;
            match result {
                Err(e) if e.is::<Transient>() => {
                    if attempt == MAX_ATTEMPTS {
                        return Err(e.context(text::stream_failed(attempt)));
                    }
                    // Discard only the unadvertised tail. Readers may still be
                    // consuming the flushed prefix, even during the next GET.
                    file.flush().await?;
                    // A later seek target may still be needed for comparison.
                    if progress.blocks.is_empty() {
                        file.set_len(progress.published).await?;
                    }
                    file.seek(SeekFrom::Start(progress.start)).await?;
                    tokio::time::sleep(Duration::from_millis(350 * attempt)).await;
                    attempt += 1;
                    let label = self.store.lock().get(id)?.log_label();
                    let message = match part {
                        Some(n) => event::part_retry(label, n + 1, attempt, MAX_ATTEMPTS),
                        None => event::single_retry(label, attempt, MAX_ATTEMPTS),
                    };
                    self.logs.info("download", message);
                }
                other => return other,
            }
        }
    }

    /// The current GET started at zero. Every byte before `position` was
    /// either written from it or compared equal, so there is no need to
    /// request that prefix a second time. Retire the old map before truncation.
    async fn replace_partial(
        &self,
        id: &str,
        file: &mut File,
        progress: &mut Progress,
        position: u64,
        size: u64,
    ) -> Result<()> {
        ensure!(progress.can_replace, text::version_changed());
        file.flush().await?;
        self.reserve_stream(id, size)?;
        if progress.length.is_some_and(|old| size > old)
            && let Some(free) = crate::paths::available_bytes(&self.folder("item", id)?)
        {
            ensure!(
                size.saturating_sub(file.metadata().await?.len()) <= free,
                text::disk_full()
            );
        }
        {
            let mut s = self.store.lock();
            ensure!(s.get(id)?.status == Status::Downloading, text::job_paused());
            let old = s.get(id)?.playback.clone();
            s.update(id, |m| {
                m.playback = old.next();
                m.size = size;
                m.saved = position;
                m.blocks.clear();
                m.validator.clear();
            })?;
            // The store lock keeps the snapshot and the transition atomic
            // to readers. Never retire a response if saving the update failed.
            let _ = old.common_prefix.set(position);
            s.priority.remove(id);
        }
        progress.can_replace = false;
        progress.publish_first = true;
        progress.blocks.clear();
        progress.published = position;
        progress.length = Some(size);
        self.signal();
        file.set_len(position).await?;
        file.seek(SeekFrom::Start(position)).await?;
        let label = self.store.lock().get(id)?.log_label();
        self.logs.info("download", event::range_replaced(label));
        Ok(())
    }

    async fn write_stream(
        &self,
        id: &str,
        file: &mut File,
        progress: &mut Progress,
        mut response: Response,
    ) -> Result<u64> {
        let start = progress.start;
        let mut position = start;
        let declared = if response.status() == 206 {
            let (lo, hi, _) = network::range_details(&response)?;
            Some(hi - lo + 1)
        } else {
            response.content_length()
        };
        if let Some(len) = declared {
            if progress.can_replace && progress.length != Some(len) {
                self.replace_partial(id, file, progress, 0, len).await?;
            }
            ensure!(
                len > 0 && len <= 2 * 1024u64.pow(4) && progress.length.is_none_or(|n| n == len),
                text::video_size_changed()
            );
            progress.length = Some(len);
        }
        if let Some(len) = progress.length {
            self.reserve_stream(id, start.checked_add(len).context(text::video_too_large())?)?;
            if progress.part.is_some() {
                self.publish_stream(id, progress, progress.published)?;
            }
        }
        let mut previous = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| Transient(text::connection_closed().into()))?
        {
            self.meter(chunk.len()).await;
            let end = position
                .checked_add(chunk.len() as u64)
                .context(text::video_too_large())?;
            ensure!(
                progress.length.is_none_or(|len| end - start <= len),
                text::unexpected_data()
            );
            if progress.length.is_none() {
                self.reserve_stream(id, end)?;
            }
            // Write gaps directly and verify old blocks in place. A network
            // chunk can straddle both a prefix and a sparse block boundary.
            let mut remaining = &chunk[..];
            while !remaining.is_empty() {
                let (compare, span) = if position < progress.published {
                    (true, progress.published - position)
                } else if !progress.blocks.is_empty() {
                    (
                        progress.blocks.contains(&(position / BLOCK)),
                        BLOCK - position % BLOCK,
                    )
                } else {
                    (false, end - position)
                };
                let (bytes, rest) = remaining.split_at(span.min(end - position) as usize);
                if compare {
                    previous.resize(bytes.len(), 0);
                    file.read_exact(&mut previous).await?;
                    if previous != bytes {
                        let first = previous
                            .iter()
                            .zip(bytes)
                            .position(|(a, b)| a != b)
                            .unwrap();
                        let size = progress.length.context(text::version_changed())?;
                        self.replace_partial(id, file, progress, position + first as u64, size)
                            .await?;
                        file.write_all(&bytes[first..]).await?;
                    }
                } else {
                    file.write_all(bytes).await?;
                }
                position += bytes.len() as u64;
                remaining = rest;
            }
            // Unblock a waiting reader on the first new bytes. Batch later
            // notifications, including when a slow origin sends tiny chunks.
            let added = position.saturating_sub(progress.published);
            let crossed_block = !progress.blocks.is_empty()
                && position.saturating_sub(1) / BLOCK
                    > progress.published.saturating_sub(1) / BLOCK;
            if (added >= 64 * 1024 || crossed_block || (progress.publish_first && added > 0))
                && (progress.part.is_none() || progress.length.is_some())
            {
                file.flush().await?;
                self.publish_stream(id, progress, position)?;
                progress.publish_first = false;
                // A retry can truncate up to the published frontier only
                // after it covers the last previously readable sparse block.
                if progress
                    .blocks
                    .last()
                    .is_some_and(|last| position / BLOCK > *last)
                {
                    progress.blocks.clear();
                }
            }
        }
        ensure!(
            position > start
                && position >= progress.published
                && progress.length.is_none_or(|len| position - start == len),
            Transient(text::connection_closed().into())
        );
        file.flush().await?;
        if progress.part.is_some() {
            progress.length = Some(position - start);
            self.publish_stream(id, progress, position)?;
        } else {
            self.store.lock().update(id, |m| m.saved = position)?;
            self.signal();
        }
        Ok(position)
    }

    fn publish_stream(&self, id: &str, progress: &mut Progress, saved: u64) -> Result<()> {
        let mut s = self.store.lock();
        let m = s.media.get_mut(id).context(text::job_removed())?;
        ensure!(m.status == Status::Downloading, text::job_paused());
        if let Some(n) = progress.part {
            let part = m
                .playlist
                .as_mut()
                .and_then(|index| index.parts.get_mut(n))
                .context(text::no_segment())?;
            part.start = progress.start;
            part.len = progress.length.context(text::no_segment())?;
        }
        progress.published = saved;
        m.saved = saved;
        s.revision += 1;
        drop(s);
        self.signal();
        Ok(())
    }
}
