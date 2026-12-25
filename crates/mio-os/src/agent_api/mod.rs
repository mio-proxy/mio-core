//! Localhost HTTP API + Thin Discovery Skill + Request History shared by MioBox and MioCat.
//!
//! Architecture matches `miopipe` (`ext/miowire-native/src/agent_api/`):
//! - Loopback-only HTTP/1.1 binding across dynamic brand-specific port ranges
//!   (`47340..=47349` for MioBox, `47350..=47359` for MioCat) or env override,
//!   protected against DNS rebinding & browser CSRF via strict loopback `Host`
//!   and `Origin` checks + per-process `instance_id`.
//! - Capability discovery (`/api/ai/health`, `/api/ai/scope`, `/api/ai/capabilities`,
//!   `/api/ai/capabilities/recommend?intent=...`, `/api/ai/capabilities/{name}`, `/api/ai/dsl`)
//!   plus two-phase `/api/ai/invoke?mode=dryRun` & `/api/ai/invoke`.
//! - Ultra-thin static `SKILL.md` + managed marker file across AI clients (`~/.agents`,
//!   `~/.claude`, `~/.codex`, `~/.cursor`, `~/.codeium/windsurf`, `~/.gemini`, custom dir).
//! - 100-entry redacted HTTP call history ring buffer (`ApiHistoryEntry`).

use std::collections::{HashMap, VecDeque};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod capabilities;
mod server;
mod skill;

pub use server::redact_value;
pub use skill::render_skill_markdown;

const HISTORY_CAPACITY: usize = 100;
const MAX_HISTORY_DETAIL_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;
const DISPATCH_TIMEOUT: Duration = Duration::from_secs(15);
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct AgentApiBrandConfig {
    pub service: &'static str,
    pub display_name: &'static str,
    pub app_id: &'static str,
    pub app_version: &'static str,
    pub port_start: u16,
    pub port_end: u16,
    pub env_port_var: &'static str,
    pub skill_name: &'static str,
    pub skill_marker: &'static str,
    pub skill_marker_file: &'static str,
    pub config_format: &'static str,
    pub kernel_types: &'static [&'static str],
}

const DEFAULT_BRAND: AgentApiBrandConfig = AgentApiBrandConfig {
    service: "miobox",
    display_name: "MioBox",
    app_id: "com.mioproxy.miobox",
    app_version: "0.1.0",
    port_start: 47340,
    port_end: 47349,
    env_port_var: "MIOBOX_AI_API_PORT",
    skill_name: "miobox",
    skill_marker: "miobox managed AI skill v1",
    skill_marker_file: ".miobox-skill",
    config_format: "singbox",
    kernel_types: &["sing-box"],
};

static BRAND: OnceLock<AgentApiBrandConfig> = OnceLock::new();
static DATA_DIR_OVERRIDE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

pub fn init_brand(cfg: AgentApiBrandConfig) {
    let _ = BRAND.set(cfg);
}

pub(crate) fn active_brand() -> &'static AgentApiBrandConfig {
    BRAND.get().unwrap_or(&DEFAULT_BRAND)
}

