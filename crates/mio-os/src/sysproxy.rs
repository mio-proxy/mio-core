use serde::Serialize;

const WIN_BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyState {
    pub enabled: bool,
    pub server: String,
}

#[cfg(target_os = "windows")]
fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn get_system_proxy() -> Result<SystemProxyState, String> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_SZ, RegCloseKey, RegOpenKeyExW,
            RegQueryValueExW,
        };

        let subkey = wide_null(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if rc != 0 {
            return Ok(SystemProxyState {
                enabled: false,
                server: String::new(),
            });
        }

        let val_enable_name = wide_null("ProxyEnable");
        let mut reg_type = 0u32;
        let mut dword_val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let enable_rc = unsafe {
            RegQueryValueExW(
                hkey,
                val_enable_name.as_ptr(),
                std::ptr::null_mut(),
                &mut reg_type,
                (&mut dword_val as *mut u32).cast(),
                &mut size,
            )
        };
        let enabled = enable_rc == 0 && reg_type == REG_DWORD && dword_val != 0;

        let val_server_name = wide_null("ProxyServer");
        let mut buf = vec![0u16; 512];
        let mut bytes_len = (buf.len() * 2) as u32;
        let mut srv_type = 0u32;
        let srv_rc = unsafe {
            RegQueryValueExW(
                hkey,
                val_server_name.as_ptr(),
                std::ptr::null_mut(),
                &mut srv_type,
                buf.as_mut_ptr().cast(),
                &mut bytes_len,
            )
        };
        unsafe { RegCloseKey(hkey) };

        let server = if srv_rc == 0 && srv_type == REG_SZ {
            let chars = (bytes_len as usize) / 2;
            let slice = &buf[..chars.min(buf.len())];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            String::from_utf16_lossy(&slice[..end])
        } else {
            String::new()
        };

        Ok(SystemProxyState { enabled, server })
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(SystemProxyState {
            enabled: false,
            server: String::new(),
        })
    }
}

pub fn matches_local_proxy_server(server: &str, expected_port: u16) -> bool {
    if expected_port == 0 {
        return false;
    }
    let needles = [
        format!("127.0.0.1:{expected_port}"),
        format!("localhost:{expected_port}"),
        format!("[::1]:{expected_port}"),
    ];
    for part in server.split(';') {
        let trimmed = part.trim();
        let addr = match trimmed.split_once('=') {
            Some((_, rhs)) => rhs.trim(),
            None => trimmed,
        };
        let cleaned = addr
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_start_matches("socks5://")
            .trim_end_matches('/');
        if needles.iter().any(|n| cleaned.eq_ignore_ascii_case(n)) {
            return true;
        }
    }
    false
}

/// P1-3: Cleans up leftover OS system proxy pointing to `127.0.0.1:<expected_port>` from a previous crash.
pub fn cleanup_stale_system_proxy(expected_port: u16) -> Result<bool, String> {
    let state = get_system_proxy()?;
    if state.enabled && matches_local_proxy_server(&state.server, expected_port) {
        set_system_proxy(false, expected_port)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn set_system_proxy(enabled: bool, port: u16) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Networking::WinInet::{
            INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
        };
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegSetValueExW,
        };

        let subkey = wide_null(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return Err(format!("RegCreateKeyExW failed with error {rc}"));
        }

        let enable_val: u32 = if enabled { 1 } else { 0 };
        let name_enable = wide_null("ProxyEnable");
        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                name_enable.as_ptr(),
                0,
                REG_DWORD,
                (&enable_val as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if set_rc != 0 {
            unsafe { RegCloseKey(hkey) };
            return Err(format!("Failed writing ProxyEnable (error {set_rc})"));
        }

        if enabled {
            let server_w = wide_null(&format!("127.0.0.1:{port}"));
            let name_server = wide_null("ProxyServer");
            let rc1 = unsafe {
                RegSetValueExW(
                    hkey,
                    name_server.as_ptr(),
                    0,
                    REG_SZ,
                    server_w.as_ptr().cast(),
                    (server_w.len() * 2) as u32,
                )
            };

            let override_w = wide_null(WIN_BYPASS);
            let name_override = wide_null("ProxyOverride");
            let rc2 = unsafe {
                RegSetValueExW(
                    hkey,
                    name_override.as_ptr(),
                    0,
                    REG_SZ,
                    override_w.as_ptr().cast(),
                    (override_w.len() * 2) as u32,
                )
            };
            if rc1 != 0 || rc2 != 0 {
                unsafe { RegCloseKey(hkey) };
                return Err(format!("Failed writing ProxyServer/ProxyOverride ({rc1}/{rc2})"));
            }
        }

        unsafe {
            RegCloseKey(hkey);
            InternetSetOptionW(
                std::ptr::null_mut(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                std::ptr::null_mut(),
                0,
            );
            InternetSetOptionW(
                std::ptr::null_mut(),
                INTERNET_OPTION_REFRESH,
                std::ptr::null_mut(),
                0,
            );
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("networksetup")
            .arg("-listallnetworkservices")
            .output()
            .map_err(|e| format!("networksetup failed: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let svc = line.trim();
            if svc.is_empty() || svc.starts_with("An asterisk") {
                continue;
            }
            if enabled {
                let port_s = port.to_string();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setwebproxy", svc, "127.0.0.1", &port_s])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsecurewebproxy", svc, "127.0.0.1", &port_s])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsocksfirewallproxy", svc, "127.0.0.1", &port_s])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setwebproxystate", svc, "on"])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsecurewebproxystate", svc, "on"])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsocksfirewallproxystate", svc, "on"])
                    .output();
            } else {
                let _ = std::process::Command::new("networksetup")
                    .args(["-setwebproxystate", svc, "off"])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsecurewebproxystate", svc, "off"])
                    .output();
                let _ = std::process::Command::new("networksetup")
                    .args(["-setsocksfirewallproxystate", svc, "off"])
                    .output();
            }
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if enabled {
            let port_s = port.to_string();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy", "mode", "manual"])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.http", "host", "127.0.0.1"])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.http", "port", &port_s])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.https", "host", "127.0.0.1"])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.https", "port", &port_s])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.socks", "host", "127.0.0.1"])
                .output();
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy.socks", "port", &port_s])
                .output();
        } else {
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy", "mode", "none"])
                .output();
        }
        Ok(())
    }
}

