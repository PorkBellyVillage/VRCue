//! Coordinate separate VRChat resolver processes without a persistent lock file.
//! A contender checks the host again before launching a second extractor.
//! The mutex is released when the owning thread exits, including abnormal exit.
use crate::protocol::ExtractionRoute;
use std::{process::Command, ptr};
use url::Url;
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    },
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
};

pub(super) struct Turn {
    handle: HANDLE,
    pub recheck: bool,
}
impl Turn {
    pub fn acquire(id: &str) -> Option<Self> {
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let key = format!(r"Local\VRCue-resolve-{id}")
            .encode_utf16()
            .chain([0])
            .collect::<Vec<_>>();
        // SAFETY: key lives until CreateMutexW returns. A new mutex is owned by
        // this thread. An existing one must be acquired, even if abandoned.
        unsafe {
            let handle = CreateMutexW(ptr::null(), 1, key.as_ptr());
            if handle.is_null() {
                return None;
            }
            let recheck = GetLastError() == ERROR_ALREADY_EXISTS;
            if recheck
                && !matches!(
                    WaitForSingleObject(handle, 30_000),
                    WAIT_OBJECT_0 | WAIT_ABANDONED
                )
            {
                CloseHandle(handle);
                return None;
            }
            Some(Self { handle, recheck })
        }
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: Turn owns one successful acquisition and cannot cross threads.
        unsafe {
            ReleaseMutex(self.handle);
            CloseHandle(self.handle);
        }
    }
}

/// Apply only to the delegated public extraction. The game, the parent and
/// ordinary offline fallback keep their own proxy configuration.
pub(super) fn configure(cmd: &mut Command, route: &ExtractionRoute) {
    let proxy = match route {
        ExtractionRoute::Inherit => return,
        ExtractionRoute::Direct => None,
        ExtractionRoute::Proxy(raw) => {
            let Ok(url) = Url::parse(raw) else { return };
            if !matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || !matches!(url.path(), "" | "/")
                || url.query().is_some()
                || url.fragment().is_some()
                || raw.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return;
            }
            Some(raw)
        }
    };
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
        cmd.env_remove(key);
    }
    if let Some(raw) = proxy {
        cmd.env("HTTP_PROXY", raw)
            .env("HTTPS_PROXY", raw)
            .env("ALL_PROXY", raw)
            .env("NO_PROXY", "localhost,127.0.0.1,::1");
    } else {
        cmd.env("NO_PROXY", "*");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delegated_network_settings_are_scoped_to_the_child() {
        let mut cmd = Command::new("unused");
        configure(&mut cmd, &ExtractionRoute::Inherit);
        assert!(cmd.get_envs().next().is_none());
        for v in [
            "file:///tmp/test",
            "http://secret@127.0.0.1:8080",
            "http://127.0.0.1?param=1",
        ] {
            configure(&mut cmd, &ExtractionRoute::Proxy(v.into()));
            assert!(cmd.get_envs().next().is_none());
        }
        let proxy = "http://127.0.0.1:8010";
        configure(&mut cmd, &ExtractionRoute::Proxy(proxy.into()));
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "HTTPS_PROXY" && v == Some(proxy.as_ref()))
        );
        configure(&mut cmd, &ExtractionRoute::Direct);
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "NO_PROXY" && v == Some("*".as_ref()))
        );
    }
    #[test]
    fn only_a_second_owner_rechecks() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let first = Turn::acquire(&id).unwrap();
        assert!(!first.recheck);
        // Windows grants a second acquisition on the owning thread.
        let second = Turn::acquire(&id).unwrap();
        assert!(second.recheck);
        drop(second);
        drop(first);
        assert!(!Turn::acquire(&id).unwrap().recheck);
        assert!(Turn::acquire("bad id").is_none());
    }
}
