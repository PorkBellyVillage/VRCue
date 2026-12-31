//! Narrow protocol used by the resolver. No management commands or network ports.
use serde::{Deserialize, Serialize};
use url::Url;

pub const CHECK: &str = "vrcue:check";
pub const LIMIT: usize = 64 * 1024;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub explicit: Vec<String>,
    pub suffix: Vec<String>,
    pub restricted: bool,
}
pub const LOOPBACK: &str = "127.0.0.1";
pub const LEGACY: &str = "localhost.youtube.com";

impl Access {
    pub fn allows(&self, host: &str) -> bool {
        !self.restricted
            || self.explicit.iter().any(|d| d == host)
            || self
                .suffix
                .iter()
                .any(|suffix| host.ends_with(suffix) && host.len() > suffix.len())
    }
    pub fn endpoint(&self) -> Option<&'static str> {
        if self.allows(LOOPBACK) {
            return Some(LOOPBACK);
        }
        if self.allows("localhost") {
            return Some("localhost");
        }
        (self.allows(LEGACY) && crate::integration::alias_ready()).then_some(LEGACY)
    }
    pub fn permits_local(&self) -> bool {
        self.endpoint().is_some()
    }
    pub fn accepts_link(&self, link: &str) -> bool {
        self.endpoint().is_some_and(|host| valid_link(link, host))
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub input: String,
    pub access: Access,
    /// Single HTTP media URL emitted by the original resolver, never CLI options.
    pub resolved: Option<String>,
    #[serde(default)]
    pub login_required: bool,
}
impl Request {
    pub fn can_wake(&self) -> bool {
        self.access.permits_local()
            && public_http(&self.input)
                .is_some_and(|u| u.host_str().is_some_and(|h| self.access.allows(h)))
    }
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ExtractionRoute {
    Inherit,
    Direct,
    Proxy(String),
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Local(String),
    Extract { id: String, route: ExtractionRoute },
    Original,
    Ready,
}

pub fn public_http(raw: &str) -> Option<Url> {
    if raw.len() > 8192 || raw.chars().any(|c| c.is_control() || c == '\\') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?.trim_end_matches('.');
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || !host.contains('.')
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || matches!(host, "localhost.youtube.com" | "local.youtube.com")
    {
        return None;
    }
    if let url::Host::Ipv4(ip) = url.host()? {
        let o = ip.octets();
        if ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_broadcast()
            || ip.is_multicast()
            || ip.is_unspecified()
            || o[0] == 0
            || (o[0] == 100 && (64..128).contains(&o[1]))
        {
            return None;
        }
    }
    Some(url)
}
pub fn media_extension(ext: &str) -> bool {
    matches!(
        ext,
        "m3u8"
            | "mpd"
            | "mp4"
            | "webm"
            | "mkv"
            | "mov"
            | "ts"
            | "avi"
            | "flv"
            | "mpeg"
            | "ogv"
            | "wmv"
            | "m4v"
    )
}
pub fn media_file(file: &str) -> bool {
    file.strip_prefix("video.").is_some_and(media_extension)
}
pub fn local_link(s: &str) -> bool {
    valid_link(s, LOOPBACK)
}
fn valid_link(s: &str, host: &str) -> bool {
    let Some((port, tail)) = s
        .strip_prefix(&format!("http://{host}:"))
        .and_then(|s| s.split_once("/media/"))
    else {
        return false;
    };
    let Some((token, file)) = tail.split_once('/') else {
        return false;
    };
    port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|p| p > 0)
        && token.len() == 32
        && token.bytes().all(|b| b.is_ascii_hexdigit())
        && media_file(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_alias_must_be_unambiguous_and_local() {
        use crate::integration::has_mapping;
        assert!(has_mapping(
            b"127.0.0.1 localhost LOCALHOST.youtube.com # alias\r\n"
        ));
        assert!(!has_mapping(b"# 127.0.0.1 localhost.youtube.com"));
        assert!(!has_mapping(b"127.0.0.1 localhost.youtube.com.invalid"));
        assert!(!has_mapping(
            b"127.0.0.1 localhost.youtube.com\n203.0.113.1 localhost.youtube.com."
        ));
        let access = Access {
            restricted: true,
            explicit: vec!["localhost".into()],
            suffix: vec![".youtube.com".into()],
        };
        assert_eq!(access.endpoint(), Some("localhost"));
        let link = "http://localhost:12345/media/0123456789abcdef0123456789abcdef/video.mp4";
        assert!(access.accepts_link(link));
        assert!(!Access::default().accepts_link(link));
        assert!(!access.accepts_link(&link.replace("localhost", "localhost@example.net")));
    }
    #[test]
    fn restrict_domains_and_results() {
        let a = Access {
            restricted: true,
            explicit: vec!["abc.test".into()],
            suffix: vec![".media.test".into()],
        };
        assert!(a.allows("img.media.test") && a.allows("abc.test"));
        assert!(!a.allows("notmedia.test") && !a.allows("abc.test.evil.com") && !a.permits_local());
        assert!(public_http("https://cdn.example.com/file").is_some());
        for url in [
            "file:///tmp",
            "http://localhost",
            "http://169.254.169.254",
            "http://127.1",
            "http://[::1]",
            "http://user:pass@x.org/a",
            "https://example.org\n",
        ] {
            assert!(public_http(url).is_none());
        }
        let good = "http://127.0.0.1:12345/media/0123456789abcdef0123456789abcdef/video.mp4";
        assert!(local_link(good));
        for bad in [
            good.replace("127.0.0.1", "127.0.0.1@example.org"),
            good.replace("12345", "0"),
            format!("{good}\n"),
            format!("{good}?cmd=x"),
        ] {
            assert!(!local_link(&bad));
        }
    }
}
