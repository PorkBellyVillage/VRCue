//! Expand a finite static presentation to an explicit segment list. No
//! untrusted template or remote URL is passed through to the local player.
use super::{Attr, child};
use crate::i18n::text;
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;

pub(super) fn seconds(duration: &str) -> Result<f64> {
    let time = duration.strip_prefix("PT").context(text::need_muxed())?;
    let mut total = 0.;
    let mut start = 0;
    for (at, ch) in time.char_indices() {
        let scale = match ch {
            'H' => 3600.,
            'M' => 60.,
            'S' => 1.,
            '.' | '0'..='9' => continue,
            _ => bail!(text::need_muxed()),
        };
        total += time[start..at].parse::<f64>()? * scale;
        start = at + 1;
    }
    ensure!(
        start == time.len() && total.is_finite() && total > 0.,
        text::need_muxed()
    );
    Ok(total)
}
pub(super) fn substitute(pattern: &str, id: &str, rate: u64, n: u64, time: u64) -> Result<String> {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((before, tail)) = rest.split_once('$') {
        out.push_str(before);
        let (key, after) = tail.split_once('$').context(text::need_muxed())?;
        rest = after;
        if key.is_empty() {
            out.push('$');
            continue;
        }
        if key == "RepresentationID" {
            out.push_str(id);
            continue;
        }
        let (name, width) = if let Some((name, fmt)) = key.split_once('%') {
            let fmt = fmt.strip_suffix('d').context(text::need_muxed())?;
            let n = fmt.parse::<usize>()?;
            ensure!(n <= 20, text::need_muxed());
            (name, n)
        } else {
            (key, 0)
        };
        let value = match name {
            "Bandwidth" => rate,
            "Number" => n,
            "Time" => time,
            _ => bail!(text::need_muxed()),
        };
        out.push_str(&format!("{value:0width$}"));
        ensure!(out.len() <= 8192, text::url_too_long());
    }
    out.push_str(rest);
    Ok(out)
}

pub(super) struct Timeline {
    pub scale: u64,
    pub offset: u64,
    pub starts: Vec<(u64, u64)>,
}
impl Timeline {
    pub fn from(list: Node<'_, '_>, duration: f64, parent: Option<Node<'_, '_>>) -> Result<Self> {
        let attr = |name| {
            list.attribute(name)
                .or_else(|| parent.and_then(|p| p.attribute(name)))
        };
        let scale = attr("timescale").unwrap_or("1").parse::<u64>()?;
        let offset = attr("presentationTimeOffset")
            .unwrap_or("0")
            .parse::<u64>()?;
        ensure!(
            scale > 0 && duration * scale as f64 <= u64::MAX as f64,
            text::need_muxed()
        );
        let end = offset
            .checked_add((duration * scale as f64).ceil() as u64)
            .context(text::need_muxed())?;
        let mut starts = Vec::new();
        if let Some(timeline) = child(list, "SegmentTimeline")
            .or_else(|| parent.and_then(|p| child(p, "SegmentTimeline")))
        {
            let mut cursor = 0;
            let entries = timeline
                .children()
                .filter(|n| n.has_tag_name("S"))
                .collect::<Vec<_>>();
            for (i, s) in entries.iter().enumerate() {
                if let Some(t) = s.attribute("t") {
                    cursor = t.parse::<u64>()?;
                }
                let d = s.required("d")?.parse::<u64>()?;
                let repeat = s.attribute("r").unwrap_or("0").parse::<i64>()?;
                ensure!(d > 0 && repeat >= -1, text::need_muxed());
                let count = if repeat == -1 {
                    let stop = entries
                        .get(i + 1)
                        .and_then(|next| next.attribute("t"))
                        .map(str::parse::<u64>)
                        .transpose()?
                        .unwrap_or(end);
                    stop.saturating_sub(cursor).div_ceil(d)
                } else {
                    repeat as u64 + 1
                };
                ensure!(
                    count > 0 && count <= (crate::playlist::MAX_PARTS - starts.len()) as u64,
                    text::need_muxed()
                );
                for _ in 0..count {
                    starts.push((cursor, d));
                    cursor = cursor.checked_add(d).context(text::need_muxed())?;
                }
            }
        } else {
            let d = attr("duration")
                .context(text::need_muxed())?
                .parse::<u64>()?;
            ensure!(d > 0, text::need_muxed());
            let n = (end - offset).div_ceil(d);
            ensure!(n <= crate::playlist::MAX_PARTS as u64, text::need_muxed());
            for i in 0..n {
                starts.push((offset + i * d, d));
            }
        }
        ensure!(!starts.is_empty(), text::need_muxed());
        Ok(Self {
            scale,
            offset,
            starts,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padded_numbers_and_explicit_time() {
        assert_eq!(
            substitute(
                "$RepresentationID$/$Number%05d$-$Time$-$$",
                "v",
                320,
                7,
                9900
            )
            .unwrap(),
            "v/00007-9900-$"
        );
        assert!(substitute("$Number%1000d$", "", 1, 2, 3).is_err());
        assert_eq!(seconds("PT1H2M3.5S").unwrap(), 3723.5);
        assert!(seconds("PT0S").is_err());
    }
}
