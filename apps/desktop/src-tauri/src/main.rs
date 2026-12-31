#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use vrcue_core::i18n::text;
mod codecs;
mod commands;
mod extension;
#[cfg(windows)]
mod icons;
mod maintenance;
mod shell;
mod system;
mod update;
mod youtube_window;
use anyhow::Result;
use tauri::{Manager, RunEvent};
use vrcue_core::paths::Layout;
use vrcue_runtime::Client;

fn run(playback: bool) -> Result<()> {
    let context = tauri::generate_context!();
    let youtube = std::env::args_os().any(|arg| arg == "--youtube-window");
    let tray = std::env::args_os().any(|arg| arg == "--tray");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            // Playback can race a manual launch. A second tray request must
            // never bring the existing window to the foreground.
            if args.iter().any(|arg| arg == "--tray") {
                return;
            }
            if !args.iter().any(|arg| arg == "--youtube-window") {
                shell::show(app);
            } else if let Err(e) = youtube_window::show(app, None, false) {
                system::fatal(&format!("{e:#}"))
            }
        }))
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::finish_welcome,
            commands::chart,
            commands::library,
            commands::item,
            commands::sources,
            commands::edit_group,
            commands::add_video,
            commands::add_recent,
            commands::task,
            commands::set_policy,
            commands::pause_preload,
            commands::make_preview,
            commands::make_thumbnail,
            commands::revoke_preview,
            commands::copy_playback,
            commands::clean,
            commands::clean_invalid,
            commands::delete_selected,
            commands::log_page,
            commands::copy_logs,
            commands::export_logs,
            commands::open_folder,
            commands::choose_folder,
            commands::login,
            extension::setup_youtube_extension,
            commands::open_youtube_login,
            youtube_window::open_youtube_window,
            commands::configure,
            commands::route_info,
            commands::get_cover,
            commands::save_cover,
            commands::bridge_status,
            commands::connection_report,
            codecs::codec_status,
            codecs::codec_action,
            codecs::codec_help,
            commands::bridge_blocker,
            commands::bridge_change,
            commands::begin_resolver_update,
            update::check_update,
            update::install_update,
            update::dismiss_update,
            update::cancel_update,
            update::open_release,
            commands::quit,
            system::system_accent
        ])
        .setup(move |app| {
            let layout = Layout::portable()?;
            // One guide per portable installation, including a first launch to tray.
            if !layout.data.join("VRCue.sqlite3").try_exists()?
                && !vrcue_bridge::integration::location(&layout.root).try_exists()?
                && !layout.data.join("Welcome.pending").try_exists()?
            {
                std::fs::File::create_new(layout.data.join("Welcome.pending"))?;
            }
            let engine =
                tauri::async_runtime::block_on(Client::open(layout, system::system_language()))?;
            vrcue_core::i18n::set_language(
                &engine.preferences().language,
                system::system_language(),
            );
            app.manage(engine);
            update::startup(app.handle());
            let owner = app.handle().clone();
            tauri::async_runtime::spawn(async move { owner.state::<Client>().supervise().await });
            let monitor = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                maintenance::maintain(&monitor.state::<Client>()).await
            });
            let youtube_owner = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                youtube_window::session::serve(youtube_owner).await
            });
            shell::install(app.handle())?;
            app.manage(codecs::Decoders::new(&app.state::<Client>().paths.data));
            app.state::<codecs::Decoders>().startup(playback);
            if youtube {
                youtube_window::show(app.handle(), None, false)?;
            } else if !tray {
                shell::show(app.handle());
            }
            Ok(())
        })
        .build(context)?;
    app.run(|app, event| {
        if matches!(event, RunEvent::Exit) {
            app.state::<codecs::Decoders>().cancel();
        }
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
            && app.state::<Client>().preferences().tray
        {
            api.prevent_exit()
        }
    });
    Ok(())
}
fn main() {
    vrcue_core::i18n::set_language("auto", system::system_language());
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--apply-update")) {
        if update::portable::apply().is_err() {
            system::fatal(text::update_failed());
        }
        return;
    }
    let playback = std::env::args_os().any(|arg| arg == "--playback");
    if let Err(e) = run(playback)
        && !playback
    {
        system::fatal(&text::startup_failed(format!("{e:#}")));
    }
}
