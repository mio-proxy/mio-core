//! Carton-style Windows Scheduled Task + elevated loopback `mio-helper.exe` client.

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use crate::net::find_free_loopback_port;
#[cfg(target_os = "windows")]
use crate::privilege::is_elevated;
#[cfg(target_os = "windows")]
use crate::process::cmd_no_window;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "windows")]
const HELPER_EXE_NAME: &str = "mio-helper.exe";
#[cfg(not(target_os = "windows"))]
const HELPER_EXE_NAME: &str = "mio-helper";
const HELPER_ARG: &str = "--mio-elevated-helper";
#[cfg(any(target_os = "macos", target_os = "linux"))]
const REQUIRE_ROOT_ARG: &str = "--require-root";
const REQUEST_FILE_ARG: &str = "--request-file";
const TOKEN_HEADER: &str = "X-Mio-Helper-Token";
const TASK_NAME_PREFIX: &str = "MioProxy-ElevatedHelper";
const TASK_REQUEST_FILE_NAME: &str = "windows-elevated-helper-request.json";
#[cfg(target_os = "windows")]
const TASK_DEFINITION_FILE_NAME: &str = "windows-elevated-helper-task.xml";
#[cfg(target_os = "macos")]
const MACOS_HELPER_PROMPT: &str =
    "Mio requires administrator permission to authorize its TUN helper.";

static HELPER_REGISTERED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
struct HelperSession {
    port: u16,
    token: String,
}

