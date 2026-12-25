#[cfg(target_os = "windows")]
use crate::privilege;
#[cfg(target_os = "windows")]
use crate::process::cmd_no_window;
use serde::Serialize;
#[cfg(target_os = "windows")]
use std::path::Path;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpLoopbackStatus {
    pub supported: bool,
    pub exempt_count: u32,
    pub total_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpLoopbackActionResult {
    pub success: bool,
    pub cancelled: bool,
    pub exempt_count: u32,
    pub message: String,
}

/// Counts exempted SID entries in `CheckNetIsolation.exe LoopbackExempt -s` output.
pub fn parse_checknetisolation_exempt_count(stdout: &str) -> u32 {
    let mut count = 0u32;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some((_, val)) = trimmed.split_once(':') {
            if val.trim().starts_with("S-1-15-2-") {
                count += 1;
            }
        }
    }
    count
}

#[cfg(target_os = "windows")]
fn enumerate_appcontainer_sids() -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };

    let subkey: Vec<u16> = std::ffi::OsStr::new(
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppContainer\\Mappings",
    )
    .encode_wide()
    .chain(std::iter::once(0))
    .collect();

    let mut hkey: HKEY = std::ptr::null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if status != ERROR_SUCCESS || hkey.is_null() {
        return Vec::new();
    }

    let mut sids = Vec::new();
    let mut index = 0u32;
    let mut name_buf = [0u16; 256];
    loop {
        let mut len = name_buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            break;
        }
        let sid = String::from_utf16_lossy(&name_buf[..len as usize]);
        if sid.starts_with("S-1-15-2-") {
            sids.push(sid);
        }
        index += 1;
    }
    unsafe { RegCloseKey(hkey) };
    sids
}

pub fn get_status() -> UwpLoopbackStatus {
    #[cfg(target_os = "windows")]
    {
        let total_count = u32::try_from(enumerate_appcontainer_sids().len()).unwrap_or(u32::MAX);
        let exempt_count = cmd_no_window(Path::new("CheckNetIsolation.exe"))
            .args(["LoopbackExempt", "-s"])
            .output()
            .ok()
            .map(|out| {
                let text = String::from_utf8_lossy(&out.stdout);
                parse_checknetisolation_exempt_count(&text)
            })
            .unwrap_or(0);
        UwpLoopbackStatus {
            supported: true,
            exempt_count,
            total_count,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        UwpLoopbackStatus {
            supported: false,
            exempt_count: 0,
            total_count: 0,
        }
    }
}

#[cfg(target_os = "windows")]
fn run_elevated_cmd_script(script_path: &Path) -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    if privilege::is_elevated() {
        let status = cmd_no_window(Path::new("cmd.exe"))
            .args(["/C", &script_path.to_string_lossy()])
            .status()
            .map_err(|e| format!("Failed running CheckNetIsolation script: {e}"))?;
        return if status.success() {
            Ok(true)
        } else {
            Err(format!("CheckNetIsolation exited with status {status}"))
        };
    }

    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = "cmd.exe\0".encode_utf16().collect();
    let params_str = format!("/C \"{}\"", script_path.display());
    let params: Vec<u16> = params_str
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: params.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return if err == ERROR_CANCELLED {
            Ok(false)
        } else {
            Err(format!("UAC elevation failed (win32={err})"))
        };
    }

    let mut exit_code = 0u32;
    if !sei.hProcess.is_null() {
        unsafe {
            WaitForSingleObject(sei.hProcess, 60_000);
            GetExitCodeProcess(sei.hProcess, &mut exit_code);
            CloseHandle(sei.hProcess);
        }
    }
    if exit_code == 0 {
        Ok(true)
    } else {
        Err(format!("Elevated CheckNetIsolation exited with {exit_code}"))
    }
}

