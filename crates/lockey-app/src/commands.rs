//! IPC commands for the UI. Errors are returned as ready-to-show strings in
//! Lockey's voice; slow work runs on the blocking pool so the window stays
//! responsive.

use std::{
    fs,
    path::{Path, PathBuf},
};

use lockey_core::{Error, KdfCost, SealOptions};
use serde::Serialize;
use tauri::{
    AppHandle, Theme, WebviewWindow,
    async_runtime::spawn_blocking,
    window::{Effect, EffectsBuilder},
};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

use crate::assoc;

const MIN_PASSWORD_CHARS: usize = 10;

type CmdResult<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// "folder" (to lock) or "sealed" (a .lockey file to open)
    kind: &'static str,
    path: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockOutcome {
    file: String,
    file_name: String,
    items: usize,
    bytes: u64,
    original_removed: bool,
    /// Set if removing the original was asked for but failed.
    remove_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockOutcome {
    path: String,
    renamed: bool,
    sealed_removed: bool,
    /// Set if removing the .lockey file was asked for but failed.
    remove_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeekEntry {
    path: String,
    size: u64,
    is_dir: bool,
}

fn friendly(e: Error) -> String {
    match e {
        Error::WrongPassword => "Nope. That's not the password. Lockey snickers and keeps the folder.".into(),
        Error::Tampered => {
            "Someone's been meddling. This file is corrupted or was tampered with, so Lockey refuses to open it.".into()
        }
        Error::NotLockey => "That isn't a .lockey file. Lockey only tricks with its own.".into(),
        Error::UnsupportedVersion(_) => "This file was made by a newer Lockey. Update Lockey to open it.".into(),
        Error::AlreadyExists(p) => format!("{} already exists. Lockey won't overwrite it.", p.display()),
        other => other.to_string(),
    }
}

fn io_msg(e: std::io::Error) -> String {
    friendly(e.into())
}

fn display_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn target_for(path: PathBuf) -> CmdResult<Target> {
    let path = std::path::absolute(&path).map_err(io_msg)?;
    let kind = if path.is_dir() {
        if path.parent().is_none() {
            return Err("A whole drive is too big a trick. Pick a folder.".into());
        }
        "folder"
    } else if path.is_file() {
        lockey_core::read_info(&path).map_err(friendly)?;
        "sealed"
    } else {
        return Err("Lockey can't find that. It may have been moved or deleted.".into());
    };
    Ok(Target { kind, name: display_name(&path), path: path.display().to_string() })
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, Error> + Send + 'static) -> CmdResult<T> {
    spawn_blocking(f).await.map_err(|e| e.to_string())?.map_err(friendly)
}

/// What Lockey was launched with: a `.lockey` file (double-click) or a
/// folder (right-click > Hide with Lockey).
#[tauri::command]
pub fn launch_target() -> CmdResult<Option<Target>> {
    std::env::args_os()
        .skip(1)
        .find(|a| !a.to_string_lossy().starts_with('-'))
        .map(|a| target_for(PathBuf::from(a)))
        .transpose()
}

#[tauri::command]
pub fn inspect_path(path: String) -> CmdResult<Target> {
    target_for(PathBuf::from(path))
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> CmdResult<Option<Target>> {
    let picked = app.dialog().file().set_title("Which folder should Lockey hide?").blocking_pick_folder();
    picked.map(|p| p.into_path().map_err(|e| e.to_string()).and_then(target_for)).transpose()
}

#[tauri::command]
pub async fn pick_sealed(app: AppHandle) -> CmdResult<Option<Target>> {
    let picked = app
        .dialog()
        .file()
        .set_title("Open a .lockey file")
        .add_filter("Lockey files", &[lockey_core::EXTENSION])
        .blocking_pick_file();
    picked.map(|p| p.into_path().map_err(|e| e.to_string()).and_then(target_for)).transpose()
}

/// Argon2id cost for new files. "strong" costs 4x the memory of "standard",
/// which makes offline guessing that much more expensive and opening a bit slower.
fn kdf_for(strength: &str) -> KdfCost {
    match strength {
        "strong" => KdfCost { m_cost_kib: 256 * 1024, t_cost: 3, p_cost: 4 },
        _ => KdfCost::default(),
    }
}

/// Folder -> `.lockey`. With `remove_original`, the folder is deleted only
/// after the new file has been read back in full with the same password.
#[tauri::command]
pub async fn lock_folder(
    folder: String,
    password: String,
    remove_original: bool,
    strength: String,
) -> CmdResult<LockOutcome> {
    let password = Zeroizing::new(password);
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!("The password needs at least {MIN_PASSWORD_CHARS} characters."));
    }
    let folder = std::path::absolute(PathBuf::from(folder)).map_err(io_msg)?;
    let dest = lockey_core::default_sealed_path(&folder).map_err(io_msg)?;
    if dest.exists() {
        return Err(format!(
            "There's already a {} next to this folder. Open it, or move it somewhere else first.",
            display_name(&dest)
        ));
    }

    blocking(move || {
        let opts = SealOptions { kdf: kdf_for(&strength), ..SealOptions::default() };
        lockey_core::seal_folder(&folder, &dest, password.as_bytes(), &opts)?;
        let entries = match lockey_core::inspect(&dest, password.as_bytes()) {
            Ok(e) => e,
            Err(e) => {
                let _ = fs::remove_file(&dest);
                return Err(e);
            }
        };
        let remove_error = if remove_original {
            fs::remove_dir_all(&folder).err().map(|e| friendly(e.into()))
        } else {
            None
        };
        Ok(LockOutcome {
            file_name: display_name(&dest),
            file: dest.display().to_string(),
            items: entries.len(),
            bytes: fs::metadata(&dest)?.len(),
            original_removed: remove_original && remove_error.is_none(),
            remove_error,
        })
    })
    .await
}

#[tauri::command]
pub async fn peek(file: String, password: String) -> CmdResult<Vec<PeekEntry>> {
    let password = Zeroizing::new(password);
    blocking(move || {
        let entries = lockey_core::inspect(Path::new(&file), password.as_bytes())?;
        Ok(entries
            .into_iter()
            .map(|e| PeekEntry {
                path: e.path.to_string_lossy().trim_end_matches(['/', '\\']).to_string(),
                size: e.size,
                is_dir: e.is_dir,
            })
            .collect())
    })
    .await
}

/// `.lockey` -> folder, next to the file. Unless `keep_sealed`, the `.lockey`
/// is deleted once the folder is fully restored and authenticated, so there
/// is never a stale locked copy lying around to be opened into a duplicate.
#[tauri::command]
pub async fn unlock(file: String, password: String, keep_sealed: bool) -> CmdResult<UnlockOutcome> {
    let password = Zeroizing::new(password);
    blocking(move || {
        let file = std::path::absolute(PathBuf::from(file))?;
        let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let restored = lockey_core::unseal(&file, password.as_bytes(), &parent)?;
        let remove_error = if keep_sealed { None } else { fs::remove_file(&file).err().map(|e| friendly(e.into())) };
        Ok(UnlockOutcome {
            path: restored.path.display().to_string(),
            renamed: restored.renamed,
            sealed_removed: !keep_sealed && remove_error.is_none(),
            remove_error,
        })
    })
    .await
}

#[tauri::command]
pub fn show_in_explorer(path: String) -> CmdResult<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let p = Path::new(&path);
        let arg = if p.is_dir() { format!("\"{path}\"") } else { format!("/select,\"{path}\"") };
        std::process::Command::new("explorer.exe").raw_arg(arg).spawn().map_err(io_msg)?;
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

#[tauri::command]
pub fn association_status() -> CmdResult<assoc::Status> {
    assoc::status().map_err(io_msg)
}

/// `kind` is "fileType" (double-click .lockey) or "folderMenu" (right-click a folder).
#[tauri::command]
pub fn set_association(kind: String, enabled: bool) -> CmdResult<assoc::Status> {
    match kind.as_str() {
        "fileType" => assoc::set_file_type(enabled),
        "folderMenu" => assoc::set_folder_menu(enabled),
        _ => return Err(format!("unknown integration {kind:?}")),
    }
    .map_err(io_msg)?;
    assoc::status().map_err(io_msg)
}

#[tauri::command]
pub fn supports_transparency() -> bool {
    assoc::supports_mica()
}

/// Title-bar theme plus the window material. `theme` is "system", "light" or
/// "dark"; `dark` is what the UI resolved it to. Returns whether Mica is on,
/// so the UI knows to paint a solid background instead.
#[tauri::command]
pub fn apply_appearance(window: WebviewWindow, theme: String, dark: bool, transparency: bool) -> bool {
    let _ = window.set_theme(match theme.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    });
    let mica = transparency && assoc::supports_mica();
    let effects = mica.then(|| {
        EffectsBuilder::new().effect(if dark { Effect::MicaDark } else { Effect::MicaLight }).build()
    });
    window.set_effects(effects).is_ok() && mica
}

/// Opens one of Lockey's fixed links in the default browser.
#[tauri::command]
pub fn open_link(which: String) -> CmdResult<()> {
    const REPO: &str = "https://github.com/Terra-Interactive/Lockey";
    let url = match which.as_str() {
        "repo" => REPO.to_string(),
        "releases" => format!("{REPO}/releases"),
        "issues" => format!("{REPO}/issues"),
        "format" => format!("{REPO}/blob/main/FORMAT.md"),
        _ => return Err("unknown link".into()),
    };
    std::process::Command::new("explorer.exe").arg(url).spawn().map_err(io_msg)?;
    Ok(())
}