fn global_session() -> &'static Mutex<Option<HelperSession>> {
    static INSTANCE: OnceLock<Mutex<Option<HelperSession>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(None))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRegistrationResult {
    pub success: bool,
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperStartRequest {
    pub kernel_kind: String,
    pub binary_path: String,
    pub config_path: String,
    pub working_directory: String,
    #[serde(default)]
    pub result_file_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperActionResponse {
    pub success: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperStartupLogLine {
    pub sequence: u64,
    pub message: String,
    #[serde(default)]
    pub is_stderr: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperStatusResponse {
    pub has_process: bool,
    pub is_running: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub log_session: u64,
    #[serde(default)]
    pub logs: Vec<HelperStartupLogLine>,
    #[serde(default)]
    pub crash_stderr: Vec<String>,
}

#[cfg(target_os = "windows")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchRequestFile {
    port: u16,
    token: String,
    parent_pid: u32,
    expires_at_unix: u64,
}

pub fn cached_task_registered() -> bool {
    HELPER_REGISTERED.load(Ordering::Relaxed)
}

pub fn resolve_helper_exe_path() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("MIO_HELPER_PATH") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(HELPER_EXE_NAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

pub fn is_helper_available() -> bool {
    cfg!(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "linux"
    )) && resolve_helper_exe_path().is_some()
}

pub fn authorized_unix_helper_path(data_dir: &str) -> PathBuf {
    crate::storage::local_helper_dir(Path::new(data_dir)).join("mio-helper")
}

pub fn is_unix_suid_mode_authorized(uid: u32, mode: u32, is_symlink: bool) -> bool {
    !is_symlink && uid == 0 && (mode & 0o4000) != 0 && (mode & 0o001) == 0 && (mode & 0o022) == 0
}

pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn escape_applescript_double_quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn build_macos_helper_grant_shell(src: &Path, dst: &Path) -> String {
    let dst_dir = dst.parent().unwrap_or_else(|| Path::new("."));
    let q_dir = shell_single_quote(&dst_dir.to_string_lossy());
    let q_src = shell_single_quote(&src.to_string_lossy());
    let q_dst = shell_single_quote(&dst.to_string_lossy());
    format!(
        "mkdir -p {q_dir} && [ -f {q_src} ] && [ ! -L {q_src} ] && rm -f {q_dst} && cp -f {q_src} {q_dst} && chown -h root:admin {q_dst} && chmod 4750 {q_dst}"
    )
}

pub fn build_linux_helper_grant_shell(src: &Path, dst: &Path) -> String {
    let dst_dir = dst.parent().unwrap_or_else(|| Path::new("."));
    let q_dir = shell_single_quote(&dst_dir.to_string_lossy());
    let q_src = shell_single_quote(&src.to_string_lossy());
    let q_dst = shell_single_quote(&dst.to_string_lossy());
    format!(
        "group=$(id -g \"${{PKEXEC_UID:-${{SUDO_UID:-$(id -u)}}}}\") && mkdir -p {q_dir} && [ -f {q_src} ] && [ ! -L {q_src} ] && rm -f {q_dst} && cp -f {q_src} {q_dst} && chown -h \"root:$group\" {q_dst} && chmod 4750 {q_dst}"
    )
}

pub fn is_elevation_cancel_msg(msg: &str, exit_code: Option<i32>) -> bool {
    if exit_code == Some(126) {
        return true;
    }
    let lower = msg.to_ascii_lowercase();
    lower.contains("canceled by the user")
        || lower.contains("cancelled by the user")
        || lower.contains("operation was canceled")
        || lower.contains("operation was cancelled")
        || lower.contains("user canceled")
        || lower.contains("user cancelled")
        || lower.contains("(-128)")
        || lower.contains("dismissed")
        || msg.contains("用户已取消")
}

pub fn request_file_path(data_dir: &str) -> PathBuf {
    crate::storage::local_cache_dir(Path::new(data_dir)).join(TASK_REQUEST_FILE_NAME)
}

#[cfg(target_os = "windows")]
fn task_definition_path(data_dir: &str) -> PathBuf {
    crate::storage::local_cache_dir(Path::new(data_dir)).join(TASK_DEFINITION_FILE_NAME)
}

pub fn task_name_for_current_user(app_slug: &str) -> String {
    let clean_slug = app_slug.trim().to_ascii_lowercase();
    let slug = if clean_slug.is_empty() { "app" } else { clean_slug.as_str() };
    if let Some(sid) = current_user_sid_string() {
        format!("{TASK_NAME_PREFIX}-{slug}-{}", sid.replace('-', "_"))
    } else {
        format!("{TASK_NAME_PREFIX}-{slug}")
    }
}

#[cfg(target_os = "windows")]
pub fn current_user_sid_string() -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount,
        GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 || token.is_null() {
            return None;
        }
        let mut needed = 0_u32;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buf = vec![0_u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let sid = user.User.Sid;
        if sid.is_null() {
            return None;
        }
        let auth = &*GetSidIdentifierAuthority(sid);
        let sub_count = *GetSidSubAuthorityCount(sid);
        let auth_val: u64 = ((auth.Value[0] as u64) << 40)
            | ((auth.Value[1] as u64) << 32)
            | ((auth.Value[2] as u64) << 24)
            | ((auth.Value[3] as u64) << 16)
            | ((auth.Value[4] as u64) << 8)
            | (auth.Value[5] as u64);

        let mut out = format!("S-1-{auth_val}");
        for idx in 0..sub_count {
            let sub = *GetSidSubAuthority(sid, idx as u32);
            out.push('-');
            out.push_str(&sub.to_string());
        }
        Some(out)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn current_user_sid_string() -> Option<String> {
    None
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn unescape_xml(input: &str) -> String {
    input
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(unescape_xml(xml[start..end].trim()))
}

fn absolute_unless_foreign_windows(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let looks_windows_abs =
        (raw.len() >= 2 && raw.as_bytes()[1] == b':') || raw.starts_with(r"\\");
    if cfg!(not(target_os = "windows")) && looks_windows_abs {
        path.to_path_buf()
    } else {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    }
}

fn normalize_path_cmp(path: &Path) -> String {
    let abs = absolute_unless_foreign_windows(path);
    let s = abs.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.to_ascii_lowercase()
}

pub fn build_task_definition_xml(helper_exe: &Path, request_file: &Path) -> String {
    let command = escape_xml(&helper_exe.to_string_lossy());
    let arguments = escape_xml(&format!(
        "{HELPER_ARG} {REQUEST_FILE_ARG} \"{}\"",
        request_file.to_string_lossy()
    ));
    let working_dir = escape_xml(
        &helper_exe
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy(),
    );

    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers />
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>true</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>3</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
      <WorkingDirectory>{working_dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>"#
    )
}

#[cfg(target_os = "windows")]
fn encode_utf16_le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.push(0xFF);
    bytes.push(0xFE);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[cfg(target_os = "windows")]
fn decode_schtasks_output(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn xml_matches_registration(xml: &str, helper_exe: &Path, request_file: &Path) -> bool {
    let Some(command) = extract_xml_tag(xml, "Command") else {
        return false;
    };
    let Some(arguments) = extract_xml_tag(xml, "Arguments") else {
        return false;
    };
    let working_dir = extract_xml_tag(xml, "WorkingDirectory").unwrap_or_else(|| ".".to_string());

    if normalize_path_cmp(Path::new(&command)) != normalize_path_cmp(helper_exe) {
        return false;
    }

    let expected_req = absolute_unless_foreign_windows(request_file);
    let expected_req_str = expected_req.to_string_lossy();
    let expected_req_clean = expected_req_str.strip_prefix(r"\\?\").unwrap_or(&expected_req_str);
    let expected_args = format!("{HELPER_ARG} {REQUEST_FILE_ARG} \"{expected_req_clean}\"");
    if !arguments.eq_ignore_ascii_case(&expected_args) {
        return false;
    }

    let expected_wd = helper_exe.parent().unwrap_or_else(|| Path::new("."));
    normalize_path_cmp(Path::new(&working_dir)) == normalize_path_cmp(expected_wd)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn files_identical_bytes(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let Ok(ma) = std::fs::metadata(a) else {
        return false;
    };
    let Ok(mb) = std::fs::metadata(b) else {
        return false;
    };
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut ba = [0_u8; 8192];
    let mut bb = [0_u8; 8192];
    loop {
        let Ok(na) = fa.read(&mut ba) else {
            return false;
        };
        let Ok(nb) = fb.read(&mut bb) else {
            return false;
        };
        if na != nb {
            return false;
        }
        if na == 0 {
            return true;
        }
        if ba[..na] != bb[..nb] {
            return false;
        }
    }
}

pub fn is_task_registration_current(app_slug: &str, data_dir: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        let Some(helper_exe) = resolve_helper_exe_path() else {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return false;
        };
        let task_name = task_name_for_current_user(app_slug);
        let output = cmd_no_window(Path::new("schtasks.exe"))
            .args(["/Query", "/TN", &task_name, "/XML"])
            .output();
        let Ok(output) = output else {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return false;
        };
        if !output.status.success() {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return false;
        }
        let xml = decode_schtasks_output(&output.stdout);
        let req_file = request_file_path(data_dir);
        let current = xml_matches_registration(&xml, &helper_exe, &req_file);
        HELPER_REGISTERED.store(current, Ordering::Relaxed);
        current
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = app_slug;
        let Some(src) = resolve_helper_exe_path() else {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return false;
        };
        let dst = authorized_unix_helper_path(data_dir);
        let Ok(meta) = std::fs::symlink_metadata(&dst) else {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return false;
        };
        let current = is_unix_suid_mode_authorized(
            meta.uid(),
            meta.mode(),
            meta.file_type().is_symlink(),
        ) && files_identical_bytes(&src, &dst);
        HELPER_REGISTERED.store(current, Ordering::Relaxed);
        current
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (app_slug, data_dir);
        HELPER_REGISTERED.store(false, Ordering::Relaxed);
        false
    }
}

#[cfg(target_os = "windows")]
fn escape_ps_single(value: &str) -> String {
    value.replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn run_uac_powershell(script: &str) -> TaskRegistrationResult {
    let mut utf16_bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16_bytes);

    let output = cmd_no_window(Path::new("powershell.exe"))
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .output();

    match output {
        Ok(out) if out.status.success() => TaskRegistrationResult {
            success: true,
            cancelled: false,
            error: None,
        },
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let details = if stderr.is_empty() { stdout } else { stderr };
            let cancelled = is_elevation_cancel_msg(&details, out.status.code());
            TaskRegistrationResult {
                success: false,
                cancelled,
                error: Some(if details.is_empty() {
                    "UAC elevation denied or failed".to_string()
                } else {
                    details
                }),
            }
        }
        Err(e) => TaskRegistrationResult {
            success: false,
            cancelled: false,
            error: Some(format!("Failed launching elevated command: {e}")),
        },
    }
}

#[cfg(target_os = "macos")]
fn is_macos_admin_member() -> bool {
    let Ok(out) = std::process::Command::new("id").args(["-Gn"]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .any(|g| g == "admin")
}

#[cfg(target_os = "macos")]
fn run_unix_elevated_shell(shell_cmd: &str, prompt: &str) -> TaskRegistrationResult {
    let escaped_cmd = escape_applescript_double_quoted(shell_cmd);
    let escaped_prompt = escape_applescript_double_quoted(prompt);
    let script = format!(
        "do shell script \"{escaped_cmd}\" with prompt \"{escaped_prompt}\" with administrator privileges"
    );
    match std::process::Command::new("osascript")
        .args(["-e", &script])
        .output()
    {
        Ok(out) if out.status.success() => TaskRegistrationResult {
            success: true,
            cancelled: false,
            error: None,
        },
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let details = if stderr.is_empty() { stdout } else { stderr };
            let cancelled = is_elevation_cancel_msg(&details, out.status.code());
            TaskRegistrationResult {
                success: false,
                cancelled,
                error: Some(if details.is_empty() {
                    "Administrator authorization denied or failed".to_string()
                } else {
                    details
                }),
            }
        }
        Err(e) => TaskRegistrationResult {
            success: false,
            cancelled: false,
            error: Some(format!("Failed invoking osascript: {e}")),
        },
    }
}

#[cfg(target_os = "linux")]
fn run_unix_elevated_shell(shell_cmd: &str, _prompt: &str) -> TaskRegistrationResult {
    match std::process::Command::new("pkexec")
        .args(["/bin/sh", "-c", shell_cmd])
        .output()
    {
        Ok(out) if out.status.success() => TaskRegistrationResult {
            success: true,
            cancelled: false,
            error: None,
        },
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let details = if stderr.is_empty() { stdout } else { stderr };
            let cancelled = is_elevation_cancel_msg(&details, out.status.code());
            TaskRegistrationResult {
                success: false,
                cancelled,
                error: Some(if details.is_empty() {
                    format!("pkexec failed with exit code {:?}", out.status.code())
                } else {
                    details
                }),
            }
        }
        Err(e) => TaskRegistrationResult {
            success: false,
            cancelled: false,
            error: Some(format!("Failed invoking pkexec: {e}")),
        },
    }
}

pub fn ensure_task_registered(app_slug: &str, data_dir: &str) -> TaskRegistrationResult {
    #[cfg(target_os = "windows")]
    {
        let Some(helper_exe) = resolve_helper_exe_path() else {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some("mio-helper.exe not found beside executable".to_string()),
            };
        };

        let req_file = request_file_path(data_dir);
        let xml_path = task_definition_path(data_dir);
        if let Some(parent) = xml_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let xml = build_task_definition_xml(&helper_exe, &req_file);
        if let Err(e) = std::fs::write(&xml_path, encode_utf16_le_with_bom(&xml)) {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some(format!("Failed writing task XML: {e}")),
            };
        }

        let task_name = task_name_for_current_user(app_slug);
        let result = if is_elevated() {
            match cmd_no_window(Path::new("schtasks.exe"))
                .args([
                    "/Create",
                    "/TN",
                    &task_name,
                    "/XML",
                    &xml_path.to_string_lossy(),
                    "/F",
                ])
                .output()
            {
                Ok(out) if out.status.success() => TaskRegistrationResult {
                    success: true,
                    cancelled: false,
                    error: None,
                },
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let msg = if err.is_empty() {
                        String::from_utf8_lossy(&out.stdout).trim().to_string()
                    } else {
                        err
                    };
                    TaskRegistrationResult {
                        success: false,
                        cancelled: false,
                        error: Some(if msg.is_empty() {
                            "schtasks /Create failed".to_string()
                        } else {
                            msg
                        }),
                    }
                }
                Err(e) => TaskRegistrationResult {
                    success: false,
                    cancelled: false,
                    error: Some(format!("Failed invoking schtasks.exe: {e}")),
                },
            }
        } else {
            let task_args = format!(
                "/Create /TN \"{}\" /XML \"{}\" /F",
                escape_ps_single(&task_name),
                escape_ps_single(&xml_path.to_string_lossy())
            );
            let script = format!(
                "$p = Start-Process -FilePath 'schtasks.exe' -ArgumentList '{}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; if ($p) {{ exit $p.ExitCode }}",
                escape_ps_single(&task_args)
            );
            run_uac_powershell(&script)
        };

        let _ = std::fs::remove_file(&xml_path);
        HELPER_REGISTERED.store(result.success, Ordering::Relaxed);
        result
    }

    #[cfg(target_os = "macos")]
    {
        let Some(src) = resolve_helper_exe_path() else {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some("mio-helper not found beside executable".to_string()),
            };
        };
        if !is_macos_admin_member() {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some("TUN helper authorization requires a macOS administrator account (admin group).".to_string()),
            };
        }
        let dst = authorized_unix_helper_path(data_dir);
        if let Some(parent) = dst.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some(format!("Failed creating helper directory: {e}")),
            };
        }
        let shell = build_macos_helper_grant_shell(&src, &dst);
        let res = run_unix_elevated_shell(&shell, MACOS_HELPER_PROMPT);
        if !res.success {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return res;
        }
        let current = is_task_registration_current(app_slug, data_dir);
        TaskRegistrationResult {
            success: current,
            cancelled: false,
            error: if current {
                None
            } else {
                Some("Failed verifying SUID mio-helper permissions after authorization.".to_string())
            },
        }
    }

    #[cfg(target_os = "linux")]
    {
        let Some(src) = resolve_helper_exe_path() else {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some("mio-helper not found beside executable".to_string()),
            };
        };
        let dst = authorized_unix_helper_path(data_dir);
        if let Some(parent) = dst.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return TaskRegistrationResult {
                success: false,
                cancelled: false,
                error: Some(format!("Failed creating helper directory: {e}")),
            };
        }
        let shell = build_linux_helper_grant_shell(&src, &dst);
        let res = run_unix_elevated_shell(&shell, "");
        if !res.success {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return res;
        }
        let current = is_task_registration_current(app_slug, data_dir);
        TaskRegistrationResult {
            success: current,
            cancelled: false,
            error: if current {
                None
            } else {
                Some("Failed verifying SUID mio-helper permissions after authorization (target directory may be nosuid).".to_string())
            },
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (app_slug, data_dir);
        TaskRegistrationResult {
            success: false,
            cancelled: false,
            error: Some("Elevated helper authorization is not supported on this platform".to_string()),
        }
    }
}

