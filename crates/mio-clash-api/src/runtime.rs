use mio_os::crash::{KernelCrashCapture, is_crash_start_line};
use mio_os::helper::{self, HelperStartRequest};
use mio_os::privilege::is_elevated;
use mio_os::process::{
    CoreLogEntry, CoreStatePoll, JobHandle, attach_kill_on_close_job, cmd_no_window, now_hms,
    parse_log_line, strip_ansi,
};
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_LOG_ENTRIES: usize = 900;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartMihomoRequest {
    pub bin_path: String,
    pub data_dir: String,
    pub runtime_yaml: String,
    pub controller_base_url: String,
    pub controller_ws_base_url: String,
    pub controller_secret: String,
    pub log_level: String,
    pub tun_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachMihomoRequest {
    pub data_dir: String,
    pub controller_base_url: String,
    pub controller_ws_base_url: String,
    pub controller_secret: String,
    pub log_level: String,
}

struct TelemetryState {
    upload_speed: f64,
    download_speed: f64,
    upload_total: f64,
    download_total: f64,
    memory_bytes: f64,
    connections_json: Option<String>,
    logs: VecDeque<CoreLogEntry>,
    next_log_id: u32,
    unexpected_exit: Option<String>,
    crash_capture: KernelCrashCapture,
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self {
            upload_speed: 0.0,
            download_speed: 0.0,
            upload_total: 0.0,
            download_total: 0.0,
            memory_bytes: 0.0,
            connections_json: None,
            logs: VecDeque::with_capacity(MAX_LOG_ENTRIES),
            next_log_id: 1,
            unexpected_exit: None,
            crash_capture: KernelCrashCapture::default(),
        }
    }
}

impl TelemetryState {
    fn push_log(&mut self, timestamp: String, level: &str, message: String) {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return;
        }
        let id = self.next_log_id;
        self.next_log_id = self.next_log_id.wrapping_add(1).max(1);
        if self.logs.len() >= MAX_LOG_ENTRIES {
            self.logs.pop_front();
        }
        self.logs.push_back(CoreLogEntry {
            id,
            timestamp: if timestamp.is_empty() {
                now_hms()
            } else {
                timestamp
            },
            level: mio_os::process::normalize_log_level(level).to_string(),
            message: trimmed.to_string(),
        });
    }

    fn push_stderr(&mut self, line: &str) {
        self.crash_capture.record_stderr(line);
    }

    fn finalize_and_record_crash(
        &mut self,
        data_dir: &str,
        exit_code: Option<i32>,
        fallback_msg: &str,
        record_unexpected_exit: bool,
    ) -> String {
        let msg = self.crash_capture.finalize_crash_report(
            data_dir,
            "mihomo",
            exit_code,
            fallback_msg,
        );
        self.push_log(now_hms(), "fatal", msg.clone());
        if record_unexpected_exit {
            self.unexpected_exit = Some(msg.clone());
        }
        msg
    }
}

struct MihomoManager {
    child: Option<Child>,
    job: Option<JobHandle>,
    via_helper: bool,
    attached: bool,
    pid: u32,
    started_at: Option<Instant>,
    controller_base_url: String,
    controller_secret: String,
    stop_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    ui_active: Arc<AtomicBool>,
    ui_cond: Arc<(Mutex<()>, Condvar)>,
    telemetry: Arc<Mutex<TelemetryState>>,
}

impl MihomoManager {
    fn new() -> Self {
        Self {
            child: None,
            job: None,
            via_helper: false,
            attached: false,
            pid: 0,
            started_at: None,
            controller_base_url: String::new(),
            controller_secret: String::new(),
            stop_flag: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            connections_active: Arc::new(AtomicBool::new(false)),
            ui_active: Arc::new(AtomicBool::new(true)),
            ui_cond: Arc::new((Mutex::new(()), Condvar::new())),
            telemetry: Arc::new(Mutex::new(TelemetryState::default())),
        }
    }
}

fn global_mgr() -> &'static Mutex<MihomoManager> {
    static INSTANCE: OnceLock<Mutex<MihomoManager>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(MihomoManager::new()))
}

