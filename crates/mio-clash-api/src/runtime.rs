use crate::kernel::ClashKernelKind;
use mio_os::crash::{KernelCrashCapture, is_crash_start_line};
use mio_os::helper;
#[cfg(not(target_os = "android"))]
use mio_os::helper::HelperStartRequest;
use mio_os::privilege::is_elevated;
use mio_os::process::{CoreLogBuffer, CoreStatePoll, JobHandle, now_hms, strip_ansi};
#[cfg(not(target_os = "android"))]
use mio_os::process::{attach_kill_on_close_job, cmd_no_window};
use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(not(target_os = "android"))]
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Child;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

static CLASH_API_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .build()
        .new_agent()
});

const MAX_LOG_ENTRIES: usize = 900;
const MAX_CLOSED_CONNECTIONS: usize = 200;

fn percent_encode_query_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn ws_log_level_for_kernel(kernel_id: &str, raw_level: &str) -> &'static str {
    let mapped = match raw_level.trim().to_ascii_lowercase().as_str() {
        "trace" | "debug" => "debug",
        "warn" | "warning" => "warning",
        "error" | "fatal" | "panic" => "error",
        _ => "info",
    };
    if kernel_id.eq_ignore_ascii_case("meow") && mapped == "debug" {
        // meow-rs logs WebSocket /logs writes at debug level, creating a feedback loop if subscribed at debug.
        "info"
    } else {
        mapped
    }
}

#[derive(Default)]
struct ClashConnectionTracker {
    active_by_id: HashMap<String, serde_json::Value>,
    closed_ring: VecDeque<serde_json::Value>,
}

impl ClashConnectionTracker {
    fn reset(&mut self) {
        self.active_by_id.clear();
        self.active_by_id.shrink_to_fit();
        self.closed_ring.clear();
        self.closed_ring.shrink_to_fit();
    }

    fn normalize_connection(mut conn: serde_json::Value) -> Option<(String, serde_json::Value)> {
        let obj = conn.as_object_mut()?;
        let id = obj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if id.is_empty() {
            return None;
        }
        obj.insert("active".to_string(), serde_json::Value::Bool(true));

        if let Some(chains) = obj.get_mut("chains").and_then(|v| v.as_array_mut()) {
            chains.reverse();
        }

        if let Some(meta) = obj.get_mut("metadata").and_then(|v| v.as_object_mut()) {
            let host_empty = meta
                .get("host")
                .and_then(|v| v.as_str())
                .is_none_or(|s| s.is_empty());
            if host_empty
                && let Some(sniff) = meta.get("sniffHost").and_then(|v| v.as_str())
                && !sniff.is_empty()
            {
                meta.insert("host".to_string(), serde_json::Value::String(sniff.to_string()));
            }

            let proc_path_empty = meta
                .get("processPath")
                .and_then(|v| v.as_str())
                .is_none_or(|s| s.is_empty());
            if proc_path_empty
                && let Some(proc_name) = meta.get("process").and_then(|v| v.as_str())
                && !proc_name.is_empty()
            {
                meta.insert(
                    "processPath".to_string(),
                    serde_json::Value::String(proc_name.to_string()),
                );
            }

            let proto_empty = meta
                .get("protocol")
                .and_then(|v| v.as_str())
                .is_none_or(|s| s.is_empty());
            if proto_empty {
                let fallback = meta
                    .get("type")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        meta.get("dnsMode")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                    })
                    .map(str::to_string);
                if let Some(proto) = fallback {
                    meta.insert("protocol".to_string(), serde_json::Value::String(proto));
                }
            }
        }
        Some((id, conn))
    }

    fn ingest_frame(&mut self, root: &serde_json::Value) -> String {
        let arr = root
            .get("connections")
            .and_then(|v| v.as_array())
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        let mut next_active_ids = HashSet::with_capacity(arr.len());
        let mut active_list = Vec::with_capacity(arr.len());

        for item in arr {
            if let Some((id, norm)) = Self::normalize_connection(item.clone()) {
                next_active_ids.insert(id.clone());
                self.active_by_id.insert(id, norm.clone());
                active_list.push(norm);
            }
        }

        let disappeared: Vec<String> = self
            .active_by_id
            .keys()
            .filter(|id| !next_active_ids.contains(*id))
            .cloned()
            .collect();

        if !disappeared.is_empty() {
            let closed_at = now_hms();
            for id in disappeared {
                if let Some(mut closed) = self.active_by_id.remove(&id)
                    && let Some(obj) = closed.as_object_mut()
                {
                    obj.insert("active".to_string(), serde_json::Value::Bool(false));
                    obj.insert(
                        "closedAt".to_string(),
                        serde_json::Value::String(closed_at.clone()),
                    );
                    if self.closed_ring.len() >= MAX_CLOSED_CONNECTIONS {
                        self.closed_ring.pop_back();
                    }
                    self.closed_ring.push_front(closed);
                }
            }
        }

        active_list.extend(self.closed_ring.iter().cloned());
        serde_json::json!({ "connections": active_list }).to_string()
    }
}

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
    logs: CoreLogBuffer,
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
            logs: CoreLogBuffer::with_capacity(MAX_LOG_ENTRIES),
            unexpected_exit: None,
            crash_capture: KernelCrashCapture::default(),
        }
    }
}

