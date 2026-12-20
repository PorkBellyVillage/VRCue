//! App-owned YouTube session. The remote site gets a native window and a bare
//! WebView2 controller, never a Tauri webview, app IPC or initialization script.
use anyhow::{Result, ensure};
use std::cell::{Cell, RefCell};
use tauri::{AppHandle, Manager, Url, Window, WindowBuilder, WindowEvent};
use vrcue_core::i18n::text;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
use windows_core::Interface;
use wry::{
    NewWindowResponse, PermissionResponse, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const LABEL: &str = "youtube-web";
const HOME: &str = "https://www.youtube.com/";

// WebView2 COM objects are apartment-bound. Creation and disposal both run
// on the desktop event loop, including when the owner window is destroyed.
thread_local! {
    static SITE: Cell<Option<&'static str>> = const { Cell::new(None) };
    static PAGE: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

const SITES: [&str; 6] = [
    "www.youtube.com",
    "youtube.com",
    "accounts.youtube.com",
    "consent.youtube.com",
    "accounts.google.com",
    "consent.google.com",
];

fn site(target: &str) -> Option<&'static str> {
    let url = Url::parse(target).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    SITES.into_iter().find(|entry| *entry == host)
}

fn title() -> String {
    let caption = text::youtube_window_title();
    match SITE.get() {
        Some(domain) => format!("{caption}  |  {domain}"),
        None => caption.into(),
    }
}

mod completion;
pub mod session;
pub use completion::signed_in;

fn harden(page: &WebView) -> Result<()> {
    // SAFETY: settings are applied on the owning UI thread before the first
    // external navigation. No COM pointer leaves that thread.
    unsafe {
        let settings = page.webview().Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings
            .cast::<ICoreWebView2Settings4>()?
            .SetIsPasswordAutosaveEnabled(false)?;
    }
    Ok(())
}

fn restricted(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    builder
        .with_devtools(false)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .with_general_autofill_enabled(false)
        .with_clipboard(false)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_permission_handler(|_| PermissionResponse::Deny)
}

fn attach(window: &Window, profile: std::path::PathBuf) -> Result<WebView> {
    std::fs::create_dir_all(&profile)?;
    let mut context = WebContext::new(Some(profile));
    let app = window.app_handle().clone();
    let page = restricted(WebViewBuilder::new_with_web_context(&mut context))
        .with_navigation_handler(|url| site(&url).is_some())
        .with_on_page_load_handler(move |_, url| {
            // The caption uses only a known hostname. Never show a page title,
            // account identifier, path, query, or redirect parameter.
            SITE.set(site(&url));
            if let Some(window) = app.get_window(LABEL) {
                let _ = window.set_title(&title());
            }
        })
        .build(window)?;
    harden(&page)?;
    page.load_url(HOME)?;
    Ok(page)
}

fn remote_debugging() -> bool {
    std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
        .is_ok_and(|args| args.to_ascii_lowercase().contains("remote-debugging"))
}

fn focus(window: &Window) -> Result<()> {
    window.unminimize()?;
    window.show()?;
    window.set_focus()?;
    Ok(())
}

pub(crate) fn show(app: &AppHandle, owner: Option<&Window>, manage: bool) -> Result<()> {
    ensure!(!remote_debugging(), text::youtube_window_debug());
    if let Some(window) = app.get_window(LABEL) {
        return focus(&window);
    }
    let profile = std::env::current_exe()?
        .with_file_name("Data")
        .join("YouTubeWebView");
    let mut builder = WindowBuilder::new(app, LABEL);
    if let Some(parent) = owner {
        builder = builder.owner(parent)?;
    }
    let window = builder
        .title(text::youtube_window_title())
        .inner_size(860., 720.)
        .min_inner_size(435., 500.)
        .center()
        .visible(false)
        .build()?;
    window.on_window_event(|event| {
        if matches!(event, WindowEvent::Destroyed) {
            SITE.set(None);
            let page = PAGE.with(|slot| slot.take());
            drop(page);
        }
    });
    let result = (|| {
        let page = attach(&window, profile)?;
        // WebView2 creation pumps messages, including a possible close.
        ensure!(app.get_window(LABEL).is_some(), "Window was closed");
        window.show()?;
        window.set_focus()?;
        page.focus()?;
        PAGE.with(|slot| slot.replace(Some(page)));
        completion::start(&window, manage);
        Ok(())
    })();
    if result.is_err() {
        let _ = window.destroy();
    }
    result
}

pub fn update_title(app: &AppHandle) -> tauri::Result<()> {
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(window) = handle.get_window(LABEL) {
            let _ = window.set_title(&title());
        }
    })
}

#[tauri::command]
pub async fn open_youtube_window(
    app: AppHandle,
    window: tauri::WebviewWindow,
    manage: Option<bool>,
) -> Result<(), String> {
    let error = || text::youtube_window_error().to_owned();
    if window.label() != "main" {
        return Err(error());
    }
    // Never open a real login page in a desktop QA session with DevTools attached.
    if remote_debugging() {
        return Err(text::youtube_window_debug().to_owned());
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    let owner = app.clone();
    app.run_on_main_thread(move || {
        let opened = owner
            .get_window("main")
            .is_some_and(|parent| show(&owner, Some(&parent), manage.unwrap_or(false)).is_ok());
        let _ = send.send(opened);
    })
    .map_err(|_| error())?;
    if receive.await.unwrap_or(false) {
        Ok(())
    } else {
        Err(error())
    }
}

#[cfg(test)]
mod tests;
