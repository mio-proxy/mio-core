use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeTarget {
    pub id: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub id: String,
    pub latency_ms: Option<u32>,
}

fn build_probe_agent(proxy_port: Option<u16>, timeout_ms: u32) -> Result<ureq::Agent, String> {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(timeout_ms.max(500) as u64)))
        .http_status_as_error(false);

    if let Some(port) = proxy_port
        && port > 0
    {
        let proxy = ureq::Proxy::new(&format!("http://127.0.0.1:{port}"))
            .map_err(|e| format!("Invalid local proxy URI: {e}"))?;
        builder = builder.proxy(Some(proxy));
    }

    Ok(builder.build().into())
}

fn probe_single_target(agent: &ureq::Agent, url: &str, total_budget: Duration) -> Option<u32> {
    let overall_start = Instant::now();
    let resp = agent
        .head(url)
        .header("User-Agent", "mio-proxy/1.0")
        .header("Connection", "keep-alive")
        .call()
        .ok()?;
    let first_ms = (overall_start.elapsed().as_millis() as u32).max(1);
    if !(200..500).contains(&resp.status().as_u16()) {
        let _ = resp.into_body().read_to_vec();
        return None;
    }
    let closes_conn = resp
        .headers()
        .get("connection")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("close"));
    let _ = resp.into_body().read_to_vec();

    if closes_conn || total_budget.saturating_sub(overall_start.elapsed()) < Duration::from_millis(400)
    {
        return Some(first_ms);
    }

    // Measure 1-RTT on the warmed Keep-Alive socket (unified-delay semantics)
    let rtt_start = Instant::now();
    if let Ok(resp2) = agent
        .head(url)
        .header("User-Agent", "mio-proxy/1.0")
        .header("Connection", "keep-alive")
        .call()
    {
        let rtt_ms = (rtt_start.elapsed().as_millis() as u32).max(1);
        let status2 = resp2.status().as_u16();
        let _ = resp2.into_body().read_to_vec();
        if (200..500).contains(&status2) {
            return Some(rtt_ms);
        }
    }

    Some(first_ms)
}

pub fn probe_connectivity(
    targets: Vec<ProbeTarget>,
    proxy_port: Option<u16>,
    timeout_ms: u32,
) -> Vec<ProbeResult> {
    let total_budget = Duration::from_millis(timeout_ms.max(500) as u64);
    let agent = match build_probe_agent(proxy_port, timeout_ms) {
        Ok(a) => a,
        Err(_) => {
            return targets
                .into_iter()
                .map(|t| ProbeResult {
                    id: t.id,
                    latency_ms: None,
                })
                .collect();
        }
    };

    std::thread::scope(|scope| {
        let handles: Vec<_> = targets
            .into_iter()
            .map(|target| {
                let agent_ref = &agent;
                scope.spawn(move || {
                    let latency_ms = probe_single_target(agent_ref, &target.url, total_budget);
                    ProbeResult {
                        id: target.id,
                        latency_ms,
                    }
                })
            })
            .collect();

        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .collect()
    })
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FetchedSubscription {
    pub content: String,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<u64>,
    pub web_page_url: Option<String>,
    pub update_interval_hours: Option<u32>,
    pub suggested_name: Option<String>,
}

pub fn parse_subscription_userinfo(header: &str) -> (Option<u64>, Option<u64>, Option<u64>, Option<u64>) {
    let mut upload = None;
    let mut download = None;
    let mut total = None;
    let mut expire = None;
    for part in header.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        let parsed = val.parse::<u64>().ok().or_else(|| {
            val.parse::<f64>().ok().and_then(|f| {
                if f.is_finite() && f >= 0.0 {
                    Some(f.round() as u64)
                } else {
                    None
                }
            })
        });
        match key.as_str() {
            "upload" => upload = parsed,
            "download" => download = parsed,
            "total" => total = parsed,
            "expire" => expire = parsed,
            _ => {}
        }
    }
    (upload, download, total, expire)
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn parse_content_disposition_filename(header: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    for part in header.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let raw_val = trimmed.split_once('=').map(|(_, v)| v.trim())?;
            let encoded = if let Some((_, rest)) = raw_val.split_once("''") {
                rest
            } else {
                raw_val
            };
            let decoded = percent_decode_utf8(encoded.trim_matches('"').trim());
            let clean = decoded.trim().to_owned();
            if !clean.is_empty() {
                return Some(clean);
            }
        } else if lower.starts_with("filename=") {
            let raw_val = trimmed
                .split_once('=')
                .map(|(_, v)| v.trim().trim_matches('"').trim())?;
            if !raw_val.is_empty() {
                fallback = Some(raw_val.to_owned());
            }
        }
    }
    fallback
}

