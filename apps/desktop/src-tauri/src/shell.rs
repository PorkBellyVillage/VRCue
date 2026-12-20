use anyhow::Result;
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use vrcue_runtime::Client;

use vrcue_core::i18n::text;

pub fn show(app: &AppHandle) -> Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    let engine = app.state::<Client>();
    let data = engine.paths.runtime.join("WebView2");
    std::fs::create_dir_all(&data)?;
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(text::window_title())
        .inner_size(1280.0, 820.0)
        .min_inner_size(880.0, 590.0)
        .center()
        .resizable(true)
        .data_directory(data)
        .on_navigation(|url| url.host_str() == Some("tauri.localhost") || url.scheme() == "tauri")
        .build()?;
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
        memory_target(&window, !window.is_focused().unwrap_or(true));
    }
    Ok(())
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
                "open" => show(app),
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
            ) && let Err(e) = show(tray.app_handle())
            {
                crate::system::fatal(&e.to_string());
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
