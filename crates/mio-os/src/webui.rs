use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const OFFICIAL_DASHBOARD_ORIGIN: &str = "https://sing-box-dashboard.sagernet.org";
const PREFERRED_BOOTSTRAP_PORT: u16 = 9092;
const DASHBOARD_SERVER_ID: &str = "mio-local";
const MAX_REQUEST_HEADER_BYTES: usize = 16 * 1024;
const MAX_CACHED_ASSETS: usize = 96;
const INDEX_CACHE_TTL: Duration = Duration::from_secs(300);
const ASSET_CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebUiBootstrapEndpoint {
    pub url: String,
    pub port: u16,
}

#[derive(Debug, Clone)]
struct WebUiConfig {
    api_host: String,
    api_port: u16,
    api_secret: String,
    display_name: String,
}

#[derive(Debug, Clone)]
struct CachedAsset {
    content_type: String,
    body: Vec<u8>,
    expires_at: Instant,
}

struct WebUiServerState {
    port: u16,
    config: RwLock<WebUiConfig>,
    cache: Mutex<HashMap<String, CachedAsset>>,
    agent: ureq::Agent,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DashboardServerEntry<'a> {
    id: &'a str,
    name: &'a str,
    url: String,
    secret: &'a str,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DashboardServersState<'a> {
    servers: [DashboardServerEntry<'a>; 1],
    active_id: &'a str,
}

static WEBUI_SERVER: OnceLock<Arc<WebUiServerState>> = OnceLock::new();

fn normalize_api_host(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed == "0.0.0.0"
        || trimmed == "::"
        || trimmed == "[::]"
    {
        "127.0.0.1".to_string()
    } else {
        trimmed.trim_matches(|c| c == '[' || c == ']').to_string()
    }
}

fn normalize_display_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "MioBox".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn normalize_request_target(raw_target: &str) -> Option<String> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path_only = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let after_scheme = trimmed.split_once("://")?.1;
        match after_scheme.find('/') {
            Some(idx) => &after_scheme[idx..],
            None => "/",
        }
    } else if trimmed.starts_with('/') {
        trimmed
    } else {
        return None;
    };

    if path_only.contains("..") {
        return None;
    }
    if path_only == "/index.html" {
        return Some("/".to_string());
    }
    Some(path_only.to_string())
}

fn build_bootstrap_script(config: &WebUiConfig) -> String {
    let host_formatted = if config.api_host.contains(':') {
        format!("[{}]", config.api_host)
    } else {
        config.api_host.clone()
    };
    let state = DashboardServersState {
        servers: [DashboardServerEntry {
            id: DASHBOARD_SERVER_ID,
            name: &config.display_name,
            url: format!("{host_formatted}:{}", config.api_port),
            secret: &config.api_secret,
        }],
        active_id: DASHBOARD_SERVER_ID,
    };
    let json = serde_json::to_string(&state)
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/");

    format!(
        r#"<script>
(function () {{
  try {{
    var key = "sing-box-dashboard.servers";
    var next = {json};
    localStorage.setItem(key, JSON.stringify(next));
  }} catch (_) {{}}
}})();
</script>
"#
    )
}

pub fn inject_dashboard_storage(html: &str, api_host: &str, api_port: u16, api_secret: &str, display_name: &str) -> String {
    let config = WebUiConfig {
        api_host: normalize_api_host(api_host),
        api_port,
        api_secret: api_secret.to_string(),
        display_name: normalize_display_name(display_name),
    };
    let injection = build_bootstrap_script(&config);
    let lower = html.to_ascii_lowercase();
    if let Some(idx) = lower.find("<script type=\"module\"") {
        let mut out = String::with_capacity(html.len() + injection.len());
        out.push_str(&html[..idx]);
        out.push_str(&injection);
        out.push_str(&html[idx..]);
        return out;
    }
    if let Some(idx) = lower.find("</head>") {
        let mut out = String::with_capacity(html.len() + injection.len());
        out.push_str(&html[..idx]);
        out.push_str(&injection);
        out.push_str(&html[idx..]);
        return out;
    }
    format!("{injection}{html}")
}

