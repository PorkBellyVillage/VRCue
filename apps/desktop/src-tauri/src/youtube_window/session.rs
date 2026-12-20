//! Read only VRCue's own WebView2 profile via the supported cookie API.
//! Secrets travel on the verified manager pipe, never through frontend IPC.
use super::*;
use std::time::Duration;
use tokio::sync::oneshot;
use vrcue_runtime::{Client, Op};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2_2, ICoreWebView2CookieList,
};
use webview2_com::{GetCookiesCompletedHandler, take_pwstr};
use windows_core::{PWSTR, w};
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const SYNC_LABEL: &str = "youtube-sync";
thread_local! {
    static TEMP: RefCell<Option<(Window, WebView)>> = const { RefCell::new(None) };
}
fn profile() -> Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?
        .with_file_name("Data")
        .join("YouTubeWebView"))
}
fn controller(app: &AppHandle, refresh: bool) -> Result<ICoreWebView2> {
    if let Some(view) = PAGE.with_borrow(|p| p.as_ref().map(WebViewExtWindows::webview)) {
        return Ok(view);
    }
    if let Some(view) = TEMP.with_borrow(|p| p.as_ref().map(|(_, p)| p.webview())) {
        return Ok(view);
    }
    let dir = profile()?;
    ensure!(dir.is_dir(), "No VRCue web session");
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let label = format!(
        "{SYNC_LABEL}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let window = WindowBuilder::new(app, label)
        .visible(false)
        .focused(false)
        .build()?;
    let result = (|| {
        let mut context = WebContext::new(Some(dir));
        let page = restricted(WebViewBuilder::new_with_web_context(&mut context))
            .with_visible(false)
            .with_focused(false)
            .with_navigation_handler(|url| url == "about:blank" || site(&url).is_some())
            .build(&window)?;
        harden(&page)?;
        if refresh {
            page.load_url(HOME)?;
        }
        let controller = page.webview();
        TEMP.with(|p| p.replace(Some((window.clone(), page))));
        Ok(controller)
    })();
    if result.is_err() {
        let _ = window.destroy();
    }
    result
}
fn collect(list: &ICoreWebView2CookieList) -> windows_core::Result<String> {
    // All COM calls execute on the owning STA. Strings are copied and freed
    // using the WebView2 allocator before sending the bounded text to Rust.
    unsafe {
        let mut count = 0;
        list.Count(&mut count)?;
        let mut rows = Vec::new();
        for index in 0..count.min(1024) {
            let item = list.GetValueAtIndex(index)?;
            let mut field = PWSTR::null();
            item.Domain(&mut field)?;
            let domain = take_pwstr(field);
            if !matches!(
                domain.as_str(),
                ".youtube.com" | "youtube.com" | "www.youtube.com" | ".www.youtube.com"
            ) {
                continue;
            }
            item.Name(&mut field)?;
            let name = take_pwstr(field);
            item.Value(&mut field)?;
            let value = take_pwstr(field);
            item.Path(&mut field)?;
            let path = take_pwstr(field);
            if [&domain, &name, &value, &path]
                .iter()
                .any(|s| s.contains(['\t', '\n', '\r', '\0']))
            {
                continue;
            }
            let mut expiry = 0.;
            let mut http = false.into();
            let mut secure = false.into();
            let mut session = false.into();
            item.Expires(&mut expiry)?;
            item.IsHttpOnly(&mut http)?;
            item.IsSecure(&mut secure)?;
            item.IsSession(&mut session)?;
            let expiry = if session.as_bool() {
                0
            } else {
                expiry.max(0.) as u64
            };
            if expiry != 0
                && expiry
                    <= std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
            {
                continue;
            }
            rows.push(format!(
                "{}{domain}\t{}\t{path}\t{}\t{expiry}\t{name}\t{value}",
                if http.as_bool() { "#HttpOnly_" } else { "" },
                if domain.starts_with('.') {
                    "TRUE"
                } else {
                    "FALSE"
                },
                if secure.as_bool() { "TRUE" } else { "FALSE" }
            ));
        }
        rows.sort();
        Ok(format!(
            "# Netscape HTTP Cookie File\n{}\n",
            rows.join("\n")
        ))
    }
}
fn request(view: ICoreWebView2, tx: oneshot::Sender<Option<String>>) -> Result<()> {
    unsafe {
        view.cast::<ICoreWebView2_2>()?
            .CookieManager()?
            .GetCookies(
                w!("https://www.youtube.com/"),
                &GetCookiesCompletedHandler::create(Box::new(move |code, list| {
                    let value = code
                        .ok()
                        .and(list)
                        .and_then(|list| collect(&list).ok())
                        .filter(|s| s.len() < 256 * 1024);
                    let _ = tx.send(value);
                    Ok(())
                })),
            )?;
    }
    Ok(())
}
pub async fn read(app: &AppHandle, refresh: bool) -> Option<String> {
    if remote_debugging() {
        return None;
    }
    let _one = SERIAL.lock().await;
    let (created, ready) = oneshot::channel();
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let ok = controller(&owner, refresh).is_ok();
        let _ = created.send(ok);
    })
    .ok()?;
    if !ready.await.ok()? {
        return None;
    }
    if refresh {
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    let (tx, rx) = oneshot::channel();
    app.run_on_main_thread(move || {
        let view = PAGE
            .with_borrow(|p| p.as_ref().map(WebViewExtWindows::webview))
            .or_else(|| TEMP.with_borrow(|p| p.as_ref().map(|(_, p)| p.webview())));
        if let Some(view) = view {
            let _ = request(view, tx);
        }
    })
    .ok()?;
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
    let (tx, rx) = oneshot::channel();
    let _ = app.run_on_main_thread(move || {
        if let Some((window, view)) = TEMP.with(|p| p.take()) {
            drop(view);
            let _ = window.destroy();
        }
        let _ = tx.send(());
    });
    let _ = rx.await;
    result
}
pub async fn connected(app: &AppHandle) -> bool {
    let Some(client) = app.try_state::<Client>() else {
        return true;
    };
    let Some(raw) = read(app, false).await else {
        return false;
    };
    if !vrcue_core::web_session::has_login(&raw) {
        return false;
    }
    client.call::<()>(Op::WebLogin(raw, true)).await.is_ok()
}
pub async fn serve(app: AppHandle) {
    if remote_debugging() {
        return;
    }
    let client = app.state::<Client>();
    // Upgrade the user's existing VRCue login once. Explicit removal or a
    // manual import opt out and survive restarts.
    if profile().is_ok_and(|p| p.is_dir())
        && client.call::<bool>(Op::WebEligible).await.unwrap_or(false)
        && let Some(raw) = read(&app, false).await
    {
        let _ = client.call::<()>(Op::WebLogin(raw, false)).await;
    }
    loop {
        match client.call::<Option<(String, bool)>>(Op::WebNext).await {
            Ok(Some((ticket, refresh))) => {
                let raw = read(&app, refresh).await;
                let _ = client.call::<()>(Op::WebReply(ticket, raw)).await;
            }
            Ok(None) => (),
            Err(_) => tokio::time::sleep(Duration::from_secs(3)).await,
        }
    }
}

#[cfg(test)]
pub(super) fn seed_fixture(app: &AppHandle) {
    let view = controller(app, false).unwrap();
    unsafe {
        let manager = view
            .cast::<ICoreWebView2_2>()
            .unwrap()
            .CookieManager()
            .unwrap();
        for (domain, name, value) in [
            (".youtube.com", "SID", "fixture-native"),
            (".google.com", "SID", "fixture-google"),
            (".example.test", "SID", "fixture-other"),
        ] {
            let cookie = manager
                .CreateCookie(
                    &windows_core::HSTRING::from(name),
                    &windows_core::HSTRING::from(value),
                    &windows_core::HSTRING::from(domain),
                    w!("/"),
                )
                .unwrap();
            cookie.SetIsHttpOnly(true).unwrap();
            cookie.SetIsSecure(true).unwrap();
            manager.AddOrUpdateCookie(&cookie).unwrap();
        }
    }
}
