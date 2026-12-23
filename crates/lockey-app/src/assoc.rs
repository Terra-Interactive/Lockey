//! Per-user shell integration (HKCU, no admin needed):
//! - `.lockey` files open in Lockey on double-click
//! - right-click a folder -> "Hide with Lockey"
//!
//! The NSIS installer registers the file type itself; this lets a portable or
//! dev build do the same, and points the entries at whichever exe is running.

use std::io;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub file_type: bool,
    pub folder_menu: bool,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    const PROG_ID: &str = "Lockey.Vault";
    const EXT_KEY: &str = r"Software\Classes\.lockey";
    const PROG_KEY: &str = r"Software\Classes\Lockey.Vault";
    const FOLDER_VERB: &str = r"Software\Classes\Directory\shell\Lockey";

    fn exe() -> io::Result<String> {
        Ok(std::env::current_exe()?.display().to_string())
    }

    fn open_command(exe: &str) -> String {
        format!("\"{exe}\" \"%1\"")
    }

    fn read(hkcu: &RegKey, path: &str) -> Option<String> {
        hkcu.open_subkey(path).and_then(|k| k.get_value::<String, _>("")).ok()
    }

    fn write(hkcu: &RegKey, path: &str, name: &str, value: &str) -> io::Result<()> {
        let (key, _) = hkcu.create_subkey(path)?;
        key.set_value(name, &value.to_string())
    }

    pub fn status() -> io::Result<Status> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let cmd = open_command(&exe()?);
        let cmd = Some(cmd.as_str());
        Ok(Status {
            file_type: read(&hkcu, EXT_KEY).as_deref() == Some(PROG_ID)
                && read(&hkcu, &format!(r"{PROG_KEY}\shell\open\command")).as_deref() == cmd,
            folder_menu: read(&hkcu, &format!(r"{FOLDER_VERB}\command")).as_deref() == cmd,
        })
    }

    /// `.lockey` files open in Lockey on double-click.
    pub fn set_file_type(on: bool) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if on {
            let exe = exe()?;
            write(&hkcu, EXT_KEY, "", PROG_ID)?;
            write(&hkcu, PROG_KEY, "", "Lockey hidden folder")?;
            write(&hkcu, &format!(r"{PROG_KEY}\DefaultIcon"), "", &format!("{exe},0"))?;
            write(&hkcu, &format!(r"{PROG_KEY}\shell\open\command"), "", &open_command(&exe))?;
        } else {
            // Only remove the extension mapping if it's still ours.
            if read(&hkcu, EXT_KEY).as_deref() == Some(PROG_ID) {
                delete_tree(&hkcu, EXT_KEY)?;
            }
            delete_tree(&hkcu, PROG_KEY)?;
        }
        notify_shell();
        Ok(())
    }

    /// Right-click a folder -> "Hide with Lockey".
    pub fn set_folder_menu(on: bool) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if on {
            let exe = exe()?;
            write(&hkcu, FOLDER_VERB, "", "Hide with Lockey")?;
            write(&hkcu, FOLDER_VERB, "Icon", &format!("{exe},0"))?;
            write(&hkcu, &format!(r"{FOLDER_VERB}\command"), "", &open_command(&exe))?;
        } else {
            delete_tree(&hkcu, FOLDER_VERB)?;
        }
        notify_shell();
        Ok(())
    }

    /// Mica needs Windows 11 (build 22000+).
    pub fn supports_mica() -> bool {
        RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
            .ok()
            .and_then(|b| b.parse::<u32>().ok())
            .is_some_and(|b| b >= 22000)
    }

    fn delete_tree(hkcu: &RegKey, path: &str) -> io::Result<()> {
        match hkcu.delete_subkey_all(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// Tell Explorer to refresh icons and verbs right away.
    fn notify_shell() {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        // SAFETY: documented usage; both item pointers may be null for ASSOCCHANGED.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn status() -> io::Result<Status> {
        Ok(Status { file_type: false, folder_menu: false })
    }
    pub fn set_file_type(_on: bool) -> io::Result<()> {
        Err(io::Error::other("shell integration is only available on Windows"))
    }
    pub fn set_folder_menu(_on: bool) -> io::Result<()> {
        Err(io::Error::other("shell integration is only available on Windows"))
    }
    pub fn supports_mica() -> bool {
        false
    }
}

pub use imp::{set_file_type, set_folder_menu, status, supports_mica};
