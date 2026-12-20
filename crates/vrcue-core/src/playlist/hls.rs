//! RFC 8216 VOD. Emit only parsed fields and our own relative resource paths.
//! Key-bearing and open-ended playlists must remain on the player's native path.
use super::{Plan, Resource, document};
use crate::{i18n::text, model::Preferences};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use url::Url;

type Fields<'a> = BTreeMap<&'a str, &'a str>;
fn fields(mut row: &str) -> Result<Fields<'_>> {
    let mut out = Fields::new();
    while !row.is_empty() {
        let (key, value) = row.split_once('=').context(text::need_muxed())?;
        let (parsed, rest) = if let Some(stripped) = value.strip_prefix('"') {
            let (field, tail) = stripped.split_once('"').context(text::need_muxed())?;
            (field, tail.strip_prefix(',').unwrap_or(tail))
        } else {
            value.split_once(',').unwrap_or((value, ""))
        };
        ensure!(out.insert(key.trim(), parsed).is_none(), text::need_muxed());
        row = rest.trim_start();
    }
    Ok(out)
}
pub(super) async fn parse(
    plan: &mut Plan,
    base: &Url,
    raw: &str,
    p: &Preferences,
    port: u16,
) -> Result<()> {
    let lines = raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    ensure!(
        lines.first() == Some(&"#EXTM3U")
            && !lines.iter().any(|s| s.starts_with("#EXT-X-SESSION-KEY:")),
        text::need_muxed()
    );
    if !lines.iter().any(|s| s.starts_with("#EXT-X-STREAM-INF:")) {
        return media(plan, base, raw, "video.m3u8", false);
    }
    let mut audio = Vec::new();
    let mut variants = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(attrs) = line.strip_prefix("#EXT-X-MEDIA:") {
            let params = fields(attrs)?;
            if params.get("TYPE") == Some(&"AUDIO") {
                audio.push(params);
            }
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let params = fields(attrs)?;
            let Some(url) = lines.get(i + 1).filter(|line| !line.starts_with('#')) else {
                continue;
            };
            let rate = params
                .get("BANDWIDTH")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or_default();
            if rate > 0 {
                variants.push((rate, params, *url));
            }
        }
    }
    let (rate, params, entry) = variants
        .into_iter()
        .max_by_key(|v| v.0)
        .context(text::need_muxed())?;
    let mut playlist = String::from("#EXTM3U\n#EXT-X-VERSION:7\n");
    let mut group = "";
    if let Some(key) = params.get("AUDIO") {
        let item = audio
            .into_iter()
            .filter(|v| v.get("GROUP-ID") == Some(key))
            .max_by_key(|v| v.get("DEFAULT") == Some(&"YES"))
            .context(text::need_muxed())?;
        if let Some(uri) = item.get("URI") {
            child(plan, base, uri, p, port, true).await?;
            playlist.push_str("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"main\",NAME=\"Audio\",DEFAULT=YES,AUTOSELECT=YES,URI=\"audio.m3u8\"\n");
            group = ",AUDIO=\"main\"";
        }
    }
    child(plan, base, entry, p, port, false).await?;
    playlist.push_str(&format!(
        "#EXT-X-STREAM-INF:BANDWIDTH={rate}{group}\nmain.m3u8\n"
    ));
    plan.index.docs.insert("video.m3u8".into(), playlist);
    Ok(())
}
async fn child(
    plan: &mut Plan,
    base: &Url,
    uri: &str,
    p: &Preferences,
    port: u16,
    audio: bool,
) -> Result<()> {
    let (url, r) = plan
        .get(
            Resource {
                url: base.join(uri)?,
                range: None,
            },
            p,
            port,
        )
        .await?;
    let data = document(r).await?;
    media(
        plan,
        &url,
        &data,
        if audio { "audio.m3u8" } else { "main.m3u8" },
        audio,
    )
}
fn extent(raw: &str, previous: Option<u64>) -> Result<(u64, u64)> {
    let (length, start) = if let Some((n, at)) = raw.split_once('@') {
        (n, at.parse()?)
    } else {
        (raw, previous.context(text::range_invalid())?)
    };
    let n = length.parse::<u64>()?;
    let end = start.checked_add(n).context(text::range_invalid())?;
    ensure!(n > 0, text::range_invalid());
    Ok((start, end - 1))
}
fn media(plan: &mut Plan, base: &Url, raw: &str, name: &str, audio: bool) -> Result<()> {
    let mut rows = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    ensure!(rows.next() == Some("#EXTM3U"), text::need_muxed());
    let mut duration = None;
    let mut range = None;
    let mut previous: Option<(Url, u64)> = None;
    let mut target = 0;
    let mut end = false;
    let mut count = 0;
    let mut sequence = 0;
    let mut init = false;
    let mut body = String::new();
    for line in rows {
        if let Some(key) = line.strip_prefix("#EXT-X-KEY:") {
            ensure!(
                fields(key)?.get("METHOD") == Some(&"NONE"),
                text::need_muxed()
            );
        } else if let Some(value) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = fields(value)?;
            let url = base.join(attrs.get("URI").context(text::need_muxed())?)?;
            let bytes = attrs
                .get("BYTERANGE")
                .map(|v| extent(v, None))
                .transpose()?;
            let local = plan.add(url, bytes, if audio { "m4a" } else { "mp4" })?;
            init = true;
            body.push_str(&format!("#EXT-X-MAP:URI=\"{local}\"\n"));
        } else if let Some(n) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target = n.parse::<u64>()?;
        } else if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = n.parse::<u64>()?;
        } else if let Some(d) = line.strip_prefix("#EXTINF:") {
            let seconds = d.split(',').next().unwrap_or("").trim().parse::<f64>()?;
            ensure!(
                seconds.is_finite() && seconds > 0.0 && duration.is_none(),
                text::need_muxed()
            );
            duration = Some(seconds);
        } else if let Some(bytes) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = Some(bytes);
        } else if line == "#EXT-X-DISCONTINUITY" {
            body.push_str("#EXT-X-DISCONTINUITY\n");
        } else if line == "#EXT-X-ENDLIST" {
            end = true;
        } else if line.starts_with("#EXT-X-STREAM-INF:")
            || line.starts_with("#EXT-X-SESSION-KEY:")
            || line.starts_with("#EXT-X-GAP")
            || line.starts_with("#EXT-X-I-FRAMES-ONLY")
        {
            bail!(text::need_muxed())
        } else if !line.starts_with('#') {
            ensure!(!end && !line.contains("{$"), text::need_muxed());
            let url = base.join(line)?;
            let offset = previous.as_ref().filter(|(u, _)| u == &url).map(|p| p.1);
            let bytes = range
                .take()
                .map(|value| extent(value, offset))
                .transpose()?;
            previous = bytes.map(|(_, b)| (url.clone(), b + 1));
            let ext = match url
                .path()
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "mp3" => "mp3",
                "aac" => "aac",
                "ts" => "ts",
                _ if audio && init => "m4a",
                _ if init => "m4s",
                _ if audio => "aac",
                _ => "ts",
            };
            let local = plan.add(url, bytes, ext)?;
            let secs = duration.take().context(text::need_muxed())?;
            body.push_str(&format!("#EXTINF:{secs},\n{local}\n"));
            count += 1;
            ensure!(count <= super::MAX_PARTS, text::video_too_large());
        }
    }
    ensure!(
        end && count > 0 && target > 0 && duration.is_none() && range.is_none(),
        text::need_muxed()
    );
    plan.index.docs.insert(name.into(),format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n#EXT-X-PLAYLIST-TYPE:VOD\n{body}#EXT-X-ENDLIST\n"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_and_attribute_lists() {
        assert_eq!(extent("5@8", None).unwrap(), (8, 12));
        assert_eq!(extent("5", Some(13)).unwrap(), (13, 17));
        assert!(extent("0@1", None).is_err());
        assert!(extent("1", None).is_err());
        let v = fields(r#"TYPE=AUDIO,CODECS="abc,xyz",URI="audio/stream.m3u8?a=1&b=2""#).unwrap();
        assert_eq!(v["CODECS"], "abc,xyz");
        assert_eq!(v["URI"], "audio/stream.m3u8?a=1&b=2");
    }
}
