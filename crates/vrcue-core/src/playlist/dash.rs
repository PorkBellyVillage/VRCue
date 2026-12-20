//! Static, clear DASH presentations. Keep one audio and one video representation,
//! and resolve inherited BaseURLs before issuing any requests.
mod template;
use super::Plan;
use crate::i18n::text;
use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::fmt::Write;
use template::{Timeline, seconds, substitute};
use url::Url;

trait Attr<'a> {
    fn required(&self, key: &str) -> Result<&'a str>;
}
impl<'a, 'b: 'a> Attr<'a> for Node<'a, 'b> {
    fn required(&self, key: &str) -> Result<&'a str> {
        self.attribute(key).context(text::need_muxed())
    }
}
fn child<'a, 'b>(node: Node<'a, 'b>, key: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|c| c.has_tag_name(key))
}
fn range(s: &str) -> Result<(u64, u64)> {
    let (a, b) = s.split_once('-').context(text::range_format())?;
    Ok((a.parse()?, b.parse()?))
}
fn field<'a, 'b>(r: Node<'a, 'b>, key: &str) -> Option<&'a str> {
    r.attribute(key)
        .or_else(|| r.parent().and_then(|a| a.attribute(key)))
}
fn safe(s: &str) -> bool {
    s.len() <= 256
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_:., /".contains(&c))
}
pub(super) fn parse(plan: &mut Plan, url: &Url, raw: &str) -> Result<()> {
    let xml = Document::parse_with_options(
        raw,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
            ..Default::default()
        },
    )?;
    let root = xml.root_element();
    ensure!(
        root.has_tag_name("MPD")
            && root.attribute("type").is_none_or(|t| t == "static")
            && !root
                .descendants()
                .any(|e| e.has_tag_name("ContentProtection") || e.has_tag_name("Laurl")),
        text::need_muxed()
    );
    let mut periods = root.children().filter(|n| n.has_tag_name("Period"));
    let period = periods.next().context(text::need_muxed())?;
    ensure!(periods.next().is_none(), text::need_muxed());
    let duration = seconds(
        period
            .attribute("duration")
            .or_else(|| root.attribute("mediaPresentationDuration"))
            .context(text::need_muxed())?,
    )?;
    let mut out = format!(
        r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT{duration}S" minBufferTime="PT1S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011"><Period start="PT0S">"#
    );
    let mut emitted = false;
    for kind in ["video", "audio"] {
        let selected = period
            .children()
            .filter(|s| s.has_tag_name("AdaptationSet"))
            .flat_map(|s| s.children().filter(|r| r.has_tag_name("Representation")))
            .filter(|&r| {
                field(r, "mimeType")
                    .and_then(|v| v.split_once('/'))
                    .map(|(top, _)| top)
                    .or_else(|| field(r, "contentType"))
                    == Some(kind)
            })
            .max_by_key(|r| {
                r.attribute("bandwidth")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or_default()
            });
        let Some(r) = selected else { continue };
        let group = r.parent().context(text::need_muxed())?;
        let mime = field(r, "mimeType").unwrap_or(if kind == "audio" {
            "audio/mp4"
        } else {
            "video/mp4"
        });
        let ext = match mime {
            "video/mp4" => "mp4",
            "audio/mp4" => "m4a",
            "video/webm" => "webm",
            "audio/webm" => "weba",
            _ => bail!(text::need_muxed()),
        };
        let rate = r.required("bandwidth")?.parse::<u64>()?;
        let id = r.attribute("id").unwrap_or(kind);
        ensure!(safe(id), text::need_muxed());
        write!(
            out,
            r#"<AdaptationSet contentType="{kind}" mimeType="{mime}"><Representation id="{kind}" bandwidth="{rate}""#
        )?;
        for attr in [
            "codecs",
            "width",
            "height",
            "frameRate",
            "audioSamplingRate",
            "sar",
        ] {
            if let Some(v) = field(r, attr).filter(|v| safe(v)) {
                write!(out, r#" {attr}="{v}""#)?;
            }
        }
        out.push('>');
        let mut base = url.clone();
        for n in [root, period, group, r] {
            if let Some(b) = child(n, "BaseURL").and_then(|v| v.text()) {
                base = base.join(b.trim())?;
            }
        }
        let inherited = |tag| child(group, tag).or_else(|| child(period, tag));
        let list = child(r, "SegmentList").or_else(|| inherited("SegmentList"));
        let tmpl = child(r, "SegmentTemplate").or_else(|| inherited("SegmentTemplate"));
        if let Some(node) = list.or(tmpl) {
            let parent = if list.is_some() {
                inherited("SegmentList")
            } else {
                inherited("SegmentTemplate")
            };
            let attr = |name| {
                node.attribute(name)
                    .or_else(|| parent.and_then(|p| p.attribute(name)))
            };
            let timeline = Timeline::from(node, duration, parent)?;
            write!(
                out,
                r#"<SegmentList timescale="{}" presentationTimeOffset="{}"><SegmentTimeline>"#,
                timeline.scale, timeline.offset
            )?;
            for (at, d) in &timeline.starts {
                write!(out, r#"<S t="{at}" d="{d}"/>"#)?;
            }
            out.push_str("</SegmentTimeline>");
            if list.is_some() {
                if let Some(init) = child(node, "Initialization") {
                    let uri = base.join(init.attribute("sourceURL").unwrap_or(""))?;
                    let bytes = init.attribute("range").map(range).transpose()?;
                    let local = plan.add(uri, bytes, ext)?;
                    write!(out, r#"<Initialization sourceURL="{local}"/>"#)?;
                }
                let mut count = 0;
                for item in node.children().filter(|n| n.has_tag_name("SegmentURL")) {
                    let uri = base.join(item.attribute("media").unwrap_or(""))?;
                    let bytes = item.attribute("mediaRange").map(range).transpose()?;
                    let local = plan.add(uri, bytes, ext)?;
                    write!(out, r#"<SegmentURL media="{local}"/>"#)?;
                    count += 1;
                }
                ensure!(count == timeline.starts.len(), text::need_muxed());
            } else {
                let first = attr("startNumber").unwrap_or("1").parse::<u64>()?;
                if let Some(init) = attr("initialization") {
                    let uri = base.join(&substitute(init, id, rate, first, 0)?)?;
                    let local = plan.add(uri, None, ext)?;
                    write!(out, r#"<Initialization sourceURL="{local}"/>"#)?;
                }
                let media = attr("media").context(text::need_muxed())?;
                for (i, (time, _)) in timeline.starts.iter().enumerate() {
                    let n = first.checked_add(i as u64).context(text::need_muxed())?;
                    let uri = base.join(&substitute(media, id, rate, n, *time)?)?;
                    let local = plan.add(uri, None, ext)?;
                    write!(out, r#"<SegmentURL media="{local}"/>"#)?;
                }
            }
            out.push_str("</SegmentList>");
        } else {
            ensure!(base != *url, text::need_muxed());
            let local = plan.add(base, None, ext)?;
            write!(out, "<BaseURL>{local}</BaseURL>")?;
            if let Some(node) = child(r, "SegmentBase").or_else(|| inherited("SegmentBase")) {
                let (low, high) = range(node.required("indexRange")?)?;
                write!(out, r#"<SegmentBase indexRange="{low}-{high}">"#)?;
                if let Some(init) = child(node, "Initialization") {
                    ensure!(init.attribute("sourceURL").is_none(), text::need_muxed());
                    let (a, b) = range(init.required("range")?)?;
                    write!(out, r#"<Initialization range="{a}-{b}"/>"#)?;
                }
                out.push_str("</SegmentBase>");
            }
        }
        out.push_str("</Representation></AdaptationSet>");
        emitted = true;
    }
    ensure!(emitted, text::need_muxed());
    out.push_str("</Period></MPD>");
    plan.index.docs.insert("video.mpd".to_owned(), out);
    Ok(())
}
