//! Dance rooms also log individual queue operations and the current list of IDs.
//! Only consume the numeric payload of a recognized operation, never player data.
use crate::model::Source;

pub(super) fn song(tag: &str, id: u32) -> Option<Source> {
    if id == 0 {
        return None;
    }
    let raw = match tag {
        "pypydancequeue" => format!("http://api.pypy.dance/video?id={id}"),
        "wannadancequeue" => format!("http://api.udon.dance/Api/Songs/play?id={id}"),
        "dudufitqueue" | "dudufitdancequeue" => {
            format!("https://api.dudufit.dance/api/v1/videos/{id}")
        }
        _ => return None,
    };
    Source::parse(&raw, "").ok()
}

fn clock(line: &str) -> Option<&str> {
    let (time, rest) = line.strip_prefix('[')?.split_once(']')?;
    if time.len() != 8
        || !time.bytes().enumerate().all(|(i, b)| {
            if i == 2 || i == 5 {
                b == b':'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return None;
    }
    Some(rest.trim_start().strip_prefix(':')?.trim_start())
}

fn number(value: &str) -> Option<u32> {
    let value = value.trim();
    if !value.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub(super) fn event(line: &str) -> Option<(String, Vec<Source>)> {
    if let Some(ids) =
        line.strip_prefix("[VideoImageHandler] DownloadImageForDanceIds called with danceIds:")
    {
        // The leading -1 denotes an empty player, followed by queued tracks.
        let tracks = ids
            .split(',')
            .filter_map(number)
            .filter_map(|id| song("dudufitqueue", id))
            .collect();
        return Some(("dudufitqueue".into(), tracks));
    }
    let (tag, value) = if let Some(rest) = line.strip_prefix("[VideoQueueManager]") {
        let operation = clock(rest.trim_start()).unwrap_or(rest.trim_start());
        (
            "wannadancequeue",
            operation
                .strip_prefix("AddVideoQueueItem:")?
                .trim_start()
                .strip_prefix("danceId")?
                .trim_start()
                .strip_prefix('=')?,
        )
    } else {
        let operation = clock(line).unwrap_or(line);
        let id =
            if let Some(value) = operation.strip_prefix("[VideoQueueHandler.AddVideoQueueItem]") {
                value
                    .trim_start()
                    .strip_prefix("dance ID")?
                    .trim_start()
                    .strip_prefix('=')?
            } else {
                operation
                    .strip_prefix("[VideoQueueHandler.InstantiateNewQueueItemFromDanceId]")?
                    .trim_start()
                    .strip_prefix("instantiate new queue item from dance id ")?
            };
        ("dudufitqueue", id)
    };
    let id = number(value.split(',').next()?)?;
    Some((format!("{tag}.add"), vec![song(tag, id)?]))
}
