#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HELPER_ARG: &str = "--mio-elevated-helper";
const REQUIRE_ROOT_ARG: &str = "--require-root";
const REQUEST_FILE_ARG: &str = "--request-file";
const TOKEN_HEADER: &str = "X-Mio-Helper-Token";
const MAX_STARTUP_LOG_LINES: usize = 128;
const MAX_RUNTIME_STDERR_LINES: usize = 80;
const MAX_CRASH_STDERR_LINES: usize = 64;
const MAX_STARTUP_LOG_LINE_LENGTH: usize = 2048;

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

fn is_crash_start_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    CRASH_START_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchRequestFile {
    port: u16,
    token: String,
    parent_pid: u32,
    expires_at_unix: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperStartRequest {
    kernel_kind: String,
    binary_path: String,
    config_path: String,
    working_directory: String,
    #[serde(default)]
    result_file_path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperActionResponse {
    success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperStartupLogLine {
    sequence: u64,
    message: String,
    #[serde(default)]
    is_stderr: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct HelperStatusResponse {
    has_process: bool,
    is_running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default)]
    log_session: u64,
    #[serde(default)]
    logs: Vec<HelperStartupLogLine>,
    #[serde(default)]
    crash_stderr: Vec<String>,
}

#[derive(Clone, Debug)]
struct LaunchOptions {
    port: u16,
    token: String,
    parent_pid: u32,
    #[cfg_attr(not(unix), allow(dead_code))]
    require_root: bool,
}

impl LaunchOptions {
    fn parse(args: &[String]) -> Result<Option<Self>, String> {
        let has_marker = args.iter().any(|a| a == HELPER_ARG);
        if !has_marker {
            return Ok(None);
        }

        let mut port = 0_u16;
        let mut token = String::new();
        let mut parent_pid = 0_u32;
        let mut require_root = false;
        let mut request_file: Option<PathBuf> = None;

        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                REQUIRE_ROOT_ARG => {
                    require_root = true;
                }
                "--port" if i + 1 < args.len() => {
                    port = args[i + 1].parse().unwrap_or(0);
                    i += 1;
                }
                "--token" if i + 1 < args.len() => {
                    token = args[i + 1].clone();
                    i += 1;
                }
                "--parent-pid" if i + 1 < args.len() => {
                    parent_pid = args[i + 1].parse().unwrap_or(0);
                    i += 1;
                }
                REQUEST_FILE_ARG if i + 1 < args.len() => {
                    request_file = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }

        if let Some(path) = request_file {
            let Ok(payload) = fs::read_to_string(&path) else {
                return Ok(None);
            };
            let _ = fs::remove_file(&path);
            let req: LaunchRequestFile = serde_json::from_str(&payload)
                .map_err(|e| format!("Invalid launch request JSON: {e}"))?;
            if req.port == 0 || req.token.trim().is_empty() || !expires_in_future(req.expires_at_unix)
            {
                return Ok(None);
            }
            return Ok(Some(Self {
                port: req.port,
                token: req.token,
                parent_pid: req.parent_pid,
                require_root,
            }));
        }

        if port == 0 || token.trim().is_empty() {
            return Ok(None);
        }

        Ok(Some(Self {
            port,
            token,
            parent_pid,
            require_root,
        }))
    }
}

fn expires_in_future(expires_at_unix: u64) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(u64::MAX);
    expires_at_unix > now
}

struct HelperState {
    child: Option<Child>,
    last_known_pid: Option<u32>,
    last_known_exit_code: Option<i32>,
    last_known_error: Option<String>,
    logs: VecDeque<HelperStartupLogLine>,
    runtime_stderr: VecDeque<String>,
    crash_stderr: Vec<String>,
    crash_latched: bool,
    log_session: u64,
    next_seq: u64,
}

impl HelperState {
    fn new() -> Self {
        Self {
            child: None,
            last_known_pid: None,
            last_known_exit_code: None,
            last_known_error: None,
            logs: VecDeque::with_capacity(MAX_STARTUP_LOG_LINES),
            runtime_stderr: VecDeque::with_capacity(MAX_RUNTIME_STDERR_LINES),
            crash_stderr: Vec::new(),
            crash_latched: false,
            log_session: 0,
            next_seq: 1,
        }
    }
}

fn build_exit_error_message(st: &HelperState, fallback: String) -> String {
    if !st.crash_stderr.is_empty() {
        return st
            .crash_stderr
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ");
    }
    if !st.runtime_stderr.is_empty() {
        let mut tail: Vec<String> = st
            .runtime_stderr
            .iter()
            .rev()
            .take(5)
            .cloned()
            .collect();
        tail.reverse();
        return tail.join(" | ");
    }
    if !st.logs.is_empty() {
        let mut tail: Vec<String> = st
            .logs
            .iter()
            .rev()
            .take(5)
            .map(|l| l.message.clone())
            .collect();
        tail.reverse();
        return tail.join(" | ");
    }
    fallback
}

struct HelperRuntime {
    launch: LaunchOptions,
    state: Mutex<HelperState>,
    should_stop: AtomicBool,
}

impl HelperRuntime {
    fn new(launch: LaunchOptions) -> Arc<Self> {
        Arc::new(Self {
            launch,
            state: Mutex::new(HelperState::new()),
            should_stop: AtomicBool::new(false),
        })
    }

    fn run(self: &Arc<Self>) -> Result<(), String> {
        let listener = TcpListener::bind(("127.0.0.1", self.launch.port))
            .map_err(|e| format!("Failed binding helper port {}: {e}", self.launch.port))?;
        self.run_with_listener(listener)
    }

    fn run_with_listener(self: &Arc<Self>, listener: TcpListener) -> Result<(), String> {
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed configuring listener nonblocking: {e}"))?;

        let watchdog = if self.launch.parent_pid > 0 {
            let rt = Arc::clone(self);
            Some(thread::spawn(move || rt.parent_watchdog()))
        } else {
            None
        };

        while !self.should_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let rt = Arc::clone(self);
                    thread::spawn(move || {
                        let _ = rt.handle_connection(stream);
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(80));
                }
            }
        }

        let _ = self.stop_managed_child(true);
        if let Some(handle) = watchdog {
            let _ = handle.join();
        }
        Ok(())
    }

    fn parent_watchdog(&self) {
        while !self.should_stop.load(Ordering::SeqCst) {
            if !is_process_running(self.launch.parent_pid) {
                let _ = self.stop_managed_child(true);
                self.should_stop.store(true, Ordering::SeqCst);
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn handle_connection(self: &Arc<Self>, mut stream: TcpStream) -> Result<(), String> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let Some((method, target, headers, body)) = read_http_request(&mut stream)? else {
            return Ok(());
        };

        let authorized = headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case(TOKEN_HEADER) && v == &self.launch.token);
        if !authorized {
            return write_http_response(&mut stream, 401, "text/plain; charset=utf-8", b"unauthorized");
        }

        let (path, query) = parse_target(&target);
        match (method.as_str(), path.as_str()) {
            ("GET", "ping") => {
                write_http_response(
                    &mut stream,
                    200,
                    "text/plain; charset=utf-8",
                    self.launch.token.as_bytes(),
                )
            }
            ("GET", "status") => {
                let after = query.get("afterlogseq").and_then(|v| v.parse::<u64>().ok());
                let status = self.process_status(after.unwrap_or(0));
                write_json_response(&mut stream, 200, &status)
            }
            ("POST", "start") => {
                let Ok(req) = serde_json::from_slice::<HelperStartRequest>(&body) else {
                    let err = HelperActionResponse {
                        success: false,
                        pid: None,
                        error: Some("invalid start payload".to_string()),
                    };
                    return write_json_response(&mut stream, 400, &err);
                };
                match validate_start_request(&req) {
                    Ok(args) => {
                        let resp = self.start_kernel_process(&req, &args);
                        if !req.result_file_path.trim().is_empty() {
                            write_atomic_json(&req.result_file_path, &resp);
                        }
                        write_json_response(&mut stream, 200, &resp)
                    }
                    Err(msg) => {
                        let resp = HelperActionResponse {
                            success: false,
                            pid: None,
                            error: Some(msg),
                        };
                        if !req.result_file_path.trim().is_empty() {
                            write_atomic_json(&req.result_file_path, &resp);
                        }
                        write_json_response(&mut stream, 400, &resp)
                    }
                }
            }
            ("GET" | "POST", "stop") => {
                let force = query.get("force").map(|v| v == "1").unwrap_or(false);
                let resp = self.stop_managed_child(force);
                write_json_response(&mut stream, 200, &resp)
            }
            ("GET" | "POST", "shutdown") => {
                let resp = self.stop_managed_child(true);
                let res = write_json_response(&mut stream, 200, &resp);
                self.should_stop.store(true, Ordering::SeqCst);
                res
            }
            _ => write_http_response(&mut stream, 404, "text/plain; charset=utf-8", b"not found"),
        }
    }

    fn reset_logs(&self) -> u64 {
        let mut st = self.state.lock().unwrap();
        st.log_session = st.log_session.wrapping_add(1);
        st.logs.clear();
        st.runtime_stderr.clear();
        st.crash_stderr.clear();
        st.crash_latched = false;
        st.next_seq = 1;
        st.last_known_exit_code = None;
        st.last_known_error = None;
        st.log_session
    }

    fn spawn_log_pump<R: Read + Send + 'static>(
        self: &Arc<Self>,
        stream: R,
        session: u64,
        is_stderr: bool,
    ) {
        let rt = Arc::clone(self);
        thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let cleaned = strip_ansi(line.trim()).trim().to_string();
                        if cleaned.is_empty() {
                            continue;
                        }
                        let mut truncated = cleaned;
                        if truncated.len() > MAX_STARTUP_LOG_LINE_LENGTH {
                            truncated.truncate(MAX_STARTUP_LOG_LINE_LENGTH);
                            truncated.push_str("...");
                        }
                        if let Ok(mut st) = rt.state.lock() {
                            if st.log_session != session {
                                return;
                            }
                            if is_stderr {
                                if st.runtime_stderr.len() >= MAX_RUNTIME_STDERR_LINES {
                                    st.runtime_stderr.pop_front();
                                }
                                st.runtime_stderr.push_back(truncated.clone());
                                if !st.crash_latched && is_crash_start_line(&truncated) {
                                    st.crash_latched = true;
                                }
                                if st.crash_latched && st.crash_stderr.len() < MAX_CRASH_STDERR_LINES
                                {
                                    st.crash_stderr.push(truncated.clone());
                                }
                            }
                            let seq = st.next_seq;
                            st.next_seq += 1;
                            st.logs.push_back(HelperStartupLogLine {
                                sequence: seq,
                                message: truncated,
                                is_stderr,
                            });
                            while st.logs.len() > MAX_STARTUP_LOG_LINES {
                                st.logs.pop_front();
                            }
                        }
                    }
                }
            }
        });
    }

    fn start_kernel_process(
        self: &Arc<Self>,
        req: &HelperStartRequest,
        args: &[String],
    ) -> HelperActionResponse {
        let _ = self.stop_managed_child(true);
        let session = self.reset_logs();

        let mut cmd = Command::new(&req.binary_path);
        cmd.args(args)
            .current_dir(&req.working_directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let err = format!("Failed spawning {}: {e}", req.kernel_kind);
                if let Ok(mut st) = self.state.lock() {
                    st.last_known_error = Some(err.clone());
                }
                return HelperActionResponse {
                    success: false,
                    pid: None,
                    error: Some(err),
                };
            }
        };

        let pid = child.id();
        if let Some(out) = child.stdout.take() {
            self.spawn_log_pump(out, session, false);
        }
        if let Some(err) = child.stderr.take() {
            self.spawn_log_pump(err, session, true);
        }

        {
            let mut st = self.state.lock().unwrap();
            st.child = Some(child);
            st.last_known_pid = Some(pid);
        }

        // Wait briefly to catch immediate startup failures (invalid config, port conflict, driver error)
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            {
                let mut st = self.state.lock().unwrap();
                if let Some(ref mut ch) = st.child {
                    if let Ok(Some(status)) = ch.try_wait() {
                        let code = status.code();
                        st.child = None;
                        st.last_known_exit_code = code;
                        drop(st);
                        thread::sleep(Duration::from_millis(25));
                        let mut st = self.state.lock().unwrap();
                        let msg = build_exit_error_message(
                            &st,
                            format!("{} exited immediately ({status})", req.kernel_kind),
                        );
                        st.last_known_error = Some(msg.clone());
                        return HelperActionResponse {
                            success: false,
                            pid: None,
                            error: Some(msg),
                        };
                    }
                }
            }
            thread::sleep(Duration::from_millis(25));
        }

        HelperActionResponse {
            success: true,
            pid: Some(pid),
            error: None,
        }
    }

    fn stop_managed_child(&self, force: bool) -> HelperActionResponse {
        let child_opt = {
            let mut st = self.state.lock().unwrap();
            st.child.take()
        };

        let Some(mut child) = child_opt else {
            return HelperActionResponse {
                success: true,
                pid: None,
                error: None,
            };
        };

        let pid = child.id();

        #[cfg(target_os = "windows")]
        {
            kill_process_tree(pid);
            let _ = child.kill();

            let deadline = Instant::now() + Duration::from_millis(if force { 1500 } else { 3000 });
            while Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let mut st = self.state.lock().unwrap();
                        st.last_known_pid = Some(pid);
                        st.last_known_exit_code = status.code();
                        return HelperActionResponse {
                            success: true,
                            pid: None,
                            error: None,
                        };
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(40)),
                    Err(e) => {
                        return HelperActionResponse {
                            success: false,
                            pid: None,
                            error: Some(e.to_string()),
                        };
                    }
                }
            }
        }

        #[cfg(unix)]
        {
            kill_unix_process_group(pid, libc::SIGTERM);
            let graceful_deadline =
                Instant::now() + Duration::from_millis(if force { 400 } else { 1500 });
            while Instant::now() < graceful_deadline {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let mut st = self.state.lock().unwrap();
                        st.last_known_pid = Some(pid);
                        st.last_known_exit_code = status.code();
                        return HelperActionResponse {
                            success: true,
                            pid: None,
                            error: None,
                        };
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(35)),
                    Err(e) => {
                        return HelperActionResponse {
                            success: false,
                            pid: None,
                            error: Some(e.to_string()),
                        };
                    }
                }
            }

            kill_unix_process_group(pid, libc::SIGKILL);
            let _ = child.kill();
            let kill_deadline =
                Instant::now() + Duration::from_millis(if force { 1100 } else { 1500 });
            while Instant::now() < kill_deadline {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let mut st = self.state.lock().unwrap();
                        st.last_known_pid = Some(pid);
                        st.last_known_exit_code = status.code();
                        return HelperActionResponse {
                            success: true,
                            pid: None,
                            error: None,
                        };
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(35)),
                    Err(e) => {
                        return HelperActionResponse {
                            success: false,
                            pid: None,
                            error: Some(e.to_string()),
                        };
                    }
                }
            }
        }

        HelperActionResponse {
            success: false,
            pid: None,
            error: Some(format!("Kernel process {pid} did not exit after kill")),
        }
    }

    fn process_status(&self, after_seq: u64) -> HelperStatusResponse {
        let mut st = self.state.lock().unwrap();
        let mut exited_info: Option<(Option<i32>, String)> = None;
        let is_running = if let Some(ref mut ch) = st.child {
            match ch.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    let code = status.code();
                    let msg = build_exit_error_message(&st, format!("Kernel exited ({status})"));
                    exited_info = Some((code, msg));
                    false
                }
                Err(e) => {
                    exited_info = Some((None, e.to_string()));
                    false
                }
            }
        } else {
            false
        };

        if let Some((code, msg)) = exited_info {
            st.child = None;
            st.last_known_exit_code = code;
            st.last_known_error = Some(msg);
        }

        let logs = st
            .logs
            .iter()
            .filter(|l| l.sequence > after_seq)
            .cloned()
            .collect();

        let crash_stderr = if !st.crash_stderr.is_empty() {
            st.crash_stderr.clone()
        } else if !is_running {
            st.runtime_stderr.iter().cloned().collect()
        } else {
            Vec::new()
        };

        HelperStatusResponse {
            has_process: st.child.is_some() || st.last_known_pid.is_some(),
            is_running,
            pid: st.last_known_pid,
            exit_code: st.last_known_exit_code,
            error: st.last_known_error.clone(),
            log_session: st.log_session,
            logs,
            crash_stderr,
        }
    }
}