pub fn fetch_subscription(
    url: &str,
    proxy_port: Option<u16>,
    timeout_ms: u32,
    user_agent: Option<&str>,
) -> Result<FetchedSubscription, String> {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(timeout_ms.max(1000) as u64)));

    if let Some(port) = proxy_port
        && port > 0
    {
        let proxy = ureq::Proxy::new(&format!("http://127.0.0.1:{port}"))
            .map_err(|e| format!("Invalid local proxy URI: {e}"))?;
        builder = builder.proxy(Some(proxy));
    }

    let agent: ureq::Agent = builder.build().into();
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("mio-proxy/1.0");

    let mut resp = agent
        .get(url.trim())
        .header("User-Agent", ua)
        .call()
        .map_err(|e| format!("Fetch failed: {e}"))?;

    let header_str = |name: &str| -> Option<String> {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };

    let (upload, download, total, expire) = header_str("subscription-userinfo")
        .map(|h| parse_subscription_userinfo(&h))
        .unwrap_or((None, None, None, None));

    let web_page_url = header_str("profile-web-page-url").filter(|u| {
        let low = u.to_ascii_lowercase();
        low.starts_with("http://") || low.starts_with("https://")
    });
    let update_interval_hours = header_str("profile-update-interval")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&h| h > 0);
    let suggested_name = header_str("content-disposition")
        .and_then(|h| parse_content_disposition_filename(&h));

    let content = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading response body: {e}"))?;

    Ok(FetchedSubscription {
        content,
        upload,
        download,
        total,
        expire,
        web_page_url,
        update_interval_hours,
        suggested_name,
    })
}

