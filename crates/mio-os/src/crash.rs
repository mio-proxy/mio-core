//! Unconditional GUI crash logging and kernel crash stderr capture/persistence.

use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_STDERR_LINES: usize = 80;
pub const MAX_CRASH_LINES: usize = 64;
const MAX_CRASH_LOG_BYTES: u64 = 2 * 1024 * 1024;
const CRASH_LOG_SEPARATOR: &str =
    "--------------------------------------------------------------------------------";

static HOOKS_INSTALLED: OnceLock<()> = OnceLock::new();
static DEFAULT_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static OVERRIDE_DATA_DIR: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static GUI_LOG_WRITE_LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();

#[cfg(target_os = "windows")]
static PREV_EXCEPTION_FILTER: OnceLock<isize> = OnceLock::new();
#[cfg(target_os = "windows")]
static SEH_ACTIVE: AtomicBool = AtomicBool::new(false);

const CRASH_START_MARKERS: &[&str] = &[
    "panic:",
    "fatal error:",
    "unexpected fault address",
    "runtime: out of memory",
    "runtime: goroutine stack exceeds",
    "runtime: fatal",
    "sigsegv:",
    "sigabrt:",
    "sigbus:",
    "sigill:",
    "exception 0x",
    ":fatal:",
];

fn override_dir_lock() -> &'static RwLock<Option<PathBuf>> {
    OVERRIDE_DATA_DIR.get_or_init(|| RwLock::new(None))
}

fn default_app_data_dir(app_id: &str, app_slug: &str) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if !app_id.is_empty()
            && let Ok(roaming) = std::env::var("APPDATA")
            && !roaming.trim().is_empty()
        {
            let p = PathBuf::from(roaming).join(app_id);
            if p.exists() {
                return p;
            }
        }
        if !app_id.is_empty()
            && let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            let p = PathBuf::from(local).join(app_id);
            if p.exists() {
                return p;
            }
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local).join(app_slug);
        }
        if let Ok(roaming) = std::env::var("APPDATA")
            && !roaming.trim().is_empty()
        {
            return PathBuf::from(roaming).join(app_slug);
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            let by_id = PathBuf::from(&home)
                .join("Library")
                .join("Application Support")
                .join(app_id);
            if !app_id.is_empty() && by_id.exists() {
                return by_id;
            }
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(app_slug);
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join(app_slug);
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home).join(".config").join(app_slug);
        }
    }

    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn effective_data_dir_nonblocking() -> PathBuf {
    if let Ok(guard) = override_dir_lock().try_read()
        && let Some(ref p) = *guard
        && !p.as_os_str().is_empty()
    {
        return p.clone();
    }
    DEFAULT_DATA_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| default_app_data_dir("", "mio-proxy"))
}

pub fn set_crash_log_data_dir(data_dir: &str) {
    let trimmed = data_dir.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut guard) = override_dir_lock().write() {
        *guard = Some(PathBuf::from(trimmed));
    }
}

pub fn current_gui_crash_log_path() -> PathBuf {
    effective_data_dir_nonblocking()
        .join("logs")
        .join("gui-crash.log")
}

/// Formats current UTC timestamp as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn utc_timestamp_iso8601() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs();
    let millis = dur.subsec_millis();

    let days = (total_secs / 86_400) as i64;
    let rem_secs = total_secs % 86_400;
    let hour = rem_secs / 3_600;
    let minute = (rem_secs % 3_600) / 60;
    let second = rem_secs % 60;

    // Civil-from-days algorithm (Howard Hinnant), valid across modern epochs.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn rotate_if_oversized(path: &Path) {
    if let Ok(meta) = fs::metadata(path)
        && meta.len() >= MAX_CRASH_LOG_BYTES
        && let Some(name) = path.file_name().and_then(|s| s.to_str())
    {
        let backup = path.with_file_name(format!("{name}.1"));
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(path, backup);
    }
}

fn append_log_entry_bounded(path: &Path, entry: &str) -> Result<PathBuf, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating log directory: {e}"))?;
    }
    rotate_if_oversized(path);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("Failed opening crash log '{}': {e}", path.display()))?;
    file.write_all(entry.as_bytes())
        .and_then(|_| file.flush())
        .map_err(|e| format!("Failed writing crash log '{}': {e}", path.display()))?;
    Ok(path.to_path_buf())
}