fn bind_bootstrap_listener() -> Result<(TcpListener, u16), String> {
    if let Ok(listener) = TcpListener::bind(("127.0.0.1", PREFERRED_BOOTSTRAP_PORT)) {
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed reading WebUI bootstrap port: {e}"))?
            .port();
        return Ok((listener, port));
    }
    let fallback_port = crate::net::find_free_loopback_port(PREFERRED_BOOTSTRAP_PORT, &[]);
    let listener = TcpListener::bind(("127.0.0.1", fallback_port))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .map_err(|e| format!("Failed binding WebUI bootstrap listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading WebUI bootstrap port: {e}"))?
        .port();
    Ok((listener, port))
}

fn build_upstream_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn get_or_init_server(initial_config: WebUiConfig) -> Result<Arc<WebUiServerState>, String> {
    if let Some(existing) = WEBUI_SERVER.get() {
        return Ok(existing.clone());
    }

    let (listener, port) = bind_bootstrap_listener()?;
    let state = Arc::new(WebUiServerState {
        port,
        config: RwLock::new(initial_config),
        cache: Mutex::new(HashMap::new()),
        agent: build_upstream_agent(),
    });

    match WEBUI_SERVER.set(state.clone()) {
        Ok(()) => {
            let runner_state = state.clone();
            std::thread::Builder::new()
                .name("mio-webui-bootstrap".to_string())
                .spawn(move || accept_loop(listener, runner_state))
                .map_err(|e| format!("Failed starting WebUI bootstrap thread: {e}"))?;
            Ok(state)
        }
        Err(_) => Ok(WEBUI_SERVER
            .get()
            .expect("WEBUI_SERVER initialized")
            .clone()),
    }
}

pub fn configure_singbox_dashboard(
    api_host: &str,
    api_port: u16,
    api_secret: &str,
    display_name: &str,
) -> Result<WebUiBootstrapEndpoint, String> {
    if api_port == 0 {
        return Err("API port must be greater than 0".to_string());
    }
    let next_config = WebUiConfig {
        api_host: normalize_api_host(api_host),
        api_port,
        api_secret: api_secret.to_string(),
        display_name: normalize_display_name(display_name),
    };
    let state = get_or_init_server(next_config.clone())?;
    if let Ok(mut guard) = state.config.write() {
        *guard = next_config;
    }
    Ok(WebUiBootstrapEndpoint {
        url: format!("http://127.0.0.1:{}/", state.port),
        port: state.port,
    })
}