fn build_ws_url(ws_base: &str, secret: &str, path: &str) -> String {
    if secret.is_empty() {
        format!("{ws_base}{path}")
    } else {
        let sep = if path.contains('?') { '&' } else { '?' };
        format!("{ws_base}{path}{sep}token={secret}")
    }
}

fn wait_until_ui_active_or_stopped(
    ui_active: &AtomicBool,
    ui_cond: &(Mutex<()>, Condvar),
    stop_flag: &AtomicBool,
    running_flag: &AtomicBool,
) {
    let (lock, cvar) = ui_cond;
    if let Ok(guard) = lock.lock() {
        drop(cvar.wait_while(guard, |_| {
            !ui_active.load(Ordering::Relaxed)
                && !stop_flag.load(Ordering::Relaxed)
                && running_flag.load(Ordering::Relaxed)
        }));
    }
}

fn spawn_ws_collector<F>(
    ws_url: String,
    stop_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    ui_active: Arc<AtomicBool>,
    ui_cond: Arc<(Mutex<()>, Condvar)>,
    mut on_text: F,
) where
    F: FnMut(&str) + Send + 'static,
{
    std::thread::spawn(move || {
        let mut backoff_ms = 80u64;
        while !stop_flag.load(Ordering::Relaxed) && running_flag.load(Ordering::Relaxed) {
            if !ui_active.load(Ordering::Relaxed) {
                wait_until_ui_active_or_stopped(&ui_active, &ui_cond, &stop_flag, &running_flag);
                continue;
            }
            match tungstenite::connect(&ws_url) {
                Ok((mut socket, _)) => {
                    backoff_ms = 120;
                    if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
                        let _ = tcp.set_read_timeout(Some(Duration::from_millis(450)));
                    }
                    while !stop_flag.load(Ordering::Relaxed)
                        && running_flag.load(Ordering::Relaxed)
                        && ui_active.load(Ordering::Relaxed)
                    {
                        match socket.read() {
                            Ok(tungstenite::Message::Text(txt)) => {
                                on_text(txt.as_str());
                            }
                            Ok(tungstenite::Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(ref e))
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) =>
                            {
                                continue;
                            }
                            Err(_) => break,
                        }
                    }
                    let _ = socket.close(None);
                }
                Err(_) => {
                    if ui_active.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                        backoff_ms = (backoff_ms * 2).min(1500);
                    }
                }
            }
        }
    });
}

/// P1-1: Pause/resume heavy `/connections` WebSocket streaming when user leaves/enters Connections page.
pub fn set_connections_active(active: bool) {
    if let Ok(mgr) = global_mgr().lock() {
        mgr.connections_active.store(active, Ordering::SeqCst);
        if !active && let Ok(mut t) = mgr.telemetry.lock() {
            t.connections_json = None;
        }
    }
}

fn drain_logs_after(logs: &mut VecDeque<CoreLogEntry>, after_log_id: u32) -> Vec<CoreLogEntry> {
    logs.drain(..)
        .filter(|entry| entry.id > after_log_id)
        .collect()
}

/// Suspend `/traffic`, `/memory`, and `/logs` WebSocket streaming when window is hidden in tray.
pub fn set_ui_active(active: bool) {
    let pair = {
        let Ok(mgr) = global_mgr().lock() else {
            return;
        };
        (mgr.ui_active.clone(), mgr.ui_cond.clone())
    };
    let (ui_active, ui_cond) = pair;
    if let Ok(_guard) = ui_cond.0.lock() {
        ui_active.store(active, Ordering::SeqCst);
        ui_cond.1.notify_all();
    }
}