fn write_gui_crash_record(source: &str, message: &str, stack: &str) -> Result<PathBuf, String> {
    let path = current_gui_crash_log_path();
    let ts = utc_timestamp_iso8601();
    let pid = std::process::id();
    let mut entry = String::with_capacity(256 + message.len() + stack.len());
    entry.push_str(&format!("[{ts}] {source} (pid={pid})\n"));
    if !message.trim().is_empty() {
        entry.push_str(message.trim_end());
        entry.push('\n');
    }
    if !stack.trim().is_empty() {
        entry.push_str(stack.trim_end());
        entry.push('\n');
    }
    entry.push_str(CRASH_LOG_SEPARATOR);
    entry.push('\n');

    let _guard = GUI_LOG_WRITE_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .try_lock();
    append_log_entry_bounded(&path, &entry)
}

/// Unconditionally appends a GUI crash report into `<dataDir>/logs/gui-crash.log`.
pub fn record_gui_crash(source: &str, message: &str, stack: &str) -> Result<String, String> {
    let clean_source = if source.trim().is_empty() {
        "gui.unhandled"
    } else {
        source.trim()
    };
    let written = write_gui_crash_record(clean_source, message, stack)?;
    Ok(written.to_string_lossy().into_owned())
}

/// Installs unconditional Rust panic and Windows SEH unhandled-exception crash hooks once.
pub fn install_gui_crash_hooks(app_id: &str, app_slug: &str) {
    let _ = DEFAULT_DATA_DIR.set(default_app_data_dir(app_id, app_slug));

    HOOKS_INSTALLED.get_or_init(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "<non-string panic payload>".to_string()
            };

            let thread = std::thread::current();
            let thread_name = thread.name().unwrap_or("<unnamed>");
            let location = panic_info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown location>".to_string());
            let bt = Backtrace::force_capture();
            let msg = format!("thread '{thread_name}' panicked at {location}: {payload}");
            let stack = format!("Backtrace:\n{bt}");
            let _ = write_gui_crash_record("Rust.Panic", &msg, &stack);

            prev_hook(panic_info);
        }));

        #[cfg(target_os = "windows")]
        unsafe {
            use windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;
            let prev = SetUnhandledExceptionFilter(Some(windows_unhandled_exception_filter));
            if let Some(prev_fn) = prev {
                let _ = PREV_EXCEPTION_FILTER.set(prev_fn as usize as isize);
            }
        }
    });
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn windows_unhandled_exception_filter(
    info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    if !SEH_ACTIVE.swap(true, Ordering::SeqCst) {
        let (code, flags, addr) = if !info.is_null() {
            unsafe {
                let rec = (*info).ExceptionRecord;
                if !rec.is_null() {
                    (
                        (*rec).ExceptionCode as u32,
                        (*rec).ExceptionFlags,
                        (*rec).ExceptionAddress as usize,
                    )
                } else {
                    (0, 0, 0)
                }
            }
        } else {
            (0, 0, 0)
        };

        let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let msg = format!(
            "Unhandled native SEH exception code=0x{code:08X} flags=0x{flags:08X} addr=0x{addr:016X} tid={tid}"
        );
        let _ = write_gui_crash_record("Windows.UnhandledException", &msg, "");
        SEH_ACTIVE.store(false, Ordering::SeqCst);
    }

    if let Some(&prev_ptr) = PREV_EXCEPTION_FILTER.get()
        && prev_ptr != 0
    {
        type FilterFn = unsafe extern "system" fn(
            *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
        ) -> i32;
        let prev_fn: FilterFn = unsafe { std::mem::transmute(prev_ptr as usize) };
        return unsafe { prev_fn(info) };
    }

    0 // EXCEPTION_CONTINUE_SEARCH
}

/// Returns true if a stderr/log line marks the beginning of a Go or native runtime crash dump.
pub fn is_crash_start_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    CRASH_START_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Retains rolling runtime `stderr` lines while latching Go/native crash headers + tracebacks
/// so multi-goroutine dumps never evict the root-cause panic/fatal line.
#[derive(Debug, Default)]
pub struct KernelCrashCapture {
    stderr_tail: VecDeque<String>,
    crash_trace: Vec<String>,
    crash_latched: bool,
}

impl KernelCrashCapture {
    pub fn reset(&mut self) {
        self.stderr_tail.clear();
        self.crash_trace.clear();
        self.crash_latched = false;
    }

