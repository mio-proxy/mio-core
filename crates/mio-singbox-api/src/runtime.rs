#[cfg(not(target_os = "android"))]
use crate::kernel::query_binary_version;
use crate::proto::{
    ClashMode, ClashModeStatus as ProtoClashModeStatus, CloseConnectionRequest, Connection,
    ConnectionEvent, ConnectionEvents, Empty, Group, Groups, Log, SelectOutboundRequest, Status,
    SubscribeConnectionsRequest, SubscribeStatusRequest, UrlTestRequest, Version,
    log_level_to_str,
};
#[cfg(not(target_os = "android"))]
use crate::version::validate_singbox_version;
use mio_os::crash::{KernelCrashCapture, is_crash_start_line};
use mio_os::helper;
#[cfg(not(target_os = "android"))]
use mio_os::helper::HelperStartRequest;
use mio_os::privilege::is_elevated;
use mio_os::process::{
    ClashModeStatus, CoreLogBuffer, CoreStatePoll, GroupItemSnapshot, GroupSnapshot, JobHandle,
    now_hms, parse_log_line, strip_ansi,
};
#[cfg(not(target_os = "android"))]
use mio_os::process::{attach_kill_on_close_job, cmd_no_window};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
#[cfg(not(target_os = "android"))]
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Child;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, watch};
use tonic::metadata::MetadataValue;
use tonic::transport::Channel;

const MAX_LOG_ENTRIES: usize = 900;
const SUBSCRIBE_INTERVAL_NS: i64 = 1_000_000_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSingBoxRequest {
    pub bin_path: String,
    pub data_dir: String,
    pub runtime_json: String,
    pub api_host: String,
    pub api_port: u16,
    pub api_secret: String,
    pub log_level: String,
    pub tun_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachSingBoxRequest {
    pub data_dir: String,
    pub api_host: String,
    pub api_port: u16,
    pub api_secret: String,
    pub log_level: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiConnectionMetadata {
    network: String,
    #[serde(rename = "type")]
    conn_type: String,
    #[serde(rename = "sourceIP")]
    source_ip: String,
    #[serde(rename = "destinationIP")]
    destination_ip: String,
    source_port: String,
    destination_port: String,
    host: String,
    dns_mode: String,
    protocol: String,
    process_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiConnectionItem {
    id: String,
    metadata: UiConnectionMetadata,
    upload: i64,
    download: i64,
    start: String,
    chains: Vec<String>,
    rule: String,
    rule_payload: String,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed_at: Option<String>,
}

struct TelemetryState {
    upload_speed: f64,
    download_speed: f64,
    upload_total: f64,
    download_total: f64,
    memory_bytes: f64,
    goroutines: i32,
    groups: Vec<GroupSnapshot>,
    groups_revision: u64,
    clash_mode: Option<ClashModeStatus>,
    connections_json: Option<String>,
    logs: CoreLogBuffer,
    pre_grpc_raw_tail: VecDeque<String>,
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
            goroutines: 0,
            groups: Vec::new(),
            groups_revision: 0,
            clash_mode: None,
            connections_json: None,
            logs: CoreLogBuffer::with_capacity(MAX_LOG_ENTRIES),
            pre_grpc_raw_tail: VecDeque::with_capacity(64),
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

    fn push_pre_grpc_raw_log(&mut self, raw: String, fallback_level: &'static str) {
        if raw.trim().is_empty() {
            return;
        }
        if self.pre_grpc_raw_tail.len() >= 64 {
            self.pre_grpc_raw_tail.pop_front();
        }
        self.pre_grpc_raw_tail.push_back(raw.clone());
        self.logs.push_raw(raw, fallback_level);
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
            "sing-box",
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

fn is_terminal_grpc_status(status: &tonic::Status) -> bool {
    matches!(
        status.code(),
        tonic::Code::Unauthenticated | tonic::Code::PermissionDenied
    )
}

struct SingBoxManager {
    child: Option<Child>,
    job: Option<JobHandle>,
    via_helper: bool,
    attached: bool,
    pid: u32,
    started_at: Option<Instant>,
    endpoint_uri: String,
    api_secret: String,
    channel: Option<Channel>,
    stop_flag: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    connections_notify: Arc<Notify>,
    ui_active: Arc<AtomicBool>,
    ui_tx: watch::Sender<u64>,
    groups_notify: Arc<Notify>,
    telemetry: Arc<Mutex<TelemetryState>>,
}

impl SingBoxManager {
    fn new() -> Self {
        let (ui_tx, _) = watch::channel(0_u64);
        Self {
            child: None,
            job: None,
            via_helper: false,
            attached: false,
            pid: 0,
            started_at: None,
            endpoint_uri: String::new(),
            api_secret: String::new(),
            channel: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            connections_active: Arc::new(AtomicBool::new(false)),
            connections_notify: Arc::new(Notify::new()),
            ui_active: Arc::new(AtomicBool::new(true)),
            ui_tx,
            groups_notify: Arc::new(Notify::new()),
            telemetry: Arc::new(Mutex::new(TelemetryState::default())),
        }
    }
}

fn tokio_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .thread_name("mio-singbox-grpc")
            .build()
            .expect("Failed creating sing-box gRPC Tokio runtime")
    })
}

fn global_mgr() -> &'static Mutex<SingBoxManager> {
    static INSTANCE: OnceLock<Mutex<SingBoxManager>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(SingBoxManager::new()))
}

fn log_threshold(level: &str) -> i32 {
    match level.trim().to_ascii_lowercase().as_str() {
        "panic" => 0,
        "fatal" => 1,
        "error" | "err" => 2,
        "warn" | "warning" => 3,
        "info" => 4,
        "debug" => 5,
        "trace" => 6,
        _ => 4,
    }
}

fn attach_auth<T>(req: &mut tonic::Request<T>, secret: &str) {
    let s = secret.trim();
    if !s.is_empty()
        && let Ok(val) = MetadataValue::try_from(format!("Bearer {s}"))
    {
        req.metadata_mut().insert("authorization", val);
    }
}

fn grpc_req<T>(msg: T, secret: &str) -> tonic::Request<T> {
    let mut req = tonic::Request::new(msg);
    attach_auth(&mut req, secret);
    req
}

fn map_groups(proto_groups: Groups) -> Vec<GroupSnapshot> {
    proto_groups
        .group
        .into_iter()
        .map(|g: Group| GroupSnapshot {
            name: g.tag,
            group_type: g.r#type,
            selectable: g.selectable,
            now: g.selected,
            expanded: g.is_expand,
            items: g
                .items
                .into_iter()
                .map(|it| GroupItemSnapshot {
                    name: it.tag,
                    item_type: it.r#type,
                    delay: it.url_test_delay,
                    url_test_time: it.url_test_time,
                })
                .collect(),
        })
        .collect()
}

fn split_host_port(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((host, port_part)) = rest.split_once("]:")
    {
        return (host.to_string(), port_part.to_string());
    }
    if let Some((host, port)) = trimmed.rsplit_once(':')
        && port.chars().all(|c| c.is_ascii_digit())
    {
        return (host.to_string(), port.to_string());
    }
    (trimmed.to_string(), String::new())
}

fn format_unix_ms_iso_like(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    // RFC3339-sortable numeric timestamp string preserving chronological sort order
    format!("{ms:016}")
}

fn to_ui_connection(c: &Connection, active: bool, closed_at_ms: i64) -> UiConnectionItem {
    let (source_ip, source_port) = split_host_port(&c.source);
    let (destination_ip, destination_port) = split_host_port(&c.destination);
    let process_path = c
        .process_info
        .as_ref()
        .map(|p| p.process_path.clone())
        .unwrap_or_default();

    let host_fallback = destination_ip.clone();
    UiConnectionItem {
        id: c.id.clone(),
        metadata: UiConnectionMetadata {
            network: c.network.clone(),
            conn_type: if !c.inbound_type.is_empty() {
                format!("{}/{}", c.inbound_type, c.inbound)
            } else {
                c.inbound.clone()
            },
            source_ip,
            destination_ip,
            source_port,
            destination_port,
            host: if !c.domain.is_empty() {
                c.domain.clone()
            } else {
                host_fallback
            },
            dns_mode: String::new(),
            protocol: c.protocol.clone(),
            process_path,
        },
        upload: c.uplink_total,
        download: c.downlink_total,
        start: format_unix_ms_iso_like(c.created_at),
        chains: c.chain_list.clone(),
        rule: c.rule.clone(),
        rule_payload: String::new(),
        active,
        closed_at: if !active && closed_at_ms > 0 {
            Some(format_unix_ms_iso_like(closed_at_ms))
        } else {
            None
        },
    }
}

