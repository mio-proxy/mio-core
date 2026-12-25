use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SKIP_LOG_DRAIN: u32 = u32::MAX;

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelInfo {
    pub installed: bool,
    pub version: String,
    pub path: String,
    pub source: String, // "managed" | "system" | "none"
    pub supported: bool,
    pub version_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigCheckResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreLogEntry {
    pub id: u32,
    pub timestamp: String,
    #[serde(default)]
    pub ts_ms: u64,
    pub level: String,
    pub message: String,
}

enum StoredLog {
    Parsed(CoreLogEntry),
    Raw {
        id: u32,
        ts_ms: u64,
        fallback_time: String,
        fallback_level: &'static str,
        raw: String,
    },
}

pub struct CoreLogBuffer {
    entries: VecDeque<StoredLog>,
    capacity: usize,
    next_id: u32,
}

impl CoreLogBuffer {
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(cap),
            capacity: cap,
            next_id: 1,
        }
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = if self.next_id >= u32::MAX - 1 {
            1
        } else {
            self.next_id + 1
        };
        id
    }

    pub fn push_parsed(&mut self, timestamp: String, level: &str, message: String) {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return;
        }
        let id = self.alloc_id();
        let ts_ms = now_unix_ms();
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(StoredLog::Parsed(CoreLogEntry {
            id,
            timestamp: if timestamp.is_empty() {
                now_hms()
            } else {
                timestamp
            },
            ts_ms,
            level: normalize_log_level(level).to_string(),
            message: trimmed.to_string(),
        }));
    }

    pub fn push_raw(&mut self, raw: String, fallback_level: &'static str) {
        if raw.trim().is_empty() {
            return;
        }
        let id = self.alloc_id();
        let ts_ms = now_unix_ms();
        let fallback_time = now_hms();
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(StoredLog::Raw {
            id,
            ts_ms,
            fallback_time,
            fallback_level,
            raw,
        });
    }

    pub fn drain_after(&mut self, after_log_id: u32) -> Vec<CoreLogEntry> {
        if after_log_id == SKIP_LOG_DRAIN {
            return Vec::new();
        }
        let mut out = Vec::new();
        for item in self.entries.drain(..) {
            match item {
                StoredLog::Parsed(entry) => {
                    if entry.id > after_log_id {
                        out.push(entry);
                    }
                }
                StoredLog::Raw {
                    id,
                    ts_ms,
                    fallback_time,
                    fallback_level,
                    raw,
                } => {
                    if id <= after_log_id {
                        continue;
                    }
                    let (ts, lvl, msg) = parse_log_line(&raw, fallback_level, &fallback_time);
                    let trimmed = msg.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    out.push(CoreLogEntry {
                        id,
                        timestamp: if ts.is_empty() { fallback_time } else { ts },
                        ts_ms,
                        level: lvl,
                        message: trimmed.to_string(),
                    });
                }
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupItemSnapshot {
    pub name: String,
    #[serde(rename = "type")]
    pub item_type: String,
    pub delay: i32,
    pub url_test_time: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSnapshot {
    pub name: String,
    #[serde(rename = "type")]
    pub group_type: String,
    pub selectable: bool,
    pub now: String,
    pub expanded: bool,
    pub items: Vec<GroupItemSnapshot>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashModeStatus {
    pub mode_list: Vec<String>,
    pub current_mode: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreStatePoll {
    pub running: bool,
    #[serde(default)]
    pub running_elevated: bool,
    pub pid: u32,
    pub uptime_secs: u32,
    pub unexpected_exit: Option<String>,
    pub upload_speed: f64,
    pub download_speed: f64,
    pub upload_total: f64,
    pub download_total: f64,
    pub memory_bytes: f64,
    pub goroutines: i32,
    #[serde(default)]
    pub groups_revision: u64,
    pub connections_json: Option<String>,
    pub new_logs: Vec<CoreLogEntry>,
}

pub fn cmd_no_window(program: &Path) -> std::process::Command {
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut cmd = std::process::Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn find_in_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for exe_name in candidates {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
pub struct JobHandle(*mut core::ffi::c_void);

#[cfg(target_os = "windows")]
unsafe impl Send for JobHandle {}
#[cfg(target_os = "windows")]
unsafe impl Sync for JobHandle {}

#[cfg(target_os = "windows")]
impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn attach_kill_on_close_job(child: &Child) -> Option<JobHandle> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return None;
        }
        let proc_handle = child.as_raw_handle();
        if AssignProcessToJobObject(job, proc_handle.cast()) == 0 {
            CloseHandle(job);
            return None;
        }
        Some(JobHandle(job))
    }
}

#[cfg(not(target_os = "windows"))]
pub struct JobHandle;

#[cfg(not(target_os = "windows"))]
pub fn attach_kill_on_close_job(_child: &Child) -> Option<JobHandle> {
    None
}

pub fn now_hms() -> String {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(lpSystemTime: *mut SystemTime);
        }
        let mut st = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
    }
    #[cfg(unix)]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as libc::time_t)
            .unwrap_or(0);
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let res = unsafe { libc::localtime_r(&secs, &mut tm) };
        if !res.is_null() {
            return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
        }
        let tod = (secs as u64) % 86400;
        format!("{:02}:{:02}:{:02}", tod / 3600, (tod % 3600) / 60, tod % 60)
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let tod = secs % 86400;
        format!("{:02}:{:02}:{:02}", tod / 3600, (tod % 3600) / 60, tod % 60)
    }
}

pub fn strip_ansi(input: &str) -> String {
    if !input.contains('\x1b') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1B {
            i += 1;
            if i < bytes.len() && bytes[i] == b'[' {
                i += 1;
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if (0x40..=0x7E).contains(&b) {
                        break;
                    }
                }
            } else if i < bytes.len() {
                i += 1;
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn try_normalize_log_level(raw: &str) -> Option<&'static str> {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| c == '[' || c == ']' || c == ':');
    if trimmed.eq_ignore_ascii_case("trace") {
        Some("trace")
    } else if trimmed.eq_ignore_ascii_case("debug") {
        Some("debug")
    } else if trimmed.eq_ignore_ascii_case("info") {
        Some("info")
    } else if trimmed.eq_ignore_ascii_case("warn") || trimmed.eq_ignore_ascii_case("warning") {
        Some("warn")
    } else if trimmed.eq_ignore_ascii_case("error") || trimmed.eq_ignore_ascii_case("err") {
        Some("error")
    } else if trimmed.eq_ignore_ascii_case("fatal") {
        Some("fatal")
    } else if trimmed.eq_ignore_ascii_case("panic") {
        Some("panic")
    } else {
        None
    }
}

pub fn normalize_log_level(raw: &str) -> &'static str {
    try_normalize_log_level(raw).unwrap_or("info")
}

fn extract_hms_token(token: &str, fallback: &str) -> String {
    if token.len() < 8 {
        return fallback.to_string();
    }
    if let Some(t_idx) = token.find('T')
        && t_idx + 9 <= token.len()
        && token.is_char_boundary(t_idx + 1)
        && token.is_char_boundary(t_idx + 9)
    {
        return token[t_idx + 1..t_idx + 9].to_string();
    }
    if token.is_char_boundary(8) {
        let first8 = &token[..8];
        if !first8.contains('-') && first8.matches(':').count() == 2 {
            return first8.to_string();
        }
    }
    fallback.to_string()
}

pub fn parse_log_line(raw: &str, fallback_level: &str, fallback_time: &str) -> (String, String, String) {
    let cleaned = strip_ansi(raw);
    let mut s = cleaned.trim_start();
    let norm_fallback = normalize_log_level(fallback_level);

    // 1. Bracketed level prefix: [ERROR] msg
    if s.starts_with('[')
        && let Some(end_idx) = s.find(']')
        && end_idx > 1
        && let Some(lvl) = try_normalize_log_level(&s[1..end_idx])
    {
        s = s[end_idx + 1..].trim_start();
        if s.starts_with('[')
            && let Some(sub_end) = s.find(']')
            && sub_end > 0
            && s[1..sub_end].chars().all(|c| c.is_ascii_digit())
        {
            s = s[sub_end + 1..].trim_start();
        }
        return (fallback_time.to_string(), lvl.to_string(), s.to_string());
    }

    // 2. Inline compact level prefix: INFO[0001] msg, WARN[0012] msg
    let compact_prefixes = [
        ("WARNING", "warn"),
        ("FATAL", "fatal"),
        ("PANIC", "panic"),
        ("ERROR", "error"),
        ("DEBUG", "debug"),
        ("TRACE", "trace"),
        ("WARN", "warn"),
        ("INFO", "info"),
    ];
    let upper_head: String = s.chars().take(8).collect::<String>().to_ascii_uppercase();
    for (prefix, lvl) in compact_prefixes {
        if upper_head.starts_with(prefix) && s.is_char_boundary(prefix.len()) {
            let rest = &s[prefix.len()..];
            if rest.starts_with('[') || rest.starts_with(' ') || rest.is_empty() {
                let mut payload = rest.trim_start();
                if payload.starts_with('[')
                    && let Some(end_idx) = payload.find(']')
                {
                    payload = payload[end_idx + 1..].trim_start();
                }
                return (
                    fallback_time.to_string(),
                    lvl.to_string(),
                    payload.to_string(),
                );
            }
        }
    }

    // 3. Timestamped format: +0800 2026-12-03 20:15:30 ERROR [123 0ms] dial tcp failed
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() >= 4 {
        let time_tok = parts[2];
        let parsed_time = extract_hms_token(time_tok, "");
        if !parsed_time.is_empty() {
            let mut idx = 0usize;
            for tok in &parts[..3] {
                if let Some(pos) = s[idx..].find(tok) {
                    idx += pos + tok.len();
                }
            }
            let after_time = s[idx..].trim_start();
            let (lvl_tok, mut msg_part) = match after_time.find(' ') {
                Some(space_idx) => (
                    &after_time[..space_idx],
                    after_time[space_idx + 1..].trim_start(),
                ),
                None => (after_time, ""),
            };
            let level = try_normalize_log_level(lvl_tok).unwrap_or(norm_fallback);
            if msg_part.starts_with('[')
                && let Some(end_idx) = msg_part.find(']')
            {
                msg_part = msg_part[end_idx + 1..].trim_start();
            }
            return (parsed_time, level.to_string(), msg_part.to_string());
        }
    }

    (
        fallback_time.to_string(),
        norm_fallback.to_string(),
        s.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_parses_timestamped_logs() {
        let clean = strip_ansi("\x1b[31m[ERROR]\x1b[0m dial failed");
        assert_eq!(clean, "[ERROR] dial failed");
        let (ts, lvl, msg) = parse_log_line(
            "+0800 2026-12-03 20:15:30 ERROR [123 0ms] dial tcp timeout",
            "info",
            "00:00:00",
        );
        assert_eq!(ts, "20:15:30");
        assert_eq!(lvl, "error");
        assert_eq!(msg, "dial tcp timeout");
    }

    #[test]
    fn core_log_buffer_defers_drain_on_sentinel_and_parses_raw_lazily() {
        let mut buf = CoreLogBuffer::with_capacity(4);
        buf.push_raw(
            "\x1b[31m+0800 2026-12-03 20:15:30 ERROR [123 0ms] dial timeout\x1b[0m".to_string(),
            "info",
        );
        buf.push_parsed("20:15:31".into(), "warn", "parsed warn".into());
        assert_eq!(buf.len(), 2);

        assert!(buf.drain_after(SKIP_LOG_DRAIN).is_empty());
        assert_eq!(buf.len(), 2);

        let drained = buf.drain_after(0);
        assert_eq!(drained.len(), 2);
        assert!(buf.is_empty());
        assert_eq!(drained[0].id, 1);
        assert_eq!(drained[0].timestamp, "20:15:30");
        assert_eq!(drained[0].level, "error");
        assert_eq!(drained[0].message, "dial timeout");
        assert!(drained[0].ts_ms > 0);
        assert_eq!(drained[1].id, 2);
        assert_eq!(drained[1].level, "warn");
        assert_eq!(drained[1].message, "parsed warn");
        assert!(drained[1].ts_ms > 0);

        buf.push_raw("INFO first".into(), "info");
        buf.push_raw("WARN second".into(), "info");
        let after_3 = buf.drain_after(3);
        assert_eq!(after_3.len(), 1);
        assert_eq!(after_3[0].id, 4);
        assert_eq!(after_3[0].level, "warn");
        assert_eq!(after_3[0].message, "second");
    }

    #[test]
    #[ignore]
    fn bench_parse_and_strip_logs() {
        let samples = [
            ("compact-fatal", "FATAL[0000] decode config at C:\\Users\\bf\\AppData\\Roaming\\Carton\\runtime.json: unknown field"),
            ("ansi-fatal", "\x1b[31mFATAL\x1b[0m[0000] decode config at C:\\Users\\bf\\runtime.json: unknown field"),
            ("structured-error", "ERROR 2026-05-31T21:30:40+08:00 main router: outbound unavailable"),
            ("plain-info", "startup complete"),
            ("ansi-debug", " \x1b[37mDEBUG\x1b[0m [0001] dns: lookup succeed for example.com: 69.63.220.57"),
            ("clean-typical", "dns: lookup succeed for dm.89330595.xyz: 69.63.220.57"),
            ("clean-long", "connection 2338118782: outbound/proxy: connected to server-hk-01 via relay-us-02 with latency 42ms"),
        ];
        let iters = 100_000_u32;
        println!("=== Rust mio-os Log Micro-Benchmark ({iters} iters/sample) ===");
        for (name, msg) in samples {
            for _ in 0..5_000 {
                let clean = strip_ansi(msg);
                std::hint::black_box(parse_log_line(&clean, "info", "21:30:40"));
            }
            let t0 = std::time::Instant::now();
            for _ in 0..iters {
                let clean = strip_ansi(msg);
                std::hint::black_box(parse_log_line(&clean, "info", "21:30:40"));
            }
            let ns = t0.elapsed().as_nanos() as f64 / f64::from(iters);
            println!("  {name:<18} {ns:8.1} ns/op");
        }
    }
}
