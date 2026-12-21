//! A playlist shares the cache engine's writer, rate limit, quota, priority
//! queue and reader leases. The pack is append-only until a complete index and
//! the final file length have been verified.
use super::{Core, Stream};
use crate::{i18n::text, model::Preferences, playlist::Plan};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use tokio::fs::File;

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
            let source = Stream::Part {
                plan: &mut plan,
                n,
                prefs,
            };
            let (end, stamp) = self.download_stream(id, file, position, source).await?;
            position = end;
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
}