pub fn open_proxy_terminal(port: u16, title: &str, shell: &str) -> Result<(), String> {
    let http_url = format!("http://127.0.0.1:{port}");
    let socks_url = format!("socks5://127.0.0.1:{port}");
    let clean_title = if title.trim().is_empty() {
        "Mio Proxy"
    } else {
        title.trim()
    };
    let use_powershell = shell.trim().eq_ignore_ascii_case("powershell")
        || shell.trim().eq_ignore_ascii_case("pwsh");

    #[cfg(target_os = "windows")]
    {
        if use_powershell {
            let ps_init = format!(
                "$env:HTTP_PROXY='{http_url}'; $env:HTTPS_PROXY='{http_url}'; $env:ALL_PROXY='{socks_url}'; $Host.UI.RawUI.WindowTitle='{clean_title} ({port})'"
            );
            let pwsh_exe = if crate::process::find_in_path(&["pwsh.exe"]).is_some() {
                "pwsh.exe"
            } else {
                "powershell.exe"
            };
            let wt_res = std::process::Command::new("wt.exe")
                .args([pwsh_exe, "-NoExit", "-Command", &ps_init])
                .spawn();
            if wt_res.is_ok() {
                return Ok(());
            }
            std::process::Command::new("cmd.exe")
                .args([
                    "/c",
                    "start",
                    pwsh_exe,
                    "-NoExit",
                    "-Command",
                    &ps_init,
                ])
                .spawn()
                .map_err(|e| format!("Failed launching PowerShell terminal: {e}"))?;
            return Ok(());
        }

        let cmd_init = format!(
            "set HTTP_PROXY={http_url}&& set HTTPS_PROXY={http_url}&& set ALL_PROXY={socks_url}&& title {clean_title} ({port})"
        );
        let wt_res = std::process::Command::new("wt.exe")
            .args(["cmd", "/k", &cmd_init])
            .spawn();
        if wt_res.is_ok() {
            return Ok(());
        }
        std::process::Command::new("cmd.exe")
            .args(["/c", "start", "cmd.exe", "/k", &cmd_init])
            .spawn()
            .map_err(|e| format!("Failed launching terminal: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let _ = use_powershell;
        let script = format!(
            "tell application \"Terminal\" to do script \"export http_proxy={http_url} https_proxy={http_url} all_proxy={socks_url}\""
        );
        std::process::Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .map_err(|e| format!("Failed launching Terminal.app: {e}"))?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = use_powershell;
        std::process::Command::new("sh")
            .args([
                "-c",
                &format!(
                    "export http_proxy={http_url} https_proxy={http_url} all_proxy={socks_url}; x-terminal-emulator || gnome-terminal || xterm"
                ),
            ])
            .spawn()
            .map_err(|e| format!("Failed launching terminal: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_matching_local_proxy_strings() {
        assert!(matches_local_proxy_server("127.0.0.1:7890", 7890));
        assert!(matches_local_proxy_server("http://localhost:7890/", 7890));
        assert!(matches_local_proxy_server(
            "http=127.0.0.1:7890;https=127.0.0.1:7890",
            7890
        ));
        assert!(!matches_local_proxy_server("127.0.0.1:7891", 7890));
        assert!(!matches_local_proxy_server("10.0.0.2:7890", 7890));
    }
}
