use serde::Serialize;

#[cfg(target_os = "windows")]
const WIN_BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";
#[cfg(any(target_os = "macos", test))]
const MACOS_BYPASS: &[&str] = &[
    "127.0.0.1",
    "localhost",
    "::1",
    "*.local",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
];
#[cfg(any(all(unix, not(target_os = "macos")), test))]
const LINUX_GNOME_BYPASS: &[&str] = &[
    "localhost",
    ".local",
    "127.0.0.1/8",
    "192.168.0.0/16",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "::1",
];
#[cfg(all(unix, not(target_os = "macos")))]
const LINUX_KDE_BYPASS: &str =
    "localhost,.local,127.0.0.1/8,192.168.0.0/16,10.0.0.0/8,172.16.0.0/12,::1";
#[cfg(target_os = "macos")]
const NETWORKSETUP: &str = "/usr/sbin/networksetup";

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

pub fn parse_macos_network_services(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !line.starts_with('*'))
        .filter(|line| !line.starts_with("An asterisk "))
        .map(str::to_owned)
        .collect()
}

pub fn parse_macos_webproxy_output(stdout: &str) -> Option<SystemProxyState> {
    let mut enabled = false;
    let mut server = String::new();
    let mut port: u16 = 0;

    for line in stdout.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.eq_ignore_ascii_case("Enabled") {
            enabled = val.eq_ignore_ascii_case("Yes") || val == "1";
        } else if key.eq_ignore_ascii_case("Server") {
            server = val.to_string();
        } else if key.eq_ignore_ascii_case("Port") {
            port = val.parse::<u16>().unwrap_or(0);
        }
    }

    if enabled && !server.is_empty() && port > 0 {
        Some(SystemProxyState {
            enabled: true,
            server: format!("{server}:{port}"),
        })
    } else {
        None
    }
}

pub fn format_gsettings_string_list(values: &[&str]) -> String {
    let mut out = String::from("[");
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push('\'');
        out.push_str(&value.replace('\'', "\\'"));
        out.push('\'');
    }
    out.push(']');
    out
}

pub fn parse_gsettings_proxy_state(mode: &str, host: &str, port: &str) -> SystemProxyState {
    let clean = |s: &str| s.trim().trim_matches('\'').trim_matches('"').trim().to_string();
    let mode_val = clean(mode);
    let host_val = clean(host);
    let port_val = clean(port).parse::<u16>().unwrap_or(0);
    if mode_val.eq_ignore_ascii_case("manual") && !host_val.is_empty() && port_val > 0 {
        SystemProxyState {
            enabled: true,
            server: format!("{host_val}:{port_val}"),
        }
    } else {
        SystemProxyState {
            enabled: false,
            server: String::new(),
        }
    }
}