fn accept_loop(listener: TcpListener, state: Arc<WebUiServerState>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        let req_state = state.clone();
        std::thread::spawn(move || {
            let _ = handle_connection(stream, &req_state);
        });
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buf.len() >= MAX_REQUEST_HEADER_BYTES {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let first_line = text.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let raw_target = parts.next()?;
    let target = normalize_request_target(raw_target)?;
    Some((method, target))
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !head_only && !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn fetch_upstream_asset(state: &WebUiServerState, target: &str) -> Result<(String, Vec<u8>), String> {
    let now = Instant::now();
    if let Ok(cache) = state.cache.lock()
        && let Some(cached) = cache.get(target)
        && cached.expires_at > now
    {
        return Ok((cached.content_type.clone(), cached.body.clone()));
    }

    let upstream_url = format!("{OFFICIAL_DASHBOARD_ORIGIN}{target}");
    let resp = state
        .agent
        .get(&upstream_url)
        .call()
        .map_err(|e| format!("Upstream dashboard request failed ({upstream_url}): {e}"))?;

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Upstream dashboard returned HTTP {status} for {target}"));
    }

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(if target == "/" {
            "text/html; charset=utf-8"
        } else {
            "application/octet-stream"
        })
        .to_string();

    let mut body = Vec::new();
    resp.into_body()
        .into_reader()
        .take(16 * 1024 * 1024)
        .read_to_end(&mut body)
        .map_err(|e| format!("Failed reading upstream dashboard body: {e}"))?;

    let ttl = if target == "/" || content_type.to_ascii_lowercase().contains("text/html") {
        INDEX_CACHE_TTL
    } else {
        ASSET_CACHE_TTL
    };

    if let Ok(mut cache) = state.cache.lock() {
        if cache.len() >= MAX_CACHED_ASSETS {
            cache.clear();
        }
        cache.insert(
            target.to_string(),
            CachedAsset {
                content_type: content_type.clone(),
                body: body.clone(),
                expires_at: Instant::now() + ttl,
            },
        );
    }

    Ok((content_type, body))
}

fn handle_connection(mut stream: TcpStream, state: &WebUiServerState) -> std::io::Result<()> {
    let Some((method, target)) = read_http_request(&mut stream) else {
        return write_http_response(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", b"Bad Request", false);
    };
    if method != "GET" && method != "HEAD" {
        return write_http_response(&mut stream, "405 Method Not Allowed", "text/plain; charset=utf-8", b"Method Not Allowed", false);
    }
    let head_only = method == "HEAD";

    match fetch_upstream_asset(state, &target) {
        Ok((content_type, body)) => {
            if target == "/" || content_type.to_ascii_lowercase().contains("text/html") {
                let html = String::from_utf8_lossy(&body);
                let cfg = state
                    .config
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or(WebUiConfig {
                        api_host: "127.0.0.1".to_string(),
                        api_port: 9090,
                        api_secret: String::new(),
                        display_name: "MioBox".to_string(),
                    });
                let injected = inject_dashboard_storage(
                    &html,
                    &cfg.api_host,
                    cfg.api_port,
                    &cfg.api_secret,
                    &cfg.display_name,
                );
                write_http_response(
                    &mut stream,
                    "200 OK",
                    "text/html; charset=utf-8",
                    injected.as_bytes(),
                    head_only,
                )
            } else {
                write_http_response(&mut stream, "200 OK", &content_type, &body, head_only)
            }
        }
        Err(err) => write_http_response(
            &mut stream,
            "502 Bad Gateway",
            "text/plain; charset=utf-8",
            err.as_bytes(),
            head_only,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_targets_and_hosts_safely() {
        assert_eq!(normalize_request_target("/"), Some("/".to_string()));
        assert_eq!(normalize_request_target("/index.html"), Some("/".to_string()));
        assert_eq!(
            normalize_request_target("/assets/app.js?v=1"),
            Some("/assets/app.js?v=1".to_string())
        );
        assert_eq!(normalize_request_target("/../secret"), None);
        assert_eq!(normalize_api_host("0.0.0.0"), "127.0.0.1");
        assert_eq!(normalize_api_host(""), "127.0.0.1");
        assert_eq!(normalize_api_host("127.0.0.1"), "127.0.0.1");
    }

    #[test]
    fn injects_singbox_dashboard_servers_into_html() {
        let html = "<!doctype html><html><head><script type=\"module\" src=\"/app.js\"></script></head><body></body></html>";
        let out = inject_dashboard_storage(html, "0.0.0.0", 9090, "sec</script>ret", "MioBox");
        assert!(out.contains("sing-box-dashboard.servers"));
        assert!(out.contains("\"url\":\"127.0.0.1:9090\""));
        assert!(out.contains("\"activeId\":\"mio-local\""));
        assert!(out.contains("sec<\\/script>ret"));
        let script_idx = out.find("sing-box-dashboard.servers").unwrap();
        let module_idx = out.find("<script type=\"module\"").unwrap();
        assert!(script_idx < module_idx);
    }

    #[test]
    fn local_server_serves_cached_injected_html() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut cache = HashMap::new();
        cache.insert(
            "/".to_string(),
            CachedAsset {
                content_type: "text/html; charset=utf-8".to_string(),
                body: b"<html><head></head><body>ok</body></html>".to_vec(),
                expires_at: Instant::now() + Duration::from_secs(60),
            },
        );
        let state = Arc::new(WebUiServerState {
            port,
            config: RwLock::new(WebUiConfig {
                api_host: "127.0.0.1".to_string(),
                api_port: 9091,
                api_secret: "tok123".to_string(),
                display_name: "MioBox".to_string(),
            }),
            cache: Mutex::new(cache),
            agent: build_upstream_agent(),
        });

        let server_state = state.clone();
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let _ = handle_connection(stream, &server_state);
            }
        });

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("sing-box-dashboard.servers"));
        assert!(resp.contains("127.0.0.1:9091"));
        assert!(resp.contains("tok123"));
    }
}
