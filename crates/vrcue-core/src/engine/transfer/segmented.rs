//! A playlist shares the cache engine's writer, rate limit, quota, priority
//! queue and reader leases. The pack is append-only until a complete index and
//! the final file length have been verified.
use super::Core;
use crate::{
    i18n::text,
    model::{Preferences, Status},
    network,
    playlist::Plan,
};
use anyhow::{Context, Result, ensure};
use reqwest::header;
use std::collections::BTreeSet;
use tokio::{fs::File, io::AsyncWriteExt};

impl Core {
    pub(super) async fn segmented(
        &self,
        id: &str,
        file: &mut File,
        mut plan: Plan,
        prefs: &Preferences,
    ) -> Result<()> {
        let (mut missing, mut position) = {
            let s = self.store.lock();
            let item = s.get(id)?;
            let index = item.playlist.as_ref().context(text::no_segment())?;
            let todo = index
                .parts
                .iter()
                .enumerate()
                .filter(|(_, part)| part.len == 0)
                .map(|(i, _)| i)
                .collect::<BTreeSet<_>>();
            (todo, item.saved)
        };
        let mut committed = 0usize;
        let mut durable = std::time::Instant::now();
        while !missing.is_empty() {
            let mut selected = None;
            if let Some(q) = self.store.lock().priority.get_mut(id) {
                while let Some(i) = q.pop_front() {
                    if missing.remove(&(i as usize)) {
                        selected = Some(i as usize);
                        break;
                    }
                }
            }
            let n = selected
                .or_else(|| missing.pop_first())
                .context(text::no_segment())?;
            let mut r = plan.fetch(n, prefs, self.listen_port()).await?;
            {
                let mut s = self.store.lock();
                let item = s.media.get_mut(id).context(text::cache_missing())?;
                for host in plan.visited() {
                    if !item.origins.iter().any(|h| h == host) {
                        item.origins.push(host.to_owned());
                    }
                }
            }
            let stamp = plan.stamp(n, &r);
            let mime = network::value(&r, header::CONTENT_TYPE).to_ascii_lowercase();
            ensure!(
                !mime.starts_with("text/")
                    && !mime.contains("json")
                    && !mime.contains("xml")
                    && !mime.contains("mpegurl"),
                text::unsupported_video()
            );
            let declared = r.content_length();
            let start = position;
            let mut last = start;
            if let Some(len) = declared {
                ensure!(
                    len > 0 && len <= 2 * 1024u64.pow(4),
                    text::video_size_changed()
                );
                self.reserve_stream(id, start.checked_add(len).context(text::video_too_large())?)?;
                self.advertise_part(id, n, start, len, position)?;
            }
            while let Some(chunk) = r.chunk().await.map_err(|e| e.without_url())? {
                self.meter(chunk.len()).await;
                position = position
                    .checked_add(chunk.len() as u64)
                    .context(text::video_too_large())?;
                ensure!(
                    declared.is_none_or(|len| position - start <= len),
                    text::unexpected_data()
                );
                if declared.is_none() {
                    self.reserve_stream(id, position)?;
                }
                file.write_all(&chunk).await?;
                if position - last >= 64 * 1024 && declared.is_some() {
                    file.flush().await?;
                    self.advertise_part(id, n, start, declared.unwrap_or_default(), position)?;
                    last = position;
                }
            }
            let length = position - start;
            ensure!(
                length > 0 && declared.is_none_or(|n| n == length),
                text::connection_closed()
            );
            file.flush().await?;
            self.advertise_part(id, n, start, length, position)?;
            if !stamp.is_empty() {
                committed += 1;
                let persist = committed == 1
                    || committed.is_multiple_of(8)
                    || durable.elapsed() >= std::time::Duration::from_secs(1);
                if persist {
                    file.sync_data().await?;
                    durable = std::time::Instant::now();
                }
                let mut s = self.store.lock();
                let item = s.media.get_mut(id).context(text::job_removed())?;
                item.playlist.as_mut().context(text::no_segment())?.parts[n].stamp = stamp;
                if persist {
                    crate::store::save(&s.db, s.get(id)?)?;
                }
            }
        }
        let s = self.store.lock();
        ensure!(
            s.get(id)?
                .playlist
                .as_ref()
                .is_some_and(|idx| idx.complete(position)),
            text::length_mismatch()
        );
        Ok(())
    }
    fn advertise_part(&self, id: &str, n: usize, start: u64, len: u64, saved: u64) -> Result<()> {
        let mut s = self.store.lock();
        let m = s.media.get_mut(id).context(text::job_removed())?;
        ensure!(m.status == Status::Downloading, text::job_paused());
        let part = m
            .playlist
            .as_mut()
            .and_then(|index| index.parts.get_mut(n))
            .context(text::no_segment())?;
        part.start = start;
        part.len = len;
        m.saved = saved;
        s.revision += 1;
        drop(s);
        self.signal();
        Ok(())
    }
}
