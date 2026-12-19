use crate::helper;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivilegeStatus {
    pub is_elevated: bool,
    pub platform: String,
    pub arch: String,
    pub can_use_tun: bool,
    pub supports_uac_relaunch: bool,
    pub helper_available: bool,
    pub helper_registered: bool,
    pub elevation_mode: String,
}

/// Pluggable privilege runner abstraction (`DirectElevatedRunner` and Carton-style `ScheduledHelperRunner`).
pub trait PrivilegeRunner: Send + Sync {
    fn status(&self) -> PrivilegeStatus;
    fn can_start_tun(&self) -> bool;
    fn request_elevation(&self) -> Result<bool, String>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DirectElevatedRunner;

impl PrivilegeRunner for DirectElevatedRunner {
    fn status(&self) -> PrivilegeStatus {
        get_status()
    }

    fn can_start_tun(&self) -> bool {
        is_elevated()
    }

    fn request_elevation(&self) -> Result<bool, String> {
        relaunch_elevated()
    }
}

#[derive(Debug, Clone)]
pub struct ScheduledHelperRunner {
    pub app_slug: String,
    pub data_dir: String,
}

impl PrivilegeRunner for ScheduledHelperRunner {
    fn status(&self) -> PrivilegeStatus {
        refresh_status(&self.app_slug, &self.data_dir)
    }

    fn can_start_tun(&self) -> bool {
        is_elevated() || helper::is_helper_available()
    }

    fn request_elevation(&self) -> Result<bool, String> {
        if self.can_start_tun() {
            return Ok(true);
        }
        relaunch_elevated()
    }
}

pub fn is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 || token.is_null() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut returned = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut returned,
            );
            CloseHandle(token);
            ok != 0 && elevation.TokenIsElevated != 0
        }
    }
    #[cfg(unix)]
    {
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        false
    }
}

fn build_status(helper_registered: bool) -> PrivilegeStatus {
    let elevated = is_elevated();
    let is_windows = cfg!(target_os = "windows");
    let helper_available = helper::is_helper_available();
    let can_use_tun = elevated || helper_available;
    let elevation_mode = if elevated {
        "elevated"
    } else if helper_available && helper_registered {
        if is_windows {
            "helper_task"
        } else {
            "helper_suid"
        }
    } else if helper_available {
        "helper_available"
    } else if is_windows {
        "uac_relaunch"
    } else {
        "unsupported"
    };
    PrivilegeStatus {
        is_elevated: elevated,
        platform: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        can_use_tun,
        supports_uac_relaunch: is_windows,
        helper_available,
        helper_registered,
        elevation_mode: elevation_mode.to_string(),
    }
}

pub fn get_status() -> PrivilegeStatus {
    build_status(helper::cached_task_registered())
}

pub fn refresh_status(app_slug: &str, data_dir: &str) -> PrivilegeStatus {
    let registered = if helper::is_helper_available() {
        helper::is_task_registration_current(app_slug, data_dir)
    } else {
        false
    };
    build_status(registered)
}

pub fn relaunch_elevated() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        if is_elevated() {
            return Ok(true);
        }

        let exe_path =
            std::env::current_exe().map_err(|e| format!("Failed resolving exe path: {e}"))?;
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = exe_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let cwd: Vec<u16> = exe_path
            .parent()
            .map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect())
            .unwrap_or_else(|| vec![0]);

        let ret = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                cwd.as_ptr(),
                SW_SHOWNORMAL,
            )
        };
        let code = ret as isize;
        if code > 32 {
            Ok(true)
        } else {
            let err = unsafe { GetLastError() };
            if err == ERROR_CANCELLED {
                Ok(false)
            } else {
                Err(format!("UAC elevation failed (code={code}, win32={err})"))
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(
            "UAC elevation relaunch is only supported on Windows; run with root privileges on Unix."
                .to_string(),
        )
    }
}

pub fn trim_working_set() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0 }
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

pub fn open_directory(path_str: &str) -> Result<(), String> {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return Err("Empty path".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed opening explorer: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed opening Finder: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed opening directory: {e}"))?;
        Ok(())
    }
}