pub fn stop_core() -> Result<bool, String> {
    let (mut child_opt, via_helper, was_attached, running_flag, stop_flag, ui_cond) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        let was_helper = mgr.via_helper;
        let was_attached = mgr.attached;
        mgr.stop_flag.store(true, Ordering::SeqCst);
        mgr.running.store(false, Ordering::SeqCst);
        mgr.started_at = None;
        mgr.pid = 0;
        mgr.via_helper = false;
        mgr.attached = false;
        mgr.controller_base_url.clear();
        mgr.controller_secret.clear();
        mgr.job = None;
        if let Ok(mut t) = mgr.telemetry.lock() {
            t.upload_speed = 0.0;
            t.download_speed = 0.0;
            t.memory_bytes = 0.0;
            t.connections_json = None;
            t.unexpected_exit = None;
        }
        (
            mgr.child.take(),
            was_helper,
            was_attached,
            mgr.running.clone(),
            mgr.stop_flag.clone(),
            mgr.ui_cond.clone(),
        )
    };

    running_flag.store(false, Ordering::SeqCst);
    stop_flag.store(true, Ordering::SeqCst);
    if let Ok(_guard) = ui_cond.0.lock() {
        ui_cond.1.notify_all();
    }

    let mut stopped = false;
    if (via_helper || was_attached) && helper::stop_kernel(true).unwrap_or(false) {
        stopped = true;
    }
    if let Some(ref mut child) = child_opt {
        let _ = child.kill();
        let _ = child.wait();
        stopped = true;
    }
    Ok(stopped)
}

fn ingest_helper_logs(
    telemetry: &Arc<Mutex<TelemetryState>>,
    helper_seq: &mut u64,
    emit_logs: bool,
) -> Option<helper::HelperStatusResponse> {
    let status = helper::poll_status(*helper_seq).ok()?;
    if let Some(last) = status.logs.last() {
        *helper_seq = last.sequence;
    }
    if (!status.logs.is_empty() || !status.crash_stderr.is_empty())
        && let Ok(mut guard) = telemetry.lock()
    {
        for line in &status.logs {
            let clean = strip_ansi(&line.message);
            if line.is_stderr || is_crash_start_line(&clean) {
                guard.push_stderr(&clean);
            }
            if emit_logs {
                let default_lvl = if line.is_stderr { "warn" } else { "info" };
                let (ts, lvl, msg) = parse_log_line(&clean, default_lvl, &now_hms());
                guard.push_log(ts, &lvl, msg);
            }
        }
        if !status.crash_stderr.is_empty() {
            guard
                .crash_capture
                .ingest_helper_crash_lines(&status.crash_stderr);
        }
    }
    Some(status)
}