    pub fn record_stderr(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.stderr_tail.len() >= MAX_STDERR_LINES {
            self.stderr_tail.pop_front();
        }
        self.stderr_tail.push_back(trimmed.to_string());

        if !self.crash_latched && is_crash_start_line(trimmed) {
            self.crash_latched = true;
        }
        if self.crash_latched && self.crash_trace.len() < MAX_CRASH_LINES {
            self.crash_trace.push(trimmed.to_string());
        }
    }

    pub fn ingest_helper_crash_lines(&mut self, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let has_marker = lines.iter().any(|l| is_crash_start_line(l));
        if has_marker && !self.crash_latched {
            let start_idx = lines
                .iter()
                .position(|l| is_crash_start_line(l))
                .unwrap_or(0);
            self.crash_latched = true;
            self.crash_trace.clear();
            for line in &lines[start_idx..] {
                let trimmed = line.trim();
                if !trimmed.is_empty() && self.crash_trace.len() < MAX_CRASH_LINES {
                    self.crash_trace.push(trimmed.to_string());
                }
            }
        }
        for line in lines {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if self.stderr_tail.back().map(String::as_str) != Some(trimmed) {
                if self.stderr_tail.len() >= MAX_STDERR_LINES {
                    self.stderr_tail.pop_front();
                }
                self.stderr_tail.push_back(trimmed.to_string());
            }
        }
    }

    pub fn has_crash_trace(&self) -> bool {
        self.crash_latched && !self.crash_trace.is_empty()
    }

    pub fn summary(&self, max_lines: usize) -> String {
        let count = max_lines.max(1);
        if self.crash_latched && !self.crash_trace.is_empty() {
            return self
                .crash_trace
                .iter()
                .take(count)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
        }
        let mut tail: Vec<String> = self
            .stderr_tail
            .iter()
            .rev()
            .take(count)
            .cloned()
            .collect();
        tail.reverse();
        tail.join(" | ")
    }

    pub fn diagnostic_lines(&self) -> Vec<String> {
        if self.crash_latched && !self.crash_trace.is_empty() {
            let mut out = self.crash_trace.clone();
            for line in &self.stderr_tail {
                if !out.iter().any(|existing| existing == line) {
                    out.push(line.clone());
                }
            }
            return out;
        }
        self.stderr_tail.iter().cloned().collect()
    }

    /// Builds a concise user-facing crash summary, persists full diagnostic output to
    /// `<data_dir>/logs/<kernel_name>-crash.log`, and returns the formatted message.
    pub fn finalize_crash_report(
        &self,
        data_dir: &str,
        kernel_name: &str,
        exit_code: Option<i32>,
        fallback_msg: &str,
    ) -> String {
        let cap_summary = self.summary(4);
        let summary = if !cap_summary.is_empty() {
            cap_summary
        } else if !fallback_msg.trim().is_empty() {
            fallback_msg.trim().to_string()
        } else {
            format!(
                "{kernel_name} exited unexpectedly (exit_code={})",
                format_exit_code(exit_code)
            )
        };

        let mut diag_lines = self.diagnostic_lines();
        if diag_lines.is_empty() && !fallback_msg.trim().is_empty() {
            diag_lines.push(fallback_msg.trim().to_string());
        }

        if let Some(log_path) =
            persist_kernel_crash_log(data_dir, kernel_name, exit_code, &summary, &diag_lines)
        {
            format!("{summary} (Crash log: {})", log_path.display())
        } else {
            summary
        }
    }
}

pub fn format_exit_code(code: Option<i32>) -> String {
    match code {
        Some(c) if c < 0 || c > 0x0FFF => {
            format!("{c} (0x{:08X})", c as u32)
        }
        Some(c) => c.to_string(),
        None => "unknown".to_string(),
    }
}

