//! Start-with-Windows toggle for the GPUI shell.
//!
//! Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\OmniBar`
//! = the current exe path, quoted, and `StartupApproved\Run\OmniBar` not
//! marked disabled (`0x03`) by Task Manager. Linux (dev fallback): an XDG
//! autostart `.desktop` file. Enabled state is read from the OS each time,
//! so the Settings toggle and the tray menu always agree with reality.

#[cfg(windows)]
const RUN_VALUE: &str = "OmniBar";
#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

fn exe_path() -> Option<String> {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(any(windows, test))]
fn normalize_windows_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    let stripped = unquoted.strip_prefix(r"\\?\").unwrap_or(unquoted);
    stripped.replace('/', "\\").to_lowercase()
}

#[cfg(any(windows, test))]
fn run_value_matches_exe(value: &str, exe: &str) -> bool {
    !exe.is_empty() && normalize_windows_path(value) == normalize_windows_path(exe)
}

#[cfg(any(windows, test))]
fn startup_approved_enabled(bytes: Option<&[u8]>) -> bool {
    bytes
        .and_then(|b| b.first())
        .is_none_or(|flag| *flag != 0x03)
}

pub fn is_enabled() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let Some(exe) = exe_path() else {
            return false;
        };
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let Ok(run) = hkcu.open_subkey(RUN_KEY) else {
            return false;
        };
        let Ok(value) = run.get_value::<String, _>(RUN_VALUE) else {
            return false;
        };
        if !run_value_matches_exe(&value, &exe) {
            return false;
        }
        let approved = hkcu
            .open_subkey(STARTUP_APPROVED_KEY)
            .ok()
            .and_then(|k| k.get_raw_value(RUN_VALUE).ok());
        startup_approved_enabled(approved.as_ref().map(|rv| rv.bytes.as_ref()))
    }
    #[cfg(not(windows))]
    {
        autostart_file().map(|p| p.exists()).unwrap_or(false)
    }
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::borrow::Cow;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE, REG_BINARY};
        use winreg::{RegKey, RegValue};

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(RUN_KEY, KEY_WRITE)
            .map_err(|e| e.to_string())?;
        let set_startup_approved = |flag: u8| {
            if let Ok(approved) = hkcu.open_subkey_with_flags(STARTUP_APPROVED_KEY, KEY_WRITE) {
                let bytes = [flag, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                let raw = RegValue {
                    vtype: REG_BINARY,
                    bytes: Cow::Borrowed(&bytes),
                };
                let _ = approved.set_raw_value(RUN_VALUE, &raw);
            }
        };
        if on {
            let exe = exe_path().ok_or("current exe path unavailable")?;
            key.set_value(RUN_VALUE, &format!("\"{exe}\""))
                .map_err(|e| e.to_string())?;
            set_startup_approved(0x02);
            Ok(())
        } else {
            let deleted = match key.delete_value(RUN_VALUE) {
                Ok(()) => Ok(()),
                Err(_) if key.get_value::<String, _>(RUN_VALUE).is_err() => Ok(()),
                Err(e) => Err(e.to_string()),
            };
            if deleted.is_ok() {
                set_startup_approved(0x03);
            }
            deleted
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

#[cfg(test)]
mod tests {
    use super::{run_value_matches_exe, startup_approved_enabled};

    #[test]
    fn run_value_requires_matching_executable_path() {
        let exe = r"C:\Users\Hitsu\AppData\Local\Programs\OmniBar\OmniBar-GPUI.exe";
        assert!(run_value_matches_exe(
            r#""C:\Users\Hitsu\AppData\Local\Programs\OmniBar\OmniBar-GPUI.exe""#,
            exe
        ));
        assert!(run_value_matches_exe(
            r"c:\users\hitsu\appdata\local\programs\omnibar\omnibar-gpui.exe",
            exe
        ));
        assert!(run_value_matches_exe(
            r"C:/Users/Hitsu/AppData/Local/Programs/OmniBar/OmniBar-GPUI.exe",
            exe
        ));
        assert!(!run_value_matches_exe(
            r#""C:\Users\Hitsu\AppData\Local\Temp\OmniBar-test.exe""#,
            exe
        ));
        assert!(!run_value_matches_exe("", exe));
    }

    #[test]
    fn startup_approved_disabled_flag_overrides_present_run_value() {
        assert!(startup_approved_enabled(None));
        assert!(startup_approved_enabled(Some(&[
            2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(startup_approved_enabled(Some(&[])));
        assert!(!startup_approved_enabled(Some(&[
            3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
    }
}