fn validate_start_request(req: &HelperStartRequest) -> Result<Vec<String>, String> {
    let bin = Path::new(&req.binary_path);
    let cfg = Path::new(&req.config_path);
    let work_dir = Path::new(&req.working_directory);

    if !bin.is_file() {
        return Err(format!("Kernel binary not found: {}", req.binary_path));
    }
    if !cfg.is_file() {
        return Err(format!("Config file not found: {}", req.config_path));
    }
    if !work_dir.is_dir() {
        return Err(format!(
            "Working directory not found: {}",
            req.working_directory
        ));
    }

    let file_name = bin
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match req.kernel_kind.as_str() {
        "sing-box" => {
            if file_name != "sing-box" && file_name != "sing-box.exe" {
                return Err(format!(
                    "Disallowed binary '{file_name}' for kernelKind 'sing-box'"
                ));
            }
            Ok(vec![
                "run".to_string(),
                "-c".to_string(),
                req.config_path.clone(),
            ])
        }
        "concord" => {
            if file_name != "concord" && file_name != "concord.exe" {
                return Err(format!(
                    "Disallowed binary '{file_name}' for kernelKind 'concord'"
                ));
            }
            Ok(vec![
                "run".to_string(),
                "-d".to_string(),
                req.working_directory.clone(),
                "-f".to_string(),
                req.config_path.clone(),
            ])
        }
        "mihomo" => {
            if file_name != "mihomo" && file_name != "mihomo.exe" {
                return Err(format!(
                    "Disallowed binary '{file_name}' for kernelKind 'mihomo'"
                ));
            }
            Ok(vec![
                "-d".to_string(),
                req.working_directory.clone(),
                "-f".to_string(),
                req.config_path.clone(),
            ])
        }
        "clash-rs" => {
            if file_name != "clash-rs" && file_name != "clash-rs.exe" {
                return Err(format!(
                    "Disallowed binary '{file_name}' for kernelKind 'clash-rs'"
                ));
            }
            Ok(vec![
                "-d".to_string(),
                req.working_directory.clone(),
                "-f".to_string(),
                req.config_path.clone(),
            ])
        }
        "meow" => {
            if file_name != "meow" && file_name != "meow.exe" {
                return Err(format!(
                    "Disallowed binary '{file_name}' for kernelKind 'meow'"
                ));
            }
            Ok(vec![
                "-d".to_string(),
                req.working_directory.clone(),
                "-f".to_string(),
                req.config_path.clone(),
            ])
        }
        other => Err(format!("Unsupported kernelKind '{other}'")),
    }
}