pub fn exempt_all() -> UwpLoopbackActionResult {
    #[cfg(target_os = "windows")]
    {
        let sids = enumerate_appcontainer_sids();
        if sids.is_empty() {
            let st = get_status();
            return UwpLoopbackActionResult {
                success: true,
                cancelled: false,
                exempt_count: st.exempt_count,
                message: "No UWP AppContainer packages found.".to_string(),
            };
        }

        let mut script = String::from("@echo off\r\n");
        for sid in &sids {
            script.push_str(&format!(
                "CheckNetIsolation.exe LoopbackExempt -a -p={sid} >nul 2>&1\r\n"
            ));
        }
        let temp_path = std::env::temp_dir().join(format!(
            "mio-uwp-loopback-{}-{}.cmd",
            std::process::id(),
            crate::archive::current_unix_ms()
        ));
        if let Err(e) = std::fs::write(&temp_path, script) {
            return UwpLoopbackActionResult {
                success: false,
                cancelled: false,
                exempt_count: get_status().exempt_count,
                message: format!("Failed staging loopback script: {e}"),
            };
        }

        let run_res = run_elevated_cmd_script(&temp_path);
        let _ = std::fs::remove_file(&temp_path);
        let st = get_status();

        match run_res {
            Ok(true) => UwpLoopbackActionResult {
                success: true,
                cancelled: false,
                exempt_count: st.exempt_count,
                message: format!("Exempted {} UWP app(s).", st.exempt_count),
            },
            Ok(false) => UwpLoopbackActionResult {
                success: false,
                cancelled: true,
                exempt_count: st.exempt_count,
                message: "UAC prompt cancelled.".to_string(),
            },
            Err(e) => UwpLoopbackActionResult {
                success: false,
                cancelled: false,
                exempt_count: st.exempt_count,
                message: e,
            },
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        UwpLoopbackActionResult {
            success: false,
            cancelled: false,
            exempt_count: 0,
            message: "UWP Loopback exemption is only supported on Windows.".to_string(),
        }
    }
}

pub fn clear_all() -> UwpLoopbackActionResult {
    #[cfg(target_os = "windows")]
    {
        let temp_path = std::env::temp_dir().join(format!(
            "mio-uwp-clear-{}-{}.cmd",
            std::process::id(),
            crate::archive::current_unix_ms()
        ));
        if let Err(e) = std::fs::write(&temp_path, "@echo off\r\nCheckNetIsolation.exe LoopbackExempt -c >nul 2>&1\r\n") {
            return UwpLoopbackActionResult {
                success: false,
                cancelled: false,
                exempt_count: get_status().exempt_count,
                message: format!("Failed staging loopback script: {e}"),
            };
        }
        let run_res = run_elevated_cmd_script(&temp_path);
        let _ = std::fs::remove_file(&temp_path);
        let st = get_status();
        match run_res {
            Ok(true) => UwpLoopbackActionResult {
                success: true,
                cancelled: false,
                exempt_count: st.exempt_count,
                message: "Cleared UWP loopback exemptions.".to_string(),
            },
            Ok(false) => UwpLoopbackActionResult {
                success: false,
                cancelled: true,
                exempt_count: st.exempt_count,
                message: "UAC prompt cancelled.".to_string(),
            },
            Err(e) => UwpLoopbackActionResult {
                success: false,
                cancelled: false,
                exempt_count: st.exempt_count,
                message: e,
            },
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        UwpLoopbackActionResult {
            success: false,
            cancelled: false,
            exempt_count: 0,
            message: "UWP Loopback exemption is only supported on Windows.".to_string(),
        }
    }
}

pub fn resolve_enable_loopback_tool() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("EnableLoopback.exe"));
        candidates.push(exe_dir.join("assets").join("windows").join("EnableLoopback.exe"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("EnableLoopback.exe"));
        candidates.push(cwd.join("assets").join("windows").join("EnableLoopback.exe"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn launch_enable_loopback_tool() -> UwpLoopbackActionResult {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
        use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let Some(tool_path) = resolve_enable_loopback_tool() else {
            return UwpLoopbackActionResult {
                success: false,
                cancelled: false,
                exempt_count: get_status().exempt_count,
                message: "EnableLoopback.exe was not found in the application directory."
                    .to_string(),
            };
        };

        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = tool_path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let work_dir: Vec<u16> = tool_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: 0,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpDirectory: work_dir.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };

        let ok = unsafe { ShellExecuteExW(&mut sei) };
        let st = get_status();
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return if err == ERROR_CANCELLED {
                UwpLoopbackActionResult {
                    success: false,
                    cancelled: true,
                    exempt_count: st.exempt_count,
                    message: "UAC prompt cancelled.".to_string(),
                }
            } else {
                UwpLoopbackActionResult {
                    success: false,
                    cancelled: false,
                    exempt_count: st.exempt_count,
                    message: format!("Failed launching EnableLoopback.exe (win32={err})"),
                }
            };
        }

        UwpLoopbackActionResult {
            success: true,
            cancelled: false,
            exempt_count: st.exempt_count,
            message: "EnableLoopback.exe launched.".to_string(),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        UwpLoopbackActionResult {
            success: false,
            cancelled: false,
            exempt_count: 0,
            message: "UWP Loopback tool is only supported on Windows.".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checknetisolation_output_counts_sids() {
        let sample = "\
List Loopback Exempted AppContainers\r\n\
\r\n\
[1] -----------------------------------------------------------------\r\n\
    Name: microsoft.windowsstore_8wekyb3d8bbwe\r\n\
    SID:  S-1-15-2-1609473798-1231923017-684268153-4268514328-882773646-2760585861-2672816220\r\n\
\r\n\
[2] -----------------------------------------------------------------\r\n\
    Name: test\r\n\
    SID:  S-1-15-2-111111-222222\r\n\
OK.\r\n";
        assert_eq!(parse_checknetisolation_exempt_count(sample), 2);
        assert_eq!(parse_checknetisolation_exempt_count("OK.\r\n"), 0);
    }
}
