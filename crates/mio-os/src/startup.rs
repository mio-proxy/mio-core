use std::path::Path;

pub fn launched_hidden() -> bool {
    std::env::args().any(|a| a == "--hidden" || a == "--minimized")
}

pub fn format_windows_run_command(exe_path: &Path, start_hidden: bool) -> String {
    if start_hidden {
        format!("\"{}\" --hidden", exe_path.display())
    } else {
        format!("\"{}\"", exe_path.display())
    }
}

pub fn format_linux_desktop_entry(app_name: &str, exe_path: &Path, start_hidden: bool) -> String {
    let args = if start_hidden { " --hidden" } else { "" };
    format!(
        "[Desktop Entry]\nType=Application\nName={app_name}\nExec=\"{}\"{args}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe_path.display()
    )
}

pub fn format_macos_launch_agent_plist(
    app_id: &str,
    exe_path: &Path,
    start_hidden: bool,
) -> String {
    let hidden_arg = if start_hidden {
        "\n        <string>--hidden</string>"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>Label</key>\n    <string>{app_id}</string>\n    <key>ProgramArguments</key>\n    <array>\n        <string>{}</string>{hidden_arg}\n    </array>\n    <key>RunAtLoad</key>\n    <true/>\n</dict>\n</plist>\n",
        exe_path.display()
    )
}

pub fn apply_launch_at_login(
    app_name: &str,
    app_id: &str,
    enabled: bool,
    start_hidden: bool,
) -> Result<(), String> {
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Failed resolving exe path: {e}"))?;

    #[cfg(target_os = "windows")]
    {
        let _ = app_id;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
            RegOpenKeyExW, RegSetValueExW,
        };

        let subkey: Vec<u16> = std::ffi::OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let val_name: Vec<u16> = std::ffi::OsStr::new(app_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let mut hkey: HKEY = std::ptr::null_mut();
        let open_rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
        if open_rc != ERROR_SUCCESS || hkey.is_null() {
            return Err(format!("Failed opening HKCU Run key (win32={open_rc})"));
        }

        let res = if enabled {
            let cmd = format_windows_run_command(&exe_path, start_hidden);
            let wide: Vec<u16> = std::ffi::OsStr::new(&cmd)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let rc = unsafe {
                RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr().cast(),
                    (wide.len() * 2) as u32,
                )
            };
            if rc == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("Failed setting HKCU Run value (win32={rc})"))
            }
        } else {
            let rc = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
            if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("Failed removing HKCU Run value (win32={rc})"))
            }
        };
        unsafe { RegCloseKey(hkey) };
        res
    }

    #[cfg(target_os = "macos")]
    {
        let _ = app_name;
        let home = std::env::var_os("HOME").ok_or_else(|| "HOME not set".to_string())?;
        let agents_dir = Path::new(&home).join("Library/LaunchAgents");
        let plist_path = agents_dir.join(format!("{app_id}.plist"));
        if enabled {
            std::fs::create_dir_all(&agents_dir)
                .map_err(|e| format!("Failed creating LaunchAgents dir: {e}"))?;
            let content = format_macos_launch_agent_plist(app_id, &exe_path, start_hidden);
            std::fs::write(&plist_path, content)
                .map_err(|e| format!("Failed writing LaunchAgent plist: {e}"))
        } else if plist_path.exists() {
            std::fs::remove_file(&plist_path)
                .map_err(|e| format!("Failed removing LaunchAgent plist: {e}"))
        } else {
            Ok(())
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
            .ok_or_else(|| "Config directory not set".to_string())?;
        let autostart_dir = config_dir.join("autostart");
        let desktop_path = autostart_dir.join(format!("{app_id}.desktop"));
        if enabled {
            std::fs::create_dir_all(&autostart_dir)
                .map_err(|e| format!("Failed creating autostart dir: {e}"))?;
            let content = format_linux_desktop_entry(app_name, &exe_path, start_hidden);
            std::fs::write(&desktop_path, content)
                .map_err(|e| format!("Failed writing autostart desktop file: {e}"))
        } else if desktop_path.exists() {
            std::fs::remove_file(&desktop_path)
                .map_err(|e| format!("Failed removing autostart desktop file: {e}"))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_autostart_commands_with_and_without_hidden_flag() {
        let exe = Path::new("C:\\Program Files\\MioBox\\MioBox.exe");
        assert_eq!(
            format_windows_run_command(exe, false),
            "\"C:\\Program Files\\MioBox\\MioBox.exe\""
        );
        assert_eq!(
            format_windows_run_command(exe, true),
            "\"C:\\Program Files\\MioBox\\MioBox.exe\" --hidden"
        );

        let linux_exe = Path::new("/opt/miobox/MioBox");
        assert!(format_linux_desktop_entry("MioBox", linux_exe, true).contains("--hidden"));
        assert!(!format_linux_desktop_entry("MioBox", linux_exe, false).contains("--hidden"));

        let mac_plist = format_macos_launch_agent_plist("com.mioproxy.miobox", linux_exe, true);
        assert!(mac_plist.contains("<string>--hidden</string>"));
        assert!(mac_plist.contains("<string>com.mioproxy.miobox</string>"));
    }
}