pub fn set_data_dir(dir: &str) {
    let slot = DATA_DIR_OVERRIDE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        let trimmed = dir.trim();
        *guard = if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        };
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTargetStatus {
    pub id: String,
    pub label: String,
    pub recommended: bool,
    pub detected: bool,
    pub installed: bool,
    pub current: bool,
    pub managed: bool,
    pub state: String,
    pub message: String,
    pub display_path: String,
    pub dir: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentApiStatus {
    pub service: String,
    pub enabled: bool,
    pub running: bool,
    pub bound_port: u32,
    pub port_range: String,
    pub base_url: String,
    pub instance_id: String,
    pub skill_installed: bool,
    pub skill_current: bool,
    pub skill_managed: bool,
    pub skill_state: String,
    pub skill_message: String,
    pub skill_dir: String,
    pub skill_path: String,
    pub skill_targets: Vec<SkillTargetStatus>,
    pub history_count: u32,
    pub history_seq: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentApiRequest {
    pub id: u32,
    pub tool: String,
    pub mode: String,
    pub args_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentApiActionResult {
    pub ok: bool,
    pub message: String,
    pub status: AgentApiStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiHistoryEntry {
    pub request_id: String,
    pub timestamp_ms: f64,
    pub method: String,
    pub route: String,
    pub capability: Option<String>,
    pub target: Option<String>,
    pub status: u32,
    pub duration_ms: u32,
    pub request_detail: String,
    pub response_detail: String,
}

struct ServerHandle {
    bound_port: u16,
    stop_flag: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

struct AgentState {
    initialized: bool,
    enabled: bool,
    instance_id: String,
    last_error: Option<String>,
    server: Option<ServerHandle>,
}

impl Default for AgentState {
    fn default() -> Self {
        Self {
            initialized: false,
            enabled: false,
            instance_id: String::new(),
            last_error: None,
            server: None,
        }
    }
}

pub(crate) struct DispatchReply {
    pub(crate) ok: bool,
    pub(crate) status_code: u16,
    pub(crate) error_code: String,
    pub(crate) payload_json: String,
}

struct DispatchHub {
    next_id: u32,
    pending: VecDeque<AgentApiRequest>,
    waiters: HashMap<u32, mpsc::SyncSender<DispatchReply>>,
}

struct QueueSync {
    hub: Mutex<DispatchHub>,
    cvar: Condvar,
}

struct HistoryRing {
    entries: VecDeque<ApiHistoryEntry>,
    seq: u32,
}

static STATE: OnceLock<Mutex<AgentState>> = OnceLock::new();
static QUEUE: OnceLock<QueueSync> = OnceLock::new();
static HISTORY: OnceLock<Mutex<HistoryRing>> = OnceLock::new();

fn state_lock() -> &'static Mutex<AgentState> {
    STATE.get_or_init(|| Mutex::new(AgentState::default()))
}

fn queue_sync() -> &'static QueueSync {
    QUEUE.get_or_init(|| QueueSync {
        hub: Mutex::new(DispatchHub {
            next_id: 1,
            pending: VecDeque::new(),
            waiters: HashMap::new(),
        }),
        cvar: Condvar::new(),
    })
}

fn history_lock() -> &'static Mutex<HistoryRing> {
    HISTORY.get_or_init(|| {
        Mutex::new(HistoryRing {
            entries: VecDeque::with_capacity(HISTORY_CAPACITY),
            seq: 0,
        })
    })
}

fn ensure_initialized(st: &mut AgentState) {
    if st.initialized {
        return;
    }
    st.enabled = false;
    st.instance_id = skill::random_hex(8);
    st.initialized = true;
}

pub(crate) fn current_instance_id() -> String {
    let mut guard = state_lock().lock().unwrap();
    ensure_initialized(&mut guard);
    guard.instance_id.clone()
}

pub(crate) fn record_history(entry: ApiHistoryEntry) {
    if let Ok(mut guard) = history_lock().lock() {
        if guard.entries.len() >= HISTORY_CAPACITY {
            guard.entries.pop_front();
        }
        guard.entries.push_back(entry);
        guard.seq = guard.seq.wrapping_add(1);
    }
}

pub fn get_history() -> Vec<ApiHistoryEntry> {
    history_lock()
        .lock()
        .map(|g| g.entries.iter().rev().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_history() -> AgentApiStatus {
    if let Ok(mut guard) = history_lock().lock() {
        guard.entries.clear();
        guard.seq = guard.seq.wrapping_add(1);
    }
    get_status()
}

fn history_counts() -> (u32, u32) {
    history_lock()
        .lock()
        .map(|g| (g.entries.len() as u32, g.seq))
        .unwrap_or((0, 0))
}

fn build_status(st: &AgentState) -> AgentApiStatus {
    let brand = active_brand();
    let bound_port = st.server.as_ref().map(|s| s.bound_port).unwrap_or(0);
    let running = st.server.is_some();
    let base_url = if bound_port > 0 {
        format!("http://127.0.0.1:{bound_port}")
    } else {
        format!("http://127.0.0.1:{}", brand.port_start)
    };
    let skill_targets = skill::inspect_all_skill_targets(None);
    let primary = &skill_targets[0];
    let (history_count, history_seq) = history_counts();

    AgentApiStatus {
        service: brand.service.to_owned(),
        enabled: st.enabled,
        running,
        bound_port: bound_port as u32,
        port_range: skill::active_port_range_label(),
        base_url,
        instance_id: st.instance_id.clone(),
        skill_installed: primary.installed,
        skill_current: primary.current,
        skill_managed: primary.managed,
        skill_state: primary.state.clone(),
        skill_message: primary.message.clone(),
        skill_dir: primary.dir.clone(),
        skill_path: primary.file.clone(),
        skill_targets,
        history_count,
        history_seq,
        last_error: st.last_error.clone(),
    }
}

pub fn get_status() -> AgentApiStatus {
    let mut guard = state_lock().lock().unwrap();
    ensure_initialized(&mut guard);
    build_status(&guard)
}

fn stop_server_handle(handle: Option<ServerHandle>) {
    if let Some(mut h) = handle {
        h.stop_flag.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", h.bound_port));
        if let Some(j) = h.join.take() {
            let _ = j.join();
        }
    }
    let qs = queue_sync();
    if let Ok(mut hub) = qs.hub.lock() {
        hub.pending.clear();
        for (_, tx) in hub.waiters.drain() {
            let _ = tx.send(DispatchReply {
                ok: false,
                status_code: 503,
                error_code: "server_stopped".to_owned(),
                payload_json: "本地 AI API 服务已停止".to_owned(),
            });
        }
    }
    qs.cvar.notify_all();
}

fn bind_first_available_port(ports: &[u16]) -> Result<(TcpListener, u16), String> {
    let mut errors = Vec::new();
    for &port in ports {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => {
                let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
                return Ok((listener, bound));
            }
            Err(e) => {
                errors.push(format!("{port}: {e}"));
            }
        }
    }
    Err(format!(
        "候选端口均不可用，无法监听本地回环地址（{}）",
        errors.join("; ")
    ))
}

fn start_server_on_candidates(ports: &[u16]) -> Result<ServerHandle, String> {
    let (listener, bound_port) = bind_first_available_port(ports)?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);
    let thread_name = format!("{}-agent-api", active_brand().service);

    let join = thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            for stream in listener.incoming() {
                if stop_clone.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    if stop_clone.load(Ordering::SeqCst) {
                        let _ = stream.shutdown(Shutdown::Both);
                        break;
                    }
                    thread::spawn(move || server::handle_client(stream, bound_port));
                }
            }
        })
        .map_err(|e| format!("创建 HTTP 监听线程失败: {e}"))?;

    Ok(ServerHandle {
        bound_port,
        stop_flag,
        join: Some(join),
    })
}

