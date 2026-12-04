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

pub fn probe_connectivity(
    targets: Vec<ProbeTarget>,
    proxy_port: Option<u16>,
    timeout_ms: u32,
) -> Vec<ProbeResult> {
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
                    let start = Instant::now();
                    let latency_ms = match agent_ref
                        .head(&target.url)
                        .header("User-Agent", "mio-proxy/1.0")
                        .call()
                    {
                        Ok(resp) => {
                            let status = resp.status().as_u16();
                            if (200..500).contains(&status) {
                                Some((start.elapsed().as_millis() as u32).max(1))
                            } else {
                                None
                            }
                        }
                        Err(_) => None,
                    };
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