pub fn start_core(req: StartMihomoRequest) -> Result<(), String> {
    let use_helper = if req.tun_enabled && !is_elevated() {
        if helper::is_helper_available() {
            true
        } else {
            return Err(
                "ELEVATION_REQUIRED: TUN mode requires Administrator privileges on this OS."
                    .to_string(),
            );
        }
    } else {
        false
    };

    let bin_path = Path::new(&req.bin_path);
    if !bin_path.is_file() {
        return Err(format!("mihomo binary not found: {}", req.bin_path));
    }

    let _ = stop_core();

    let data_dir = Path::new(&req.data_dir);
    std::fs::create_dir_all(data_dir).map_err(|e| format!("Failed creating data dir: {e}"))?;
    let runtime_cfg = data_dir.join("runtime-config.yaml");
    std::fs::write(&runtime_cfg, &req.runtime_yaml)
        .map_err(|e| format!("Failed writing runtime-config.yaml: {e}"))?;

    let (child_opt, job_handle, pid, stdout, stderr) = if use_helper {
        let result_file = data_dir
            .join("cache")
            .join("windows-elevated-helper-start-result.json");
        let resp = helper::start_kernel(
            "miocat",
            &req.data_dir,
            &HelperStartRequest {
                kernel_kind: "mihomo".to_string(),
                binary_path: bin_path.to_string_lossy().into_owned(),
                config_path: runtime_cfg.to_string_lossy().into_owned(),
                working_directory: data_dir.to_string_lossy().into_owned(),
                result_file_path: result_file.to_string_lossy().into_owned(),
            },
        )?;
        (None, None, resp.pid.unwrap_or(0), None, None)
    } else {
        let mut cmd = cmd_no_window(bin_path);
        cmd.arg("-d")
            .arg(data_dir)
            .arg("-f")
            .arg(&runtime_cfg)
            .current_dir(data_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning mihomo: {e}"))?;
        let job_handle = attach_kill_on_close_job(&child);
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        (Some(child), job_handle, pid, stdout, stderr)
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let ws_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, ui_active, ui_cond) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        mgr.child = child_opt;
        mgr.job = job_handle;
        mgr.via_helper = use_helper;
        mgr.attached = false;
        mgr.pid = pid;
        mgr.started_at = Some(Instant::now());
        mgr.controller_base_url = req.controller_base_url.clone();
        mgr.controller_secret = req.controller_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.ui_active.clone(),
            mgr.ui_cond.clone(),
        )
    };

    if let Some(out) = stdout {
        let tel = telemetry.clone();
        let ws_conn = ws_logs_connected.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                if !ws_conn.load(Ordering::Relaxed)
                    && let Ok(mut guard) = tel.lock()
                {
                    let (ts, lvl, msg) = parse_log_line(&line, "info", &now_hms());
                    guard.push_log(ts, &lvl, msg);
                }
            }
        });
    }

    if let Some(err) = stderr {
        let tel = telemetry.clone();
        let ws_conn = ws_logs_connected.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut guard) = tel.lock() {
                    let clean = strip_ansi(&line);
                    guard.push_stderr(&clean);
                    if !ws_conn.load(Ordering::Relaxed) {
                        let (ts, lvl, msg) = parse_log_line(&clean, "warn", &now_hms());
                        guard.push_log(ts, &lvl, msg);
                    }
                }
            }
        });
    }

    // Wait up to 30s (35s TUN) for Clash API /version readiness
    let check_url = format!("{}/version", req.controller_base_url.trim_end_matches('/'));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_millis(600)))
        .http_status_as_error(false)
        .build()
        .into();

    let ready_timeout = if req.tun_enabled {
        Duration::from_secs(35)
    } else {
        Duration::from_secs(30)
    };
    let deadline = Instant::now() + ready_timeout;
    let mut ready = false;
    let mut helper_log_seq = 0_u64;
    while Instant::now() < deadline {
        if stop_flag.load(Ordering::Relaxed) {
            return Err("Start cancelled".to_string());
        }
        if use_helper {
            if let Some(st) = ingest_helper_logs(&telemetry, &mut helper_log_seq, true)
                && !st.is_running
            {
                let _ = stop_core();
                let fallback = st
                    .error
                    .filter(|e| !e.trim().is_empty())
                    .unwrap_or_else(|| "mihomo exited immediately".to_string());
                let err_msg = telemetry
                    .lock()
                    .map(|mut t| {
                        t.finalize_and_record_crash(&req.data_dir, st.exit_code, &fallback, false)
                    })
                    .unwrap_or(fallback);
                return Err(err_msg);
            }
        } else {
            let mut mgr = global_mgr()
                .lock()
                .map_err(|_| "mihomo lock poisoned".to_string())?;
            if let Some(ref mut ch) = mgr.child
                && let Ok(Some(status)) = ch.try_wait()
            {
                let tel_arc = mgr.telemetry.clone();
                drop(mgr);
                std::thread::sleep(Duration::from_millis(50));
                let _ = stop_core();
                let fallback = format!("mihomo exited immediately ({status})");
                let err_msg = tel_arc
                    .lock()
                    .map(|mut t| {
                        t.finalize_and_record_crash(&req.data_dir, status.code(), &fallback, false)
                    })
                    .unwrap_or(fallback);
                return Err(err_msg);
            }
        }

        let mut req_builder = agent.get(&check_url);
        if !req.controller_secret.is_empty() {
            req_builder = req_builder
                .header("Authorization", &format!("Bearer {}", req.controller_secret));
        }
        if let Ok(resp) = req_builder.call() {
            let code = resp.status().as_u16();
            if code < 400 || code == 401 {
                ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    if !ready {
        let fallback = format!(
            "mihomo Clash API did not become ready within {}s",
            ready_timeout.as_secs()
        );
        let _ = stop_core();
        let err_msg = telemetry
            .lock()
            .map(|mut t| t.finalize_and_record_crash(&req.data_dir, None, &fallback, false))
            .unwrap_or(fallback);
        return Err(err_msg);
    }

    // Monitor unexpected exits (child or helper-managed process)
    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let ws_conn = ws_logs_connected.clone();
        let crash_data_dir = req.data_dir.clone();
        std::thread::spawn(move || {
            let mut seq = helper_log_seq;
            while !sf.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(350));
                if use_helper {
                    let status_opt = ingest_helper_logs(&tel, &mut seq, !ws_conn.load(Ordering::Relaxed));
                    let still_mine = global_mgr()
                        .lock()
                        .map(|m| m.via_helper && m.pid == pid)
                        .unwrap_or(false);
                    if !still_mine {
                        break;
                    }
                    if let Some(ref st) = status_opt
                        && st.pid.is_some_and(|hp| hp != pid)
                    {
                        break;
                    }
                    if let Some(st) = status_opt
                        && !st.is_running
                        && !sf.load(Ordering::Relaxed)
                    {
                        if let Ok(mut mgr) = global_mgr().lock()
                            && mgr.via_helper
                            && mgr.pid == pid
                        {
                            mgr.pid = 0;
                            mgr.via_helper = false;
                            mgr.started_at = None;
                            rf.store(false, Ordering::SeqCst);
                        }
                        let fallback = st
                            .error
                            .filter(|e| !e.trim().is_empty())
                            .unwrap_or_else(|| "mihomo elevated helper exited unexpectedly".to_string());
                        if let Ok(mut guard) = tel.lock() {
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                st.exit_code,
                                &fallback,
                                true,
                            );
                        }
                        break;
                    }
                    continue;
                }

                let mut exited_status: Option<std::process::ExitStatus> = None;
                if let Ok(mut mgr) = global_mgr().try_lock() {
                    if mgr.pid != pid {
                        break;
                    }
                    if let Some(ref mut ch) = mgr.child {
                        match ch.try_wait() {
                            Ok(Some(status)) => {
                                mgr.child = None;
                                mgr.pid = 0;
                                mgr.started_at = None;
                                rf.store(false, Ordering::SeqCst);
                                if !sf.load(Ordering::Relaxed) {
                                    exited_status = Some(status);
                                }
                            }
                            Ok(None) => {}
                            Err(_) => break,
                        }
                    } else {
                        break;
                    }
                }
                if let Some(status) = exited_status {
                    std::thread::sleep(Duration::from_millis(50));
                    let fallback = format!("mihomo exited unexpectedly ({status})");
                    if let Ok(mut guard) = tel.lock() {
                        guard.finalize_and_record_crash(
                            &crash_data_dir,
                            status.code(),
                            &fallback,
                            true,
                        );
                    }
                    break;
                }
            }
        });
    }

    spawn_mihomo_collectors(
        req.controller_ws_base_url,
        req.controller_secret,
        req.log_level,
        stop_flag,
        running_flag,
        connections_active,
        ui_active,
        ui_cond,
        telemetry,
        ws_logs_connected,
    );
    Ok(())
}