impl TelemetryState {
    fn push_log(&mut self, timestamp: String, level: &str, message: String) {
        self.logs.push_parsed(timestamp, level, message);
    }

    fn push_raw_log(&mut self, raw: String, fallback_level: &'static str) {
        self.logs.push_raw(raw, fallback_level);
    }

    fn push_stderr(&mut self, line: &str) {
        self.crash_capture.record_stderr(line);
    }

    fn finalize_and_record_crash(
        &mut self,
        data_dir: &str,
        kernel_name: &str,
        exit_code: Option<i32>,
        fallback_msg: &str,
        record_unexpected_exit: bool,
    ) -> String {
        let msg = self.crash_capture.finalize_crash_report(
            data_dir,
            kernel_name,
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

pub fn build_start_args(kind: ClashKernelKind, data_dir: &Path, runtime_cfg: &Path) -> Vec<String> {
    let dir = data_dir.to_string_lossy().into_owned();
    let cfg = runtime_cfg.to_string_lossy().into_owned();
    match kind {
        ClashKernelKind::Concord => vec!["run".into(), "-d".into(), dir, "-f".into(), cfg],
        ClashKernelKind::Mihomo | ClashKernelKind::ClashRs | ClashKernelKind::Meow => {
            vec!["-d".into(), dir, "-f".into(), cfg]
        }
    }
}

struct MihomoManager {
    child: Option<Child>,
    job: Option<JobHandle>,
    via_helper: bool,
    attached: bool,
    pid: u32,
    kernel_name: String,
    started_at: Option<Instant>,
    controller_base_url: String,
    controller_secret: String,
    stop_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    connections_cond: Arc<(Mutex<()>, Condvar)>,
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
            kernel_name: "concord".to_string(),
            started_at: None,
            controller_base_url: String::new(),
            controller_secret: String::new(),
            stop_flag: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            connections_active: Arc::new(AtomicBool::new(false)),
            connections_cond: Arc::new((Mutex::new(()), Condvar::new())),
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
        let encoded = percent_encode_query_value(secret);
        format!("{ws_base}{path}{sep}token={encoded}")
    }
}

fn connect_clash_ws(
    ws_url: &str,
    secret: &str,
) -> Result<
    (
        tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
        tungstenite::handshake::client::Response,
    ),
    tungstenite::Error,
> {
    use tungstenite::client::IntoClientRequest;
    use tungstenite::http::header::{AUTHORIZATION, HeaderValue};

    let mut req = ws_url.into_client_request()?;
    if !secret.is_empty()
        && let Ok(val) = HeaderValue::from_str(&format!("Bearer {secret}"))
    {
        req.headers_mut().insert(AUTHORIZATION, val);
    }
    tungstenite::connect(req)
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
    secret: String,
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
            match connect_clash_ws(&ws_url, &secret) {
                Ok((mut socket, _)) => {
                    let connected_at = Instant::now();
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
                    if !stop_flag.load(Ordering::Relaxed)
                        && running_flag.load(Ordering::Relaxed)
                        && ui_active.load(Ordering::Relaxed)
                    {
                        backoff_ms = if connected_at.elapsed() >= Duration::from_secs(2) {
                            120
                        } else {
                            (backoff_ms * 2).min(1500)
                        };
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                    }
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
    let (conn_active, conn_cond, telemetry) = {
        let Ok(mgr) = global_mgr().lock() else {
            return;
        };
        (
            mgr.connections_active.clone(),
            mgr.connections_cond.clone(),
            mgr.telemetry.clone(),
        )
    };
    if let Ok(_guard) = conn_cond.0.lock() {
        conn_active.store(active, Ordering::SeqCst);
        conn_cond.1.notify_all();
    }
    if !active && let Ok(mut t) = telemetry.lock() {
        t.connections_json = None;
    }
}

/// Suspend `/traffic`, `/memory`, and `/logs` WebSocket streaming when window is hidden in tray.
pub fn set_ui_active(active: bool) {
    let (ui_active, ui_cond, telemetry) = {
        let Ok(mgr) = global_mgr().lock() else {
            return;
        };
        (
            mgr.ui_active.clone(),
            mgr.ui_cond.clone(),
            mgr.telemetry.clone(),
        )
    };
    if let Ok(_guard) = ui_cond.0.lock() {
        ui_active.store(active, Ordering::SeqCst);
        ui_cond.1.notify_all();
    }
    if !active && let Ok(mut t) = telemetry.lock() {
        t.connections_json = None;
    }
}

pub fn stop_core() -> Result<bool, String> {
    let (mut child_opt, via_helper, was_attached, running_flag, stop_flag, conn_cond, ui_cond) = {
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
            mgr.connections_cond.clone(),
            mgr.ui_cond.clone(),
        )
    };

    running_flag.store(false, Ordering::SeqCst);
    stop_flag.store(true, Ordering::SeqCst);
    if let Ok(_guard) = conn_cond.0.lock() {
        conn_cond.1.notify_all();
    }
    if let Ok(_guard) = ui_cond.0.lock() {
        ui_cond.1.notify_all();
    }

    #[cfg(target_os = "android")]
    let mut stopped = {
        let _ = (via_helper, was_attached);
        let _ = mio_os::android_vpn::request_vpn_stop();
        true
    };
    #[cfg(not(target_os = "android"))]
    let mut stopped = (via_helper || was_attached) && helper::stop_kernel(true).unwrap_or(false);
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
                guard.push_raw_log(line.message.clone(), default_lvl);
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

#[cfg(target_os = "android")]
fn start_core_android(req: StartMihomoRequest) -> Result<(), String> {
    let _ = stop_core();

    let prepared_yaml = crate::android_core::normalize_android_runtime_yaml(&req.runtime_yaml)?;
    let data_dir = Path::new(&req.data_dir);
    let runtime_dir = mio_os::storage::local_runtime_dir(data_dir);
    let _ = std::fs::create_dir_all(&runtime_dir);
    let _ = std::fs::write(runtime_dir.join("runtime-config.yaml"), &prepared_yaml);

    let _start_code = mio_os::android_vpn::request_vpn_start(&prepared_yaml)?;

    let wait_deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match mio_os::android_vpn::vpn_status() {
            Ok(st) if st == "running" => break,
            Ok(st) if st.starts_with("error:") => {
                return Err(st.trim_start_matches("error:").trim().to_string());
            }
            Ok(st) if st == "stopped" => {
                return Err("Android VPN was cancelled or stopped".to_string());
            }
            Ok(_) | Err(_) => {
                if Instant::now() >= wait_deadline {
                    let _ = mio_os::android_vpn::request_vpn_stop();
                    return Err("Timed out waiting for Android VPN startup".to_string());
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }

    let check_url = format!("{}/version", req.controller_base_url.trim_end_matches('/'));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_millis(600)))
        .http_status_as_error(false)
        .build()
        .into();

    let api_deadline = Instant::now() + Duration::from_secs(10);
    let mut ready = false;
    while Instant::now() < api_deadline {
        let mut builder = agent.get(&check_url);
        if !req.controller_secret.is_empty() {
            builder = builder.header("Authorization", &format!("Bearer {}", req.controller_secret));
        }
        if let Ok(resp) = builder.call() {
            let code = resp.status().as_u16();
            if code < 400 || code == 401 {
                ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    if !ready {
        let _ = stop_core();
        return Err("Embedded Concord Clash API did not become ready within 10s".to_string());
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let ws_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, connections_cond, ui_active, ui_cond) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        mgr.child = None;
        mgr.job = None;
        mgr.via_helper = false;
        mgr.attached = false;
        mgr.pid = std::process::id();
        mgr.kernel_name = "concord".to_string();
        mgr.started_at = Some(Instant::now());
        mgr.controller_base_url = req.controller_base_url.clone();
        mgr.controller_secret = req.controller_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_cond.clone(),
            mgr.ui_active.clone(),
            mgr.ui_cond.clone(),
        )
    };

    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let crash_data_dir = req.data_dir.clone();
        std::thread::spawn(move || {
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                if sf.load(Ordering::Relaxed) || !rf.load(Ordering::Relaxed) {
                    break;
                }
                match mio_os::android_vpn::vpn_status() {
                    Ok(st) if st == "running" || st == "starting" => {}
                    Ok(st) => {
                        if let Ok(mut mgr) = global_mgr().lock() {
                            mgr.pid = 0;
                            mgr.started_at = None;
                            rf.store(false, Ordering::SeqCst);
                        }
                        if st.starts_with("error:")
                            && let Ok(mut guard) = tel.lock()
                        {
                            let msg = st.trim_start_matches("error:").trim().to_string();
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                "concord",
                                None,
                                &msg,
                                true,
                            );
                        }
                        break;
                    }
                    Err(_) => {}
                }
            }
        });
    }

    spawn_mihomo_collectors(
        req.controller_ws_base_url,
        req.controller_secret,
        req.log_level,
        "concord".to_string(),
        stop_flag,
        running_flag,
        connections_active,
        connections_cond,
        ui_active,
        ui_cond,
        telemetry,
        ws_logs_connected,
    );
    Ok(())
}

pub fn start_core(req: StartMihomoRequest) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return start_core_android(req);
    }