pub fn delete_task(app_slug: &str, data_dir: &str) -> Result<bool, String> {
    let _ = shutdown_helper();

    #[cfg(target_os = "windows")]
    {
        let _ = data_dir;
        let task_name = task_name_for_current_user(app_slug);
        let exists = cmd_no_window(Path::new("schtasks.exe"))
            .args(["/Query", "/TN", &task_name])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !exists {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return Ok(true);
        }

        let ok = if is_elevated() {
            cmd_no_window(Path::new("schtasks.exe"))
                .args(["/Delete", "/TN", &task_name, "/F"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            let task_args = format!("/Delete /TN \"{}\" /F", escape_ps_single(&task_name));
            let script = format!(
                "$p = Start-Process -FilePath 'schtasks.exe' -ArgumentList '{}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; if ($p) {{ exit $p.ExitCode }}",
                escape_ps_single(&task_args)
            );
            let res = run_uac_powershell(&script);
            if res.cancelled {
                return Ok(false);
            }
            if !res.success {
                return Err(res.error.unwrap_or_else(|| "Failed deleting task".to_string()));
            }
            true
        };

        if ok {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
        }
        Ok(ok)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let _ = app_slug;
        let dst = authorized_unix_helper_path(data_dir);
        if std::fs::symlink_metadata(&dst).is_err() {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return Ok(true);
        }
        if std::fs::remove_file(&dst).is_ok() {
            HELPER_REGISTERED.store(false, Ordering::Relaxed);
            return Ok(true);
        }
        let q_dst = shell_single_quote(&dst.to_string_lossy());
        let shell = format!("chmod a-s {q_dst} 2>/dev/null || true; rm -f {q_dst}");
        #[cfg(target_os = "macos")]
        let res = run_unix_elevated_shell(&shell, MACOS_HELPER_PROMPT);
        #[cfg(target_os = "linux")]
        let res = run_unix_elevated_shell(&shell, "");
        if res.cancelled {
            return Ok(false);
        }
        if !res.success {
            return Err(res.error.unwrap_or_else(|| "Failed removing authorized helper".to_string()));
        }
        HELPER_REGISTERED.store(false, Ordering::Relaxed);
        Ok(true)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (app_slug, data_dir);
        Ok(false)
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn generate_token() -> String {
    let mut bytes = [0_u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn helper_agent(timeout_ms: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_millis(timeout_ms)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn ping_helper(port: u16, token: &str) -> bool {
    let url = format!("http://127.0.0.1:{port}/ping");
    let Ok(mut resp) = helper_agent(800).get(&url).header(TOKEN_HEADER, token).call() else {
        return false;
    };
    if resp.status().as_u16() != 200 {
        return false;
    }
    resp.body_mut()
        .read_to_string()
        .map(|s| s.trim() == token)
        .unwrap_or(false)
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn wait_for_helper_ready(port: u16, token: &str) -> bool {
    for _ in 0..35 {
        if ping_helper(port, token) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(160));
    }
    false
}

#[cfg(target_os = "windows")]
fn write_launch_request_file(
    req_file: &Path,
    port: u16,
    token: &str,
    parent_pid: u32,
) -> Result<(), String> {
    if let Some(parent) = req_file.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating cache dir: {e}"))?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let payload = LaunchRequestFile {
        port,
        token: token.to_string(),
        parent_pid,
        expires_at_unix: now + 120,
    };
    let json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    std::fs::write(req_file, json).map_err(|e| format!("Failed writing launch request: {e}"))
}

#[cfg(target_os = "windows")]
fn run_scheduled_task(app_slug: &str) -> bool {
    let task_name = task_name_for_current_user(app_slug);
    cmd_no_window(Path::new("schtasks.exe"))
        .args(["/Run", "/TN", &task_name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn run_helper_via_uac(helper_exe: &Path, port: u16, token: &str, parent_pid: u32) -> Result<bool, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let args = format!("{HELPER_ARG} --port {port} --token {token} --parent-pid {parent_pid}");
    let verb_w: Vec<u16> = "runas\0".encode_utf16().collect();
    let file_w: Vec<u16> = helper_exe
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let args_w: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
    let cwd_w: Vec<u16> = helper_exe
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();

    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            file_w.as_ptr(),
            args_w.as_ptr(),
            cwd_w.as_ptr(),
            SW_HIDE,
        )
    };
    if (ret as isize) > 32 {
        Ok(true)
    } else {
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            Ok(false)
        } else {
            Err(format!("Failed launching elevated mio-helper.exe (win32={err})"))
        }
    }
}

#[cfg(target_os = "windows")]
fn try_start_via_scheduled_task(
    app_slug: &str,
    data_dir: &str,
    preferred_port: u16,
    parent_pid: u32,
) -> Result<Option<HelperSession>, String> {
    if !is_task_registration_current(app_slug, data_dir) {
        let reg = ensure_task_registered(app_slug, data_dir);
        if !reg.success {
            if reg.cancelled {
                return Err("UAC_CANCELLED: User cancelled elevated helper task registration.".to_string());
            }
            return Ok(None);
        }
    }

    let req_file = request_file_path(data_dir);
    for attempt in 0..2 {
        let port = find_free_loopback_port(preferred_port + attempt, &[]);
        let token = generate_token();
        if write_launch_request_file(&req_file, port, &token, parent_pid).is_err() {
            return Ok(None);
        }
        if run_scheduled_task(app_slug) && wait_for_helper_ready(port, &token) {
            return Ok(Some(HelperSession { port, token }));
        }
        let _ = std::fs::remove_file(&req_file);
    }

    Ok(None)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn wait_for_spawned_helper_ready(
    child: &mut std::process::Child,
    port: u16,
    token: &str,
) -> bool {
    for _ in 0..35 {
        if let Ok(Some(_)) = child.try_wait() {
            return false;
        }
        if ping_helper(port, token) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    false
}

pub fn ensure_helper_running(app_slug: &str, data_dir: &str) -> Result<(u16, String), String> {
    if let Ok(guard) = global_session().lock()
        && let Some(ref existing) = *guard
        && ping_helper(existing.port, &existing.token)
    {
        return Ok((existing.port, existing.token.clone()));
    }

    let helper_exe = resolve_helper_exe_path()
        .ok_or_else(|| format!("{HELPER_EXE_NAME} not found beside executable"))?;
    let preferred_port = if app_slug.eq_ignore_ascii_case("miocat") {
        47892
    } else {
        47891
    };
    let parent_pid = std::process::id();

    #[cfg(target_os = "windows")]
    {
        if let Some(session) =
            try_start_via_scheduled_task(app_slug, data_dir, preferred_port, parent_pid)?
        {
            if let Ok(mut guard) = global_session().lock() {
                *guard = Some(session.clone());
            }
            return Ok((session.port, session.token));
        }

        // Fallback: direct UAC ShellExecuteW("runas") if scheduled task failed without user cancellation
        let port = find_free_loopback_port(preferred_port, &[]);
        let token = generate_token();
        if !run_helper_via_uac(&helper_exe, port, &token, parent_pid)? {
            return Err("UAC_CANCELLED: User cancelled Administrator privilege prompt.".to_string());
        }
        if !wait_for_helper_ready(port, &token) {
            return Err("Elevated helper did not become ready in time.".to_string());
        }
        let session = HelperSession { port, token };
        if let Ok(mut guard) = global_session().lock() {
            *guard = Some(session.clone());
        }
        return Ok((session.port, session.token));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut suid_ready = is_task_registration_current(app_slug, data_dir);
        if !suid_ready {
            let reg = ensure_task_registered(app_slug, data_dir);
            if reg.cancelled {
                return Err(
                    "UAC_CANCELLED: User cancelled administrator authorization.".to_string(),
                );
            }
            suid_ready = is_task_registration_current(app_slug, data_dir);
        }

        if suid_ready {
            let auth_exe = authorized_unix_helper_path(data_dir);
            let port = find_free_loopback_port(preferred_port, &[]);
            let token = generate_token();
            if let Ok(mut child) = std::process::Command::new(&auth_exe)
                .args([
                    HELPER_ARG,
                    REQUIRE_ROOT_ARG,
                    "--port",
                    &port.to_string(),
                    "--token",
                    &token,
                    "--parent-pid",
                    &parent_pid.to_string(),
                ])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if wait_for_spawned_helper_ready(&mut child, port, &token) {
                    let session = HelperSession { port, token };
                    if let Ok(mut guard) = global_session().lock() {
                        *guard = Some(session.clone());
                    }
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok((session.port, session.token));
                }
                let _ = child.kill();
                let _ = child.wait();
            }
        }

        // Fallback: one-shot elevated launch (e.g. nosuid data volume)
        let port = find_free_loopback_port(preferred_port, &[]);
        let token = generate_token();
        let launch_cmd = format!(
            "{} {HELPER_ARG} --port {port} --token {token} --parent-pid {parent_pid} < /dev/null > /dev/null 2>&1 &",
            shell_single_quote(&helper_exe.to_string_lossy())
        );
        #[cfg(target_os = "macos")]
        let res = run_unix_elevated_shell(&launch_cmd, MACOS_HELPER_PROMPT);
        #[cfg(target_os = "linux")]
        let res = run_unix_elevated_shell(&launch_cmd, "");

        if res.cancelled {
            return Err("UAC_CANCELLED: User cancelled administrator authorization.".to_string());
        }
        if !res.success {
            return Err(res
                .error
                .unwrap_or_else(|| "Failed launching elevated mio-helper".to_string()));
        }
        if !wait_for_helper_ready(port, &token) {
            return Err("Elevated helper did not become ready in time.".to_string());
        }
        let session = HelperSession { port, token };
        if let Ok(mut guard) = global_session().lock() {
            *guard = Some(session.clone());
        }
        Ok((session.port, session.token))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (data_dir, preferred_port, parent_pid, helper_exe);
        Err("Elevated helper is not supported on this platform".to_string())
    }
}

fn active_session() -> Option<HelperSession> {
    global_session().lock().ok().and_then(|g| g.clone())
}

pub fn start_kernel(
    app_slug: &str,
    data_dir: &str,
    req: &HelperStartRequest,
) -> Result<HelperActionResponse, String> {
    let (port, token) = ensure_helper_running(app_slug, data_dir)?;
    let url = format!("http://127.0.0.1:{port}/start");
    let body_bytes = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    let mut resp = helper_agent(8000)
        .post(&url)
        .header(TOKEN_HEADER, &token)
        .header("Content-Type", "application/json")
        .send(body_bytes.as_slice())
        .map_err(|e| format!("Failed sending start request to mio-helper: {e}"))?;

    let code = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if let Ok(parsed) = serde_json::from_str::<HelperActionResponse>(&body) {
        if parsed.success {
            return Ok(parsed);
        }
        return Err(parsed
            .error
            .unwrap_or_else(|| format!("Helper start failed (HTTP {code})")));
    }
    Err(format!("Invalid response from mio-helper (HTTP {code}): {body}"))
}

pub fn poll_status(after_log_seq: u64) -> Result<HelperStatusResponse, String> {
    let Some(session) = active_session() else {
        return Err("No active elevated helper session".to_string());
    };
    let url = format!(
        "http://127.0.0.1:{}/status?afterLogSeq={after_log_seq}",
        session.port
    );
    let mut resp = helper_agent(2500)
        .get(&url)
        .header(TOKEN_HEADER, &session.token)
        .call()
        .map_err(|e| format!("Helper status request failed: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str::<HelperStatusResponse>(&body)
        .map_err(|e| format!("Failed parsing helper status: {e}"))
}

pub fn stop_kernel(force: bool) -> Result<bool, String> {
    let Some(session) = active_session() else {
        return Ok(false);
    };
    let flag = if force { "1" } else { "0" };
    let url = format!("http://127.0.0.1:{}/stop?force={flag}", session.port);
    match helper_agent(4000)
        .post(&url)
        .header(TOKEN_HEADER, &session.token)
        .send_empty()
    {
        Ok(mut resp) => {
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            if let Ok(parsed) = serde_json::from_str::<HelperActionResponse>(&body) {
                Ok(parsed.success)
            } else {
                Ok(resp.status().as_u16() < 400)
            }
        }
        Err(_) => {
            if let Ok(mut g) = global_session().lock() {
                *g = None;
            }
            Ok(false)
        }
    }
}

pub fn shutdown_helper() -> bool {
    let session_opt = global_session().lock().ok().and_then(|mut g| g.take());
    let Some(session) = session_opt else {
        return false;
    };
    let url = format!("http://127.0.0.1:{}/shutdown", session.port);
    helper_agent(2500)
        .post(&url)
        .header(TOKEN_HEADER, &session.token)
        .send_empty()
        .map(|r| r.status().as_u16() < 400)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_matches_carton_style_task_xml() {
        let exe = Path::new(r"C:\Apps\MioBox\mio-helper.exe");
        let req = Path::new(r"C:\Users\demo\AppData\Local\miobox\cache\windows-elevated-helper-request.json");
        let xml = build_task_definition_xml(exe, req);
        assert!(xml.contains("<?xml version=\"1.0\" encoding=\"UTF-16\"?>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<Hidden>true</Hidden>"));
        assert!(xml_matches_registration(&xml, exe, req));

        let other = Path::new(r"D:\Other\mio-helper.exe");
        assert!(!xml_matches_registration(&xml, other, req));
    }

    #[test]
    fn escapes_xml_special_characters_safely() {
        let exe = Path::new(r"C:\Program Files\Mio & Cat\mio-helper.exe");
        let req = Path::new(r"C:\Users\A&B\cache\req.json");
        let xml = build_task_definition_xml(exe, req);
        assert!(xml.contains("Mio &amp; Cat"));
        assert!(xml_matches_registration(&xml, exe, req));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolves_current_windows_user_sid() {
        let sid = current_user_sid_string().expect("current Windows SID should resolve");
        assert!(sid.starts_with("S-1-"));
        assert!(task_name_for_current_user("miobox").starts_with("MioProxy-ElevatedHelper-miobox-S_1_"));
    }

    #[test]
    fn validates_unix_suid_helper_permissions() {
        assert!(is_unix_suid_mode_authorized(0, 0o104750, false));
        assert!(!is_unix_suid_mode_authorized(1000, 0o104750, false));
        assert!(!is_unix_suid_mode_authorized(0, 0o104750, true));
        assert!(!is_unix_suid_mode_authorized(0, 0o100750, false));
        assert!(!is_unix_suid_mode_authorized(0, 0o104755, false));
        assert!(!is_unix_suid_mode_authorized(0, 0o106755, false));
        assert!(!is_unix_suid_mode_authorized(0, 0o104770, false));
    }

    #[test]
    fn builds_unix_elevation_shell_and_detects_cancellation() {
        let src = Path::new("/Applications/Mio Box.app/Contents/MacOS/mio-helper");
        let dst = Path::new("/Users/a'b/Library/Application Support/miobox/helper/mio-helper");
        let mac = build_macos_helper_grant_shell(src, dst);
        assert!(mac.contains("chown -h root:admin"));
        assert!(mac.contains("chmod 4750"));
        assert!(mac.contains("[ ! -L '/Applications/Mio Box.app/Contents/MacOS/mio-helper' ]"));
        assert!(mac.contains("a'\\''b"));

        let lin = build_linux_helper_grant_shell(src, dst);
        assert!(lin.contains("PKEXEC_UID"));
        assert!(lin.contains("chown -h \"root:$group\""));
        assert!(lin.contains("chmod 4750"));

        assert!(is_elevation_cancel_msg("execution error: User canceled. (-128)", Some(1)));
        assert!(is_elevation_cancel_msg("Error executing command as another user: Request dismissed", Some(126)));
        assert!(is_elevation_cancel_msg("Request cancelled", Some(126)));
        assert!(is_elevation_cancel_msg("The operation was canceled by the user.", Some(1)));
        assert!(!is_elevation_cancel_msg("Permission denied", Some(1)));
    }
}