fn probe_clash_version(base_url: &str, secret: &str, timeout_ms: u64) -> Result<(), String> {
    let check_url = format!("{}/version", base_url.trim_end_matches('/'));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_connect(Some(Duration::from_millis(timeout_ms)))
        .timeout_global(Some(Duration::from_millis(timeout_ms)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req_builder = agent.get(&check_url);
    if !secret.is_empty() {
        req_builder = req_builder.header("Authorization", &format!("Bearer {secret}"));
    }
    let resp = req_builder
        .call()
        .map_err(|e| format!("Clash API probe failed ({check_url}): {e}"))?;
    let code = resp.status().as_u16();
    if code >= 200 && code < 300 {
        Ok(())
    } else {
        Err(format!("Clash API probe returned HTTP {code}"))
    }
}

pub fn attach_core(req: AttachMihomoRequest) -> Result<(), String> {
    let base = req.controller_base_url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err("Empty controller base URL".to_string());
    }
    probe_clash_version(&base, &req.controller_secret, 450)?;

    let helper_status = helper::poll_status(0)
        .ok()
        .filter(|st| st.is_running);
    let via_helper = helper_status.is_some();
    let pid = helper_status.as_ref().and_then(|st| st.pid).unwrap_or(0);

    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let ws_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, ui_active, ui_cond) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        mgr.child = None;
        mgr.job = None;
        mgr.via_helper = via_helper;
        mgr.attached = true;
        mgr.pid = pid;
        mgr.started_at = Some(Instant::now());
        mgr.controller_base_url = base.clone();
        mgr.controller_secret = req.controller_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.ui_active.clone(),
            mgr.ui_cond.clone(),
        )
    };

    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let secret = req.controller_secret.clone();
        let ws_conn = ws_logs_connected.clone();
        let crash_data_dir = req.data_dir.clone();
        std::thread::spawn(move || {
            let mut helper_seq = 0_u64;
            let mut consecutive_failures = 0_u8;
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(2));
                if sf.load(Ordering::Relaxed) || !rf.load(Ordering::Relaxed) {
                    break;
                }
                if via_helper
                    && let Some(st) = ingest_helper_logs(&tel, &mut helper_seq, !ws_conn.load(Ordering::Relaxed))
                    && !st.is_running
                {
                    if let Ok(mut mgr) = global_mgr().lock()
                        && mgr.attached
                    {
                        mgr.pid = 0;
                        mgr.via_helper = false;
                        mgr.attached = false;
                        mgr.started_at = None;
                        rf.store(false, Ordering::SeqCst);
                    }
                    let fallback = st
                        .error
                        .filter(|e| !e.trim().is_empty())
                        .unwrap_or_else(|| "Attached mihomo helper exited unexpectedly".to_string());
                    if let Ok(mut guard) = tel.lock() {
                        guard.finalize_and_record_crash(&crash_data_dir, st.exit_code, &fallback, true);
                    }
                    break;
                }
                if probe_clash_version(&base, &secret, 1000).is_ok() {
                    consecutive_failures = 0;
                } else {
                    consecutive_failures += 1;
                    if consecutive_failures >= 2 {
                        if let Ok(mut mgr) = global_mgr().lock()
                            && mgr.attached
                        {
                            mgr.pid = 0;
                            mgr.via_helper = false;
                            mgr.attached = false;
                            mgr.started_at = None;
                            rf.store(false, Ordering::SeqCst);
                        }
                        if let Ok(mut guard) = tel.lock() {
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                None,
                                "Attached mihomo kernel disconnected unexpectedly",
                                true,
                            );
                        }
                        break;
                    }
                }
            }
        });
    }

    spawn_mihomo_collectors(
        req.controller_ws_base_url,
        req.controller_secret,
        req.log_level,
        stop_flag,
        running_flag,
        connections_active,
        ui_active,
        ui_cond,
        telemetry,
        ws_logs_connected,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn spawn_mihomo_collectors(
    controller_ws_base_url: String,
    controller_secret: String,
    log_level: String,
    stop_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    ui_active: Arc<AtomicBool>,
    ui_cond: Arc<(Mutex<()>, Condvar)>,
    telemetry: Arc<Mutex<TelemetryState>>,
    ws_logs_connected: Arc<AtomicBool>,
) {
    // Telemetry WebSocket collectors (suspended while hidden in tray)
    let ws_base = controller_ws_base_url.trim_end_matches('/');
    {
        let tel = telemetry.clone();
        spawn_ws_collector(
            build_ws_url(ws_base, &controller_secret, "/traffic"),
            stop_flag.clone(),
            running_flag.clone(),
            ui_active.clone(),
            ui_cond.clone(),
            move |txt| {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt)
                    && let Ok(mut guard) = tel.lock()
                {
                    if let Some(up) = v.get("up").and_then(|x| x.as_f64()) {
                        guard.upload_speed = up;
                    }
                    if let Some(down) = v.get("down").and_then(|x| x.as_f64()) {
                        guard.download_speed = down;
                    }
                }
            },
        );
    }
    {
        let tel = telemetry.clone();
        spawn_ws_collector(
            build_ws_url(ws_base, &controller_secret, "/memory"),
            stop_flag.clone(),
            running_flag.clone(),
            ui_active.clone(),
            ui_cond.clone(),
            move |txt| {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt)
                    && let Ok(mut guard) = tel.lock()
                    && let Some(inuse) = v.get("inuse").and_then(|x| x.as_f64())
                {
                    guard.memory_bytes = inuse;
                }
            },
        );
    }
    // P1-1: `/connections` WS collector reads traffic totals continuously on Clash API OR only connects while active
    // To preserve uploadTotal/downloadTotal even off-tab without UI churn, we only store heavy `connections_json` when active;
    // when inactive we still open a lightweight connection or skip heavy string allocation when connections_active is false.
    {
        let tel = telemetry.clone();
        let ws_url = build_ws_url(ws_base, &controller_secret, "/connections");
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let active_flag = connections_active;
        std::thread::spawn(move || {
            let mut backoff_ms = 80u64;
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !active_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                match tungstenite::connect(&ws_url) {
                    Ok((mut socket, _)) => {
                        backoff_ms = 120;
                        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
                            let _ = tcp.set_read_timeout(Some(Duration::from_millis(450)));
                        }
                        while !sf.load(Ordering::Relaxed)
                            && rf.load(Ordering::Relaxed)
                            && active_flag.load(Ordering::Relaxed)
                        {
                            match socket.read() {
                                Ok(tungstenite::Message::Text(txt)) => {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt.as_str())
                                        && let Ok(mut guard) = tel.lock()
                                    {
                                        if let Some(up_tot) = v.get("uploadTotal").and_then(|x| x.as_f64()) {
                                            guard.upload_total = up_tot;
                                        }
                                        if let Some(dn_tot) = v.get("downloadTotal").and_then(|x| x.as_f64()) {
                                            guard.download_total = dn_tot;
                                        }
                                        guard.connections_json = Some(txt.to_string());
                                    }
                                }
                                Ok(tungstenite::Message::Close(_)) => break,
                                Ok(_) => {}
                                Err(tungstenite::Error::Io(ref e))
                                    if matches!(
                                        e.kind(),
                                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                    ) =>
                                {
                                    continue;
                                }
                                Err(_) => break,
                            }
                        }
                        let _ = socket.close(None);
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                        backoff_ms = (backoff_ms * 2).min(1500);
                    }
                }
            }
        });
    }
    {
        let tel = telemetry;
        let mihomo_lvl = match log_level.to_ascii_lowercase().as_str() {
            "trace" | "debug" => "debug",
            "warn" | "warning" => "warning",
            "error" | "fatal" | "panic" => "error",
            _ => "info",
        };
        let path = format!("/logs?level={mihomo_lvl}");
        let ws_url = build_ws_url(ws_base, &controller_secret, &path);
        let sf = stop_flag;
        let rf = running_flag;
        let ws_conn = ws_logs_connected;
        std::thread::spawn(move || {
            let mut backoff_ms = 80u64;
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                match tungstenite::connect(&ws_url) {
                    Ok((mut socket, _)) => {
                        ws_conn.store(true, Ordering::SeqCst);
                        backoff_ms = 120;
                        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
                            let _ = tcp.set_read_timeout(Some(Duration::from_millis(450)));
                        }
                        while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                            match socket.read() {
                                Ok(tungstenite::Message::Text(txt)) => {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt.as_str())
                                        && let Ok(mut guard) = tel.lock()
                                    {
                                        let lvl = v.get("type").and_then(|x| x.as_str()).unwrap_or("info");
                                        let payload = v.get("payload").and_then(|x| x.as_str()).unwrap_or("");
                                        if !payload.is_empty() {
                                            let clean = strip_ansi(payload);
                                            let (_, norm_lvl, msg) = parse_log_line(&clean, lvl, &now_hms());
                                            guard.push_log(now_hms(), &norm_lvl, msg);
                                        }
                                    }
                                }
                                Ok(tungstenite::Message::Close(_)) => break,
                                Ok(_) => {}
                                Err(tungstenite::Error::Io(ref e))
                                    if matches!(
                                        e.kind(),
                                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                    ) =>
                                {
                                    continue;
                                }
                                Err(_) => break,
                            }
                        }
                        ws_conn.store(false, Ordering::SeqCst);
                        let _ = socket.close(None);
                    }
                    Err(_) => {
                        ws_conn.store(false, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                        backoff_ms = (backoff_ms * 2).min(1500);
                    }
                }
            }
        });
    }
}

