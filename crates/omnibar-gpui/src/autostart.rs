//! Start-with-Windows toggle for the GPUI shell (T10).
//!
//! Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\OmniBar`
//! = the current exe path, quoted. Linux (dev fallback): an XDG autostart
//! `.desktop` file. Enabled state is read from the OS each time, so the
//! Settings toggle and the tray menu always agree with reality.

const RUN_VALUE: &str = "OmniBar";

fn exe_path() -> Option<String> {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn is_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        match hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") {
            Ok(key) => key.get_value::<String, _>(RUN_VALUE).is_ok(),
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        autostart_file().map(|p| p.exists()).unwrap_or(false)
    }
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_WRITE)
            .map_err(|e| e.to_string())?;
        if on {
            let exe = exe_path().ok_or("current exe path unavailable")?;
            key.set_value(RUN_VALUE, &format!("\"{exe}\""))
                .map_err(|e| e.to_string())
        } else {
            match key.delete_value(RUN_VALUE) {
                Ok(()) => Ok(()),
                Err(_) if !is_enabled() => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }
    }
    #[cfg(not(windows))]
    {
        let path = autostart_file().ok_or("no config dir for autostart file")?;
        if on {
            let exe = exe_path().ok_or("current exe path unavailable")?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let body = format!(
                "[Desktop Entry]\nType=Application\nName=OmniBar\nExec={exe}\nHidden=false\nNoDisplay=false\nX-GNOME-Autostart-enabled=true\n"
            );
            std::fs::write(&path, body).map_err(|e| e.to_string())
        } else if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
fn autostart_file() -> Option<std::path::PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => std::path::PathBuf::from(v),
        _ => std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))?,
    };
    Some(base.join("autostart").join("omnibar.desktop"))
}
