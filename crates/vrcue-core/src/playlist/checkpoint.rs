//! A playlist can be resumed only across a contiguous, completely written
//! prefix. Verify the current resources before exposing any of those bytes.
//! Persist fingerprints, never raw CDN URLs or origin headers.
use super::{Index, Plan, Resource};
use crate::{
    model::{Preferences, hash},
    network,
};
use reqwest::Response;
use std::time::Duration;

impl Resource {
    fn stamp(&self, response: &Response) -> String {
        let version = network::strong_etag(response);
        if version.is_empty() || self.url != *response.url() {
            return String::new();
        }
        hash(&format!("{}\n{:?}\n{}", self.url, self.range, version))
    }
}
impl Plan {
    pub fn stamp(&self, n: usize, response: &Response) -> String {
        self.requests[n].stamp(response)
    }

    /// Keep a strict time budget for revalidation so a long or slow playlist
    /// cannot hold the first play request until the player times out.
    pub async fn restore_parts(
        &mut self,
        old: &Index,
        bytes: u64,
        prefs: &Preferences,
        port: u16,
    ) -> u64 {
        if old.docs != self.index.docs || old.parts.len() != self.requests.len() || bytes == 0 {
            return 0;
        }
        let mut order = old
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.len > 0 && !part.stamp.is_empty())
            .collect::<Vec<_>>();
        order.sort_unstable_by_key(|(_, p)| p.start);
        let mut end = 0;
        let _ = tokio::time::timeout(Duration::from_secs(4), async {
            for (n, part) in order {
                if part.start != end
                    || part.len > bytes.saturating_sub(end)
                    || part.ext != self.index.parts[n].ext
                {
                    break;
                }
                let resource = self.requests[n].clone();
                let Ok(target) = self.target(&resource.url, prefs, port).await else {
                    break;
                };
                let Ok(meta) = target.metadata().await else {
                    break;
                };
                if meta.status().as_u16() != 200 || resource.stamp(&meta) != part.stamp {
                    break;
                }
                let length = network::value(&meta, reqwest::header::CONTENT_LENGTH)
                    .parse::<u64>()
                    .ok();
                let valid = match resource.range {
                    Some((a, b)) => length.is_some_and(|size| size > b && part.len == b - a + 1),
                    None => length == Some(part.len),
                };
                if !valid {
                    break;
                }
                self.index.parts[n] = part.clone();
                end += part.len;
            }
        })
        .await;
        end
    }
}