/// Persists kernel unexpected exit / crash diagnostics to `<data_dir>/logs/<kernel_name>-crash.log`.
pub fn persist_kernel_crash_log(
    data_dir: &str,
    kernel_name: &str,
    exit_code: Option<i32>,
    summary: &str,
    lines: &[String],
) -> Option<PathBuf> {
    let trimmed_dir = data_dir.trim();
    if trimmed_dir.is_empty() {
        return None;
    }

    let safe_name = kernel_name.trim().to_ascii_lowercase().replace(' ', "-");
    let log_path = Path::new(trimmed_dir)
        .join("logs")
        .join(format!("{safe_name}-crash.log"));

    let ts = utc_timestamp_iso8601();
    let exit_str = format_exit_code(exit_code);
    let mut entry = String::with_capacity(512);
    entry.push_str(&format!(
        "[{ts}] {kernel_name} unexpected exit (exit_code={exit_str})\n"
    ));
    if !summary.trim().is_empty() {
        entry.push_str("Summary: ");
        entry.push_str(summary.trim());
        entry.push('\n');
    }
    if !lines.is_empty() {
        entry.push_str("Diagnostic output:\n");
        for line in lines {
            entry.push_str("  ");
            entry.push_str(line);
            entry.push('\n');
        }
    }
    entry.push_str(CRASH_LOG_SEPARATOR);
    entry.push('\n');

    append_log_entry_bounded(&log_path, &entry).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mio-crash-test-{name}-{nanos}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn crash_capture_latches_panic_header_across_goroutine_flood() {
        let mut cap = KernelCrashCapture::default();
        cap.record_stderr("normal startup line");
        cap.record_stderr("panic: runtime error: invalid memory address or nil pointer dereference");
        cap.record_stderr("[signal 0xc0000005 code=0x0 addr=0x0 pc=0x1234]");
        for i in 0..120 {
            cap.record_stderr(&format!("goroutine {i} [running]: runtime/sys.foo() +0x{i:x}"));
        }

        assert!(cap.has_crash_trace());
        let summary = cap.summary(2);
        assert!(
            summary.starts_with("panic: runtime error: invalid memory address"),
            "panic header was evicted: {summary}"
        );
        let lines = cap.diagnostic_lines();
        assert!(
            lines[0].starts_with("panic: runtime error: invalid memory address"),
            "unexpected first diagnostic line: {:?}",
            lines[0]
        );
    }

    #[test]
    fn crash_capture_keeps_panic_first_and_eviction_resistant() {
        let mut cap = KernelCrashCapture::default();
        cap.record_stderr("booting service");
        cap.record_stderr("fatal error: concurrent map writes");
        for i in 0..150 {
            cap.record_stderr(&format!("goroutine {i} stack line"));
        }

        assert!(cap.has_crash_trace());
        let diag = cap.diagnostic_lines();
        assert_eq!(diag[0], "fatal error: concurrent map writes");
        assert!(cap.summary(1).starts_with("fatal error: concurrent map writes"));
    }

    #[test]
    fn crash_capture_falls_back_to_stderr_tail_without_panic() {
        let mut cap = KernelCrashCapture::default();
        for i in 1..=100 {
            cap.record_stderr(&format!("stderr line {i}"));
        }

        assert!(!cap.has_crash_trace());
        assert_eq!(cap.diagnostic_lines().len(), MAX_STDERR_LINES);
        assert_eq!(cap.summary(3), "stderr line 98 | stderr line 99 | stderr line 100");
    }

    #[test]
    fn record_gui_crash_and_persist_kernel_crash_log_write_files() {
        let dir = temp_test_dir("persist");
        let dir_str = dir.to_string_lossy().into_owned();

        let prev_override = override_dir_lock().read().ok().and_then(|g| g.clone());
        set_crash_log_data_dir(&dir_str);

        let gui_path = record_gui_crash(
            "JS.UncaughtError",
            "ReferenceError: x is not defined",
            "at App.tsx:10:2",
        )
        .unwrap();
        let gui_content = fs::read_to_string(&gui_path).unwrap();
        assert!(gui_content.contains("JS.UncaughtError"));
        assert!(gui_content.contains("ReferenceError: x is not defined"));
        assert!(gui_content.contains("at App.tsx:10:2"));

        let kernel_path = persist_kernel_crash_log(
            &dir_str,
            "sing-box",
            Some(-1073741819),
            "panic: nil pointer",
            &[
                "panic: nil pointer".to_string(),
                "goroutine 1 [running]:".to_string(),
            ],
        )
        .unwrap();
        let kernel_content = fs::read_to_string(&kernel_path).unwrap();
        assert!(kernel_content.contains("0xC0000005"));
        assert!(kernel_content.contains("Summary: panic: nil pointer"));
        assert!(kernel_content.contains("goroutine 1 [running]:"));

        if let Ok(mut guard) = override_dir_lock().write() {
            *guard = prev_override;
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
