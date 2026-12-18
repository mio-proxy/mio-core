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
}