pub fn is_fresh_url_test_result(
    baseline_time: i64,
    baseline_delay: i32,
    item_time: i64,
    item_delay: i32,
) -> bool {
    item_time > baseline_time || item_delay != baseline_delay
}

pub fn set_connections_active(active: bool) {
    if let Ok(mgr) = global_mgr().lock() {
        let prev = mgr.connections_active.swap(active, Ordering::SeqCst);
        if prev != active {
            mgr.connections_notify.notify_waiters();
        }
        if !active && let Ok(mut t) = mgr.telemetry.lock() {
            t.connections_json = None;
        }
    }
}

pub fn set_ui_active(active: bool) {
    if let Ok(mgr) = global_mgr().lock() {
        let prev = mgr.ui_active.swap(active, Ordering::SeqCst);
        if prev != active {
            mgr.ui_tx.send_modify(|v| *v = v.wrapping_add(1));
        }
    }
}

pub fn stop_core() -> Result<bool, String> {
    let (mut child_opt, via_helper, was_attached, running_flag, stop_flag, conn_notify, ui_tx, groups_notify) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "sing-box lock poisoned".to_string())?;
        let was_helper = mgr.via_helper;
        let was_attached = mgr.attached;
        mgr.stop_flag.store(true, Ordering::SeqCst);
        mgr.running.store(false, Ordering::SeqCst);
        mgr.started_at = None;
        mgr.pid = 0;
        mgr.via_helper = false;
        mgr.attached = false;
        mgr.endpoint_uri.clear();
        mgr.api_secret.clear();
        mgr.channel = None;
        mgr.job = None;
        if let Ok(mut t) = mgr.telemetry.lock() {
            t.upload_speed = 0.0;
            t.download_speed = 0.0;
            t.memory_bytes = 0.0;
            t.goroutines = 0;
            t.groups.clear();
            t.clash_mode = None;
            t.connections_json = None;
            t.unexpected_exit = None;
        }
        (
            mgr.child.take(),
            was_helper,
            was_attached,
            mgr.running.clone(),
            mgr.stop_flag.clone(),
            mgr.connections_notify.clone(),
            mgr.ui_tx.clone(),
            mgr.groups_notify.clone(),
        )
    };

    running_flag.store(false, Ordering::SeqCst);
    stop_flag.store(true, Ordering::SeqCst);
    conn_notify.notify_waiters();
    ui_tx.send_modify(|v| *v = v.wrapping_add(1));
    groups_notify.notify_waiters();

    let mut stopped = false;
    #[cfg(target_os = "android")]
    {
        if mio_os::android_vpn::request_vpn_stop().is_ok() {
            stopped = true;
        }
    }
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
                guard.push_pre_grpc_raw_log(line.message.clone(), default_lvl);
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

async fn connect_channel(uri: &str) -> Result<Channel, String> {
    let ep = tonic::transport::Endpoint::from_shared(uri.to_string())
        .map_err(|e| format!("Invalid gRPC URI '{uri}': {e}"))?
        .connect_timeout(Duration::from_secs(2))
        .tcp_nodelay(true);
    ep.connect()
        .await
        .map_err(|e| format!("gRPC connect failed: {e}"))
}

async fn fetch_version(channel: Channel, secret: &str) -> Result<Version, String> {
    let mut grpc = tonic::client::Grpc::new(channel);
    grpc.ready()
        .await
        .map_err(|e| format!("gRPC not ready: {e}"))?;
    let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/GetVersion");
    let codec = tonic::codec::ProstCodec::<Empty, Version>::default();
    let mut req = grpc_req(Empty {}, secret);
    req.set_timeout(Duration::from_secs(2));
    grpc.unary(req, path, codec)
        .await
        .map(|r| r.into_inner())
        .map_err(|e| format!("GetVersion failed: {e}"))
}

#[cfg(target_os = "android")]
fn start_core_android(req: StartSingBoxRequest) -> Result<(), String> {
    let _ = stop_core();

    let prepared_json = crate::android_core::normalize_android_runtime_json(&req.runtime_json)?;
    let data_dir = Path::new(&req.data_dir);
    let runtime_dir = mio_os::storage::local_runtime_dir(data_dir);
    let _ = std::fs::create_dir_all(&runtime_dir);
    let _ = std::fs::write(runtime_dir.join("runtime-config.json"), &prepared_json);

    let _start_code = mio_os::android_vpn::request_vpn_start(&prepared_json)?;

    // Wait for Android VPN permission approval (if needed) and core startup.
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

    let endpoint_uri = format!("http://{}:{}", req.api_host, req.api_port);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let grpc_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, connections_notify, ui_active, ui_tx, groups_notify) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "sing-box lock poisoned".to_string())?;
        mgr.child = None;
        mgr.job = None;
        mgr.via_helper = false;
        mgr.attached = false;
        mgr.pid = std::process::id();
        mgr.started_at = Some(Instant::now());
        mgr.endpoint_uri = endpoint_uri.clone();
        mgr.api_secret = req.api_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_notify.clone(),
            mgr.ui_active.clone(),
            mgr.ui_tx.clone(),
            mgr.groups_notify.clone(),
        )
    };

    let rt = tokio_rt();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut ready_channel: Option<Channel> = None;
    let mut last_err = String::new();
    while Instant::now() < deadline && !stop_flag.load(Ordering::Relaxed) {
        let ch = match rt.block_on(connect_channel(&endpoint_uri)) {
            Ok(c) => c,
            Err(e) => {
                last_err = e;
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }
        };
        match rt.block_on(fetch_version(ch.clone(), &req.api_secret)) {
            Ok(_) => {
                ready_channel = Some(ch);
                break;
            }
            Err(e) => {
                last_err = e;
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }

    let Some(channel) = ready_channel else {
        let _ = stop_core();
        return Err(if last_err.is_empty() {
            "Timed out connecting to embedded sing-box gRPC API".to_string()
        } else {
            format!("Embedded sing-box gRPC API unavailable: {last_err}")
        });
    };

    if let Ok(mut mgr) = global_mgr().lock() {
        mgr.channel = Some(channel.clone());
    }

    // Monitor Android VpnService lifecycle so revoke/stop updates UI state cleanly.
    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let ui_tx_mon = ui_tx.clone();
        let tel_mon = telemetry.clone();
        std::thread::spawn(move || {
            while !sf.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                if let Ok(st) = mio_os::android_vpn::vpn_status()
                    && st != "running"
                    && !sf.load(Ordering::Relaxed)
                {
                    rf.store(false, Ordering::SeqCst);
                    sf.store(true, Ordering::SeqCst);
                    if st.starts_with("error:")
                        && let Ok(mut t) = tel_mon.lock()
                    {
                        t.unexpected_exit = Some(st);
                    }
                    ui_tx_mon.send_modify(|v| *v = v.wrapping_add(1));
                    break;
                }
            }
        });
    }

    spawn_singbox_streams(
        rt,
        channel,
        req.api_secret,
        req.log_level,
        stop_flag,
        running_flag,
        connections_active,
        connections_notify,
        ui_active,
        ui_tx,
        groups_notify,
        telemetry,
        grpc_logs_connected,
    );
    Ok(())
}

#[cfg(target_os = "android")]
pub fn start_core(req: StartSingBoxRequest) -> Result<(), String> {
    start_core_android(req)
}

