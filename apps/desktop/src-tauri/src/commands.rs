//! Narrow desktop IPC. Network clients cannot run these commands.
use anyhow::Result;
use serde_json::{Value, json};
use tauri::State;
use vrcue_bridge::install::{Audit, Game};
use vrcue_core::i18n::text;
use vrcue_core::{
    logs::Filter,
    model::{GroupChange, Preferences},
    views::*,
};
use vrcue_runtime::{Client, Op};
type Engine<'a> = State<'a, Client>;
type Reply<T> = Result<T, String>;

fn failure(e: anyhow::Error) -> String {
    vrcue_core::logs::redact(&format!("{e:#}"))
}
fn clipboard(text: String) -> Reply<()> {
    arboard::Clipboard::new()
        .and_then(|mut b| b.set_text(text))
        .map_err(|_| text::clipboard_busy().into())
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSnapshot {
    #[serde(flatten)]
    snapshot: Snapshot,
    welcome: bool,
    system_language: &'static str,
    bridge_stamp: String,
    maintenance: &'static str,
    web_signed_in: bool,
    update: crate::update::Status,
}

// Cheap metadata for open windows. File contents and signatures are read
// only after a change or an explicit check.
pub(crate) fn bridge_stamp() -> String {
    use std::os::windows::fs::MetadataExt;
    let Ok(game) = Game::current() else {
        return String::new();
    };
    [
        game.target,
        game.tools.join("VRCue"),
        game.tools.join("yt-dlp.exe.bkp"),
    ]
    .into_iter()
    .map(|path| {
        std::fs::symlink_metadata(path)
            .map(|m| {
                format!(
                    "{}-{}-{}",
                    m.file_size(),
                    m.last_write_time(),
                    m.file_attributes()
                )
            })
            .unwrap_or_default()
    })
    .collect::<Vec<_>>()
    .join("/")
}

#[tauri::command]
pub async fn finish_welcome(engine: Engine<'_>, direct: Option<bool>) -> Reply<()> {
    if let Some(direct) = direct {
        let root = engine.paths.root.clone();
        tokio::task::spawn_blocking(move || {
            // A first-run signature check may briefly hold the integration lock.
            let game = Game::current()?;
            for _ in 0..30 {
                match vrcue_bridge::integration::welcome(&game, &root, direct) {
                    Err(e) if e.to_string() == "busy" => {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    result => return result,
                }
            }
            anyhow::bail!("busy")
        })
        .await
        .map_err(|_| "unavailable".to_owned())?
        .map_err(|e| e.to_string())?;
    }
    vrcue_core::paths::remove_if_present(&engine.paths.data.join("Welcome.pending"))
        .map_err(failure)
}
#[tauri::command]
pub async fn snapshot(
    engine: Engine<'_>,
    updates: State<'_, crate::update::Updater>,
) -> Reply<DesktopSnapshot> {
    Ok(DesktopSnapshot {
        welcome: engine.paths.data.join("Welcome.pending").is_file(),
        snapshot: engine.call(Op::Snapshot).await.map_err(failure)?,
        system_language: crate::system::system_language(),
        bridge_stamp: format!(
            "{}/{}/{}",
            engine.host_pid(),
            bridge_stamp(),
            crate::maintenance::state()
        ),
        maintenance: crate::maintenance::state(),
        web_signed_in: crate::youtube_window::signed_in(),
        update: updates.status(),
    })
}
#[tauri::command]
pub async fn chart(engine: Engine<'_>, seconds: u32) -> Reply<Vec<(i64, u64, u64)>> {
    engine.call(Op::Chart(seconds)).await.map_err(failure)
}
#[tauri::command]
pub async fn library(engine: Engine<'_>, query: LibraryQuery) -> Reply<LibraryPage> {
    engine.call(Op::Library(query)).await.map_err(failure)
}
#[tauri::command]
pub async fn item(engine: Engine<'_>, id: String) -> Reply<MediaView> {
    engine.call(Op::Item(id)).await.map_err(failure)
}
#[tauri::command]
pub async fn sources(engine: Engine<'_>) -> Reply<SourcePage> {
    engine.call(Op::Sources).await.map_err(failure)
}
#[tauri::command]
pub async fn edit_group(engine: Engine<'_>, change: GroupChange) -> Reply<GroupResult> {
    engine.call(Op::EditGroup(change)).await.map_err(failure)
}
#[tauri::command]
pub async fn log_page(engine: Engine<'_>, filter: Filter) -> Reply<vrcue_core::logs::Page> {
    engine.call(Op::Logs(filter)).await.map_err(failure)
}
#[tauri::command]
pub async fn copy_logs(engine: Engine<'_>, filter: Filter) -> Reply<usize> {
    let selection: vrcue_core::logs::Selection =
        engine.call(Op::CopyLogs(filter)).await.map_err(failure)?;
    clipboard(selection.text)?;
    Ok(selection.count)
}
#[tauri::command]
pub async fn export_logs(
    engine: Engine<'_>,
    filter: Filter,
    json: bool,
) -> Reply<vrcue_core::logs::Export> {
    engine.call(Op::Export(filter, json)).await.map_err(failure)
}
#[tauri::command]
pub async fn add_video(
    engine: Engine<'_>,
    url: String,
    title: String,
    policy: Option<i32>,
) -> Reply<String> {
    engine
        .call(Op::Add(url, title, policy))
        .await
        .map_err(failure)
}
#[tauri::command]
pub async fn add_recent(engine: Engine<'_>, host: String) -> Reply<String> {
    engine.call(Op::Recent(host)).await.map_err(failure)
}
#[tauri::command]
pub async fn task(engine: Engine<'_>, id: String, action: String) -> Reply<()> {
    engine.call(Op::Task(id, action)).await.map_err(failure)
}
#[tauri::command]
pub async fn set_policy(engine: Engine<'_>, id: String, policy: i32) -> Reply<()> {
    engine.call(Op::Policy(id, policy)).await.map_err(failure)
}
#[tauri::command]
pub async fn pause_preload(engine: Engine<'_>, pause: bool) -> Reply<()> {
    engine.call(Op::Pause(pause)).await.map_err(failure)
}
#[tauri::command]
pub async fn clean_invalid(engine: Engine<'_>, dry: bool) -> Reply<(usize, u64)> {
    engine.call(Op::CleanInvalid(dry)).await.map_err(failure)
}
#[tauri::command]
pub async fn delete_selected(engine: Engine<'_>, ids: Vec<String>) -> Reply<(usize, usize)> {
    engine.call(Op::DeleteSelected(ids)).await.map_err(failure)
}
#[tauri::command]
pub async fn clean(engine: Engine<'_>, dry: bool) -> Reply<(usize, u64)> {
    engine.call(Op::Clean(dry)).await.map_err(failure)
}
#[tauri::command]
pub async fn make_preview(engine: Engine<'_>, id: String) -> Reply<String> {
    engine.call(Op::Session(id, true)).await.map_err(failure)
}
#[tauri::command]
pub async fn make_thumbnail(engine: Engine<'_>, id: String) -> Reply<String> {
    engine.call(Op::Thumbnail(id)).await.map_err(failure)
}
#[tauri::command]
pub async fn revoke_preview(engine: Engine<'_>, link: String) -> Reply<()> {
    engine.call(Op::Revoke(link)).await.map_err(failure)
}
#[tauri::command]
pub async fn copy_playback(engine: Engine<'_>, id: String) -> Reply<()> {
    clipboard(engine.call(Op::Session(id, false)).await.map_err(failure)?)
}
#[tauri::command]
pub async fn open_folder(engine: Engine<'_>, what: String, id: String) -> Reply<()> {
    let path: std::path::PathBuf = engine.call(Op::Folder(what, id)).await.map_err(failure)?;
    crate::system::open(&path).map_err(failure)
}
#[tauri::command]
pub async fn choose_folder() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_title(text::folder_title())
        .pick_folder()
        .await
        .map(|p| p.path().display().to_string())
}
#[tauri::command]
pub fn open_youtube_login() -> Reply<()> {
    // The separate system browser shortcut never accepts a URL from the UI.
    crate::system::open_youtube_login().map_err(failure)
}
#[tauri::command]
pub async fn login(engine: Engine<'_>, remove: bool, contents: Option<String>) -> Reply<bool> {
    if remove {
        engine.call::<()>(Op::Login(None)).await.map_err(failure)?;
        return Ok(true);
    }
    let raw = if let Some(contents) = contents {
        contents
    } else {
        let Some(file) = rfd::AsyncFileDialog::new()
            .set_title(text::cookies_title())
            .add_filter("Netscape Cookies", &["txt"])
            .pick_file()
            .await
        else {
            return Ok(false);
        };
        let meta = std::fs::metadata(file.path()).map_err(|_| text::cookie_read())?;
        if meta.len() > 256 * 1024 {
            return Err(text::cookie_large().into());
        }
        std::fs::read_to_string(file.path()).map_err(|_| text::cookie_encoding())?
    };
    if raw.len() >= 256 * 1024 {
        return Err(text::cookie_large().into());
    }
    engine
        .call::<()>(Op::Login(Some(
            raw.trim_start_matches('\u{feff}').to_owned(),
        )))
        .await
        .map_err(failure)?;
    Ok(true)
}
#[tauri::command]
pub async fn configure(
    app: tauri::AppHandle,
    engine: Engine<'_>,
    settings: Preferences,
) -> Reply<bool> {
    let old = engine.preferences();
    let changed = old.startup != settings.startup;
    settings.validate().map_err(failure)?;
    if changed {
        crate::system::startup(settings.startup).map_err(failure)?;
    }
    let language_changed = settings.language != old.language;
    match engine
        .call(Op::Configure(
            settings.clone(),
            crate::system::system_language().into(),
        ))
        .await
    {
        Ok(restart) => {
            engine.update(settings);
            if language_changed {
                vrcue_core::i18n::set_language(
                    &engine.preferences().language,
                    crate::system::system_language(),
                );
                if let Err(e) = crate::shell::update_language(&app) {
                    return Err(failure(e));
                }
            }
            Ok(restart)
        }
        Err(e) => {
            if changed {
                let _ = crate::system::startup(old.startup);
            }
            Err(failure(e))
        }
    }
}

#[tauri::command]
pub async fn route_info(engine: Engine<'_>, prefs: Preferences) -> Reply<Value> {
    Ok(json!({"via":engine.call::<Option<String>>(Op::Route(prefs)).await.map_err(failure)?}))
}

#[tauri::command]
pub async fn get_cover(engine: Engine<'_>, id: String) -> Reply<tauri::ipc::Response> {
    engine
        .call::<Vec<u8>>(Op::Cover(id))
        .await
        .map(tauri::ipc::Response::new)
        .map_err(failure)
}
#[tauri::command]
pub async fn save_cover(engine: Engine<'_>, id: String, bytes: Vec<u8>) -> Reply<()> {
    engine.call(Op::SaveCover(id, bytes)).await.map_err(failure)
}
#[tauri::command]
pub async fn bridge_blocker() -> Option<&'static str> {
    tokio::task::spawn_blocking(Game::blocker)
        .await
        .unwrap_or(Some("unavailable"))
}
#[tauri::command]
pub async fn bridge_status(engine: Engine<'_>) -> Reply<Audit> {
    let root = engine.paths.root.clone();
    tokio::task::spawn_blocking(move || {
        Game::current().map(|g| g.check_playback(&root, g.audit(&root)))
    })
    .await
    .map_err(|_| "unavailable".to_owned())?
    .map_err(failure)
}
#[tauri::command]
pub async fn connection_report(engine: Engine<'_>) -> Reply<vrcue_bridge::integration::Report> {
    let root = engine.paths.root.clone();
    tokio::task::spawn_blocking(move || vrcue_bridge::integration::report(&Game::current()?, &root))
        .await
        .map_err(|_| "unavailable".to_owned())?
        .map_err(failure)
}
#[tauri::command]
pub async fn begin_resolver_update(engine: Engine<'_>) -> Reply<Audit> {
    let root = engine.paths.root.clone();
    let result = tokio::task::spawn_blocking(move || {
        vrcue_bridge::integration::begin_update(&Game::current()?, &root)
    })
    .await
    .map_err(|_| "unavailable".to_owned())?
    .map_err(|e| e.to_string())?;
    let _ = engine.call::<()>(Op::Integration("updating".into())).await;
    Ok(result)
}
#[tauri::command]
pub async fn bridge_change(
    engine: Engine<'_>,
    enable: bool,
    auto: bool,
    network: bool,
) -> Reply<Audit> {
    let root = engine.paths.root.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<Audit> {
        let game = Game::current()?;
        let state = vrcue_bridge::integration::configure(&game, &root, enable, auto, network)?;
        Ok(game.check_playback(&root, state))
    })
    .await
    .map_err(|_| "unavailable".to_owned())?
    .map_err(|e| e.to_string())?;
    let _ = engine
        .call::<()>(Op::Integration(result.state.clone()))
        .await;
    Ok(result)
}
#[tauri::command]
pub async fn quit(app: tauri::AppHandle) {
    app.exit(0)
}