fn start_with_ports(ports: &[u16], enabled: bool, _persist: bool) -> AgentApiActionResult {
    let old_handle = {
        let mut guard = state_lock().lock().unwrap();
        ensure_initialized(&mut guard);
        guard.last_error = None;
        guard.enabled = enabled;
        guard.server.take()
    };
    stop_server_handle(old_handle);

    let mut bind_err: Option<String> = None;
    if enabled {
        match start_server_on_candidates(ports) {
            Ok(handle) => {
                let mut guard = state_lock().lock().unwrap();
                guard.server = Some(handle);
                guard.last_error = None;
            }
            Err(err) => {
                let mut guard = state_lock().lock().unwrap();
                guard.enabled = false;
                guard.last_error = Some(err.clone());
                bind_err = Some(err);
            }
        }
    }

    let final_status = get_status();

    if let Some(err) = bind_err {
        AgentApiActionResult {
            ok: false,
            message: err,
            status: final_status,
        }
    } else {
        let msg = if final_status.enabled {
            format!("本地 AI API 已启动于 {}", final_status.base_url)
        } else {
            "本地 AI API 服务已停止".to_owned()
        };
        AgentApiActionResult {
            ok: true,
            message: msg,
            status: final_status,
        }
    }
}

pub fn set_enabled(enabled: bool, persist: bool) -> AgentApiActionResult {
    let ports = skill::candidate_ports();
    start_with_ports(&ports, enabled, persist)
}

