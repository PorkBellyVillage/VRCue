//! Orchestrate resolution, file ownership, resume checks and final publication.
use crate::i18n::{event, text};
mod ranged;
mod segmented;
use super::Core;
use crate::{
    model::*,
    network,
    paths::{available_bytes, ensure_parents},
    secrets, sources,
};
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
impl Core {
    pub(super) async fn transfer(self: Arc<Self>, id: &str) -> Result<()> {
        let (m, p, cookie) = {
            let s = self.store.lock();
            (s.get(id)?.clone(), s.prefs.clone(), s.cookies.clone())
        };
        let src = Source::parse(
            &secrets::reveal(&m.origin).context(text::source_decrypt())?,
            &m.title,
        )?;
        self.logs
            .info("download", event::connecting(&id[..8], &m.host));
        let prepared = self.offers.take(id);
        let (resolved, mut probe) = if let Some(offer) = prepared {
            ensure!(
                offer.account.is_none()
                    || (p.youtube_playback
                        && offer.account.as_deref()
                            == cookie.as_ref().map(|login| login.id.as_str())),
                text::login_changed()
            );
            (offer.media, offer.probe)
        } else {
            let result = if src.youtube
                && cookie.as_ref().is_some_and(|c| c.web || c.extension)
                && (!m.vrchat || p.youtube_playback)
            {
                self.resolve_authorized(&src, &p, cookie.as_ref().unwrap(), m.vrchat)
                    .await
            } else {
                sources::resolve(&src, &p, &self.paths, self.listen_port()).await
            };
            let resolved = match result {
                Err(e)
                    if src.youtube
                        && !m.auto
                        && (!m.vrchat || p.youtube_playback)
                        && cookie.as_ref().is_some_and(|c| !c.web && !c.extension)
                        && e.is::<sources::youtube::LoginRequired>() =>
                {
                    self.resolve_authorized(
                        &src,
                        &p,
                        cookie.as_ref().context(text::login_revoked())?,
                        m.vrchat,
                    )
                    .await?
                }
                result => result?,
            };
            let probe = network::probe(
                &src,
                &resolved.url,
                &p,
                self.listen_port(),
                network::ProbeRules {
                    local: !m.auto && !m.vrchat,
                    access: &Default::default(),
                },
                resolved.agent.clone(),
            )
            .await?;
            (resolved, probe)
        };
        let mut verified = 0;
        if let Some(plan) = probe.plan.as_mut()
            && let Some(previous) = &m.playlist
            && m.private == resolved.private
            && !m.relative.is_empty()
            && m.saved > 0
            && self
                .paths
                .file(&m.base, &m.relative, id)?
                .metadata()
                .is_ok_and(|f| f.is_file() && f.len() >= m.saved)
        {
            verified = plan
                .restore_parts(previous, m.saved, &p, self.listen_port())
                .await;
        }
        let (mut file, blocks) = {
            let mut s = self.store.lock();
            if resolved.private {
                ensure!(
                    s.cookies.is_some()
                        && s.cookies.as_ref().map(|c| &c.id) == cookie.as_ref().map(|c| &c.id)
                        && (!m.vrchat || s.prefs.youtube_playback),
                    text::login_changed()
                )
            }
            let mut current = s.get(id)?.clone();
            ensure!(current.status == Status::Resolving, text::job_paused());
            let new_entry = current.relative.is_empty();
            if new_entry {
                current.relative = current.filename(&s.catalog);
            }
            ensure!(current.relative.ends_with(".part"), text::archive_write());
            let path = self.paths.file(&current.base, &current.relative, id)?;
            ensure_parents(&path)?;
            let can_resume = probe.ranged
                && probe.size == current.size
                && !probe.etag.is_empty()
                && probe.etag == current.validator
                && !new_entry
                && current.private == resolved.private
                && path
                    .metadata()
                    .is_ok_and(|f| current.checkpoint_valid(f.len()));
            if !can_resume {
                current.blocks.clear();
                ensure!(
                    verified == 0
                        || (!new_entry
                            && path
                                .metadata()
                                .is_ok_and(|f| f.is_file() && f.len() >= verified)),
                    text::file_missing()
                );
                current.saved = verified;
            }
            if let Some(title) = resolved.title {
                current.title = title;
            }
            current.private = resolved.private;
            if !can_resume && verified == 0 {
                current.origins.clear();
            }
            current.origins.append(&mut probe.origins);
            current.origins.sort_unstable();
            current.origins.dedup();
            current.size = probe.size;
            current.validator = if probe.ranged {
                probe.etag.clone()
            } else {
                String::new()
            };
            current.mime = probe.mime.clone();
            current.ext = probe.ext.clone();
            current.playlist = probe
                .plan
                .as_mut()
                .map(|plan| std::mem::take(&mut plan.index));
            let blocks = current.blocks.clone();
            let final_path = {
                current.status = Status::Complete;
                self.paths
                    .file(&current.base, &current.filename(&s.catalog), id)?
            };
            ensure!(!final_path.try_exists()?, text::archive_exists());
            let victims = self.plan_download(&s, id, probe.size, current.saved)?;
            self.evict(&mut s, victims)?;
            let unfilled = probe.size.saturating_sub(current.saved);
            if let Some(available) =
                available_bytes(path.parent().context(text::cache_folder_missing())?)
            {
                ensure!(unfilled <= available, text::disk_full());
            }
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true);
            if new_entry || !path.try_exists()? {
                opts.create_new(true);
            } else {
                opts.truncate(!can_resume && verified == 0);
            }
            let mut handle = opts.open(&path).context(text::part_open())?;
            if verified > 0 {
                use std::io::{Seek, SeekFrom};
                handle.set_len(verified)?;
                handle.seek(SeekFrom::Start(verified))?;
            }
            current.status = Status::Downloading;
            s.insert(current)?;
            (File::from_std(handle), blocks)
        };
        self.signal();
        if let Some(plan) = probe.plan.take() {
            self.segmented(id, &mut file, plan, &p).await?;
        } else if !probe.ranged {
            let response = probe.sequential().await?;
            self.logs.info("download", event::single(&id[..8]));
            self.sequential(id, &mut file, response, probe.size).await?;
        } else {
            self.logs
                .info("download", event::ranges(&id[..8], p.threads, blocks.len()));
            self.ranged(id, &mut file, &probe, blocks).await?;
        }
        file.sync_all().await?;
        let actual = file.metadata().await?.len();
        drop(file);
        {
            let mut s = self.store.lock();
            let latest = s.get(id)?;
            ensure!(latest.status == Status::Downloading, text::job_paused());
            ensure!(
                actual > 0 && latest.saved == actual && (latest.size == 0 || latest.size == actual),
                text::length_mismatch()
            );
            s.update(id, |m| {
                m.size = actual;
                m.status = Status::Complete;
                m.blocks.clear();
                if let Some(index) = &mut m.playlist {
                    for part in &mut index.parts {
                        part.stamp.clear();
                    }
                }
                m.error.clear()
            })?;
            s.priority.remove(id);
            if let Err(e) = s.relocate(id, &self.paths) {
                self.logs.warn("storage", event::move_later(e))
            }
        }
        self.logs
            .info("cache", event::complete(&id[..8], &src.host, actual));
        self.signal();
        Ok(())
    }

    async fn meter(&self, len: usize) {
        self.downloaded.fetch_add(len as u64, Ordering::Relaxed);
        let limit = self.store.lock().prefs.limit;
        if limit > 0.0 {
            // Share a single cadence across all active responses. Never hold a mutex while sleeping.
            let until = {
                let mut next = self.throttle.lock();
                let start = (*next).max(Instant::now());
                *next = start + Duration::from_secs_f64(len as f64 / (limit * 1_000_000.0));
                start
            };
            tokio::time::sleep_until(until.into()).await;
        }
    }

    async fn sequential(
        &self,
        id: &str,
        file: &mut File,
        response: reqwest::Response,
        size: u64,
    ) -> Result<()> {
        let mut stream = response.bytes_stream();
        let mut sent = 0;
        let mut reported = 0;
        while let Some(data) = stream.next().await {
            let chunk = data.map_err(|e| e.without_url())?;
            self.meter(chunk.len()).await;
            let end = sent + chunk.len() as u64;
            ensure!(size == 0 || end <= size, text::unexpected_data());
            if size == 0 {
                self.reserve_stream(id, end)?;
            }
            file.write_all(&chunk).await?;
            sent = end;
            if sent - reported >= 64 * 1024 {
                // Only advertise bytes visible to readers. Sequential progress is never used for resume.
                file.flush().await?;
                {
                    let mut s = self.store.lock();
                    if let Some(m) = s.media.get_mut(id) {
                        m.saved = sent;
                        s.revision += 1;
                    }
                }
                reported = sent;
                self.signal();
            }
        }
        file.flush().await?;
        ensure!(size == 0 || size == sent, text::connection_closed());
        self.store.lock().update(id, |m| m.saved = sent)?;
        self.signal();
        Ok(())
    }
}