pub fn parse_kde_kioslaverc_proxy(text: &str) -> Option<SystemProxyState> {
    let mut in_proxy_section = false;
    let mut proxy_type: Option<u8> = None;
    let mut http_proxy = String::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if proxy_type == Some(1) && !http_proxy.is_empty() {
                break;
            }
            in_proxy_section = line == "[Proxy Settings]" || line == "[Proxy]";
            if in_proxy_section {
                proxy_type = None;
                http_proxy.clear();
            }
            continue;
        }
        if !in_proxy_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key == "ProxyType" {
                proxy_type = val.parse::<u8>().ok();
            } else if key == "httpProxy" {
                http_proxy = val
                    .trim_start_matches("http://")
                    .trim_start_matches("https://")
                    .trim()
                    .replace(' ', ":");
            }
        }
    }

    if proxy_type == Some(1) && !http_proxy.is_empty() {
        Some(SystemProxyState {
            enabled: true,
            server: http_proxy,
        })
    } else {
        None
    }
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
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new(NETWORKSETUP)
            .arg("-listallnetworkservices")
            .output()
            .map_err(|e| format!("networksetup failed: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for svc in parse_macos_network_services(&text) {
            if let Ok(web) = std::process::Command::new(NETWORKSETUP)
                .args(["-getwebproxy", &svc])
                .output()
                && web.status.success()
                && let Some(state) = parse_macos_webproxy_output(&String::from_utf8_lossy(&web.stdout))
            {
                return Ok(state);
            }
        }
        Ok(SystemProxyState {
            enabled: false,
            server: String::new(),
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let read_gsetting = |schema: &str, key: &str| -> Option<String> {
            let out = std::process::Command::new("gsettings")
                .args(["get", schema, key])
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
        };
        if let (Some(mode), Some(host), Some(port)) = (
            read_gsetting("org.gnome.system.proxy", "mode"),
            read_gsetting("org.gnome.system.proxy.http", "host"),
            read_gsetting("org.gnome.system.proxy.http", "port"),
        ) {
            let gnome = parse_gsettings_proxy_state(&mode, &host, &port);
            if gnome.enabled {
                return Ok(gnome);
            }
        }
        let cfg_dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")));
        if let Some(dir) = cfg_dir
            && let Ok(text) = std::fs::read_to_string(dir.join("kioslaverc"))
            && let Some(kde) = parse_kde_kioslaverc_proxy(&text)
        {
            return Ok(kde);
        }
        Ok(SystemProxyState {
            enabled: false,
            server: String::new(),
        })
    }
    #[cfg(not(any(target_os = "windows", unix)))]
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

/// Returns the current platform's default system proxy bypass entries.
pub fn default_system_proxy_bypass() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        WIN_BYPASS.split(';').map(str::to_owned).collect()
    }
    #[cfg(target_os = "macos")]
    {
        MACOS_BYPASS.iter().map(|s| (*s).to_owned()).collect()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        LINUX_GNOME_BYPASS.iter().map(|s| (*s).to_owned()).collect()
    }
}

