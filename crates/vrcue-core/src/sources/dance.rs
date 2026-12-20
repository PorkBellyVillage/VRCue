//! Provider labels and media identity.
use url::Url;

pub fn identify(url: &Url) -> Option<(&'static str, String)> {
    if url.host_str()? == "api.dudufit.dance" {
        let id = url.path().strip_prefix("/api/v1/videos/")?;
        if !id.bytes().all(|c| c.is_ascii_digit()) || id.parse::<u32>().ok()? == 0 {
            return None;
        }
        return Some(("DuDuFit", id.to_owned()));
    }
    let name = match url.host_str()? {
        "api.pypy.dance" | "jd.pypy.moe" => "PyPyDance",
        "api.udon.dance" | "api.wannadance.online" => "WannaDance",
        _ => return None,
    };
    let song_route = url.host_str() == Some("api.udon.dance") && url.path() == "/Api/Songs/play";
    if !song_route && !matches!(url.path(), "/video" | "/video/") {
        return None;
    }
    let mut ids = url.query_pairs().filter(|(k, _)| k == "id");
    let id = ids.next()?.1;
    if ids.next().is_some()
        || !(1..=16).contains(&id.len())
        || !id.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some((name, id.into_owned()))
}

/// Only confirmed mirror selectors are interchangeable. Keep the
/// actual request URL intact, including the player's choice of CDN. Unknown
/// parameters (e.g. quality or authorization) remain part of the identity.
pub fn song_identity(url: &Url, id: &str) -> Option<String> {
    if url.host_str() == Some("api.dudufit.dance")
        && url.scheme() == "https"
        && url.port().is_none()
        && url.path() == format!("/api/v1/videos/{id}")
        && matches!(url.query(), None | Some("cdn=jpn"))
    {
        // Preserve the key of previously cached room URLs. Only the confirmed
        // mirror is equivalent. The network request keeps its original URL.
        return Some(format!(
            "https://api.dudufit.dance/api/v1/videos/{id}?cdn=jpn"
        ));
    }
    if url.host_str() != Some("api.udon.dance")
        || url.port().is_some()
        || url.path() != "/Api/Songs/play"
    {
        return None;
    }
    let mut node = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "id" if value == id => (),
            "node"
                if !node
                    && (1..=8).contains(&value.len())
                    && value.bytes().all(|c| c.is_ascii_alphabetic()) =>
            {
                node = true
            }
            _ => return None,
        }
    }
    let mut canonical = url.clone();
    canonical.set_query(Some(&format!("id={id}")));
    Some(canonical.to_string())
}
