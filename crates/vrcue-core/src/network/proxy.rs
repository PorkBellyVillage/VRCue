//! Resolve one upstream route per destination, including cross-host redirects.
use crate::i18n::text;
use crate::model::Preferences;
use anyhow::{Context, Result, bail, ensure};
use std::net::IpAddr;
use url::Url;

fn bypass(list: &str, host: &str) -> bool {
    list.split([';', ',', ' '])
        .filter(|p| !p.is_empty())
        .any(|pattern| {
            let p = pattern.to_ascii_lowercase();
            if p == "<local>" {
                return !host.contains('.') && !host.contains(':');
            }
            let pat = regex::escape(&p).replace(r"\*", ".*").replace(r"\?", ".");
            regex::Regex::new(&format!("^{pat}$")).is_ok_and(|r| r.is_match(host))
        })
}
fn parse_spec(spec: &str, url: &Url) -> Result<Option<String>> {
    if spec.is_empty() {
        return Ok(None);
    }
    let mut fallback = None;
    let mut chosen = None;
    for token in spec.split([';', ' ']).filter(|s| !s.is_empty()) {
        match token.split_once('=') {
            Some((proto, value)) if proto.eq_ignore_ascii_case(url.scheme()) => {
                chosen = Some(value.to_string());
                break;
            }
            Some(("socks", value)) => fallback = Some(format!("socks5h://{value}")),
            None if fallback.is_none() => fallback = Some(token.into()),
            _ => {}
        }
    }
    let Some(value) = chosen.or(fallback) else {
        return Ok(None);
    };
    let value = if value.contains("://") {
        value
    } else {
        format!("http://{value}")
    };
    let u = Url::parse(&value).context(text::system_proxy_url())?;
    ensure!(
        matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h")
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none(),
        text::system_proxy_type()
    );
    Ok(Some(value))
}

#[cfg(windows)]
fn system(url: &Url) -> Result<Option<String>> {
    use std::ptr::null;
    use windows_sys::Win32::{Foundation::GlobalFree, Networking::WinHttp::*};
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    // All non-null strings are allocated by WinHTTP and owned by this call.
    unsafe fn take(ptr: *mut u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        unsafe {
            let mut n = 0;
            while *ptr.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, n));
            GlobalFree(ptr.cast());
            s
        }
    }
    unsafe {
        let mut cfg = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        ensure!(
            WinHttpGetIEProxyConfigForCurrentUser(&mut cfg) != 0,
            text::system_proxy_read()
        );
        let mut spec = take(cfg.lpszProxy);
        let mut skip = take(cfg.lpszProxyBypass);
        let pac = take(cfg.lpszAutoConfigUrl);
        let auto = cfg.fAutoDetect != 0;
        if !pac.is_empty() || (auto && spec.is_empty()) {
            let handle = WinHttpOpen(
                wide("VRCue").as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            );
            ensure!(!handle.is_null(), text::system_proxy_init());
            let mut options = WINHTTP_AUTOPROXY_OPTIONS::default();
            let url_w = wide(url.as_str());
            let script_w = wide(&pac);
            if pac.is_empty() {
                options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
                options.dwAutoDetectFlags =
                    WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
            } else {
                options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
                options.lpszAutoConfigUrl = script_w.as_ptr();
            }
            let mut info = WINHTTP_PROXY_INFO::default();
            let ok = WinHttpGetProxyForUrl(handle, url_w.as_ptr(), &mut options, &mut info);
            let error = std::io::Error::last_os_error().raw_os_error();
            WinHttpCloseHandle(handle);
            if ok != 0 {
                spec = take(info.lpszProxy);
                skip = take(info.lpszProxyBypass);
                if info.dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY {
                    return Ok(None);
                }
                ensure!(!spec.is_empty(), text::system_proxy_script());
            } else if !pac.is_empty() || error != Some(12180) {
                bail!(text::system_proxy_failed());
            }
        }
        if bypass(&skip, url.host_str().unwrap_or_default()) {
            return Ok(None);
        }
        parse_spec(&spec, url)
    }
}
#[cfg(not(windows))]
fn system(_url: &Url) -> Result<Option<String>> {
    bail!(text::system_proxy_windows())
}

pub async fn route(p: &Preferences, url: &Url, listen: u16) -> Result<Option<String>> {
    if is_loopback(url) {
        ensure!(
            url.port_or_known_default() != Some(listen),
            text::proxy_loop()
        );
        return Ok(None);
    }
    let proxy = match p.proxy.as_str() {
        "direct" => None,
        "manual" => Some(format!(
            "{}://{}:{}",
            if p.protocol == "socks5" {
                "socks5h"
            } else {
                "http"
            },
            p.host,
            p.port
        )),
        _ => {
            let u = url.clone();
            tokio::task::spawn_blocking(move || system(&u)).await??
        }
    };
    if let Some(ref s) = proxy {
        let px = Url::parse(s)?;
        ensure!(
            !(is_loopback(&px) && px.port_or_known_default() == Some(listen)),
            text::system_proxy_loop()
        );
    }
    Ok(proxy)
}
pub(crate) fn is_loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "[::1]"))
        || url
            .host_str()
            .and_then(|h| h.parse::<IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn win_proxy_rules() {
        assert!(bypass("<local>;*.test;192.168.*", "cdn.test"));
        assert!(!bypass("*.test", "cdn.tester"));
        let u = Url::parse("https://example.com").unwrap();
        assert_eq!(
            parse_spec("http=proxy:80;https=proxy:10808", &u)
                .unwrap()
                .as_deref(),
            Some("http://proxy:10808")
        );
    }
}