fn read_http_request(
    stream: &mut TcpStream,
) -> Result<Option<(String, String, Vec<(String, String)>, Vec<u8>)>, String> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0_u8; 1024];
    let header_end;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err("Incomplete HTTP request".to_string());
            }
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
                if buf.len() > 64 * 1024 {
                    return Err("HTTP header too large".to_string());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("Socket read error: {e}")),
        }
    }

    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/").to_string();
    if method.is_empty() {
        return Ok(None);
    }

    let mut headers = Vec::new();
    let mut content_length = 0_usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((name, val)) = line.split_once(':') {
            let key = name.trim().to_string();
            let value = val.trim().to_string();
            if key.eq_ignore_ascii_case("content-length") {
                content_length = value.parse::<usize>().unwrap_or(0);
            }
            headers.push((key, value));
        }
    }

    if content_length > 2 * 1024 * 1024 {
        return Err("HTTP body too large".to_string());
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("Socket body read error: {e}")),
        }
    }
    body.truncate(content_length);
    Ok(Some((method, target, headers, body)))
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_target(target: &str) -> (String, HashMap<String, String>) {
    let (path, query_str) = target.split_once('?').unwrap_or((target, ""));
    let mut query = HashMap::new();
    for pair in query_str.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(k.to_ascii_lowercase(), v.to_string());
    }
    (path.trim_matches('/').to_ascii_lowercase(), query)
}