pub fn fetch_url_text(
    url: &str,
    proxy_port: Option<u16>,
    timeout_ms: u32,
    user_agent: Option<&str>,
) -> Result<String, String> {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(timeout_ms.max(1000) as u64)));

    if let Some(port) = proxy_port
        && port > 0
    {
        let proxy = ureq::Proxy::new(&format!("http://127.0.0.1:{port}"))
            .map_err(|e| format!("Invalid local proxy URI: {e}"))?;
        builder = builder.proxy(Some(proxy));
    }

    let agent: ureq::Agent = builder.build().into();
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("mio-proxy/1.0");

    let mut resp = agent
        .get(url.trim())
        .header("User-Agent", ua)
        .call()
        .map_err(|e| format!("Fetch failed: {e}"))?;

    resp.body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading response body: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn read_http_request(stream: &mut std::net::TcpStream) -> bool {
        let mut buf = [0u8; 4096];
        let mut total = 0usize;
        loop {
            match stream.read(&mut buf[total..]) {
                Ok(0) => return false,
                Ok(n) => {
                    total += n;
                    if buf[..total].windows(4).any(|w| w == b"\r\n\r\n") {
                        return true;
                    }
                    if total >= buf.len() {
                        return true;
                    }
                }
                Err(_) => return false,
            }
        }
    }

    #[test]
    fn reuses_keep_alive_connection_and_measures_second_rtt() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let accept_count = Arc::new(AtomicUsize::new(0));
        let request_count = Arc::new(AtomicUsize::new(0));
        let ac = accept_count.clone();
        let rc = request_count.clone();

        let srv = std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                ac.fetch_add(1, Ordering::SeqCst);
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                while read_http_request(&mut stream) {
                    let req_idx = rc.fetch_add(1, Ordering::SeqCst);
                    if req_idx == 0 {
                        std::thread::sleep(Duration::from_millis(120));
                    }
                    let resp = "HTTP/1.1 204 No Content\r\nConnection: keep-alive\r\nContent-Length: 0\r\n\r\n";
                    if stream.write_all(resp.as_bytes()).is_err() {
                        break;
                    }
                    if rc.load(Ordering::SeqCst) >= 2 {
                        break;
                    }
                }
                if rc.load(Ordering::SeqCst) >= 2 {
                    break;
                }
            }
        });

        let results = probe_connectivity(
            vec![ProbeTarget {
                id: "ka".to_string(),
                url: format!("http://{addr}/generate_204"),
            }],
            None,
            4500,
        );
        let _ = srv.join();

        assert_eq!(accept_count.load(Ordering::SeqCst), 1);
        assert_eq!(request_count.load(Ordering::SeqCst), 2);
        let latency = results[0].latency_ms.expect("expected Keep-Alive RTT");
        assert!(
            latency < 100,
            "expected second 1-RTT < 100ms after 120ms warmup, got {latency}ms"
        );
    }

    #[test]
    fn falls_back_to_first_latency_when_server_closes_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let request_count = Arc::new(AtomicUsize::new(0));
        let rc = request_count.clone();

        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                if read_http_request(&mut stream) {
                    rc.fetch_add(1, Ordering::SeqCst);
                    let resp =
                        "HTTP/1.1 204 No Content\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let results = probe_connectivity(
            vec![ProbeTarget {
                id: "close".to_string(),
                url: format!("http://{addr}/generate_204"),
            }],
            None,
            4500,
        );
        let _ = srv.join();

        assert_eq!(request_count.load(Ordering::SeqCst), 1);
        assert!(results[0].latency_ms.is_some());
    }

    #[test]
    fn parses_subscription_userinfo_and_content_disposition() {
        let (u, d, t, e) = parse_subscription_userinfo(
            "upload=1024; download=2048; total=1048576; expire=1799999999",
        );
        assert_eq!((u, d, t, e), (Some(1024), Some(2048), Some(1048576), Some(1799999999)));

        assert_eq!(
            parse_content_disposition_filename("attachment; filename*=UTF-8''%E6%9C%BA%E5%9C%BA%E8%AE%A2%E9%98%85.yaml"),
            Some("机场订阅.yaml".to_owned())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=\"demo.yaml\""),
            Some("demo.yaml".to_owned())
        );
    }

    #[test]
    fn fetch_subscription_extracts_headers_and_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                if read_http_request(&mut stream) {
                    let body = "mixed-port: 7890\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nSubscription-Userinfo: upload=10; download=20; total=100; expire=1800000000\r\nProfile-Web-Page-Url: https://panel.example.com\r\nProfile-Update-Interval: 12\r\nContent-Disposition: attachment; filename*=UTF-8''My%20Sub.yaml\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        let sub = fetch_subscription(&format!("http://{addr}/sub"), None, 3000, Some("MioCat/1.0")).unwrap();
        let _ = srv.join();
        assert_eq!(sub.content, "mixed-port: 7890\n");
        assert_eq!(sub.upload, Some(10));
        assert_eq!(sub.download, Some(20));
        assert_eq!(sub.total, Some(100));
        assert_eq!(sub.expire, Some(1800000000));
        assert_eq!(sub.web_page_url.as_deref(), Some("https://panel.example.com"));
        assert_eq!(sub.update_interval_hours, Some(12));
        assert_eq!(sub.suggested_name.as_deref(), Some("My Sub.yaml"));
    }
}
