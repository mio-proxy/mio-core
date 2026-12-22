use mio_os::net::{find_free_loopback_port, is_port_available};
use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping, Number, Value};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoOverrides {
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub core_log_level: String,
    pub outbound_mode: String,
    pub tun_enabled: bool,
    pub preferred_api_port: Option<u16>,
    #[serde(default)]
    pub locked_api_host: Option<String>,
    #[serde(default)]
    pub locked_api_port: Option<u16>,
    #[serde(default)]
    pub locked_api_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoPreparedConfig {
    pub runtime_yaml: String,
    pub api_host: String,
    pub api_port: u16,
    pub api_secret: String,
    pub mixed_port: u16,
    pub inbound_count: usize,
    pub outbound_count: usize,
    pub group_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoSummary {
    pub valid: bool,
    pub error: Option<String>,
    pub inbound_count: usize,
    pub outbound_count: usize,
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub core_log_level: String,
    #[serde(default)]
    pub group_names: Vec<String>,
}

fn s_key(k: &str) -> Value {
    Value::String(k.to_string())
}

fn map_get_str<'a>(map: &'a Mapping, key: &str) -> Option<&'a str> {
    map.get(s_key(key)).and_then(|v| v.as_str())
}

fn map_get_u16(map: &Mapping, key: &str) -> Option<u16> {
    let val = map.get(s_key(key))?;
    if let Some(n) = val.as_u64() {
        u16::try_from(n).ok().filter(|&p| p > 0)
    } else if let Some(s) = val.as_str() {
        s.trim().parse::<u16>().ok().filter(|&p| p > 0)
    } else {
        None
    }
}

fn parse_controller(raw: &str, preferred_port: u16) -> (String, u16) {
    let cleaned = raw.trim().trim_start_matches("http://").trim_start_matches("https://");
    if let Some(colon) = cleaned.rfind(':')
        && let Ok(port) = cleaned[colon + 1..].parse::<u16>()
        && port > 0
    {
        let mut host = cleaned[..colon].trim().to_string();
        if host.is_empty() || host == "0.0.0.0" || host == "::" || host == "[::]" {
            host = "127.0.0.1".to_string();
        }
        return (host, port);
    }
    ("127.0.0.1".to_string(), find_free_loopback_port(preferred_port, &[]))
}

fn count_outbound_nodes_and_groups(map: &Mapping) -> (usize, usize) {
    let mut inbounds = 0usize;
    for key in ["mixed-port", "port", "socks-port", "redir-port", "tproxy-port"] {
        if map_get_u16(map, key).is_some() {
            inbounds += 1;
        }
    }
    if inbounds == 0 {
        inbounds = 1;
    }
    let proxies = map
        .get(s_key("proxies"))
        .and_then(|v| v.as_sequence())
        .map(|s| s.len())
        .unwrap_or(0);
    let providers = map
        .get(s_key("proxy-providers"))
        .and_then(|v| v.as_mapping())
        .map(|m| m.len())
        .unwrap_or(0);
    let groups = map
        .get(s_key("proxy-groups"))
        .and_then(|v| v.as_sequence())
        .map(|s| s.len())
        .unwrap_or(0);
    (inbounds, proxies + providers + groups)
}