fn write_json_response<T: Serialize>(
    stream: &mut TcpStream,
    status: u16,
    value: &T,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    write_http_response(stream, status, "application/json; charset=utf-8", &bytes)
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("Socket write error: {e}"))
}

fn write_atomic_json<T: Serialize>(path: &str, value: &T) {
    let target = Path::new(path);
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = target.with_extension("tmp");
    let Ok(bytes) = serde_json::to_vec(value) else {
        return;
    };
    if fs::write(&tmp, &bytes).is_ok() {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
            };
            let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
            let dst_w: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
            let ok = unsafe {
                MoveFileExW(
                    src_w.as_ptr(),
                    dst_w.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                ) != 0
            };
            if ok {
                return;
            }
        }
        let _ = fs::rename(&tmp, target);
    }
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            while let Some(n) = chars.next() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}

fn is_process_running(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        const STILL_ACTIVE: u32 = 259;
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0_u32;
            let ok = GetExitCodeProcess(handle, &mut code) != 0;
            let _ = CloseHandle(handle);
            ok && code == STILL_ACTIVE
        }
    }
    #[cfg(unix)]
    {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        if raw_pid <= 0 {
            return false;
        }
        let rc = unsafe { libc::kill(raw_pid, 0) };
        if rc == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        true
    }
}

