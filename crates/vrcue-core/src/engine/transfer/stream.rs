//! A single HTTP response supplies either the whole video or one playlist part.
//! A retry replays that response from its beginning, never a speculative Range.
use super::{Core, MAX_ATTEMPTS};
use crate::{
    i18n::{event, text},
    model::{Preferences, Status},
    network::{self, Probe, Transient},
    playlist::Plan,
};
use anyhow::{Context, Result, ensure};
use reqwest::{Response, header};
use std::{io::SeekFrom, time::Duration};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
};

pub(super) enum Stream<'a> {
    Single(&'a mut Probe),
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
}

impl Core {
    pub(super) async fn download_stream(
        &self,
        id: &str,
        file: &mut File,
        start: u64,
        mut source: Stream<'_>,
    ) -> Result<(u64, String)> {
        let (part, length) = match &source {
            Stream::Single(probe) => (None, (probe.size > 0).then_some(probe.size)),
            Stream::Part { n, .. } => (Some(*n), None),
        };
        let mut progress = Progress {
            part,
            start,
            published: start,
            length,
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
                    file.set_len(progress.published).await?;
                    file.seek(SeekFrom::Start(start)).await?;
                    tokio::time::sleep(Duration::from_millis(350 * attempt)).await;
                    attempt += 1;
                    let message = match part {
                        Some(n) => event::part_retry(&id[..8], n + 1, attempt, MAX_ATTEMPTS),
                        None => event::single_retry(&id[..8], attempt, MAX_ATTEMPTS),
                    };
                    self.logs.info("download", message);
                }
                other => return other,
            }
        }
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
            // Even a server with no validators can be retried safely: compare
            // the entire visible prefix before appending any new bytes.
            let overlap = progress
                .published
                .saturating_sub(position)
                .min(chunk.len() as u64) as usize;
            if overlap > 0 {
                previous.resize(overlap, 0);
                file.read_exact(&mut previous).await?;
                ensure!(previous == chunk[..overlap], text::version_changed());
            }
            file.write_all(&chunk[overlap..]).await?;
            position = end;
            if position.saturating_sub(progress.published) >= 64 * 1024
                && (progress.part.is_none() || progress.length.is_some())
            {
                file.flush().await?;
                self.publish_stream(id, progress, position)?;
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
