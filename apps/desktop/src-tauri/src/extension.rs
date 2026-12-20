//! Register only this portable install's native host for Edge and Chrome.
use anyhow::{Result, ensure};
use vrcue_runtime::{Client, Op};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};
#[tauri::command]
pub async fn setup_youtube_extension(engine: tauri::State<'_, Client>) -> Result<String, String> {
    async fn setup(engine: &Client) -> anyhow::Result<String> {
        let root = &engine.paths.root;
        let folder = root.join("Extensions").join("YouTube");
        let id = std::fs::read_to_string(folder.join("id.txt"))?;
        let id = id.trim();
        ensure!(
            id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)),
            "Invalid extension"
        );
        let host = root.join("Tools").join("VRCueBrowser.exe");
        ensure!(host.is_file(), "Missing browser host");
        let file = root.join("Data").join("BrowserHost.json");
        let manifest = serde_json::json!({
            "name":"com.vrcue.youtube",
            "description":"VRCue YouTube session connection",
            "path":host, "type":"stdio",
            "allowed_origins":[format!("chrome-extension://{id}/")]
        });
        std::fs::write(&file, serde_json::to_vec_pretty(&manifest)?)?;
        let user = RegKey::predef(HKEY_CURRENT_USER);
        for vendor in [r"Software\Google\Chrome", r"Software\Microsoft\Edge"] {
            let (key, _) =
                user.create_subkey(format!(r"{vendor}\NativeMessagingHosts\com.vrcue.youtube"))?;
            key.set_value("", &file.to_string_lossy().to_string())?;
        }
        engine.call::<()>(Op::EnableExtension).await?;
        crate::system::open(&folder)?;
        Ok(folder.display().to_string())
    }
    setup(&engine)
        .await
        .map_err(|_| vrcue_core::i18n::text::extension_setup_error().to_owned())
}
