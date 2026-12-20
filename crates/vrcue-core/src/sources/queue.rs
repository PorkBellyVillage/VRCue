//! Public, structured video queue messages. Never scan ordinary lines for links.
mod dance;
mod public;
use crate::model::Source;
use serde_json::Value;
use vrcue_bridge::protocol::public_http;

fn field<'a>(item: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|k| {
        item.get(k)?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}
fn track(tag: &str, item: &Value) -> Option<Source> {
    let title = field(
        item,
        &["videoName", "videoTitle", "title", "songName", "name"],
    )
    .unwrap_or("");
    let raw = item.as_str().or_else(|| {
        field(
            item,
            &[
                "url",
                "videoUrl",
                "videoURL",
                "URL",
                "link",
                "uri",
                "video_url",
                "sourceUrl",
                "mediaUrl",
                "playUrl",
                "vrcUrl",
                "streamUrl",
            ],
        )
    });
    let url = if let Some(raw) = raw {
        raw.trim().to_owned()
    } else if tag.starts_with("youtube") {
        format!("https://youtu.be/{}", field(item, &["videoId", "id"])?)
    } else {
        let key = match tag {
            "pypydancequeue" => item.get("songNum")?,
            "wannadancequeue" | "dudufitqueue" | "dudufitdancequeue" => item
                .get("danceId")
                .or_else(|| item.get("songId"))
                .or_else(|| item.get("songNum"))
                .or_else(|| item.get("id"))?,
            _ => return None,
        };
        let id = key.as_u64().or_else(|| key.as_str()?.parse().ok())?;
        let mut source = dance::song(tag, u32::try_from(id).ok()?)?;
        if !title.is_empty() {
            source.title = title
                .chars()
                .filter(|c| !c.is_control())
                .take(140)
                .collect();
        }
        return Some(source);
    };
    public_http(&url)?;
    Source::parse(&url, title).ok()
}

pub fn parse(line: &str) -> Option<(String, Vec<Source>)> {
    let line = if let Some(rest) = line.strip_prefix("<color=") {
        let (color, body) = rest.split_once('>')?;
        if color.len() > 20
            || color.is_empty()
            || !color
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'#')
        {
            return None;
        }
        body.strip_suffix("</color>").unwrap_or(body).trim()
    } else {
        line
    };
    if let Some(event) = dance::event(line) {
        return Some(event);
    }
    public::parse(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_links_and_known_numbers_only() {
        let (_, songs) = parse(r#"[PyPyDanceQueue] [{"songNum":5,"videoName":"Track","playerName":"ignored"},{"songNum":0},{"songNum":6,"url":"http://127.0.0.1/"},{"songNum":7,"url":"https://v.example.org/other.mp4"},null,{"songNum":8}]"#).unwrap();
        assert_eq!(songs.len(), 3);
        assert_eq!(songs[0].title, "Track");
        assert_eq!(songs[1].host, "v.example.org");
        assert_eq!(
            parse(r#"[WannaDanceQueue] [{"songId":"9"}]"#).unwrap().1[0].host,
            "api.udon.dance"
        );
        let (_, songs) = parse(r#"[Video Playback] Queue: {"items":["https://youtu.be/AAAAAAAAAAA",{"videoUrl":"https://cdn.test/video.m3u8"},{"id":3},"http://192.168.0.1/admin","file:///tmp"]}"#).unwrap();
        assert_eq!(songs.len(), 2);
        assert!(songs[0].youtube);
        assert!(parse(r#"[Chat] [VideoQueue] ["https://a.org/"]"#).is_none());
        assert!(parse("[MyQueue] [").is_none());
    }
}