    #[cfg(not(target_os = "android"))]
    {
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
    let kind = ClashKernelKind::from_binary_path(bin_path);
    let kernel_id = kind.id();
    let kernel_label = kind.display_name();
    if !bin_path.is_file() {
        return Err(format!("{kernel_label} binary not found: {}", req.bin_path));
    }

    let _ = stop_core();

    let data_dir = Path::new(&req.data_dir);
    let runtime_dir = mio_os::storage::local_runtime_dir(data_dir);
    std::fs::create_dir_all(&runtime_dir).map_err(|e| format!("Failed creating runtime dir: {e}"))?;
    let runtime_cfg = runtime_dir.join("runtime-config.yaml");
    std::fs::write(&runtime_cfg, &req.runtime_yaml)
        .map_err(|e| format!("Failed writing runtime-config.yaml: {e}"))?;

    let (child_opt, job_handle, pid, stdout, stderr) = if use_helper {
        let result_file_path = if cfg!(target_os = "windows") {
            mio_os::storage::local_cache_dir(data_dir)
                .join("windows-elevated-helper-start-result.json")
                .to_string_lossy()
                .into_owned()
        } else {
            String::new()
        };
        let resp = helper::start_kernel(
            "miocat",
            &req.data_dir,
            &HelperStartRequest {
                kernel_kind: kernel_id.to_string(),
                binary_path: bin_path.to_string_lossy().into_owned(),
                config_path: runtime_cfg.to_string_lossy().into_owned(),
                working_directory: runtime_dir.to_string_lossy().into_owned(),
                result_file_path,
            },
        )?;
        (None, None, resp.pid.unwrap_or(0), None, None)
    } else {
        let args = build_start_args(kind, &runtime_dir, &runtime_cfg);
        let mut cmd = cmd_no_window(bin_path);
        cmd.args(&args)
            .current_dir(&runtime_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning {kernel_label}: {e}"))?;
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

    let (connections_active, connections_cond, ui_active, ui_cond) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        mgr.child = child_opt;
        mgr.job = job_handle;
        mgr.via_helper = use_helper;
        mgr.attached = false;
        mgr.pid = pid;
        mgr.kernel_name = kernel_id.to_string();
        mgr.started_at = Some(Instant::now());
        mgr.controller_base_url = req.controller_base_url.clone();
        mgr.controller_secret = req.controller_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_cond.clone(),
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
                    guard.push_raw_log(line, "info");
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
                        guard.push_raw_log(line, "warn");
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
                    .unwrap_or_else(|| format!("{kernel_label} exited immediately"));
                let err_msg = telemetry
                    .lock()
                    .map(|mut t| {
                        t.finalize_and_record_crash(
                            &req.data_dir,
                            kernel_id,
                            st.exit_code,
                            &fallback,
                            false,
                        )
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
                let fallback = format!("{kernel_label} exited immediately ({status})");
                let err_msg = tel_arc
                    .lock()
                    .map(|mut t| {
                        t.finalize_and_record_crash(
                            &req.data_dir,
                            kernel_id,
                            status.code(),
                            &fallback,
                            false,
                        )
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
        std::thread::sleep(Duration::from_millis(40));
    }

    if !ready {
        let fallback = format!(
            "{kernel_label} Clash API did not become ready within {}s",
            ready_timeout.as_secs()
        );
        let _ = stop_core();
        let err_msg = telemetry
            .lock()
            .map(|mut t| {
                t.finalize_and_record_crash(&req.data_dir, kernel_id, None, &fallback, false)
            })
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
                            .unwrap_or_else(|| format!("{kernel_label} elevated helper exited unexpectedly"));
                        if let Ok(mut guard) = tel.lock() {
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                kernel_id,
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
                    let fallback = format!("{kernel_label} exited unexpectedly ({status})");
                    if let Ok(mut guard) = tel.lock() {
                        guard.finalize_and_record_crash(
                            &crash_data_dir,
                            kernel_id,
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
        kernel_id.to_string(),
        stop_flag,
        running_flag,
        connections_active,
        connections_cond,
        ui_active,
        ui_cond,
        telemetry,
        ws_logs_connected,
    );
    Ok(())
    }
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

    let (connections_active, connections_cond, ui_active, ui_cond, kernel_id) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "mihomo lock poisoned".to_string())?;
        mgr.child = None;
        mgr.job = None;
        mgr.via_helper = via_helper;
        mgr.attached = true;
        mgr.pid = pid;
        #[cfg(target_os = "android")]
        {
            mgr.kernel_name = "concord".to_string();
        }
        mgr.started_at = Some(Instant::now());
        mgr.controller_base_url = base.clone();
        mgr.controller_secret = req.controller_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_cond.clone(),
            mgr.ui_active.clone(),
            mgr.ui_cond.clone(),
            mgr.kernel_name.clone(),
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
                #[cfg(target_os = "android")]
                match mio_os::android_vpn::vpn_status() {
                    Ok(st) if st == "running" || st == "starting" => {}
                    Ok(st) => {
                        if let Ok(mut mgr) = global_mgr().lock()
                            && mgr.attached
                        {
                            mgr.pid = 0;
                            mgr.attached = false;
                            mgr.started_at = None;
                            rf.store(false, Ordering::SeqCst);
                        }
                        if st.starts_with("error:")
                            && let Ok(mut guard) = tel.lock()
                        {
                            let msg = st.trim_start_matches("error:").trim().to_string();
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                "concord",
                                None,
                                &msg,
                                true,
                            );
                        }
                        break;
                    }
                    Err(_) => {}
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
                        let kname = global_mgr()
                            .lock()
                            .map(|m| m.kernel_name.clone())
                            .unwrap_or_else(|_| "clash".to_string());
                        guard.finalize_and_record_crash(
                            &crash_data_dir,
                            &kname,
                            st.exit_code,
                            &fallback,
                            true,
                        );
                    }
                    break;
                }
                if probe_clash_version(&base, &secret, 1000).is_ok() {
                    consecutive_failures = 0;
                } else {
                    consecutive_failures += 1;
                    if consecutive_failures >= 2 {
                        let kname = if let Ok(mut mgr) = global_mgr().lock()
                            && mgr.attached
                        {
                            mgr.pid = 0;
                            mgr.via_helper = false;
                            mgr.attached = false;
                            mgr.started_at = None;
                            rf.store(false, Ordering::SeqCst);
                            mgr.kernel_name.clone()
                        } else {
                            "clash".to_string()
                        };
                        if let Ok(mut guard) = tel.lock() {
                            guard.finalize_and_record_crash(
                                &crash_data_dir,
                                &kname,
                                None,
                                "Attached Clash kernel disconnected unexpectedly",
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
        kernel_id,
        stop_flag,
        running_flag,
        connections_active,
        connections_cond,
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
    kernel_id: String,
    stop_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    connections_cond: Arc<(Mutex<()>, Condvar)>,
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
            controller_secret.clone(),
            stop_flag.clone(),
            running_flag.clone(),
            ui_active.clone(),
            ui_cond.clone(),
            move |txt| {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt)
                    && let Ok(mut guard) = tel.lock()
                {
                    let up = v.get("up").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let down = v.get("down").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    if v.get("up").is_some() {
                        guard.upload_speed = up.max(0.0);
                    }
                    if v.get("down").is_some() {
                        guard.download_speed = down.max(0.0);
                    }
                    if let (Some(up_tot), Some(dn_tot)) = (
                        v.get("upTotal").and_then(|x| x.as_f64()),
                        v.get("downTotal").and_then(|x| x.as_f64()),
                    ) {
                        guard.upload_total = up_tot.max(0.0);
                        guard.download_total = dn_tot.max(0.0);
                    } else {
                        guard.upload_total += up.max(0.0);
                        guard.download_total += down.max(0.0);
                    }
                }
            },
        );
    }
    {
        let tel = telemetry.clone();
        spawn_ws_collector(
            build_ws_url(ws_base, &controller_secret, "/memory"),
            controller_secret.clone(),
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
    {
        let tel = telemetry.clone();
        let ws_url = build_ws_url(ws_base, &controller_secret, "/connections");
        let secret = controller_secret.clone();
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let active_flag = connections_active;
        let conn_cond = connections_cond;
        std::thread::spawn(move || {
            let mut backoff_ms = 80u64;
            let mut tracker = ClashConnectionTracker::default();
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !active_flag.load(Ordering::Relaxed) {
                    tracker.reset();
                    let (lock, cvar) = &*conn_cond;
                    if let Ok(guard) = lock.lock() {
                        drop(cvar.wait_while(guard, |_| {
                            !active_flag.load(Ordering::Relaxed)
                                && !sf.load(Ordering::Relaxed)
                                && rf.load(Ordering::Relaxed)
                        }));
                    }
                    continue;
                }
                match connect_clash_ws(&ws_url, &secret) {
                    Ok((mut socket, _)) => {
                        let connected_at = Instant::now();
                        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
                            let _ = tcp.set_read_timeout(Some(Duration::from_millis(450)));
                        }
                        while !sf.load(Ordering::Relaxed)
                            && rf.load(Ordering::Relaxed)
                            && active_flag.load(Ordering::Relaxed)
                        {
                            match socket.read() {
                                Ok(tungstenite::Message::Text(txt)) => {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt.as_str()) {
                                        let normalized_json = tracker.ingest_frame(&v);
                                        if let Ok(mut guard) = tel.lock() {
                                            if let Some(up_tot) =
                                                v.get("uploadTotal").and_then(|x| x.as_f64())
                                                && up_tot > 0.0
                                            {
                                                guard.upload_total = up_tot;
                                            }
                                            if let Some(dn_tot) =
                                                v.get("downloadTotal").and_then(|x| x.as_f64())
                                                && dn_tot > 0.0
                                            {
                                                guard.download_total = dn_tot;
                                            }
                                            guard.connections_json = Some(normalized_json);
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
                        let _ = socket.close(None);
                        if !sf.load(Ordering::Relaxed)
                            && rf.load(Ordering::Relaxed)
                            && active_flag.load(Ordering::Relaxed)
                        {
                            backoff_ms = if connected_at.elapsed() >= Duration::from_secs(2) {
                                120
                            } else {
                                (backoff_ms * 2).min(1500)
                            };
                            std::thread::sleep(Duration::from_millis(backoff_ms));
                        }
                    }
                    Err(_) => {
                        if active_flag.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(backoff_ms));
                            backoff_ms = (backoff_ms * 2).min(1500);
                        }
                    }
                }
            }
        });
    }
    {
        let tel = telemetry;
        let mihomo_lvl = ws_log_level_for_kernel(&kernel_id, &log_level);
        let path = format!("/logs?level={mihomo_lvl}");
        let ws_url = build_ws_url(ws_base, &controller_secret, &path);
        let secret = controller_secret;
        let sf = stop_flag;
        let rf = running_flag;
        let ws_conn = ws_logs_connected;
        std::thread::spawn(move || {
            let mut backoff_ms = 80u64;
            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !ui_active.load(Ordering::Relaxed) {
                    ws_conn.store(false, Ordering::SeqCst);
                    wait_until_ui_active_or_stopped(&ui_active, &ui_cond, &sf, &rf);
                    continue;
                }
                match connect_clash_ws(&ws_url, &secret) {
                    Ok((mut socket, _)) => {
                        let connected_at = Instant::now();
                        ws_conn.store(true, Ordering::SeqCst);
                        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
                            let _ = tcp.set_read_timeout(Some(Duration::from_millis(450)));
                        }
                        while !sf.load(Ordering::Relaxed)
                            && rf.load(Ordering::Relaxed)
                            && ui_active.load(Ordering::Relaxed)
                        {
                            match socket.read() {
                                Ok(tungstenite::Message::Text(txt)) => {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt.as_str())
                                        && let Ok(mut guard) = tel.lock()
                                    {
                                        let lvl = v.get("type").and_then(|x| x.as_str()).unwrap_or("info");
                                        let payload = v.get("payload").and_then(|x| x.as_str()).unwrap_or("");
                                        if !payload.is_empty() {
                                            let norm_lvl = mio_os::process::normalize_log_level(lvl);
                                            guard.push_raw_log(payload.to_string(), norm_lvl);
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
                        if !sf.load(Ordering::Relaxed)
                            && rf.load(Ordering::Relaxed)
                            && ui_active.load(Ordering::Relaxed)
                        {
                            backoff_ms = if connected_at.elapsed() >= Duration::from_secs(2) {
                                120
                            } else {
                                (backoff_ms * 2).min(1500)
                            };
                            std::thread::sleep(Duration::from_millis(backoff_ms));
                        }
                    }
                    Err(_) => {
                        ws_conn.store(false, Ordering::SeqCst);
                        if ui_active.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(backoff_ms));
                            backoff_ms = (backoff_ms * 2).min(1500);
                        }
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
    let new_logs = guard.logs.drain_after(after_log_id);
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
        groups_revision: 0,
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
    let method_upper = method.trim().to_ascii_uppercase();
    let timeout_secs = if path.starts_with("/configs/geo") {
        45
    } else if path.contains("/delay")
        || (method_upper == "PUT" && path.starts_with("/configs"))
    {
        25
    } else {
        10
    };
    let agent = &*CLASH_API_AGENT;
    let mut builder = ureq::http::Request::builder()
        .method(method_upper.as_str())
        .uri(url.as_str());
    if !secret.is_empty() {
        builder = builder.header("Authorization", &format!("Bearer {secret}"));
    }
    let mut resp = match method_upper.as_str() {
        "GET" | "DELETE" => {
            let req = builder
                .body(())
                .map_err(|e| format!("Clash API request error: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(Duration::from_secs(timeout_secs)))
                .build();
            agent.run(req)
        }
        "PUT" | "PATCH" | "POST" => {
            let req = builder
                .header("Content-Type", "application/json")
                .body(body_json.unwrap_or_default())
                .map_err(|e| format!("Clash API request error: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(Duration::from_secs(timeout_secs)))
                .build();
            agent.run(req)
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
    fn percent_encodes_ws_token_and_clamps_meow_debug_logs() {
        assert_eq!(
            build_ws_url("ws://127.0.0.1:9090", "a+b&c=1", "/logs?level=info"),
            "ws://127.0.0.1:9090/logs?level=info&token=a%2Bb%26c%3D1"
        );
        assert_eq!(ws_log_level_for_kernel("meow", "debug"), "info");
        assert_eq!(ws_log_level_for_kernel("meow", "warn"), "warning");
        assert_eq!(ws_log_level_for_kernel("concord", "debug"), "debug");
        assert_eq!(ws_log_level_for_kernel("mihomo", "trace"), "debug");
    }

    #[test]
    fn tracker_normalizes_connections_and_retains_closed_history() {
        let mut tracker = ClashConnectionTracker::default();

        let idle_json = tracker.ingest_frame(&serde_json::json!({ "connections": null }));
        let idle_val: serde_json::Value = serde_json::from_str(&idle_json).unwrap();
        assert_eq!(idle_val["connections"].as_array().unwrap().len(), 0);

        let frame1 = serde_json::json!({
            "connections": [{
                "id": "101",
                "chains": ["HK-01", "Proxy"],
                "metadata": {
                    "type": "Mixed",
                    "host": "",
                    "sniffHost": "example.com",
                    "process": "curl.exe"
                }
            }]
        });
        let out1: serde_json::Value = serde_json::from_str(&tracker.ingest_frame(&frame1)).unwrap();
        let conn1 = &out1["connections"][0];
        assert_eq!(conn1["active"], true);
        assert_eq!(conn1["chains"], serde_json::json!(["Proxy", "HK-01"]));
        assert_eq!(conn1["metadata"]["host"], "example.com");
        assert_eq!(conn1["metadata"]["processPath"], "curl.exe");
        assert_eq!(conn1["metadata"]["protocol"], "Mixed");

        let out2: serde_json::Value =
            serde_json::from_str(&tracker.ingest_frame(&serde_json::json!({ "connections": [] })))
                .unwrap();
        let list2 = out2["connections"].as_array().unwrap();
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0]["id"], "101");
        assert_eq!(list2[0]["active"], false);
        assert!(list2[0]["closedAt"].as_str().is_some_and(|s| !s.is_empty()));

        tracker.reset();
        assert!(tracker.active_by_id.is_empty());
        assert_eq!(tracker.active_by_id.capacity(), 0);
        assert!(tracker.closed_ring.is_empty());
        assert_eq!(tracker.closed_ring.capacity(), 0);
    }

    #[test]
    fn builds_start_args_per_clash_kernel() {
        let data = Path::new("C:\\data");
        let cfg = Path::new("C:\\data\\runtime-config.yaml");
        assert_eq!(
            build_start_args(ClashKernelKind::Concord, data, cfg),
            vec!["run", "-d", "C:\\data", "-f", "C:\\data\\runtime-config.yaml"]
        );
        for kind in [
            ClashKernelKind::Mihomo,
            ClashKernelKind::ClashRs,
            ClashKernelKind::Meow,
        ] {
            assert_eq!(
                build_start_args(kind, data, cfg),
                vec!["-d", "C:\\data", "-f", "C:\\data\\runtime-config.yaml"]
            );
        }
    }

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
        set_connections_active(true);
        assert!(global_mgr().lock().unwrap().connections_active.load(Ordering::SeqCst));
        set_connections_active(false);
        assert!(!global_mgr().lock().unwrap().connections_active.load(Ordering::SeqCst));
        assert!(global_mgr().lock().unwrap().telemetry.lock().unwrap().connections_json.is_none());

        let mut tel = TelemetryState::default();
        tel.push_log("12:00:01".into(), "info", "alpha".into());
        tel.push_raw_log("\x1b[33mWARN\x1b[0m[0002] beta".into(), "info");
        assert!(tel.logs.drain_after(mio_os::process::SKIP_LOG_DRAIN).is_empty());
        assert_eq!(tel.logs.len(), 2);

        let popped = tel.logs.drain_after(1);
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].level, "warn");
        assert_eq!(popped[0].message, "beta");
        assert!(tel.logs.is_empty());
    }
}