#[cfg(not(target_os = "android"))]
pub fn start_core(req: StartSingBoxRequest) -> Result<(), String> {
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
        return Err(format!("sing-box binary not found: {}", req.bin_path));
    }

    // KernelVersionGuard: enforce sing-box >= 1.14.0
    if let Some(ver) = query_binary_version(bin_path) {
        validate_singbox_version(&ver)?;
    } else {
        return Err("Unable to query sing-box binary version".to_string());
    }

    let _ = stop_core();

    let data_dir = Path::new(&req.data_dir);
    let runtime_dir = mio_os::storage::local_runtime_dir(data_dir);
    std::fs::create_dir_all(&runtime_dir).map_err(|e| format!("Failed creating runtime dir: {e}"))?;
    let runtime_cfg = runtime_dir.join("runtime-config.json");
    std::fs::write(&runtime_cfg, &req.runtime_json)
        .map_err(|e| format!("Failed writing runtime-config.json: {e}"))?;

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
            "miobox",
            &req.data_dir,
            &HelperStartRequest {
                kernel_kind: "sing-box".to_string(),
                binary_path: bin_path.to_string_lossy().into_owned(),
                config_path: runtime_cfg.to_string_lossy().into_owned(),
                working_directory: runtime_dir.to_string_lossy().into_owned(),
                result_file_path,
            },
        )?;
        (None, None, resp.pid.unwrap_or(0), None, None)
    } else {
        let mut cmd = cmd_no_window(bin_path);
        cmd.args(["run", "-c"])
            .arg(&runtime_cfg)
            .current_dir(&runtime_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning sing-box: {e}"))?;
        let job_handle = attach_kill_on_close_job(&child);
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        (Some(child), job_handle, pid, stdout, stderr)
    };

    let endpoint_uri = format!("http://{}:{}", req.api_host, req.api_port);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let grpc_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, connections_notify, ui_active, ui_tx, groups_notify) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "sing-box lock poisoned".to_string())?;
        mgr.child = child_opt;
        mgr.job = job_handle;
        mgr.via_helper = use_helper;
        mgr.attached = false;
        mgr.pid = pid;
        mgr.started_at = Some(Instant::now());
        mgr.endpoint_uri = endpoint_uri.clone();
        mgr.api_secret = req.api_secret.clone();
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_notify.clone(),
            mgr.ui_active.clone(),
            mgr.ui_tx.clone(),
            mgr.groups_notify.clone(),
        )
    };

    if let Some(out) = stdout {
        let tel = telemetry.clone();
        let gl = grpc_logs_connected.clone();
        let ua = ui_active.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                if !gl.load(Ordering::Relaxed)
                    && ua.load(Ordering::Relaxed)
                    && let Ok(mut guard) = tel.lock()
                {
                    guard.push_pre_grpc_raw_log(line, "info");
                }
            }
        });
    }

    if let Some(err) = stderr {
        let tel = telemetry.clone();
        let gl = grpc_logs_connected.clone();
        let ua = ui_active.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut guard) = tel.lock() {
                    let clean = strip_ansi(&line);
                    guard.push_stderr(&clean);
                    if !gl.load(Ordering::Relaxed) && ua.load(Ordering::Relaxed) {
                        guard.push_pre_grpc_raw_log(line, "warn");
                    }
                }
            }
        });
    }

    // Wait up to 30s (35s TUN) for native gRPC GetVersion readiness
    let ready_timeout = if req.tun_enabled {
        Duration::from_secs(35)
    } else {
        Duration::from_secs(30)
    };
    let deadline = Instant::now() + ready_timeout;
    let rt = tokio_rt();
    let mut connected_channel: Option<Channel> = None;
    let mut helper_log_seq = 0_u64;

    while Instant::now() < deadline {
        if stop_flag.load(Ordering::Relaxed) {
            return Err("Start cancelled".to_string());
        }

        // Check immediate process crash (direct child or helper-managed process)
        if use_helper {
            if let Some(st) = ingest_helper_logs(&telemetry, &mut helper_log_seq, true)
                && !st.is_running
            {
                let _ = stop_core();
                let fallback = st
                    .error
                    .filter(|e| !e.trim().is_empty())
                    .unwrap_or_else(|| "sing-box exited immediately".to_string());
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
                .map_err(|_| "sing-box lock poisoned".to_string())?;
            if let Some(ref mut ch) = mgr.child
                && let Ok(Some(status)) = ch.try_wait()
            {
                let tel_arc = mgr.telemetry.clone();
                drop(mgr);
                std::thread::sleep(Duration::from_millis(50));
                let _ = stop_core();
                let fallback = format!("sing-box exited immediately ({status})");
                let err_msg = tel_arc
                    .lock()
                    .map(|mut t| {
                        t.finalize_and_record_crash(&req.data_dir, status.code(), &fallback, false)
                    })
                    .unwrap_or(fallback);
                return Err(err_msg);
            }
        }

        if let Ok(ch) = rt.block_on(connect_channel(&endpoint_uri))
            && rt.block_on(fetch_version(ch.clone(), &req.api_secret)).is_ok()
        {
            connected_channel = Some(ch);
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }

    let Some(channel) = connected_channel else {
        let fallback = format!(
            "sing-box native gRPC API ({endpoint_uri}) did not become ready within {}s",
            ready_timeout.as_secs()
        );
        let _ = stop_core();
        let err_msg = telemetry
            .lock()
            .map(|mut t| t.finalize_and_record_crash(&req.data_dir, None, &fallback, false))
            .unwrap_or(fallback);
        return Err(err_msg);
    };

    if let Ok(mut mgr) = global_mgr().lock() {
        mgr.channel = Some(channel.clone());
    }

    // Monitor unexpected exit (child or helper-managed process)
    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let gl = grpc_logs_connected.clone();
        let ua = ui_active.clone();
        let crash_data_dir = req.data_dir.clone();
        std::thread::spawn(move || {
            let mut seq = helper_log_seq;
            while !sf.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(350));
                if use_helper {
                    let status_opt = ingest_helper_logs(
                        &tel,
                        &mut seq,
                        !gl.load(Ordering::Relaxed) && ua.load(Ordering::Relaxed),
                    );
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
                            .unwrap_or_else(|| "sing-box elevated helper exited unexpectedly".to_string());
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
                    let fallback = format!("sing-box exited unexpectedly ({status})");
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

    spawn_singbox_streams(
        rt,
        channel,
        req.api_secret,
        req.log_level,
        stop_flag,
        running_flag,
        connections_active,
        connections_notify,
        ui_active,
        ui_tx,
        groups_notify,
        telemetry,
        grpc_logs_connected,
    );
    Ok(())
}

pub fn attach_core(req: AttachSingBoxRequest) -> Result<(), String> {
    if req.api_port == 0 {
        return Err("Invalid API port 0 for sing-box attach".to_string());
    }
    let host = req.api_host.trim();
    let normalized_host = if host.is_empty() || host == "0.0.0.0" || host == "::" || host == "[::]" {
        "127.0.0.1"
    } else {
        host.trim_matches(|c| c == '[' || c == ']')
    };

    if let Ok(addr) = format!("{normalized_host}:{}", req.api_port).parse::<std::net::SocketAddr>() {
        std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(250))
            .map_err(|e| format!("No sing-box kernel listening on {addr}: {e}"))?;
    }

    let endpoint_uri = if normalized_host.contains(':') {
        format!("http://[{normalized_host}]:{}", req.api_port)
    } else {
        format!("http://{normalized_host}:{}", req.api_port)
    };
    let rt = tokio_rt();
    let channel = rt.block_on(connect_channel(&endpoint_uri))?;
    let _version = rt.block_on(fetch_version(channel.clone(), &req.api_secret))?;

    let helper_status = helper::poll_status(0)
        .ok()
        .filter(|st| st.is_running);
    let via_helper = helper_status.is_some();
    let pid = helper_status.as_ref().and_then(|st| st.pid).unwrap_or(0);

    let stop_flag = Arc::new(AtomicBool::new(false));
    let running_flag = Arc::new(AtomicBool::new(true));
    let grpc_logs_connected = Arc::new(AtomicBool::new(false));
    let telemetry = Arc::new(Mutex::new(TelemetryState::default()));

    let (connections_active, connections_notify, ui_active, ui_tx, groups_notify) = {
        let mut mgr = global_mgr()
            .lock()
            .map_err(|_| "sing-box lock poisoned".to_string())?;
        mgr.child = None;
        mgr.job = None;
        mgr.via_helper = via_helper;
        mgr.attached = true;
        mgr.pid = pid;
        mgr.started_at = Some(Instant::now());
        mgr.endpoint_uri = endpoint_uri;
        mgr.api_secret = req.api_secret.clone();
        mgr.channel = Some(channel.clone());
        mgr.stop_flag = stop_flag.clone();
        mgr.running = running_flag.clone();
        mgr.telemetry = telemetry.clone();
        (
            mgr.connections_active.clone(),
            mgr.connections_notify.clone(),
            mgr.ui_active.clone(),
            mgr.ui_tx.clone(),
            mgr.groups_notify.clone(),
        )
    };

    // Monitor unexpected exit of attached external sing-box instance
    {
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let ch = channel.clone();
        let secret = req.api_secret.clone();
        let gl = grpc_logs_connected.clone();
        let ua = ui_active.clone();
        #[cfg(target_os = "android")]
        let ui_tx_mon = ui_tx.clone();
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
                if let Ok(st) = mio_os::android_vpn::vpn_status()
                    && st != "running"
                    && st != "starting"
                {
                    if let Ok(mut mgr) = global_mgr().lock()
                        && mgr.attached
                    {
                        mgr.pid = 0;
                        mgr.attached = false;
                        mgr.started_at = None;
                        rf.store(false, Ordering::SeqCst);
                        sf.store(true, Ordering::SeqCst);
                    }
                    if st.starts_with("error:")
                        && let Ok(mut guard) = tel.lock()
                    {
                        guard.unexpected_exit = Some(st);
                    }
                    ui_tx_mon.send_modify(|v| *v = v.wrapping_add(1));
                    break;
                }
                if via_helper
                    && let Some(st) = ingest_helper_logs(
                        &tel,
                        &mut helper_seq,
                        !gl.load(Ordering::Relaxed) && ua.load(Ordering::Relaxed),
                    )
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
                        .unwrap_or_else(|| "Attached sing-box helper exited unexpectedly".to_string());
                    if let Ok(mut guard) = tel.lock() {
                        guard.finalize_and_record_crash(&crash_data_dir, st.exit_code, &fallback, true);
                    }
                    break;
                }
                if rt.block_on(fetch_version(ch.clone(), &secret)).is_ok() {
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
                                "Attached sing-box kernel disconnected unexpectedly",
                                true,
                            );
                        }
                        break;
                    }
                }
            }
        });
    }

    spawn_singbox_streams(
        rt,
        channel,
        req.api_secret,
        req.log_level,
        stop_flag,
        running_flag,
        connections_active,
        connections_notify,
        ui_active,
        ui_tx,
        groups_notify,
        telemetry,
        grpc_logs_connected,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn spawn_singbox_streams(
    rt: &tokio::runtime::Runtime,
    channel: Channel,
    api_secret: String,
    log_level: String,
    stop_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    connections_active: Arc<AtomicBool>,
    connections_notify: Arc<Notify>,
    ui_active: Arc<AtomicBool>,
    ui_tx: watch::Sender<u64>,
    groups_notify: Arc<Notify>,
    telemetry: Arc<Mutex<TelemetryState>>,
    grpc_logs_connected: Arc<AtomicBool>,
) {
    // Spawn 5 native gRPC stream tasks on shared Tokio runtime:
    // 1. SubscribeStatus (traffic + memory + goroutines; suspended while hidden in tray)
    {
        let ch = channel.clone();
        let secret = api_secret.clone();
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let ua = ui_active.clone();
        let mut ui_rx = ui_tx.subscribe();
        rt.spawn(async move {
            'reconnect: while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !ua.load(Ordering::Relaxed) {
                    let _ = ui_rx
                        .wait_for(|_| {
                            ua.load(Ordering::Relaxed)
                                || sf.load(Ordering::Relaxed)
                                || !rf.load(Ordering::Relaxed)
                        })
                        .await;
                    continue;
                }

                let mut grpc = tonic::client::Grpc::new(ch.clone());
                if grpc.ready().await.is_ok() {
                    let path = http::uri::PathAndQuery::from_static(
                        "/daemon.StartedService/SubscribeStatus",
                    );
                    let codec = tonic::codec::ProstCodec::<SubscribeStatusRequest, Status>::default();
                    let req = grpc_req(
                        SubscribeStatusRequest {
                            interval: SUBSCRIBE_INTERVAL_NS,
                        },
                        &secret,
                    );
                    match grpc.server_streaming(req, path, codec).await {
                        Ok(resp) => {
                            let mut stream = resp.into_inner();
                            while !sf.load(Ordering::Relaxed)
                                && rf.load(Ordering::Relaxed)
                                && ua.load(Ordering::Relaxed)
                            {
                                let next_msg = tokio::select! {
                                    m = stream.message() => m,
                                    _ = ui_rx.wait_for(|_| {
                                        !ua.load(Ordering::Relaxed)
                                            || sf.load(Ordering::Relaxed)
                                            || !rf.load(Ordering::Relaxed)
                                    }) => break,
                                };
                                match next_msg {
                                    Ok(Some(st)) => {
                                        if let Ok(mut g) = tel.lock() {
                                            g.memory_bytes = st.memory as f64;
                                            g.goroutines = st.goroutines;
                                            if st.traffic_available {
                                                g.upload_speed = st.uplink as f64;
                                                g.download_speed = st.downlink as f64;
                                                g.upload_total = st.uplink_total as f64;
                                                g.download_total = st.downlink_total as f64;
                                            }
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(status) if is_terminal_grpc_status(&status) => {
                                        if let Ok(mut g) = tel.lock() {
                                            g.push_log(
                                                now_hms(),
                                                "error",
                                                format!("SubscribeStatus aborted ({}): {}", status.code(), status.message()),
                                            );
                                        }
                                        break 'reconnect;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(status) if is_terminal_grpc_status(&status) => {
                            if let Ok(mut g) = tel.lock() {
                                g.push_log(
                                    now_hms(),
                                    "error",
                                    format!("SubscribeStatus rejected ({}): {}", status.code(), status.message()),
                                );
                            }
                            break 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
                if ua.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
            }
        });
    }

    // 2. SubscribeGroups (groups + URLTest delay completion notifications)
    {
        let ch = channel.clone();
        let secret = api_secret.clone();
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        let gn = groups_notify.clone();
        rt.spawn(async move {
            'reconnect: while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                let mut grpc = tonic::client::Grpc::new(ch.clone());
                if grpc.ready().await.is_ok() {
                    let path = http::uri::PathAndQuery::from_static(
                        "/daemon.StartedService/SubscribeGroups",
                    );
                    let codec = tonic::codec::ProstCodec::<Empty, Groups>::default();
                    let req = grpc_req(Empty {}, &secret);
                    match grpc.server_streaming(req, path, codec).await {
                        Ok(resp) => {
                            let mut stream = resp.into_inner();
                            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                                match stream.message().await {
                                    Ok(Some(gs)) => {
                                        let mapped = map_groups(gs);
                                        if let Ok(mut g) = tel.lock() {
                                            g.groups = mapped;
                                            g.groups_revision = g.groups_revision.wrapping_add(1);
                                        }
                                        gn.notify_waiters();
                                    }
                                    Ok(None) => break,
                                    Err(status) if is_terminal_grpc_status(&status) => {
                                        if let Ok(mut g) = tel.lock() {
                                            g.push_log(
                                                now_hms(),
                                                "error",
                                                format!("SubscribeGroups aborted ({}): {}", status.code(), status.message()),
                                            );
                                        }
                                        break 'reconnect;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(status) if is_terminal_grpc_status(&status) => {
                            if let Ok(mut g) = tel.lock() {
                                g.push_log(
                                    now_hms(),
                                    "error",
                                    format!("SubscribeGroups rejected ({}): {}", status.code(), status.message()),
                                );
                            }
                            break 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        });
    }

    // 3. SubscribeClashMode
    {
        let ch = channel.clone();
        let secret = api_secret.clone();
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let tel = telemetry.clone();
        rt.spawn(async move {
            let mut grpc = tonic::client::Grpc::new(ch.clone());
            if grpc.ready().await.is_ok() {
                let path = http::uri::PathAndQuery::from_static(
                    "/daemon.StartedService/GetClashModeStatus",
                );
                let codec = tonic::codec::ProstCodec::<Empty, ProtoClashModeStatus>::default();
                if let Ok(resp) = grpc.unary(grpc_req(Empty {}, &secret), path, codec).await {
                    let st = resp.into_inner();
                    if let Ok(mut g) = tel.lock() {
                        g.clash_mode = Some(ClashModeStatus {
                            mode_list: st.mode_list,
                            current_mode: st.current_mode,
                        });
                    }
                }
            }
            'reconnect: while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                let mut grpc = tonic::client::Grpc::new(ch.clone());
                if grpc.ready().await.is_ok() {
                    let path = http::uri::PathAndQuery::from_static(
                        "/daemon.StartedService/SubscribeClashMode",
                    );
                    let codec = tonic::codec::ProstCodec::<Empty, ClashMode>::default();
                    match grpc
                        .server_streaming(grpc_req(Empty {}, &secret), path, codec)
                        .await
                    {
                        Ok(resp) => {
                            let mut stream = resp.into_inner();
                            while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                                match stream.message().await {
                                    Ok(Some(cm)) => {
                                        if let Ok(mut g) = tel.lock()
                                            && let Some(ref mut cur) = g.clash_mode
                                        {
                                            cur.current_mode = cm.mode;
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(status) if is_terminal_grpc_status(&status) => {
                                        if let Ok(mut g) = tel.lock() {
                                            g.push_log(
                                                now_hms(),
                                                "error",
                                                format!("SubscribeClashMode aborted ({}): {}", status.code(), status.message()),
                                            );
                                        }
                                        break 'reconnect;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(status) if is_terminal_grpc_status(&status) => {
                            if let Ok(mut g) = tel.lock() {
                                g.push_log(
                                    now_hms(),
                                    "error",
                                    format!("SubscribeClashMode rejected ({}): {}", status.code(), status.message()),
                                );
                            }
                            break 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        });
    }

    // 4. SubscribeLog (suspended while hidden in tray; reconnect replay is tail-deduplicated)
    {
        const LOG_TAIL_DEDUP_LEN: usize = 64;
        let ch = channel.clone();
        let secret = api_secret.clone();
        let threshold = log_threshold(&log_level);
        let sf = stop_flag.clone();
        let rf = running_flag.clone();
        let ua = ui_active.clone();
        let mut ui_rx = ui_tx.subscribe();
        let tel = telemetry.clone();
        let gl = grpc_logs_connected;
        rt.spawn(async move {
            let mut last_emitted_tail: VecDeque<(i32, String)> =
                VecDeque::with_capacity(LOG_TAIL_DEDUP_LEN);
            'reconnect: while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !ua.load(Ordering::Relaxed) {
                    gl.store(false, Ordering::SeqCst);
                    let _ = ui_rx
                        .wait_for(|_| {
                            ua.load(Ordering::Relaxed)
                                || sf.load(Ordering::Relaxed)
                                || !rf.load(Ordering::Relaxed)
                        })
                        .await;
                    continue;
                }

                let mut grpc = tonic::client::Grpc::new(ch.clone());
                if grpc.ready().await.is_ok() {
                    let path = http::uri::PathAndQuery::from_static(
                        "/daemon.StartedService/SubscribeLog",
                    );
                    let codec = tonic::codec::ProstCodec::<Empty, Log>::default();
                    match grpc
                        .server_streaming(grpc_req(Empty {}, &secret), path, codec)
                        .await
                    {
                        Ok(resp) => {
                            gl.store(true, Ordering::SeqCst);
                            let mut awaiting_initial_replay = true;
                            let mut stream = resp.into_inner();
                            while !sf.load(Ordering::Relaxed)
                                && rf.load(Ordering::Relaxed)
                                && ua.load(Ordering::Relaxed)
                            {
                                let next_msg = tokio::select! {
                                    m = stream.message() => m,
                                    _ = ui_rx.wait_for(|_| {
                                        !ua.load(Ordering::Relaxed)
                                            || sf.load(Ordering::Relaxed)
                                            || !rf.load(Ordering::Relaxed)
                                    }) => break,
                                };
                                match next_msg {
                                    Ok(Some(batch)) => {
                                        let filtered: Vec<(i32, String)> = batch
                                            .messages
                                            .into_iter()
                                            .filter(|msg| msg.level <= threshold)
                                            .map(|msg| (msg.level, msg.message))
                                            .collect();
                                        if !filtered.is_empty()
                                            && let Ok(mut g) = tel.lock()
                                        {
                                            let is_replay = batch.reset || awaiting_initial_replay;
                                            let was_empty = last_emitted_tail.is_empty();
                                            let skip = if is_replay {
                                                if !was_empty {
                                                    overlap_skip_len(&last_emitted_tail, &filtered)
                                                } else if !g.pre_grpc_raw_tail.is_empty() {
                                                    let pre_msgs: VecDeque<String> = g
                                                        .pre_grpc_raw_tail
                                                        .iter()
                                                        .map(|raw| {
                                                            parse_log_line(raw, "info", "")
                                                                .2
                                                                .trim()
                                                                .to_string()
                                                        })
                                                        .collect();
                                                    let inc_msgs: Vec<String> = filtered
                                                        .iter()
                                                        .map(|(lvl, msg)| {
                                                            parse_log_line(
                                                                msg,
                                                                log_level_to_str(*lvl),
                                                                "",
                                                            )
                                                            .2
                                                            .trim()
                                                            .to_string()
                                                        })
                                                        .collect();
                                                    overlap_skip_len(&pre_msgs, &inc_msgs)
                                                } else {
                                                    0
                                                }
                                            } else {
                                                0
                                            };
                                            let to_emit = &filtered[skip..];
                                            awaiting_initial_replay = false;
                                            g.pre_grpc_raw_tail.clear();

                                            for (level, message) in to_emit {
                                                g.push_raw_log(
                                                    message.clone(),
                                                    log_level_to_str(*level),
                                                );
                                            }
                                            let tail_source =
                                                if was_empty { &filtered[..] } else { to_emit };
                                            for (level, message) in tail_source {
                                                if last_emitted_tail.len() >= LOG_TAIL_DEDUP_LEN {
                                                    last_emitted_tail.pop_front();
                                                }
                                                last_emitted_tail
                                                    .push_back((*level, message.clone()));
                                            }
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(status) if is_terminal_grpc_status(&status) => {
                                        gl.store(false, Ordering::SeqCst);
                                        if let Ok(mut g) = tel.lock() {
                                            g.push_log(
                                                now_hms(),
                                                "error",
                                                format!("SubscribeLog aborted ({}): {}", status.code(), status.message()),
                                            );
                                        }
                                        break 'reconnect;
                                    }
                                    Err(_) => break,
                                }
                            }
                            gl.store(false, Ordering::SeqCst);
                        }
                        Err(status) if is_terminal_grpc_status(&status) => {
                            if let Ok(mut g) = tel.lock() {
                                g.push_log(
                                    now_hms(),
                                    "error",
                                    format!("SubscribeLog rejected ({}): {}", status.code(), status.message()),
                                );
                            }
                            break 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
                if ua.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                }
            }
        });
    }

    // 5. SubscribeConnections (P1-1: active only when user is on ConnectionsPage)
    {
        let ch = channel;
        let secret = api_secret;
        let sf = stop_flag;
        let rf = running_flag;
        let tel = telemetry;
        let active_flag = connections_active;
        let notify = connections_notify;
        rt.spawn(async move {
            'reconnect: while !sf.load(Ordering::Relaxed) && rf.load(Ordering::Relaxed) {
                if !active_flag.load(Ordering::Relaxed) {
                    notify.notified().await;
                    continue;
                }

                let mut active_map: HashMap<String, Connection> = HashMap::new();
                let mut closed_list: VecDeque<UiConnectionItem> = VecDeque::with_capacity(120);
                let mut grpc = tonic::client::Grpc::new(ch.clone());
                if grpc.ready().await.is_ok() {
                    let path = http::uri::PathAndQuery::from_static(
                        "/daemon.StartedService/SubscribeConnections",
                    );
                    let codec =
                        tonic::codec::ProstCodec::<SubscribeConnectionsRequest, ConnectionEvents>::default();
                    let req = grpc_req(
                        SubscribeConnectionsRequest {
                            interval: SUBSCRIBE_INTERVAL_NS,
                        },
                        &secret,
                    );
                    match grpc.server_streaming(req, path, codec).await {
                        Ok(resp) => {
                            let mut stream = resp.into_inner();
                            while !sf.load(Ordering::Relaxed)
                                && rf.load(Ordering::Relaxed)
                                && active_flag.load(Ordering::Relaxed)
                            {
                                let next_msg = tokio::select! {
                                    m = stream.message() => m,
                                    _ = notify.notified() => break,
                                };
                                match next_msg {
                                    Ok(Some(evts)) => {
                                        if evts.reset {
                                            active_map.clear();
                                            closed_list.clear();
                                        }
                                        for ev in evts.events {
                                            apply_connection_event(
                                                ev,
                                                &mut active_map,
                                                &mut closed_list,
                                            );
                                        }
                                        let mut items: Vec<UiConnectionItem> = active_map
                                            .values()
                                            .map(|c| to_ui_connection(c, true, 0))
                                            .collect();
                                        items.sort_by(|a, b| {
                                            b.start.cmp(&a.start).then_with(|| b.id.cmp(&a.id))
                                        });
                                        for closed in closed_list.iter().rev() {
                                            items.push(closed.clone());
                                        }
                                        let json = serde_json::json!({ "connections": items }).to_string();
                                        if let Ok(mut g) = tel.lock() {
                                            g.connections_json = Some(json);
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(status) if is_terminal_grpc_status(&status) => {
                                        if let Ok(mut g) = tel.lock() {
                                            g.push_log(
                                                now_hms(),
                                                "error",
                                                format!("SubscribeConnections aborted ({}): {}", status.code(), status.message()),
                                            );
                                        }
                                        break 'reconnect;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        Err(status) if is_terminal_grpc_status(&status) => {
                            if let Ok(mut g) = tel.lock() {
                                g.push_log(
                                    now_hms(),
                                    "error",
                                    format!("SubscribeConnections rejected ({}): {}", status.code(), status.message()),
                                );
                            }
                            break 'reconnect;
                        }
                        Err(_) => {}
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
    }
}

fn overlap_skip_len<T: PartialEq>(tail: &VecDeque<T>, incoming: &[T]) -> usize {
    if tail.is_empty() || incoming.is_empty() {
        return 0;
    }
    let tail_len = tail.len();
    if incoming.len() >= tail_len {
        for start in (0..=incoming.len() - tail_len).rev() {
            if incoming[start..start + tail_len]
                .iter()
                .zip(tail.iter())
                .all(|(a, b)| a == b)
            {
                return start + tail_len;
            }
        }
    }
    let max_k = tail_len.min(incoming.len());
    for k in (1..=max_k).rev() {
        if incoming[..k]
            .iter()
            .zip(tail.iter().skip(tail_len - k))
            .all(|(a, b)| a == b)
        {
            return k;
        }
    }
    0
}

#[cfg(test)]
fn slice_after_tail_overlap<'a>(
    tail: &VecDeque<(i32, String)>,
    incoming: &'a [(i32, String)],
) -> &'a [(i32, String)] {
    &incoming[overlap_skip_len(tail, incoming)..]
}

fn apply_connection_event(
    ev: ConnectionEvent,
    active_map: &mut HashMap<String, Connection>,
    closed_list: &mut VecDeque<UiConnectionItem>,
) {
    match ev.r#type {
        // CONNECTION_EVENT_NEW = 0
        0 => {
            if let Some(c) = ev.connection
                && c.closed_at <= 0
            {
                active_map.insert(c.id.clone(), c);
            }
        }
        // CONNECTION_EVENT_UPDATE = 1
        1 => {
            if let Some(entry) = active_map.get_mut(&ev.id) {
                entry.uplink = ev.uplink_delta;
                entry.downlink = ev.downlink_delta;
                entry.uplink_total += ev.uplink_delta;
                entry.downlink_total += ev.downlink_delta;
            }
        }
        // CONNECTION_EVENT_CLOSED = 2
        2 => {
            if let Some(mut c) = active_map.remove(&ev.id) {
                c.closed_at = ev.closed_at;
                if closed_list.len() >= 120 {
                    closed_list.pop_front();
                }
                closed_list.push_back(to_ui_connection(&c, false, ev.closed_at));
            }
        }
        _ => {}
    }
}

pub fn poll_core_state(after_log_id: u32) -> Result<CoreStatePoll, String> {
    let (running, running_elevated, pid, uptime_secs, telemetry_arc) = {
        let mgr = global_mgr()
            .lock()
            .map_err(|_| "sing-box lock poisoned".to_string())?;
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
        goroutines: guard.goroutines,
        groups_revision: guard.groups_revision,
        connections_json: guard.connections_json.clone(),
        new_logs,
    })
}

fn active_channel_and_secret() -> Result<(Channel, String, Arc<Mutex<TelemetryState>>, Arc<Notify>), String> {
    let mgr = global_mgr()
        .lock()
        .map_err(|_| "sing-box lock poisoned".to_string())?;
    if !mgr.running.load(Ordering::Relaxed) {
        return Err("sing-box core is not running".to_string());
    }
    let ch = mgr
        .channel
        .clone()
        .ok_or_else(|| "gRPC channel not connected".to_string())?;
    Ok((
        ch,
        mgr.api_secret.clone(),
        mgr.telemetry.clone(),
        mgr.groups_notify.clone(),
    ))
}

pub fn get_groups() -> Result<Vec<GroupSnapshot>, String> {
    let mgr = global_mgr()
        .lock()
        .map_err(|_| "sing-box lock poisoned".to_string())?;
    let guard = mgr
        .telemetry
        .lock()
        .map_err(|_| "Telemetry lock poisoned".to_string())?;
    Ok(guard.groups.clone())
}

pub fn get_clash_mode() -> Result<ClashModeStatus, String> {
    let mgr = global_mgr()
        .lock()
        .map_err(|_| "sing-box lock poisoned".to_string())?;
    let guard = mgr
        .telemetry
        .lock()
        .map_err(|_| "Telemetry lock poisoned".to_string())?;
    Ok(guard.clash_mode.clone().unwrap_or(ClashModeStatus {
        mode_list: vec!["rule".into(), "global".into(), "direct".into()],
        current_mode: "rule".into(),
    }))
}

pub fn set_clash_mode(mode: &str) -> Result<(), String> {
    let (ch, secret, tel, _) = active_channel_and_secret()?;
    let target_mode = mode.trim().to_string();
    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/SetClashMode");
        let codec = tonic::codec::ProstCodec::<ClashMode, Empty>::default();
        grpc.unary(
            grpc_req(ClashMode { mode: target_mode.clone() }, &secret),
            path,
            codec,
        )
        .await
        .map_err(|e| format!("SetClashMode failed: {e}"))?;
        if let Ok(mut g) = tel.lock()
            && let Some(ref mut cm) = g.clash_mode
        {
            cm.current_mode = target_mode;
        }
        Ok(())
    })
}

pub fn select_outbound(group_tag: &str, outbound_tag: &str) -> Result<(), String> {
    let (ch, secret, _, _) = active_channel_and_secret()?;
    let g = group_tag.to_string();
    let o = outbound_tag.to_string();
    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/SelectOutbound");
        let codec = tonic::codec::ProstCodec::<SelectOutboundRequest, Empty>::default();
        grpc.unary(
            grpc_req(
                SelectOutboundRequest {
                    group_tag: g,
                    outbound_tag: o,
                },
                &secret,
            ),
            path,
            codec,
        )
        .await
        .map_err(|e| format!("SelectOutbound failed: {e}"))?;
        Ok(())
    })
}

pub fn resolve_url_test_group_tag(groups: &[GroupSnapshot], tag: &str) -> Option<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(grp) = groups.iter().find(|g| g.name.eq_ignore_ascii_case(trimmed)) {
        return Some(grp.name.clone());
    }
    let is_auto_group = |gt: &str| {
        let lower = gt.trim().to_ascii_lowercase();
        lower == "urltest" || lower == "url-test" || lower == "fallback"
    };
    if let Some(grp) = groups.iter().find(|g| {
        is_auto_group(&g.group_type)
            && g.items.iter().any(|it| it.name.eq_ignore_ascii_case(trimmed))
    }) {
        return Some(grp.name.clone());
    }
    groups
        .iter()
        .find(|g| g.items.iter().any(|it| it.name.eq_ignore_ascii_case(trimmed)))
        .map(|g| g.name.clone())
}

pub fn trigger_url_test(outbound_tag: &str) -> Result<(), String> {
    let (ch, secret, tel, _) = active_channel_and_secret()?;
    let tag = outbound_tag.trim().to_string();
    if tag.is_empty() {
        return Ok(());
    }
    let rpc_tag = {
        let g = tel
            .lock()
            .map_err(|_| "Telemetry lock poisoned".to_string())?;
        resolve_url_test_group_tag(&g.groups, &tag).unwrap_or_else(|| tag.clone())
    };
    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/URLTest");
        let codec = tonic::codec::ProstCodec::<UrlTestRequest, Empty>::default();
        grpc.unary(
            grpc_req(
                UrlTestRequest {
                    outbound_tag: rpc_tag,
                },
                &secret,
            ),
            path,
            codec,
        )
        .await
        .map_err(|e| format!("URLTest failed: {e}"))?;
        Ok(())
    })
}

pub fn url_test(outbound_tag: &str, timeout_ms: u32) -> Result<i32, String> {
    let (ch, secret, tel, gn) = active_channel_and_secret()?;
    let tag = outbound_tag.trim().to_string();
    if tag.is_empty() {
        return Ok(0);
    }

    // Record baseline url_test_time & delay and resolve group tag for sing-box 1.14 URLTest RPC
    let (baseline_time, baseline_delay, rpc_tag) = {
        let g = tel
            .lock()
            .map_err(|_| "Telemetry lock poisoned".to_string())?;
        let mut found = (0i64, 0i32);
        'outer: for grp in &g.groups {
            for item in &grp.items {
                if item.name.eq_ignore_ascii_case(&tag) {
                    found = (item.url_test_time, item.delay);
                    break 'outer;
                }
            }
        }
        let resolved = resolve_url_test_group_tag(&g.groups, &tag).unwrap_or_else(|| tag.clone());
        (found.0, found.1, resolved)
    };

    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/URLTest");
        let codec = tonic::codec::ProstCodec::<UrlTestRequest, Empty>::default();
        grpc.unary(
            grpc_req(
                UrlTestRequest {
                    outbound_tag: rpc_tag,
                },
                &secret,
            ),
            path,
            codec,
        )
        .await
        .map_err(|e| format!("URLTest failed: {e}"))?;

        let wait_deadline =
            tokio::time::Instant::now() + Duration::from_millis(timeout_ms.max(1000) as u64);

        loop {
            {
                if let Ok(g) = tel.lock() {
                    for grp in &g.groups {
                        for item in &grp.items {
                            if item.name.eq_ignore_ascii_case(&tag)
                                && is_fresh_url_test_result(
                                    baseline_time,
                                    baseline_delay,
                                    item.url_test_time,
                                    item.delay,
                                )
                            {
                                return Ok(item.delay);
                            }
                        }
                    }
                }
            }
            let now = tokio::time::Instant::now();
            if now >= wait_deadline {
                return Ok(0);
            }
            let _ = tokio::time::timeout(wait_deadline - now, gn.notified()).await;
        }
    })
}

pub fn close_connection(id: &str) -> Result<(), String> {
    let (ch, secret, _, _) = active_channel_and_secret()?;
    let conn_id = id.to_string();
    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path = http::uri::PathAndQuery::from_static("/daemon.StartedService/CloseConnection");
        let codec = tonic::codec::ProstCodec::<CloseConnectionRequest, Empty>::default();
        grpc.unary(
            grpc_req(CloseConnectionRequest { id: conn_id }, &secret),
            path,
            codec,
        )
        .await
        .map_err(|e| format!("CloseConnection failed: {e}"))?;
        Ok(())
    })
}

pub fn close_all_connections() -> Result<(), String> {
    let (ch, secret, _, _) = active_channel_and_secret()?;
    tokio_rt().block_on(async move {
        let mut grpc = tonic::client::Grpc::new(ch);
        grpc.ready()
            .await
            .map_err(|e| format!("gRPC not ready: {e}"))?;
        let path =
            http::uri::PathAndQuery::from_static("/daemon.StartedService/CloseAllConnections");
        let codec = tonic::codec::ProstCodec::<Empty, Empty>::default();
        grpc.unary(grpc_req(Empty {}, &secret), path, codec)
            .await
            .map_err(|e| format!("CloseAllConnections failed: {e}"))?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mio_os::net::find_free_loopback_port;

    #[test]
    fn checks_fresh_url_test_results_monotonically() {
        assert!(!is_fresh_url_test_result(1700, 120, 1700, 120));
        assert!(is_fresh_url_test_result(1700, 120, 1701, 120));
        assert!(is_fresh_url_test_result(1700, 120, 1700, 0));
    }

    #[test]
    fn resolves_url_test_group_tag_for_groups_and_leaves() {
        let sample = vec![
            GroupSnapshot {
                name: "Proxy".into(),
                group_type: "Selector".into(),
                selectable: true,
                now: "Auto".into(),
                expanded: true,
                items: vec![
                    GroupItemSnapshot {
                        name: "Auto".into(),
                        item_type: "URLTest".into(),
                        delay: 0,
                        url_test_time: 0,
                    },
                    GroupItemSnapshot {
                        name: "HK-01".into(),
                        item_type: "VLESS".into(),
                        delay: 0,
                        url_test_time: 0,
                    },
                    GroupItemSnapshot {
                        name: "US-01".into(),
                        item_type: "VLESS".into(),
                        delay: 0,
                        url_test_time: 0,
                    },
                ],
            },
            GroupSnapshot {
                name: "Auto".into(),
                group_type: "URLTest".into(),
                selectable: false,
                now: "HK-01".into(),
                expanded: false,
                items: vec![GroupItemSnapshot {
                    name: "HK-01".into(),
                    item_type: "VLESS".into(),
                    delay: 0,
                    url_test_time: 0,
                }],
            },
        ];

        assert_eq!(resolve_url_test_group_tag(&sample, "proxy").as_deref(), Some("Proxy"));
        assert_eq!(resolve_url_test_group_tag(&sample, "hk-01").as_deref(), Some("Auto"));
        assert_eq!(resolve_url_test_group_tag(&sample, "US-01").as_deref(), Some("Proxy"));
        assert_eq!(resolve_url_test_group_tag(&sample, "non-existent"), None);
        assert_eq!(resolve_url_test_group_tag(&sample, "  "), None);
    }

    #[test]
    fn live_singbox_1_14_grpc_smoke() {
        let info = crate::kernel::detect_kernel("");
        if !info.installed || !info.supported {
            eprintln!("Skipping live sing-box 1.14+ gRPC smoke test (installed={}, supported={})", info.installed, info.supported);
            return;
        }

        let api_port = find_free_loopback_port(19191, &[]);
        let mixed_port = find_free_loopback_port(19291, &[api_port]);
        let work_dir = std::env::temp_dir().join(format!("mio-grpc-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work_dir);
        std::fs::create_dir_all(&work_dir).unwrap();

        let runtime_json = serde_json::json!({
            "log": { "level": "info" },
            "inbounds": [
                { "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": mixed_port }
            ],
            "outbounds": [
                { "type": "direct", "tag": "direct-a" },
                { "type": "direct", "tag": "direct-b" },
                { "type": "selector", "tag": "Proxy", "outbounds": ["direct-a", "direct-b"] }
            ],
            "services": [
                {
                    "type": "api",
                    "tag": "mio-test-api",
                    "listen": "127.0.0.1",
                    "listen_port": api_port
                }
            ],
            "experimental": {
                "clash_api": {
                    "external_controller": "",
                    "default_mode": "rule"
                }
            }
        })
        .to_string();

        start_core(StartSingBoxRequest {
            bin_path: info.path.clone(),
            data_dir: work_dir.to_string_lossy().into_owned(),
            runtime_json,
            api_host: "127.0.0.1".to_string(),
            api_port,
            api_secret: String::new(),
            log_level: "info".to_string(),
            tun_enabled: false,
        })
        .expect("sing-box 1.14+ should start with native gRPC api service");

        // Give SubscribeGroups + SubscribeClashMode a brief moment to deliver initial snapshot
        for _ in 0..20 {
            if !get_groups().unwrap_or_default().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        let groups = get_groups().expect("get_groups");
        let proxy_grp = groups.iter().find(|g| g.name == "Proxy").expect("Proxy group present");
        assert_eq!(proxy_grp.items.len(), 2);

        let mode_before = get_clash_mode().expect("get_clash_mode");
        assert_eq!(mode_before.current_mode, "rule");

        set_clash_mode("global").expect("set_clash_mode");
        assert_eq!(get_clash_mode().unwrap().current_mode, "global");

        select_outbound("Proxy", "direct-b").expect("select_outbound");
        let mut saw_direct_b = false;
        for _ in 0..30 {
            let groups_after = get_groups().expect("get_groups after select");
            if let Some(proxy_after) = groups_after.iter().find(|g| g.name == "Proxy")
                && proxy_after.now == "direct-b"
            {
                saw_direct_b = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(saw_direct_b, "SubscribeGroups should push direct-b after select_outbound");

        let poll = poll_core_state(0).expect("poll_core_state");
        assert!(poll.running);
        assert!(poll.pid > 0);
        let initial_messages: Vec<String> = poll.new_logs.iter().map(|l| l.message.clone()).collect();
        let mut last_log_id = poll.new_logs.last().map(|l| l.id).unwrap_or(0);
        eprintln!("Initial logs before tray ({}): {:?}", initial_messages.len(), initial_messages);
        let initial_set: std::collections::HashSet<&str> =
            initial_messages.iter().map(String::as_str).collect();
        assert_eq!(
            initial_set.len(),
            initial_messages.len(),
            "Initial startup logs should not duplicate stdout and SubscribeLog replay: {initial_messages:?}"
        );

        // Verify tray pause suspends SubscribeLog and resume replays tray-period logs without duplicates
        set_ui_active(false);
        std::thread::sleep(Duration::from_millis(150));

        if let Ok(mut stream) =
            std::net::TcpStream::connect_timeout(
                &format!("127.0.0.1:{mixed_port}").parse().unwrap(),
                Duration::from_millis(500),
            )
        {
            use std::io::Write;
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.write_all(
                b"GET http://tray-probe.invalid/ HTTP/1.1\r\nHost: tray-probe.invalid\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.flush();
        }
        std::thread::sleep(Duration::from_millis(200));

        let skipped = poll_core_state(mio_os::process::SKIP_LOG_DRAIN).expect("skip poll");
        assert!(skipped.new_logs.is_empty(), "SKIP_LOG_DRAIN must not drain logs");

        set_ui_active(true);
        let mut resumed_messages: Vec<String> = Vec::new();
        for _ in 0..30 {
            let p = poll_core_state(last_log_id).expect("resume poll");
            if !p.new_logs.is_empty() {
                last_log_id = p.new_logs.last().unwrap().id;
                resumed_messages.extend(p.new_logs.into_iter().map(|l| l.message));
                if resumed_messages.iter().any(|m| m.contains("tray-probe.invalid")) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("Resumed logs after tray ({}): {:?}", resumed_messages.len(), resumed_messages);
        let replayed_dups: Vec<&str> = resumed_messages
            .iter()
            .map(String::as_str)
            .filter(|m| initial_set.contains(m))
            .collect();
        assert!(
            resumed_messages.iter().any(|m| m.contains("tray-probe.invalid")),
            "SubscribeLog should replay tray-period log after set_ui_active(true); got: {resumed_messages:?}"
        );
        assert!(
            replayed_dups.is_empty(),
            "Resume should not duplicate initial logs; duplicated: {replayed_dups:?}"
        );

        let stopped = stop_core().expect("stop_core");
        assert!(stopped);
        let _ = std::fs::remove_dir_all(&work_dir);
    }

    #[test]
    #[ignore]
    fn bench_serialize_1000_connections() {
        let items: Vec<UiConnectionItem> = (0..1000)
            .map(|i| UiConnectionItem {
                id: format!("conn-{i:04}"),
                metadata: UiConnectionMetadata {
                    network: "tcp".into(),
                    conn_type: "mixed/mixed-in".into(),
                    source_ip: "127.0.0.1".into(),
                    destination_ip: "140.82.114.4".into(),
                    source_port: format!("{}", 40000 + i),
                    destination_port: "443".into(),
                    host: format!("edge-{i:04}.example.com"),
                    dns_mode: "".into(),
                    protocol: "tls".into(),
                    process_path: "C:\\Program Files\\App\\app.exe".into(),
                },
                upload: 1024 * i,
                download: 8192 * i,
                start: "2026-12-04T20:00:00Z".into(),
                chains: vec!["Proxy".into(), "HK-01".into()],
                rule: "domain_suffix".into(),
                rule_payload: "example.com".into(),
                active: i < 880,
                closed_at: (i >= 880).then(|| "2026-12-04T20:01:00Z".into()),
            })
            .collect();
        let iters = 100_u32;
        let t0 = std::time::Instant::now();
        let mut last_len = 0;
        for _ in 0..iters {
            let s = serde_json::json!({ "connections": &items }).to_string();
            last_len = s.len();
            std::hint::black_box(s);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(iters);
        println!("=== Rust mio-singbox-api 1000-conn serialize ({} KB): {ms:.2} ms/tick ===", last_len / 1024);
    }

    #[test]
    fn set_ui_active_toggles_cleanly() {
        set_ui_active(false);
        assert!(!global_mgr().lock().unwrap().ui_active.load(Ordering::SeqCst));
        set_ui_active(true);
        assert!(global_mgr().lock().unwrap().ui_active.load(Ordering::SeqCst));
    }

    #[test]
    fn drain_logs_after_pops_consumed_entries_only() {
        let mut tel = TelemetryState::default();
        tel.push_log("12:00:01".into(), "info", "first".into());
        tel.push_log("12:00:02".into(), "info", "second".into());
        tel.push_log("12:00:03".into(), "warn", "third".into());
        assert_eq!(tel.logs.len(), 3);

        assert!(tel.logs.drain_after(mio_os::process::SKIP_LOG_DRAIN).is_empty());
        assert_eq!(tel.logs.len(), 3);

        let batch = tel.logs.drain_after(1);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].message, "second");
        assert_eq!(batch[1].message, "third");
        assert!(tel.logs.is_empty());

        assert!(tel.logs.drain_after(3).is_empty());
    }

    #[test]
    fn slice_after_tail_overlap_deduplicates_reconnect_replays() {
        let tail: VecDeque<(i32, String)> = vec![
            (4, "alpha".to_string()),
            (4, "beta".to_string()),
            (4, "gamma".to_string()),
        ]
        .into();

        // Full match with new lines appended
        let full_with_new = vec![
            (4, "old".to_string()),
            (4, "alpha".to_string()),
            (4, "beta".to_string()),
            (4, "gamma".to_string()),
            (4, "delta".to_string()),
        ];
        assert_eq!(
            slice_after_tail_overlap(&tail, &full_with_new),
            &[(4, "delta".to_string())]
        );

        // No new logs since disconnect
        let exact_same = vec![
            (4, "alpha".to_string()),
            (4, "beta".to_string()),
            (4, "gamma".to_string()),
        ];
        assert!(slice_after_tail_overlap(&tail, &exact_same).is_empty());

        // Partial ring rotation: only suffix of tail remains at front of replay
        let partial_overlap = vec![
            (4, "beta".to_string()),
            (4, "gamma".to_string()),
            (4, "delta".to_string()),
        ];
        assert_eq!(
            slice_after_tail_overlap(&tail, &partial_overlap),
            &[(4, "delta".to_string())]
        );

        // Complete ring rotation: no overlap
        let disjoint = vec![(4, "delta".to_string()), (4, "epsilon".to_string())];
        assert_eq!(slice_after_tail_overlap(&tail, &disjoint), &disjoint[..]);

        // Repeated lines: matches the latest full tail occurrence
        let repeated_tail: VecDeque<(i32, String)> =
            vec![(4, "ping".to_string()), (4, "ping".to_string())].into();
        let repeated_incoming = vec![
            (4, "ping".to_string()),
            (4, "ping".to_string()),
            (4, "ping".to_string()),
            (4, "pong".to_string()),
        ];
        assert_eq!(
            slice_after_tail_overlap(&repeated_tail, &repeated_incoming),
            &[(4, "pong".to_string())]
        );

        // Startup stdout tail overlapping with SubscribeLog initial replay
        let pre_grpc: VecDeque<String> =
            ["l0", "l1", "l2", "l3", "l4"].into_iter().map(String::from).collect();
        let exact_replay: Vec<String> = ["l2", "l3", "l4"].into_iter().map(String::from).collect();
        assert_eq!(overlap_skip_len(&pre_grpc, &exact_replay), 3);

        let replay_with_new: Vec<String> =
            ["l2", "l3", "l4", "l5"].into_iter().map(String::from).collect();
        let skip = overlap_skip_len(&pre_grpc, &replay_with_new);
        assert_eq!(skip, 3);
        assert_eq!(&replay_with_new[skip..], &["l5".to_string()]);
    }
}