#[cfg(unix)]
fn kill_unix_process_group(pid: u32, sig: i32) {
    if let Ok(pgid) = libc::pid_t::try_from(pid)
        && pgid > 0
    {
        unsafe {
            let _ = libc::kill(-pgid, sig);
            let _ = libc::kill(pgid, sig);
        }
    }
}

#[cfg(target_os = "windows")]
fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    use std::os::windows::process::CommandExt;
    let _ = Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let launch = match LaunchOptions::parse(&args) {
        Ok(Some(opts)) => opts,
        Ok(None) | Err(_) => return,
    };

    #[cfg(unix)]
    {
        if launch.require_root && unsafe { libc::geteuid() != 0 } {
            std::process::exit(77);
        }
        if unsafe { libc::geteuid() == 0 && libc::getuid() != 0 } {
            unsafe {
                let _ = libc::setgid(0);
                let _ = libc::setuid(0);
            }
        }
    }

    let rt = HelperRuntime::new(launch);
    let _ = rt.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mio-helper-test-{name}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn request_file_parses_and_rejects_expired() {
        let dir = temp_dir("req");
        let valid_path = dir.join("valid.json");
        let future = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 60;
        let valid = LaunchRequestFile {
            port: 47891,
            token: "abc123".to_string(),
            parent_pid: 0,
            expires_at_unix: future,
        };
        fs::write(&valid_path, serde_json::to_string(&valid).unwrap()).unwrap();
        let parsed = LaunchOptions::parse(&[
            "mio-helper.exe".into(),
            HELPER_ARG.into(),
            REQUEST_FILE_ARG.into(),
            valid_path.to_string_lossy().into_owned(),
        ])
        .unwrap()
        .expect("valid request file should parse");
        assert_eq!(parsed.port, 47891);
        assert_eq!(parsed.token, "abc123");
        assert!(!valid_path.exists(), "single-use request file should be removed");

        let expired_path = dir.join("expired.json");
        let expired = LaunchRequestFile {
            port: 47891,
            token: "abc123".to_string(),
            parent_pid: 0,
            expires_at_unix: 1,
        };
        fs::write(&expired_path, serde_json::to_string(&expired).unwrap()).unwrap();
        let res = LaunchOptions::parse(&[
            "mio-helper.exe".into(),
            HELPER_ARG.into(),
            REQUEST_FILE_ARG.into(),
            expired_path.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(res.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_request_allowlist_rejects_arbitrary_binaries() {
        let dir = temp_dir("allowlist");
        let bad_bin = dir.join("cmd.exe");
        let sing_bin = dir.join("sing-box.exe");
        let concord_bin = dir.join("concord.exe");
        let mihomo_bin = dir.join("mihomo.exe");
        let clash_rs_bin = dir.join("clash-rs.exe");
        let meow_bin = dir.join("meow.exe");
        let cfg = dir.join("config.json");
        fs::write(&bad_bin, b"x").unwrap();
        fs::write(&sing_bin, b"x").unwrap();
        fs::write(&concord_bin, b"x").unwrap();
        fs::write(&mihomo_bin, b"x").unwrap();
        fs::write(&clash_rs_bin, b"x").unwrap();
        fs::write(&meow_bin, b"x").unwrap();
        fs::write(&cfg, b"{}").unwrap();

        let err = validate_start_request(&HelperStartRequest {
            kernel_kind: "sing-box".into(),
            binary_path: bad_bin.to_string_lossy().into_owned(),
            config_path: cfg.to_string_lossy().into_owned(),
            working_directory: dir.to_string_lossy().into_owned(),
            result_file_path: String::new(),
        })
        .unwrap_err();
        assert!(err.contains("Disallowed binary"));

        let mismatch = validate_start_request(&HelperStartRequest {
            kernel_kind: "concord".into(),
            binary_path: mihomo_bin.to_string_lossy().into_owned(),
            config_path: cfg.to_string_lossy().into_owned(),
            working_directory: dir.to_string_lossy().into_owned(),
            result_file_path: String::new(),
        })
        .unwrap_err();
        assert!(mismatch.contains("Disallowed binary"));

        let sb_args = validate_start_request(&HelperStartRequest {
            kernel_kind: "sing-box".into(),
            binary_path: sing_bin.to_string_lossy().into_owned(),
            config_path: cfg.to_string_lossy().into_owned(),
            working_directory: dir.to_string_lossy().into_owned(),
            result_file_path: String::new(),
        })
        .unwrap();
        assert_eq!(sb_args[0], "run");

        let concord_args = validate_start_request(&HelperStartRequest {
            kernel_kind: "concord".into(),
            binary_path: concord_bin.to_string_lossy().into_owned(),
            config_path: cfg.to_string_lossy().into_owned(),
            working_directory: dir.to_string_lossy().into_owned(),
            result_file_path: String::new(),
        })
        .unwrap();
        assert_eq!(concord_args[0], "run");
        assert_eq!(concord_args[1], "-d");

        for (kind, bin_path) in [
            ("mihomo", &mihomo_bin),
            ("clash-rs", &clash_rs_bin),
            ("meow", &meow_bin),
        ] {
            let args = validate_start_request(&HelperStartRequest {
                kernel_kind: kind.into(),
                binary_path: bin_path.to_string_lossy().into_owned(),
                config_path: cfg.to_string_lossy().into_owned(),
                working_directory: dir.to_string_lossy().into_owned(),
                result_file_path: String::new(),
            })
            .unwrap();
            assert_eq!(args[0], "-d");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_require_root_flag_cleanly() {
        let parsed = LaunchOptions::parse(&[
            "mio-helper".into(),
            HELPER_ARG.into(),
            REQUIRE_ROOT_ARG.into(),
            "--port".into(),
            "47891".into(),
            "--token".into(),
            "tok123".into(),
            "--parent-pid".into(),
            "99".into(),
        ])
        .unwrap()
        .expect("direct launch args should parse");
        assert!(parsed.require_root);
        assert_eq!(parsed.port, 47891);
        assert_eq!(parsed.token, "tok123");
        assert_eq!(parsed.parent_pid, 99);
    }

    #[test]
    fn loopback_server_enforces_token_and_handles_ping_status_shutdown() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let rt = HelperRuntime::new(LaunchOptions {
            port,
            token: "secret-tok".into(),
            parent_pid: 0,
            require_root: false,
        });
        let server_rt = Arc::clone(&rt);
        let handle = thread::spawn(move || server_rt.run_with_listener(listener).unwrap());

        let send = |req_str: String| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(req_str.as_bytes()).unwrap();
            s.flush().unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };

        let unauth = send(format!("GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(unauth.starts_with("HTTP/1.1 401"));

        let ping = send(format!(
            "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{TOKEN_HEADER}: secret-tok\r\n\r\n"
        ));
        assert!(ping.starts_with("HTTP/1.1 200") && ping.ends_with("secret-tok"));

        let status = send(format!(
            "GET /status?afterLogSeq=0 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{TOKEN_HEADER}: secret-tok\r\n\r\n"
        ));
        assert!(status.contains("\"isRunning\":false"));

        let shut = send(format!(
            "POST /shutdown HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{TOKEN_HEADER}: secret-tok\r\nContent-Length: 0\r\n\r\n"
        ));
        assert!(shut.starts_with("HTTP/1.1 200"));
        handle.join().unwrap();
    }
}
