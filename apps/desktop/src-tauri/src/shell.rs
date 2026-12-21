use anyhow::Result;
use std::{sync::mpsc, time::Duration};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::PageLoadEvent,
};
use tokio::sync::Mutex;
use vrcue_core::i18n::{self, text};
use vrcue_runtime::Client;

// Building WebView2 synchronously inside a Windows tray or single-instance
// callback can deadlock. Let Tauri dispatch creation to its event loop after
// the callback returns, and coalesce clicks until the first page is ready.
pub fn show(app: &AppHandle) {
    static OPENING: Mutex<()> = Mutex::const_new(());
    let Ok(opening) = OPENING.try_lock() else {
        return;
    };
    let owner = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = open(&owner);
        drop(opening);
        if let Err(e) = result {
            crate::system::fatal(&text::startup_failed(format!("{e:#}")));
        }
    });
}

fn open(app: &AppHandle) -> Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    let engine = app.state::<Client>();
    let data = engine.paths.runtime.join("WebView2");
    std::fs::create_dir_all(&data)?;
    let prefs = engine.preferences();
    let startup = serde_json::json!({
        "language": i18n::active(),
        "theme": prefs.theme,
        "accent": prefs.accent,
        "reduced": prefs.reduced,
    });
    let (ready, loaded) = mpsc::sync_channel(1);
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(text::window_title())
        .visible(false)
        .initialization_script(format!("window.__VRCUE_STARTUP__ = {startup};"))
        .on_page_load(move |_, page| {
            if page.event() == PageLoadEvent::Finished {
                let _ = ready.try_send(());
            }
        })
        .inner_size(1280.0, 820.0)
        .min_inner_size(880.0, 590.0)
        .center()
        .resizable(true)
        .data_directory(data)
        .on_navigation(|url| url.host_str() == Some("tauri.localhost") || url.scheme() == "tauri")
        .build()?;
    let result = (|| {
        #[cfg(windows)]
        {
            crate::icons::install(&window)?;
            let owner = app.clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::Focused(focused) = event
                    && let Some(view) = owner.get_webview_window("main")
                {
                    memory_target(&view, !focused);
                }
            });
        }
        // Only this worker waits for the local document, never the UI thread
        // or the cache service. Don't leave a failed hidden window registered.
        loaded
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| anyhow::anyhow!("WebView2 · {}", text::connection_timeout()))?;
        window.show()?;
        window.set_focus()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = window.destroy();
    }
    result
}

// WebView2 owns the renderer. Ask it to trim inactive pages on its UI thread,
// leaving the native playback service and older runtimes untouched.
#[cfg(windows)]
fn memory_target(view: &tauri::WebviewWindow, inactive: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows_core::Interface;

    let _ = view.with_webview(move |platform| {
        // SAFETY: with_webview runs on the controller's owning thread. No COM
        // reference escapes the callback, including on unsupported versions.
        unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                return;
            };
            let Ok(version) = core.cast::<ICoreWebView2_19>() else {
                return;
            };
            let level = if inactive {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = version.SetMemoryUsageTargetLevel(level);
        }
    });
}

pub fn install(app: &AppHandle) -> Result<()> {
    let open = MenuItem::with_id(app, "open", text::tray_open(), true, None::<&str>)?;
    let cache = MenuItem::with_id(app, "cache", text::tray_cache(), true, None::<&str>)?;
    let logs = MenuItem::with_id(app, "logs", text::tray_logs(), true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", text::tray_exit(), true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &cache, &logs, &exit])?;
    let icon = app.default_window_icon().expect("application icon").clone();
    #[cfg(windows)]
    let icon = crate::icons::tray().unwrap_or(icon);
    let tray = TrayIconBuilder::new()
        .tooltip(text::window_title())
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let engine = app.state::<Client>();
            let res = match event.id.as_ref() {
                "open" => return show(app),
                "cache" | "logs" => engine
                    .folder(event.id.as_ref())
                    .and_then(|path| crate::system::open(&path)),
                "exit" => {
                    app.exit(0);
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(e) = res {
                crate::system::fatal(&format!("{e:#}"));
            }
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(TrayMenu {
        tray,
        open,
        cache,
        logs,
        exit,
    });
    Ok(())
}

struct TrayMenu {
    tray: tauri::tray::TrayIcon,
    open: MenuItem<tauri::Wry>,
    cache: MenuItem<tauri::Wry>,
    logs: MenuItem<tauri::Wry>,
    exit: MenuItem<tauri::Wry>,
}

pub fn update_language(app: &AppHandle) -> Result<()> {
    let menu = app.state::<TrayMenu>();
    if let Some(window) = app.get_webview_window("main") {
        window.set_title(text::window_title())?;
    }
    crate::youtube_window::update_title(app)?;
    menu.tray.set_tooltip(Some(text::window_title()))?;
    menu.open.set_text(text::tray_open())?;
    menu.cache.set_text(text::tray_cache())?;
    menu.logs.set_text(text::tray_logs())?;
    menu.exit.set_text(text::tray_exit())?;
    Ok(())
}