fn resolve_bypass_entries(custom_bypass: Option<&[String]>, defaults: &[&str]) -> Vec<String> {
    if let Some(list) = custom_bypass {
        let cleaned: Vec<String> = list
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    defaults.iter().map(|s| (*s).to_owned()).collect()
}

pub fn set_system_proxy(enabled: bool, port: u16) -> Result<(), String> {
    set_system_proxy_with_bypass(enabled, port, None)
}

pub fn set_system_proxy_with_bypass(
    enabled: bool,
    port: u16,
    custom_bypass: Option<&[String]>,
) -> Result<(), String> {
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

            let win_defaults: Vec<&str> = WIN_BYPASS.split(';').collect();
            let bypass_joined = resolve_bypass_entries(custom_bypass, &win_defaults).join(";");
            let override_w = wide_null(&bypass_joined);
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
        let out = std::process::Command::new(NETWORKSETUP)
            .arg("-listallnetworkservices")
            .output()
            .map_err(|e| format!("networksetup failed: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        for svc in parse_macos_network_services(&text) {
            if enabled {
                let port_s = port.to_string();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setautoproxystate", &svc, "off"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setwebproxy", &svc, "127.0.0.1", &port_s])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsecurewebproxy", &svc, "127.0.0.1", &port_s])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsocksfirewallproxy", &svc, "127.0.0.1", &port_s])
                    .output();
                let bypass_list = resolve_bypass_entries(custom_bypass, MACOS_BYPASS);
                let mut bypass_args: Vec<&str> = vec!["-setproxybypassdomains", &svc];
                bypass_args.extend(bypass_list.iter().map(String::as_str));
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(&bypass_args)
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setwebproxystate", &svc, "on"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsecurewebproxystate", &svc, "on"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsocksfirewallproxystate", &svc, "on"])
                    .output();
            } else {
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setautoproxystate", &svc, "off"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setwebproxystate", &svc, "off"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsecurewebproxystate", &svc, "off"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setsocksfirewallproxystate", &svc, "off"])
                    .output();
                let _ = std::process::Command::new(NETWORKSETUP)
                    .args(["-setproxybypassdomains", &svc, "Empty"])
                    .output();
            }
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if enabled {
            let port_s = port.to_string();
            let gnome_bypass = resolve_bypass_entries(custom_bypass, LINUX_GNOME_BYPASS);
            let gnome_refs: Vec<&str> = gnome_bypass.iter().map(String::as_str).collect();
            let ignore_hosts = format_gsettings_string_list(&gnome_refs);
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy", "ignore-hosts", &ignore_hosts])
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
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy", "mode", "manual"])
                .output();

            if let Some(kwrite) = crate::process::find_in_path(&["kwriteconfig6", "kwriteconfig5"]) {
                let http_val = format!("http://127.0.0.1:{port}");
                let socks_val = format!("socks://127.0.0.1:{port}");
                for group in ["Proxy Settings", "Proxy"] {
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "ProxyType", "1"])
                        .output();
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "httpProxy", &http_val])
                        .output();
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "httpsProxy", &http_val])
                        .output();
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "socksProxy", &socks_val])
                        .output();
                    let kde_bypass = resolve_bypass_entries(
                        custom_bypass,
                        &LINUX_KDE_BYPASS.split(',').collect::<Vec<_>>(),
                    )
                    .join(",");
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "NoProxyFor", &kde_bypass])
                        .output();
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "UseSameProxy", "true"])
                        .output();
                }
                for cmd in ["kbuildsycoca6", "kbuildsycoca5"] {
                    if let Some(bin) = crate::process::find_in_path(&[cmd]) {
                        let _ = std::process::Command::new(bin).output();
                    }
                }
            }
        } else {
            let _ = std::process::Command::new("gsettings")
                .args(["set", "org.gnome.system.proxy", "mode", "none"])
                .output();
            if let Some(kwrite) = crate::process::find_in_path(&["kwriteconfig6", "kwriteconfig5"]) {
                for group in ["Proxy Settings", "Proxy"] {
                    let _ = std::process::Command::new(&kwrite)
                        .args(["--file", "kioslaverc", "--group", group, "--key", "ProxyType", "0"])
                        .output();
                }
                for cmd in ["kbuildsycoca6", "kbuildsycoca5"] {
                    if let Some(bin) = crate::process::find_in_path(&[cmd]) {
                        let _ = std::process::Command::new(bin).output();
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn open_proxy_terminal(port: u16, title: &str, shell: &str) -> Result<(), String> {
    let http_url = format!("http://127.0.0.1:{port}");
    let socks_url = format!("socks5://127.0.0.1:{port}");
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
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

    #[test]
    fn parses_macos_services_and_webproxy_output() {
        let services = parse_macos_network_services(
            "An asterisk (*) denotes that a network service is disabled.\n*Thunderbolt Ethernet\nWi-Fi\nUSB 10/100/1000 LAN\n",
        );
        assert_eq!(services, vec!["Wi-Fi", "USB 10/100/1000 LAN"]);
        assert!(MACOS_BYPASS.contains(&"127.0.0.1"));

        let active = parse_macos_webproxy_output(
            "Enabled: Yes\nServer: 127.0.0.1\nPort: 7890\nAuthenticated Proxy Enabled: 0\n",
        )
        .expect("enabled webproxy should parse");
        assert!(active.enabled);
        assert_eq!(active.server, "127.0.0.1:7890");
        assert!(parse_macos_webproxy_output("Enabled: No\nServer: 127.0.0.1\nPort: 7890\n").is_none());
    }

    #[test]
    fn formats_linux_bypass_and_parses_gnome_kde_states() {
        let formatted = format_gsettings_string_list(LINUX_GNOME_BYPASS);
        assert!(formatted.starts_with("['localhost', '.local'"));
        let gnome = parse_gsettings_proxy_state("'manual'", "'127.0.0.1'", "7890");
        assert!(gnome.enabled);
        assert_eq!(gnome.server, "127.0.0.1:7890");
        assert!(!parse_gsettings_proxy_state("'none'", "'127.0.0.1'", "7890").enabled);

        let kde = parse_kde_kioslaverc_proxy(
            "[Proxy Settings]\nProxyType=1\nhttpProxy=http://127.0.0.1:7890\n",
        )
        .expect("kde proxy should parse");
        assert!(kde.enabled);
        assert_eq!(kde.server, "127.0.0.1:7890");

        let custom = vec!["  internal.corp  ".to_owned(), "".to_owned(), "*.lan".to_owned()];
        assert_eq!(
            resolve_bypass_entries(Some(&custom), MACOS_BYPASS),
            vec!["internal.corp", "*.lan"]
        );
        assert_eq!(
            resolve_bypass_entries(Some(&[]), MACOS_BYPASS).len(),
            MACOS_BYPASS.len()
        );
        assert!(!default_system_proxy_bypass().is_empty());
    }
}
