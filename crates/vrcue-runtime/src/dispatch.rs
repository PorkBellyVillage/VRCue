//! Only the verified desktop may call this dispatcher.
use anyhow::{Result, bail};
use serde::Serialize;
use std::sync::Arc;
use vrcue_core::{
    Core,
    i18n::{self, event},
};
use vrcue_runtime::Op;
fn encode(value: impl Serialize) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&value)?)
}
pub async fn dispatch(c: &Arc<Core>, op: Op) -> Result<Vec<u8>> {
    match op {
        Op::Attach(lang) => {
            let prefs = c.preferences();
            i18n::set_language(&prefs.language, &lang);
            encode((prefs, std::process::id()))
        }
        Op::Snapshot => encode(c.snapshot()?),
        Op::PlaybackBusy => encode(c.has_playback(|| false)),
        Op::Chart(sec) => encode(c.chart(sec)),
        Op::Library(q) => encode(c.library(q)),
        Op::Item(id) => encode(c.item(&id)?),
        Op::Sources => encode(c.sources()),
        Op::EditGroup(ch) => encode(c.change_group(ch)?),
        Op::Logs(f) => encode(c.logs.page(&f)),
        Op::CopyLogs(f) => encode(c.logs.selection(&f, false)?),
        Op::Export(f, json) => {
            let out = c.logs.export(&c.paths.exports, &f, json)?;
            c.logs.info("system", event::log_export());
            encode(out)
        }
        Op::Add(url, title, p) => encode(c.add(&url, &title, p)?),
        Op::Recent(host) => encode(c.add_recent(&host)?),
        Op::Task(id, action) => {
            c.task(&id, &action)?;
            encode(())
        }
        Op::Policy(id, p) => {
            c.set_policy(&id, p)?;
            encode(())
        }
        Op::Pause(p) => {
            c.pause_background(p);
            encode(())
        }
        Op::CleanInvalid(dry) => encode(c.clean_invalid(dry)?),
        Op::DeleteSelected(ids) => encode(c.delete_selected(ids)),
        Op::Clean(dry) => encode(c.clean(dry)?),
        Op::Session(id, preview) => encode(c.session(&id, preview)?),
        Op::Thumbnail(id) => encode(c.thumbnail_session(&id)?),
        Op::Revoke(token) => {
            c.revoke(&token);
            encode(())
        }
        Op::Folder(name, id) => encode(c.folder(&name, &id)?),
        Op::EnableExtension => {
            c.enable_extension()?;
            encode(())
        }
        Op::WebEligible => encode(c.web_eligible()),
        Op::WebLogin(raw, explicit) => {
            c.import_web_login(&raw, explicit)?;
            encode(())
        }
        Op::WebNext => encode(c.next_web_sync().await),
        Op::WebReply(ticket, raw) => {
            c.finish_web_sync(&ticket, raw.as_deref())?;
            encode(())
        }
        Op::Login(login) => {
            c.set_login(login.as_deref())?;
            encode(())
        }
        Op::Configure(p, lang) => {
            let restart = c.configure(p.clone())?;
            i18n::set_language(&p.language, &lang);
            encode(restart)
        }
        Op::Route(p) => encode(c.route_info(p).await?),
        Op::Cover(id) => encode(c.get_cover(&id)?),
        Op::SaveCover(id, bytes) => {
            c.save_cover(&id, &bytes)?;
            encode(())
        }
        Op::Integration(state) => {
            match state.as_str() {
                "updating" => c.logs.info("resolver", event::update_started()),
                "updated" => c.logs.info("resolver", event::update_adopted()),
                "resumed" => c.logs.info("resolver", event::update_same()),
                "reconnected" => c.logs.info("resolver", event::auto_reconnected()),
                "direct" => c.logs.info("resolver", event::direct_restored()),
                "waiting" => c.logs.info("resolver", event::auto_wait()),
                "connected" => c.logs.info("resolver", event::auto_connected()),
                "upgraded" => c.logs.info("resolver", event::auto_upgraded()),
                "recovered" => c.logs.info("resolver", event::auto_recovered()),
                "approval" | "package" => c.logs.warn("resolver", event::auto_package()),
                "proxy" => c.logs.warn("resolver", event::auto_proxy()),
                "review" => c.logs.warn("resolver", event::auto_invalid()),
                "deferred" => c.logs.warn("resolver", event::auto_retry()),
                "active" => c.logs.info("resolver", event::bridge_enabled()),
                "disconnected" => c.logs.warn("resolver", event::bridge_disconnected()),
                "original" => c.logs.info("resolver", event::bridge_disabled()),
                _ => bail!("Unknown integration state"),
            }
            encode(())
        }
    }
}