pub fn poll_core_state(after_log_id: u32) -> Result<CoreStatePoll, String> {
    let (running, running_elevated, pid, uptime_secs, telemetry_arc) = {
        let mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        let running = mgr.running.load(Ordering::Relaxed);
        let running_elevated = running && (is_elevated() || mgr.via_helper);
        let uptime_secs = mgr
            .started_at
            .map(|t| t.elapsed().as_secs() as u32)
            .unwrap_or(0);
        (running, running_elevated, mgr.pid, uptime_secs, mgr.telemetry.clone())
    };

    let mut guard = telemetry_arc
        .lock()
        .map_err(|_| "Telemetry lock poisoned".to_string())?;
    let new_logs = drain_logs_after(&mut guard.logs, after_log_id);
    let unexpected_exit = guard.unexpected_exit.take();

    Ok(CoreStatePoll {
        running,
        running_elevated,
        pid,
        uptime_secs,
        unexpected_exit,
        upload_speed: guard.upload_speed,
        download_speed: guard.download_speed,
        upload_total: guard.upload_total,
        download_total: guard.download_total,
        memory_bytes: guard.memory_bytes,
        goroutines: 0,
        connections_json: guard.connections_json.clone(),
        new_logs,
    })
}

pub fn clash_api_request(
    method: &str,
    path: &str,
    body_json: Option<String>,
) -> Result<String, String> {
    let (base_url, secret, is_running) = {
        let mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        (
            mgr.controller_base_url.clone(),
            mgr.controller_secret.clone(),
            mgr.running.load(Ordering::Relaxed),
        )
    };

    if !is_running || base_url.is_empty() {
        return Err("mihomo core is not running".to_string());
    }

    let url = format!("{}{}", base_url.trim_end_matches('/'), path);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();

    let method_upper = method.trim().to_ascii_uppercase();
    let mut resp = match method_upper.as_str() {
        "GET" => {
            let mut req = agent.get(&url);
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            req.call()
        }
        "PUT" => {
            let mut req = agent.put(&url).header("Content-Type", "application/json");
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            req.send(body_json.unwrap_or_default())
        }
        "PATCH" => {
            let mut req = agent.patch(&url).header("Content-Type", "application/json");
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            req.send(body_json.unwrap_or_default())
        }
        "POST" => {
            let mut req = agent.post(&url).header("Content-Type", "application/json");
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            req.send(body_json.unwrap_or_default())
        }
        "DELETE" => {
            let mut req = agent.delete(&url);
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            req.call()
        }
        _ => return Err(format!("Unsupported HTTP method: {method}")),
    }
    .map_err(|e| format!("Clash API request error: {e}"))?;

    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    if status >= 400 {
        return Err(format!("HTTP {status}: {text}"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_ui_active_toggles_and_drains_logs_cleanly() {
        set_ui_active(false);
        assert!(!global_mgr().lock().unwrap().ui_active.load(Ordering::SeqCst));
        set_ui_active(true);
        assert!(global_mgr().lock().unwrap().ui_active.load(Ordering::SeqCst));

        if let Ok(mgr) = global_mgr().lock()
            && let Ok(mut t) = mgr.telemetry.lock()
        {
            t.connections_json = Some("{\"connections\":[]}".into());
        }
        set_connections_active(false);
        assert!(global_mgr().lock().unwrap().telemetry.lock().unwrap().connections_json.is_none());

        let mut tel = TelemetryState::default();
        tel.push_log("12:00:01".into(), "info", "alpha".into());
        tel.push_log("12:00:02".into(), "info", "beta".into());
        let popped = drain_logs_after(&mut tel.logs, 1);
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].message, "beta");
        assert!(tel.logs.is_empty());
    }
}