fn extract_group_names(map: &Mapping) -> Vec<String> {
    map.get(s_key("proxy-groups"))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|item| {
                    item.as_mapping()
                        .and_then(|m| map_get_str(m, "name"))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn inspect_mihomo_config(raw: &str) -> MihomoSummary {
    let doc: Value = match yaml_serde::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            return MihomoSummary {
                valid: false,
                error: Some(format!("Invalid YAML/JSON: {e}")),
                inbound_count: 0,
                outbound_count: 0,
                mixed_port: 7890,
                allow_lan: false,
                core_log_level: "info".to_string(),
                group_names: Vec::new(),
            };
        }
    };
    let Some(map) = doc.as_mapping() else {
        return MihomoSummary {
            valid: false,
            error: Some("Root YAML value must be a mapping/object".to_string()),
            inbound_count: 0,
            outbound_count: 0,
            mixed_port: 7890,
            allow_lan: false,
            core_log_level: "info".to_string(),
            group_names: Vec::new(),
        };
    };

    if map.contains_key(s_key("outbounds"))
        && !map.contains_key(s_key("proxies"))
        && !map.contains_key(s_key("proxy-groups"))
        && !map.contains_key(s_key("proxy-providers"))
    {
        return MihomoSummary {
            valid: false,
            error: Some("Detected sing-box JSON config; expected Clash/Mihomo YAML".to_string()),
            inbound_count: 0,
            outbound_count: 0,
            mixed_port: 7890,
            allow_lan: false,
            core_log_level: "info".to_string(),
            group_names: Vec::new(),
        };
    }

    let (inbound_count, outbound_count) = count_outbound_nodes_and_groups(map);
    let group_names = extract_group_names(map);
    let mixed_port = map_get_u16(map, "mixed-port")
        .or_else(|| map_get_u16(map, "port"))
        .unwrap_or(7890);
    let allow_lan = map
        .get(s_key("allow-lan"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let core_log_level = match map_get_str(map, "log-level")
        .unwrap_or("info")
        .to_ascii_lowercase()
        .as_str()
    {
        "debug" | "info" | "warning" | "error" | "silent" => {
            let raw = map_get_str(map, "log-level").unwrap_or("info").to_ascii_lowercase();
            if raw == "warning" { "warn".to_string() } else { raw }
        }
        _ => "info".to_string(),
    };

    MihomoSummary {
        valid: true,
        error: None,
        inbound_count,
        outbound_count,
        mixed_port,
        allow_lan,
        core_log_level,
        group_names,
    }
}

pub fn apply_mihomo_overrides(raw: &str, ov: &MihomoOverrides) -> Result<MihomoPreparedConfig, String> {
    let mut doc: Value =
        yaml_serde::from_str(raw).map_err(|e| format!("Invalid mihomo YAML/JSON config: {e}"))?;
    let map = doc
        .as_mapping_mut()
        .ok_or_else(|| "Root config must be a YAML mapping".to_string())?;

    let mihomo_level = match ov.core_log_level.to_ascii_lowercase().as_str() {
        "trace" | "debug" => "debug",
        "warn" | "warning" => "warning",
        "error" | "fatal" | "panic" => "error",
        _ => "info",
    };
    let mihomo_mode = match ov.outbound_mode.trim().to_ascii_lowercase().as_str() {
        "global" => "global",
        "direct" => "direct",
        _ => "rule",
    };

    map.insert(
        s_key("mixed-port"),
        Value::Number(Number::from(ov.mixed_port)),
    );
    map.insert(s_key("allow-lan"), Value::Bool(ov.allow_lan));
    map.insert(
        s_key("bind-address"),
        Value::String(if ov.allow_lan { "*" } else { "127.0.0.1" }.to_string()),
    );
    map.insert(s_key("mode"), Value::String(mihomo_mode.to_string()));
    map.insert(s_key("log-level"), Value::String(mihomo_level.to_string()));

    let preferred = ov.preferred_api_port.unwrap_or(9090);
    let existing_ctrl = map_get_str(map, "external-controller").unwrap_or("");
    let (api_host, api_port, api_secret) = if let Some(locked_port) = ov.locked_api_port.filter(|&p| p > 0) {
        let host = ov
            .locked_api_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("127.0.0.1")
            .to_string();
        let secret = ov.locked_api_secret.clone().unwrap_or_default();
        if secret.is_empty() {
            map.remove(s_key("secret"));
        } else {
            map.insert(s_key("secret"), Value::String(secret.clone()));
        }
        (host, locked_port, secret)
    } else {
        let (host, port) = if existing_ctrl.trim().is_empty() {
            (
                "127.0.0.1".to_string(),
                find_free_loopback_port(preferred, &[ov.mixed_port]),
            )
        } else {
            let (parsed_host, parsed_port) = parse_controller(existing_ctrl, preferred);
            let resolved_port = if parsed_port == ov.mixed_port || !is_port_available(parsed_port) {
                find_free_loopback_port(parsed_port.saturating_add(1).max(1024), &[ov.mixed_port])
            } else {
                parsed_port
            };
            (parsed_host, resolved_port)
        };
        let secret = map_get_str(map, "secret").unwrap_or("").to_string();
        (host, port, secret)
    };
    map.insert(
        s_key("external-controller"),
        Value::String(format!("{api_host}:{api_port}")),
    );
    map.remove(s_key("external-controller-pipe"));
    map.remove(s_key("external-controller-unix"));

    // Ensure enabled DNS always has fallback nameservers (required by meow-rs when nameserver is empty)
    if let Some(dns_map) = map.get_mut(s_key("dns")).and_then(|v| v.as_mapping_mut())
        && dns_map
            .get(s_key("enable"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    {
        let ns_empty = match dns_map.get(s_key("nameserver")) {
            None => true,
            Some(Value::Sequence(seq)) => seq.is_empty(),
            _ => false,
        };
        if ns_empty {
            dns_map.insert(
                s_key("nameserver"),
                Value::Sequence(vec![
                    Value::String("223.5.5.5".to_string()),
                    Value::String("119.29.29.29".to_string()),
                ]),
            );
        }
    }

    // TUN section: clean mihomo defaults when enabled; disabled otherwise
    let mut tun_map = map
        .get(s_key("tun"))
        .and_then(|v| v.as_mapping())
        .cloned()
        .unwrap_or_default();
    tun_map.insert(s_key("enable"), Value::Bool(ov.tun_enabled));
    if ov.tun_enabled {
        if !tun_map.contains_key(s_key("stack")) {
            tun_map.insert(s_key("stack"), Value::String("system".to_string()));
        }
        if !tun_map.contains_key(s_key("auto-route")) {
            tun_map.insert(s_key("auto-route"), Value::Bool(true));
        }
        if !tun_map.contains_key(s_key("auto-detect-interface")) {
            tun_map.insert(s_key("auto-detect-interface"), Value::Bool(true));
        }
        if !tun_map.contains_key(s_key("dns-hijack")) {
            tun_map.insert(
                s_key("dns-hijack"),
                Value::Sequence(vec![Value::String("any:53".to_string())]),
            );
        }
    }
    map.insert(s_key("tun"), Value::Mapping(tun_map));

    // Default profile persistence cache for fast restarts & FakeIP preservation
    let mut profile_map = map
        .get(s_key("profile"))
        .and_then(|v| v.as_mapping())
        .cloned()
        .unwrap_or_default();
    if !profile_map.contains_key(s_key("store-selected")) {
        profile_map.insert(s_key("store-selected"), Value::Bool(true));
    }
    if !profile_map.contains_key(s_key("store-fake-ip")) {
        profile_map.insert(s_key("store-fake-ip"), Value::Bool(true));
    }
    map.insert(s_key("profile"), Value::Mapping(profile_map));

    let group_names = extract_group_names(map);
    let (inbound_count, outbound_count) = count_outbound_nodes_and_groups(map);
    let runtime_yaml =
        yaml_serde::to_string(&doc).map_err(|e| format!("Failed serializing mihomo YAML: {e}"))?;

    Ok(MihomoPreparedConfig {
        runtime_yaml,
        api_host,
        api_port,
        api_secret,
        mixed_port: ov.mixed_port,
        inbound_count,
        outbound_count,
        group_names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_yaml_with_ports_mode_and_tun() {
        let sample = r#"
mixed-port: 7890
mode: rule
proxies:
  - name: demo
    type: ss
    server: 1.2.3.4
    port: 443
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - demo
      - DIRECT
rules:
  - MATCH,Proxy
"#;
        let prep = apply_mihomo_overrides(
            sample,
            &MihomoOverrides {
                mixed_port: 17890,
                allow_lan: true,
                core_log_level: "warn".into(),
                outbound_mode: "global".into(),
                tun_enabled: true,
                preferred_api_port: Some(19090),
                locked_api_host: None,
                locked_api_port: None,
                locked_api_secret: None,
            },
        )
        .unwrap();

        assert_eq!(prep.mixed_port, 17890);
        assert!(prep.api_port >= 19090);
        assert!(prep.runtime_yaml.contains("log-level: warning"));
        assert!(prep.runtime_yaml.contains("mode: global"));
        assert!(prep.runtime_yaml.contains("enable: true"));
        assert_eq!(prep.outbound_count, 2);
        assert_eq!(prep.group_names, vec!["Proxy"]);
    }

    #[test]
    fn preserves_declared_proxy_group_order() {
        let sample = r#"
proxy-groups:
  - name: Media
    type: select
    proxies: [DIRECT]
  - name: Auto
    type: url-test
    proxies: [DIRECT]
  - name: Proxy
    type: select
    proxies: [Auto, DIRECT]
"#;
        let prep = apply_mihomo_overrides(
            sample,
            &MihomoOverrides {
                mixed_port: 7890,
                allow_lan: false,
                core_log_level: "info".into(),
                outbound_mode: "rule".into(),
                tun_enabled: false,
                preferred_api_port: Some(19090),
                locked_api_host: None,
                locked_api_port: None,
                locked_api_secret: None,
            },
        )
        .unwrap();
        assert_eq!(prep.group_names, vec!["Media", "Auto", "Proxy"]);
    }

    #[test]
    fn strips_ipc_controllers_and_populates_empty_dns_nameservers() {
        let sample = r#"
mixed-port: 7890
external-controller-pipe: \\.\pipe\mihomo
external-controller-unix: /tmp/mihomo.sock
dns:
  enable: true
  nameserver: []
proxies:
  - name: demo
    type: ss
    server: 1.2.3.4
    port: 443
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - demo
rules:
  - MATCH,Proxy
"#;
        let prep = apply_mihomo_overrides(
            sample,
            &MihomoOverrides {
                mixed_port: 7890,
                allow_lan: false,
                core_log_level: "info".into(),
                outbound_mode: "rule".into(),
                tun_enabled: false,
                preferred_api_port: Some(19090),
                locked_api_host: None,
                locked_api_port: None,
                locked_api_secret: None,
            },
        )
        .unwrap();

        assert!(!prep.runtime_yaml.contains("external-controller-pipe"));
        assert!(!prep.runtime_yaml.contains("external-controller-unix"));
        assert!(prep.runtime_yaml.contains("223.5.5.5"));
        assert!(prep.runtime_yaml.contains("119.29.29.29"));
    }

    #[test]
    fn locked_api_preserves_live_controller_during_hot_reload() {
        let bound = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let active_port = bound.local_addr().unwrap().port();
        let sample = "mixed-port: 7890\nmode: rule\n";
        let prep = apply_mihomo_overrides(
            sample,
            &MihomoOverrides {
                mixed_port: 7891,
                allow_lan: false,
                core_log_level: "info".into(),
                outbound_mode: "rule".into(),
                tun_enabled: false,
                preferred_api_port: Some(active_port),
                locked_api_host: Some("127.0.0.1".into()),
                locked_api_port: Some(active_port),
                locked_api_secret: Some("live-secret".into()),
            },
        )
        .unwrap();

        assert_eq!(prep.api_port, active_port);
        assert_eq!(prep.api_secret, "live-secret");
        assert!(prep.runtime_yaml.contains(&format!("127.0.0.1:{active_port}")));
        assert!(prep.runtime_yaml.contains("live-secret"));
    }

    #[test]
    #[ignore]
    fn bench_mihomo_overrides_large_yaml() {
        let mut yaml = String::from("mixed-port: 7890\nmode: rule\nproxies:\n");
        for i in 0..300 {
            yaml.push_str(&format!(
                "  - {{ name: Node-{i:03}, type: ss, server: 1.2.3.4, port: {}, cipher: aes-128-gcm, password: sec }}\n",
                1000 + i
            ));
        }
        yaml.push_str("proxy-groups:\n");
        for g in 0..20 {
            yaml.push_str(&format!("  - name: Group-{g:02}\n    type: select\n    proxies:\n"));
            for i in 0..300 {
                yaml.push_str(&format!("      - Node-{i:03}\n"));
            }
        }
        yaml.push_str("rules:\n  - MATCH,Group-00\n");
        let ov = MihomoOverrides {
            mixed_port: 17890,
            allow_lan: false,
            core_log_level: "info".into(),
            outbound_mode: "rule".into(),
            tun_enabled: true,
            preferred_api_port: Some(19090),
            locked_api_host: Some("127.0.0.1".into()),
            locked_api_port: Some(19090),
            locked_api_secret: Some("bench".into()),
        };
        let t0 = std::time::Instant::now();
        let iters = 10_u32;
        for _ in 0..iters {
            std::hint::black_box(apply_mihomo_overrides(&yaml, &ov).unwrap());
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(iters);
        println!("=== Rust mio-clash-api 300-node x 20-group YAML override ({} KB): {ms:.2} ms/op ===", yaml.len() / 1024);
    }

    #[test]
    fn reassigns_occupied_external_controller_port() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy_port = listener.local_addr().unwrap().port();
        let yaml = format!("mixed-port: 7890\nexternal-controller: 127.0.0.1:{busy_port}\n");
        let ov = MihomoOverrides {
            mixed_port: 7890,
            allow_lan: false,
            core_log_level: "info".into(),
            outbound_mode: "rule".into(),
            tun_enabled: false,
            preferred_api_port: Some(busy_port),
            locked_api_host: None,
            locked_api_port: None,
            locked_api_secret: None,
        };
        let prepared = apply_mihomo_overrides(&yaml, &ov).unwrap();
        assert_ne!(prepared.api_port, busy_port);
        assert!(prepared.api_port > 0);
    }

    #[test]
    fn inspect_extracts_group_names_and_rejects_singbox_json() {
        let clash = r#"
mixed-port: 7890
proxies:
  - { name: HK-01, type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
proxy-groups:
  - { name: Proxy, type: select, proxies: [HK-01, DIRECT] }
  - { name: "🇭🇰 香港", type: url-test, proxies: [HK-01] }
"#;
        let ok = inspect_mihomo_config(clash);
        assert!(ok.valid);
        assert_eq!(ok.group_names, vec!["Proxy", "🇭🇰 香港"]);

        let sb = r#"{ "inbounds": [], "outbounds": [{ "type": "direct", "tag": "direct" }] }"#;
        let bad = inspect_mihomo_config(sb);
        assert!(!bad.valid);
        assert!(bad.group_names.is_empty());
        assert!(bad.error.unwrap_or_default().contains("sing-box"));
    }

    #[test]
    fn defaults_profile_cache_and_preserves_explicit_false() {
        let ov = MihomoOverrides {
            mixed_port: 7890,
            allow_lan: false,
            core_log_level: "info".into(),
            outbound_mode: "rule".into(),
            tun_enabled: false,
            preferred_api_port: Some(19090),
            locked_api_host: None,
            locked_api_port: None,
            locked_api_secret: None,
        };

        let sample_default = "mixed-port: 7890\nproxy-groups:\n  - { name: Proxy, type: select, proxies: [DIRECT] }\n";
        let prep_default = apply_mihomo_overrides(sample_default, &ov).unwrap();
        let doc_default: Value = yaml_serde::from_str(&prep_default.runtime_yaml).unwrap();
        let prof_default = doc_default.as_mapping().unwrap().get(s_key("profile")).unwrap().as_mapping().unwrap();
        assert_eq!(prof_default.get(s_key("store-selected")).and_then(|v| v.as_bool()), Some(true));
        assert_eq!(prof_default.get(s_key("store-fake-ip")).and_then(|v| v.as_bool()), Some(true));

        let sample_explicit = "mixed-port: 7890\nprofile:\n  store-selected: false\n  store-fake-ip: false\n";
        let prep_explicit = apply_mihomo_overrides(sample_explicit, &ov).unwrap();
        let doc_explicit: Value = yaml_serde::from_str(&prep_explicit.runtime_yaml).unwrap();
        let prof_explicit = doc_explicit.as_mapping().unwrap().get(s_key("profile")).unwrap().as_mapping().unwrap();
        assert_eq!(prof_explicit.get(s_key("store-selected")).and_then(|v| v.as_bool()), Some(false));
        assert_eq!(prof_explicit.get(s_key("store-fake-ip")).and_then(|v| v.as_bool()), Some(false));
    }
}