pub fn start_ephemeral() -> AgentApiActionResult {
    start_with_ports(&[0], true, false)
}

pub fn stop_ephemeral() -> AgentApiActionResult {
    set_enabled(false, false)
}

pub fn install_skill_target(target_id: &str) -> AgentApiActionResult {
    match skill::resolve_target_dir_by_id(target_id, None).and_then(|(spec, dir)| {
        let insp = skill::install_skill_at(&dir)?;
        Ok((spec.label, insp))
    }) {
        Ok((label, insp)) => AgentApiActionResult {
            ok: true,
            message: format!("{label}: {}（{}）", insp.message, insp.file.display()),
            status: get_status(),
        },
        Err(e) => AgentApiActionResult {
            ok: false,
            message: e,
            status: get_status(),
        },
    }
}

pub fn uninstall_skill_target(target_id: &str) -> AgentApiActionResult {
    match skill::resolve_target_dir_by_id(target_id, None).and_then(|(spec, dir)| {
        let insp = skill::uninstall_skill_at(&dir)?;
        Ok((spec.label, insp))
    }) {
        Ok((label, _)) => AgentApiActionResult {
            ok: true,
            message: format!("已从 {label} 移除托管 Skill"),
            status: get_status(),
        },
        Err(e) => AgentApiActionResult {
            ok: false,
            message: e,
            status: get_status(),
        },
    }
}

pub fn install_skill_to_custom_dir(base_dir: &str) -> AgentApiActionResult {
    match skill::resolve_custom_skill_dir(base_dir)
        .and_then(|dir| skill::install_skill_at(&dir))
    {
        Ok(insp) => AgentApiActionResult {
            ok: true,
            message: format!("已安装到 {}（{}）", insp.dir.display(), insp.message),
            status: get_status(),
        },
        Err(e) => AgentApiActionResult {
            ok: false,
            message: e,
            status: get_status(),
        },
    }
}

pub fn open_skill_dir(dir_path: &str) -> AgentApiActionResult {
    let trimmed = dir_path.trim();
    if trimmed.is_empty() {
        return AgentApiActionResult {
            ok: false,
            message: "Skill 目录路径为空".to_owned(),
            status: get_status(),
        };
    }
    match crate::privilege::open_directory(trimmed) {
        Ok(()) => AgentApiActionResult {
            ok: true,
            message: format!("已打开目录 {trimmed}"),
            status: get_status(),
        },
        Err(e) => AgentApiActionResult {
            ok: false,
            message: e,
            status: get_status(),
        },
    }
}

pub(crate) fn enqueue_and_wait(tool: String, mode: String, args_json: String) -> DispatchReply {
    let qs = queue_sync();
    let (id, rx) = {
        let mut hub = qs.hub.lock().unwrap();
        let id = hub.next_id;
        hub.next_id = hub.next_id.wrapping_add(1).max(1);
        let (tx, rx) = mpsc::sync_channel(1);
        hub.waiters.insert(id, tx);
        hub.pending.push_back(AgentApiRequest {
            id,
            tool,
            mode,
            args_json,
        });
        qs.cvar.notify_one();
        (id, rx)
    };

    match rx.recv_timeout(DISPATCH_TIMEOUT) {
        Ok(reply) => reply,
        Err(_) => {
            if let Ok(mut hub) = qs.hub.lock() {
                hub.waiters.remove(&id);
                hub.pending.retain(|r| r.id != id);
            }
            DispatchReply {
                ok: false,
                status_code: 504,
                error_code: "dispatch_timeout".to_owned(),
                payload_json: "等待应用主线程处理请求超时（15s）".to_owned(),
            }
        }
    }
}

