//! Queue formats shared by worlds. An explicit queue field or operation must
//! precede a URL. Never follow links in chat, titles, covers, or removed items.
use super::{Source, Value, track};
use regex::Regex;
use std::sync::LazyLock;

fn normalized(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-' | '.'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
fn queue_key(key: &str) -> bool {
    matches!(
        key,
        "queue"
            | "playlist"
            | "videoqueue"
            | "videoqueueitems"
            | "playqueue"
            | "songqueue"
            | "videoplaylist"
            | "queuedvideos"
            | "upnext"
            | "queueitems"
            | "待播放"
            | "播放列表"
            | "待播放列表"
            | "播放队列"
            | "再生リスト"
            | "キュー"
    )
}
fn queue_tag(tag: &str) -> bool {
    tag.ends_with("queue") || tag.ends_with("playlist") || queue_key(tag)
}

static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?ix)^(?:(?:on|sync|update[d]?|set|add(?:ed)?(?:video|item)?(?:to)?)?[\x20_.-]*(?:(?:video|song|play)[\x20_.-]*)?(?:queue[d]?|playlist|enqueue|up[\x20_-]?next)(?:[\x20_.-]*(?:add(?:ed)?|update[d]?|items?|videos?|urls?|sync|snapshot|changed|push|append))?|(?:添加到|加入|更新)?(?:待播放列表|播放队列|播放列表|待播放|再生リスト|キュー))\s*(?:[:：=]|\(|\[|\{|\s)").unwrap()
});
static URL_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)^(?:[-#\d.,\]\s]+)?(?:(?:add(?:ed)?|push|append|enqueue)\s*[:=]?\s*)?(?:(?:video[ _-]?)?(?:url|link|uri|source)\s*[:=]\s*)?(?:vrcurl\(\s*)?['"]?(https?://[^\s"'<>]+)"#).unwrap()
});

fn collect(tag: &str, item: &Value, inside: bool, out: &mut Vec<Source>) {
    match item {
        Value::Array(values) => {
            for value in values {
                collect(tag, value, inside, out);
            }
        }
        Value::Object(map) => {
            if let Some(op) = super::field(item, &["action", "op", "event", "type"])
                && ["remove", "delete", "clear", "dequeue", "skip"]
                    .iter()
                    .any(|k| normalized(op).contains(k))
            {
                return;
            }
            let mut list = false;
            for (key, value) in map {
                let key = normalized(key);
                let explicit = queue_key(&key);
                let wrapper = matches!(key.as_str(), "data" | "payload" | "state" | "result");
                let nested = matches!(
                    key.as_str(),
                    "items"
                        | "item"
                        | "songs"
                        | "tracks"
                        | "entries"
                        | "videos"
                        | "video"
                        | "urls"
                        | "links"
                        | "sources"
                        | "media"
                        | "entry"
                );
                if explicit || wrapper || (inside && nested) {
                    collect(tag, value, inside || explicit, out);
                    list = true;
                }
            }
            if inside
                && !list
                && let Some(src) = track(tag, item)
            {
                out.push(src);
            }
        }
        Value::String(_) if inside => {
            if let Some(src) = track(tag, item) {
                out.push(src);
            }
        }
        _ => {}
    }
}

pub(super) fn parse(line: &str) -> Option<(String, Vec<Source>)> {
    let mut body = line;
    let mut tag = String::new();
    let mut marked = false;
    for _ in 0..4 {
        let Some((label, rest)) = body.strip_prefix('[').and_then(|v| v.split_once(']')) else {
            break;
        };
        if label.len() > 96 || label.contains(['"', '{', '[', '/']) || label.trim().is_empty() {
            break;
        }
        let label = normalized(label);
        if [
            "chat",
            "message",
            "avatar",
            "download",
            "assetbundle",
            "telemetry",
            "image",
            "stringload",
            "remove",
            "delete",
            "dequeue",
            "clear",
            "skip",
        ]
        .iter()
        .any(|v| label.contains(v))
        {
            return None;
        }
        if !marked {
            marked = queue_tag(&label);
            tag = label;
        }
        body = rest
            .trim_start()
            .strip_prefix("</color>")
            .unwrap_or(rest.trim_start())
            .trim_start();
    }
    if let Some(action) = ACTION.find(body) {
        let prefix = action.as_str().trim_end_matches(['[', '{']);
        body = body[prefix.len()..].trim_start();
        marked = true;
    }
    let raw = body.trim_start_matches([' ', '\t', ':', '：', '=']);
    let mut out = vec![];
    if raw.starts_with(['[', '{']) {
        let value: Value = serde_json::from_str(raw).ok()?;
        collect(&tag, &value, marked, &mut out);
        if !marked && out.is_empty() {
            return None;
        }
    } else if marked {
        let url = URL_FIELD.captures(raw)?.get(1)?.as_str();
        let url = url.trim_end_matches([',', ';', ']']);
        let url = if raw.contains('(') && !url.contains('(') {
            url.trim_end_matches(')')
        } else {
            url
        };
        out.push(track(&tag, &Value::String(url.to_owned()))?);
    } else {
        return None;
    }
    Some((tag, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_world_logs_need_an_explicit_queue_and_public_media() {
        for line in [
            r#"[Example] [Player] Playlist updated: {"data":{"items":[{"sourceUrl":"https://media.test/play/7"}]}}"#,
            r#"[任意播放器] {"state":{"video_queue":[{"video":{"video_url":"https://media.test/play/7"}}]}}"#,
            r#"[Udon] [Example] AddToQueue: url=https://media.test/play/7"#,
            r#"[场景] 待播放列表：[{"url":"https://media.test/play/7","thumbnailUrl":"https://cover.test/a"}]"#,
            r#"[Next] Enqueue(VRCUrl("https://media.test/play/7"))"#,
            r#"{"playlist":[{"url":"https://media.test/play/7"}]}"#,
        ] {
            let entries = parse(line).unwrap_or_else(|| panic!("{line}")).1;
            assert_eq!(entries.len(), 1, "{line}");
            assert_eq!(entries[0].host, "media.test");
        }
        for line in [
            r#"[Chat] [Queue] https://media.test/a"#,
            r#"[Player] Info: Queue: https://media.test/a"#,
            r#"[VideoQueue] Remove: https://media.test/a"#,
            r#"[VideoQueue] [{"action":"remove","url":"https://media.test/a"}]"#,
            r#"[List] {"queue":[{"thumbnailUrl":"https://media.test/a","title":"https://media.test/b"}]}"#,
            r#"[Video Playback] URL 'https://test.org' resolved to 'https://other.org'"#,
            r#"[String Download] Queue: https://test.org"#,
            r#"[Example] playlist: https://127.0.0.1/admin"#,
            r#"[Player] {"items":[{"url":"https://media.test/a"}]}"#,
        ] {
            assert!(
                parse(line).is_none_or(|(_, items)| items.is_empty()),
                "{line}"
            );
        }
    }
}