pub fn pop_next_request_blocking() -> Option<AgentApiRequest> {
    let qs = queue_sync();
    let guard = qs.hub.lock().ok()?;
    let (mut guard, _) = qs
        .cvar
        .wait_timeout_while(guard, Duration::from_millis(400), |h| h.pending.is_empty())
        .ok()?;
    guard.pending.pop_front()
}

pub fn respond(id: u32, ok: bool, status_code: u16, error_code: &str, payload_json: &str) {
    let qs = queue_sync();
    let waiter = qs.hub.lock().ok().and_then(|mut h| h.waiters.remove(&id));
    if let Some(tx) = waiter {
        let _ = tx.send(DispatchReply {
            ok,
            status_code,
            error_code: error_code.to_owned(),
            payload_json: payload_json.to_owned(),
        });
    }
}

pub fn local_http_call_sync(
    port: u16,
    custom_host_header: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> String {
    server::local_http_call_sync(port, custom_host_header, method, path, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn parse_resp(raw: &str) -> Value {
        serde_json::from_str(raw).expect("valid http wrapper json")
    }

    fn temp_dir(prefix: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}_{nonce}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn candidate_ports_respects_override_and_defaults() {
        assert_eq!(
            skill::candidate_ports_from_override(Some("49123")),
            vec![49123]
        );
        assert_eq!(
            skill::candidate_ports_from_override(Some("80")),
            (47340..=47349).collect::<Vec<_>>()
        );
        assert_eq!(
            skill::candidate_ports_from_override(Some("not-a-port")),
            (47340..=47349).collect::<Vec<_>>()
        );
    }

    #[test]
    fn redact_value_masks_sensitive_keys_recursively() {
        let input = json!({
            "name": "my-profile",
            "password": "secret-password",
            "nested": {
                "uuid": "11111111-2222-3333-4444-555555555555",
                "api_key": "sk-test",
                "secretKey": "s3-secret",
                "token": "tok-123",
                "host": "example.com"
            },
            "entries": [
                { "name": "Authorization", "value": "Bearer xyz" },
                { "name": "region", "value": "us-east-1" }
            ]
        });
        let redacted = redact_value(&input);
        assert_eq!(redacted["name"], "my-profile");
        assert_eq!(redacted["password"], "***");
        assert_eq!(redacted["nested"]["uuid"], "***");
        assert_eq!(redacted["nested"]["api_key"], "***");
        assert_eq!(redacted["nested"]["secretKey"], "***");
        assert_eq!(redacted["nested"]["token"], "***");
        assert_eq!(redacted["nested"]["host"], "example.com");
        assert_eq!(redacted["entries"][0]["value"], "***");
        assert_eq!(redacted["entries"][1]["value"], "us-east-1");
    }

    #[test]
    fn skill_four_states_install_outdated_unmanaged_uninstall() {
        let root = temp_dir("mio_agent_skill_test");
        let dir = root.join("skills").join("miobox");

        let s0 = skill::inspect_skill_at(&dir);
        assert_eq!(s0.state, "not_installed");
        assert!(!s0.installed);

        let s1 = skill::install_skill_at(&dir).unwrap();
        assert_eq!(s1.state, "current");
        assert!(s1.installed && s1.current && s1.managed);

        fs::write(dir.join("SKILL.md"), "# old managed version\n").unwrap();
        let s2 = skill::inspect_skill_at(&dir);
        assert_eq!(s2.state, "outdated");
        assert!(s2.installed && !s2.current && s2.managed);

        let s3 = skill::install_skill_at(&dir).unwrap();
        assert_eq!(s3.state, "current");

        skill::uninstall_skill_at(&dir).unwrap();
        let s4 = skill::inspect_skill_at(&dir);
        assert_eq!(s4.state, "not_installed");

        // Unmanaged existing skill must not be overwritten or deleted
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), "# user custom skill\n").unwrap();
        let s5 = skill::inspect_skill_at(&dir);
        assert_eq!(s5.state, "unmanaged");
        assert!(skill::install_skill_at(&dir).is_err());
        assert!(skill::uninstall_skill_at(&dir).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn http_server_discovery_security_and_dispatch_work() {
        let started = start_ephemeral();
        assert!(started.ok, "{}", started.message);
        let port = started.status.bound_port as u16;
        let inst = started.status.instance_id.clone();

        // 0. Root descriptor
        let root = parse_resp(&local_http_call_sync(port, None, "GET", "/api/ai", ""));
        assert_eq!(root["status"], 200);
        assert_eq!(root["body"]["ok"], true);
        assert_eq!(root["body"]["data"]["service"], active_brand().service);

        // 1. Health check
        let health = parse_resp(&local_http_call_sync(port, None, "GET", "/api/ai/health", ""));
        assert_eq!(health["status"], 200);
        assert_eq!(health["body"]["ok"], true);
        assert_eq!(health["body"]["data"]["service"], active_brand().service);
        assert_eq!(health["body"]["data"]["instance_id"], inst);

        // 2. Host DNS-rebinding rejection
        let bad_host = parse_resp(&local_http_call_sync(
            port,
            Some("evil.example.com"),
            "GET",
            "/api/ai/health",
            "",
        ));
        assert_eq!(bad_host["status"], 403);
        assert_eq!(bad_host["body"]["error"]["code"], "forbidden_host");

        // 3. Origin CSRF rejection
        let origin_status = {
            use std::io::{Read, Write};
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let req = format!(
                "GET /api/ai/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            resp.lines().next().unwrap_or("").to_owned()
        };
        assert!(origin_status.contains("403"), "got: {origin_status}");

        // 4. Capabilities, recommend, detail, dsl
        let caps = parse_resp(&local_http_call_sync(
            port,
            None,
            "GET",
            "/api/ai/capabilities",
            "",
        ));
        assert_eq!(caps["status"], 200);
        assert!(caps["body"]["data"]["capabilities"].as_array().unwrap().len() >= 30);

        let rec = parse_resp(&local_http_call_sync(
            port,
            None,
            "GET",
            "/api/ai/capabilities/recommend?intent=dns",
            "",
        ));
        assert_eq!(rec["status"], 200);
        assert!(
            rec["body"]["data"]["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "update_dns_override")
        );

        let detail = parse_resp(&local_http_call_sync(
            port,
            None,
            "GET",
            "/api/ai/capabilities/add_custom_rule",
            "",
        ));
        assert_eq!(detail["status"], 200);
        assert_eq!(detail["body"]["data"]["name"], "add_custom_rule");

        let dsl = parse_resp(&local_http_call_sync(port, None, "GET", "/api/ai/dsl", ""));
        assert_eq!(dsl["status"], 200);

        // 5. Instance mismatch -> 409
        let mismatch = parse_resp(&local_http_call_sync(
            port,
            None,
            "POST",
            "/api/ai/invoke",
            &json!({
                "instance_id": "deadbeefdeadbeef",
                "capability": "get_status",
                "arguments": {}
            })
            .to_string(),
        ));
        assert_eq!(mismatch["status"], 409);
        assert_eq!(mismatch["body"]["error"]["code"], "instance_mismatch");

        // 6. Unknown capability -> 404
        let unknown = parse_resp(&local_http_call_sync(
            port,
            None,
            "POST",
            "/api/ai/invoke",
            &json!({
                "instance_id": inst,
                "capability": "does_not_exist",
                "arguments": {}
            })
            .to_string(),
        ));
        assert_eq!(unknown["status"], 404);
        assert_eq!(unknown["body"]["error"]["code"], "capability_not_found");

        // 7. Live dispatch roundtrip (scope + invoke) with secret redaction check
        let responder = thread::spawn(|| {
            if let Some(req) = pop_next_request_blocking() {
                assert_eq!(req.tool, "get_status");
                assert_eq!(req.mode, "dryRun");
                respond(
                    req.id,
                    true,
                    200,
                    "",
                    &json!({ "valid": true, "capability": "get_status" }).to_string(),
                );
            }
        });
        let invoked = parse_resp(&local_http_call_sync(
            port,
            None,
            "POST",
            "/api/ai/invoke?mode=dryRun",
            &json!({
                "instance_id": inst,
                "capability": "get_status",
                "arguments": {
                    "password": "super-secret-value",
                    "token": "tok-999-secret"
                }
            })
            .to_string(),
        ));
        responder.join().unwrap();
        assert_eq!(invoked["status"], 200);
        assert_eq!(invoked["body"]["data"]["valid"], true);

        // 8. History recorded & redaction applied & clear_history works
        let hist = get_history();
        assert!(!hist.is_empty());
        let invoke_entry = hist
            .iter()
            .find(|e| e.capability.as_deref() == Some("get_status"))
            .expect("invoke history entry");
        assert!(!invoke_entry.request_detail.contains("super-secret-value"));
        assert!(!invoke_entry.request_detail.contains("tok-999-secret"));
        assert!(invoke_entry.request_detail.contains("***"));

        let cleared = clear_history();
        assert_eq!(cleared.history_count, 0);
        assert!(get_history().is_empty());

        let stopped = stop_ephemeral();
        assert!(stopped.ok);
        assert!(!stopped.status.running);
    }

    #[test]
    fn capabilities_catalog_is_complete_and_well_formed() {
        let caps = capabilities::capabilities();
        assert_eq!(caps.len(), 53);

        let mut seen = std::collections::HashSet::new();
        let brand = active_brand();
        for cap in caps {
            assert!(seen.insert(cap.name), "duplicate capability: {}", cap.name);
            assert!(!cap.category.trim().is_empty());
            assert!(!cap.summary.trim().is_empty());
            assert!(!cap.keywords.trim().is_empty());

            let detail = capabilities::capability_detail_json(cap.name, brand)
                .unwrap_or_else(|| panic!("missing detail for {}", cap.name));
            assert_eq!(detail["name"], cap.name);
            assert!(detail["parameters"].is_object());
        }

        let check_rec = |intent: &str, expected: &[&str]| {
            let list = capabilities::recommend_capabilities_json(intent, brand);
            let names: Vec<&str> = list
                .as_array()
                .expect("array")
                .iter()
                .filter_map(|item| item["name"].as_str())
                .collect();
            for exp in expected {
                assert!(
                    names.contains(exp),
                    "intent '{intent}' missing '{exp}' in {names:?}"
                );
            }
        };

        check_rec("kernel update", &["check_kernel_update", "install_latest_kernel"]);
        check_rec("规则", &["add_custom_rule"]);
        check_rec("导入 订阅", &["import_profile"]);
        check_rec("dns", &["update_dns_override"]);
        check_rec("策略组", &["list_proxy_groups", "select_proxy"]);
    }

    #[test]
    fn render_skill_markdown_reflects_brand_config() {
        let brand = active_brand();
        let md = render_skill_markdown();
        assert!(md.contains(brand.service));
        assert!(md.contains(brand.env_port_var));
        assert!(md.contains("/api/ai/health"));
        assert!(md.contains("/api/ai/capabilities/recommend"));
        assert!(md.contains("/api/ai/invoke"));
    }
}
