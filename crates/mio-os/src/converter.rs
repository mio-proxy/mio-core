//! Built-in subscription & config converter supporting:
//! - Share URI lists / Base64 subscriptions (`vless`, `vmess`, `trojan`, `ss`, `hysteria2`, `tuic`, `anytls`, `socks5`, `http`)
//! - Clash/Mihomo YAML <-> sing-box 1.14+ JSON bidirectional conversion
//! - Two rule strategies: `overwrite` (clean native template + optional region groups) and `preserve` (map groups/rules + report skipped items)

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue, json};
use url::Url;
use yaml_serde::Value as YamlValue;

use crate::overrides::{
    CustomRuleInput, format_clash_custom_rule, format_singbox_custom_rule, yaml_value_to_json,
};

const INFO_NODE_KEYWORDS: &[&str] = &[
    "剩余流量",
    "到期",
    "套餐",
    "官网",
    "流量重置",
    "过期时间",
    "expire",
    "remaining",
    "traffic",
    "reset",
];

const REGION_DEFS: &[(&str, &[&str])] = &[
    ("🇭🇰 香港", &["香港", "🇭🇰", "hong kong", "hongkong", "hkg", "hk"]),
    ("🇹🇼 台湾", &["台湾", "台灣", "🇹🇼", "taiwan", "taipei", "tpe", "tw"]),
    ("🇯🇵 日本", &["日本", "东京", "大阪", "🇯🇵", "japan", "tokyo", "osaka", "nrt", "kix", "jp"]),
    ("🇸🇬 新加坡", &["新加坡", "狮城", "🇸🇬", "singapore", "sgp", "sin", "sg"]),
    ("🇺🇸 美国", &["美国", "美國", "洛杉矶", "圣何塞", "纽约", "西雅图", "🇺🇸", "united states", "america", "usa", "lax", "sjc", "sea", "us"]),
    ("🇰🇷 韩国", &["韩国", "韓國", "首尔", "🇰🇷", "korea", "seoul", "icn", "kr"]),
    ("🇪🇺 欧洲", &["欧洲", "德国", "英国", "法国", "荷兰", "瑞士", "🇪🇺", "🇩🇪", "🇬🇧", "🇫🇷", "🇳🇱", "germany", "frankfurt", "london", "uk", "france", "netherlands", "amsterdam", "de", "gb", "fr", "nl"]),
];

fn default_rule_mode() -> String {
    "preserve".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_classical() -> String {
    "classical".to_owned()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertRuleSetSpec {
    pub tag: String,
    #[serde(default = "default_classical")]
    pub behavior: String,
    pub url: String,
    pub target: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertExtraGroupSpec {
    pub name: String,
    #[serde(default)]
    pub prefer_direct: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertRuleTemplateSpec {
    #[serde(default)]
    pub primary_group_name: String,
    #[serde(default)]
    pub auto_group_name: String,
    #[serde(default)]
    pub extra_groups: Vec<ConvertExtraGroupSpec>,
    #[serde(default)]
    pub rule_sets: Vec<ConvertRuleSetSpec>,
    #[serde(default)]
    pub inline_rules: Vec<CustomRuleInput>,
    #[serde(default)]
    pub final_target: String,
    #[serde(default)]
    pub download_mirror: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertConfigRequest {
    pub raw_content: String,
    pub target_format: String,
    #[serde(default = "default_rule_mode")]
    pub rule_mode: String,
    #[serde(default = "default_true")]
    pub auto_region_groups: bool,
    #[serde(default = "default_true")]
    pub filter_info_nodes: bool,
    #[serde(default)]
    pub template: Option<ConvertRuleTemplateSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertConfigResult {
    pub detected_format: String,
    pub content: String,
    pub node_count: usize,
    pub group_count: usize,
    pub rule_count: usize,
    pub skipped_nodes: Vec<String>,
    pub skipped_rules: Vec<String>,
}

#[derive(Debug, Clone)]
struct NodeIr {
    clash: Map<String, JsonValue>,
    singbox: Map<String, JsonValue>,
    tag: String,
}

#[derive(Debug, Clone)]
struct GroupIr {
    name: String,
    kind: String, // "select" | "url-test" | "fallback"
    members: Vec<String>,
    url: Option<String>,
    interval: Option<u64>,
}

#[derive(Debug, Clone)]
enum RuleIr {
    Match {
        domain: Vec<String>,
        domain_suffix: Vec<String>,
        domain_keyword: Vec<String>,
        ip_cidr: Vec<String>,
        process_name: Vec<String>,
        port: Vec<u16>,
        ip_is_private: bool,
        target: String,
    },
    Final {
        target: String,
    },
}

fn decode_base64_flexible(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() < 8 {
        return None;
    }
    for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(bytes) = engine.decode(cleaned.as_bytes())
            && let Ok(text) = String::from_utf8(bytes)
        {
            return Some(text);
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Ok(hi), Ok(lo)) = (
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 2]).unwrap_or(""), 16),
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 2..i + 3]).unwrap_or(""), 16),
            )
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

fn is_share_uri_line(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    [
        "vless://",
        "vmess://",
        "trojan://",
        "ss://",
        "hysteria2://",
        "hy2://",
        "tuic://",
        "anytls://",
        "socks5://",
        "socks://",
        "http://",
        "https://",
    ]
    .iter()
    .any(|prefix| low.starts_with(prefix))
}

fn is_info_node(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    INFO_NODE_KEYWORDS
        .iter()
        .any(|kw| name.contains(kw) || low.contains(kw))
}

fn detect_region(name: &str) -> Option<&'static str> {
    let low = name.to_ascii_lowercase();
    for (label, keywords) in REGION_DEFS {
        for kw in *keywords {
            if kw.len() <= 3 && kw.is_ascii() {
                // Match short ISO codes on token boundaries to avoid false positives
                let matched = low
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|tok| tok == *kw);
                if matched {
                    return Some(label);
                }
            } else if name.contains(kw) || low.contains(kw) {
                return Some(label);
            }
        }
    }
    None
}

fn dedupe_node_tag(raw: &str, used: &mut HashMap<String, usize>) -> String {
    let base = if raw.trim().is_empty() { "Node" } else { raw.trim() };
    let count = used.entry(base.to_owned()).or_insert(0);
    *count += 1;
    if *count == 1 {
        base.to_owned()
    } else {
        format!("{base} ({})", *count)
    }
}

fn query_map(url: &Url) -> HashMap<String, String> {
    url.query_pairs()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.into_owned()))
        .collect()
}

fn parse_share_uri(line: &str) -> Result<NodeIr, String> {
    let trimmed = line.trim();
    let low = trimmed.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix("vmess://").map(|_| &trimmed[8..]) {
        let decoded = decode_base64_flexible(rest)
            .ok_or_else(|| "Invalid vmess base64 payload".to_owned())?;
        let obj: JsonValue = serde_json::from_str(&decoded)
            .map_err(|e| format!("Invalid vmess JSON: {e}"))?;
        let server = obj["add"].as_str().unwrap_or("").trim().to_owned();
        let port = obj["port"]
            .as_u64()
            .or_else(|| obj["port"].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0) as u16;
        let uuid = obj["id"].as_str().unwrap_or("").trim().to_owned();
        if server.is_empty() || port == 0 || uuid.is_empty() {
            return Err("vmess missing server/port/id".to_owned());
        }
        let aid = obj["aid"]
            .as_u64()
            .or_else(|| obj["aid"].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0);
        let cipher = obj["scy"].as_str().unwrap_or("auto").to_owned();
        let tag = obj["ps"].as_str().unwrap_or(&server).trim().to_owned();
        let tls = matches!(obj["tls"].as_str().unwrap_or("").to_ascii_lowercase().as_str(), "tls" | "1" | "true");
        let sni = obj["sni"].as_str().or_else(|| obj["host"].as_str()).unwrap_or("").trim().to_owned();
        let net = obj["net"].as_str().unwrap_or("tcp").to_ascii_lowercase();
        let path = obj["path"].as_str().unwrap_or("").trim().to_owned();
        let host_hdr = obj["host"].as_str().unwrap_or("").trim().to_owned();

        let mut clash = Map::new();
        clash.insert("name".into(), json!(tag));
        clash.insert("type".into(), json!("vmess"));
        clash.insert("server".into(), json!(server));
        clash.insert("port".into(), json!(port));
        clash.insert("uuid".into(), json!(uuid));
        clash.insert("alterId".into(), json!(aid));
        clash.insert("cipher".into(), json!(cipher));
        clash.insert("udp".into(), json!(true));
        if tls {
            clash.insert("tls".into(), json!(true));
            if !sni.is_empty() {
                clash.insert("servername".into(), json!(sni));
            }
        }
        if net == "ws" {
            clash.insert("network".into(), json!("ws"));
            let mut ws = Map::new();
            if !path.is_empty() {
                ws.insert("path".into(), json!(path));
            }
            if !host_hdr.is_empty() {
                ws.insert("headers".into(), json!({ "Host": host_hdr }));
            }
            clash.insert("ws-opts".into(), JsonValue::Object(ws));
        }

        let mut sb = Map::new();
        sb.insert("type".into(), json!("vmess"));
        sb.insert("tag".into(), json!(tag));
        sb.insert("server".into(), json!(server));
        sb.insert("server_port".into(), json!(port));
        sb.insert("uuid".into(), json!(uuid));
        sb.insert("security".into(), json!(cipher));
        sb.insert("alter_id".into(), json!(aid));
        if tls {
            let mut tls_obj = Map::new();
            tls_obj.insert("enabled".into(), json!(true));
            if !sni.is_empty() {
                tls_obj.insert("server_name".into(), json!(sni));
            }
            sb.insert("tls".into(), JsonValue::Object(tls_obj));
        }
        if net == "ws" {
            let mut tr = Map::new();
            tr.insert("type".into(), json!("ws"));
            if !path.is_empty() {
                tr.insert("path".into(), json!(path));
            }
            if !host_hdr.is_empty() {
                tr.insert("headers".into(), json!({ "Host": host_hdr }));
            }
            sb.insert("transport".into(), JsonValue::Object(tr));
        }
        return Ok(NodeIr { clash, singbox: sb, tag });
    }

    if let Some(rest) = low.strip_prefix("ss://").map(|_| &trimmed[5..]) {
        let (main_part, tag) = match rest.split_once('#') {
            Some((m, f)) => (m, percent_decode(f)),
            None => (rest, String::new()),
        };
        let main_no_query = main_part.split('?').next().unwrap_or(main_part);
        let (method, password, server, port) = if let Some((userinfo, hostport)) = main_no_query.split_once('@') {
            let decoded_ui = decode_base64_flexible(userinfo).unwrap_or_else(|| percent_decode(userinfo));
            let (m, pw) = decoded_ui
                .split_once(':')
                .ok_or_else(|| "Invalid ss userinfo".to_owned())?;
            let (h, p_str) = hostport
                .rsplit_once(':')
                .ok_or_else(|| "Invalid ss host:port".to_owned())?;
            let port = p_str.parse::<u16>().map_err(|_| "Invalid ss port".to_owned())?;
            (m.to_owned(), pw.to_owned(), h.trim_matches(['[', ']']).to_owned(), port)
        } else {
            let decoded = decode_base64_flexible(main_no_query)
                .ok_or_else(|| "Invalid ss base64".to_owned())?;
            let (userinfo, hostport) = decoded
                .split_once('@')
                .ok_or_else(|| "Invalid ss decoded payload".to_owned())?;
            let (m, pw) = userinfo
                .split_once(':')
                .ok_or_else(|| "Invalid ss cipher:password".to_owned())?;
            let (h, p_str) = hostport
                .rsplit_once(':')
                .ok_or_else(|| "Invalid ss host:port".to_owned())?;
            let port = p_str.parse::<u16>().map_err(|_| "Invalid ss port".to_owned())?;
            (m.to_owned(), pw.to_owned(), h.trim_matches(['[', ']']).to_owned(), port)
        };
        let final_tag = if tag.trim().is_empty() { format!("{server}:{port}") } else { tag.trim().to_owned() };
        let mut clash = Map::new();
        clash.insert("name".into(), json!(final_tag));
        clash.insert("type".into(), json!("ss"));
        clash.insert("server".into(), json!(server));
        clash.insert("port".into(), json!(port));
        clash.insert("cipher".into(), json!(method));
        clash.insert("password".into(), json!(password));
        clash.insert("udp".into(), json!(true));

        let mut sb = Map::new();
        sb.insert("type".into(), json!("shadowsocks"));
        sb.insert("tag".into(), json!(final_tag));
        sb.insert("server".into(), json!(server));
        sb.insert("server_port".into(), json!(port));
        sb.insert("method".into(), json!(method));
        sb.insert("password".into(), json!(password));
        return Ok(NodeIr { clash, singbox: sb, tag: final_tag });
    }

    let url = Url::parse(trimmed).map_err(|e| format!("Invalid URI: {e}"))?;
    let scheme = url.scheme().to_ascii_lowercase();
    let host = url
        .host_str()
        .map(|h| h.trim_matches(['[', ']']).to_owned())
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "URI missing host".to_owned())?;
    let port = url.port().unwrap_or(match scheme.as_str() {
        "http" | "socks" | "socks5" => 1080,
        _ => 443,
    });
    let tag = url
        .fragment()
        .map(percent_decode)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{host}:{port}"));
    let q = query_map(&url);
    let user = percent_decode(url.username());
    let pass = url.password().map(percent_decode).unwrap_or_default();

    match scheme.as_str() {
        "vless" => {
            let uuid = user;
            if uuid.is_empty() {
                return Err("vless missing uuid".to_owned());
            }
            let security = q.get("security").cloned().unwrap_or_default().to_ascii_lowercase();
            let sni = q.get("sni").cloned().unwrap_or_default();
            let fp = q.get("fp").cloned().unwrap_or_default();
            let flow = q.get("flow").cloned().unwrap_or_default();
            let pbk = q.get("pbk").cloned().unwrap_or_default();
            let sid = q.get("sid").cloned().unwrap_or_default();
            let net = q.get("type").cloned().unwrap_or_else(|| "tcp".to_owned()).to_ascii_lowercase();
            let path = q.get("path").cloned().unwrap_or_default();
            let host_hdr = q.get("host").cloned().unwrap_or_default();

            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("vless"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            clash.insert("uuid".into(), json!(uuid));
            clash.insert("udp".into(), json!(true));
            if !flow.is_empty() {
                clash.insert("flow".into(), json!(flow));
            }
            if security == "tls" || security == "reality" {
                clash.insert("tls".into(), json!(true));
                if !sni.is_empty() {
                    clash.insert("servername".into(), json!(sni));
                }
                if !fp.is_empty() {
                    clash.insert("client-fingerprint".into(), json!(fp));
                }
                if security == "reality" {
                    clash.insert("reality-opts".into(), json!({ "public-key": pbk, "short-id": sid }));
                }
            }
            if net == "ws" {
                clash.insert("network".into(), json!("ws"));
                let mut ws = Map::new();
                if !path.is_empty() {
                    ws.insert("path".into(), json!(path));
                }
                if !host_hdr.is_empty() {
                    ws.insert("headers".into(), json!({ "Host": host_hdr }));
                }
                clash.insert("ws-opts".into(), JsonValue::Object(ws));
            } else if net == "grpc" {
                clash.insert("network".into(), json!("grpc"));
                if let Some(sn) = q.get("servicename") {
                    clash.insert("grpc-opts".into(), json!({ "grpc-service-name": sn }));
                }
            }

            let mut sb = Map::new();
            sb.insert("type".into(), json!("vless"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            sb.insert("uuid".into(), json!(uuid));
            if !flow.is_empty() {
                sb.insert("flow".into(), json!(flow));
            }
            if security == "tls" || security == "reality" {
                let mut tls_obj = Map::new();
                tls_obj.insert("enabled".into(), json!(true));
                if !sni.is_empty() {
                    tls_obj.insert("server_name".into(), json!(sni));
                }
                if !fp.is_empty() {
                    tls_obj.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
                }
                if security == "reality" {
                    tls_obj.insert("reality".into(), json!({ "enabled": true, "public_key": pbk, "short_id": sid }));
                }
                sb.insert("tls".into(), JsonValue::Object(tls_obj));
            }
            if net == "ws" {
                let mut tr = Map::new();
                tr.insert("type".into(), json!("ws"));
                if !path.is_empty() {
                    tr.insert("path".into(), json!(path));
                }
                if !host_hdr.is_empty() {
                    tr.insert("headers".into(), json!({ "Host": host_hdr }));
                }
                sb.insert("transport".into(), JsonValue::Object(tr));
            } else if net == "grpc" {
                let mut tr = Map::new();
                tr.insert("type".into(), json!("grpc"));
                if let Some(sn) = q.get("servicename") {
                    tr.insert("service_name".into(), json!(sn));
                }
                sb.insert("transport".into(), JsonValue::Object(tr));
            }
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "trojan" => {
            let sni = q.get("sni").or_else(|| q.get("peer")).cloned().unwrap_or_default();
            let insecure = matches!(q.get("allowinsecure").map(String::as_str), Some("1" | "true"));
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("trojan"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            clash.insert("password".into(), json!(user));
            clash.insert("udp".into(), json!(true));
            if !sni.is_empty() {
                clash.insert("sni".into(), json!(sni));
            }
            if insecure {
                clash.insert("skip-cert-verify".into(), json!(true));
            }

            let mut tls_obj = json!({ "enabled": true });
            if let Some(tm) = tls_obj.as_object_mut() {
                if !sni.is_empty() {
                    tm.insert("server_name".into(), json!(sni));
                }
                if insecure {
                    tm.insert("insecure".into(), json!(true));
                }
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("trojan"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            sb.insert("password".into(), json!(user));
            sb.insert("tls".into(), tls_obj);
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "hysteria2" | "hy2" => {
            let sni = q.get("sni").cloned().unwrap_or_default();
            let insecure = matches!(q.get("insecure").map(String::as_str), Some("1" | "true"));
            let obfs = q.get("obfs").cloned().unwrap_or_default();
            let obfs_pw = q.get("obfs-password").cloned().unwrap_or_default();
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("hysteria2"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            clash.insert("password".into(), json!(user));
            if !sni.is_empty() {
                clash.insert("sni".into(), json!(sni));
            }
            if insecure {
                clash.insert("skip-cert-verify".into(), json!(true));
            }
            if !obfs.is_empty() {
                clash.insert("obfs".into(), json!(obfs));
                if !obfs_pw.is_empty() {
                    clash.insert("obfs-password".into(), json!(obfs_pw));
                }
            }

            let mut tls_obj = json!({ "enabled": true });
            if let Some(tm) = tls_obj.as_object_mut() {
                if !sni.is_empty() {
                    tm.insert("server_name".into(), json!(sni));
                }
                if insecure {
                    tm.insert("insecure".into(), json!(true));
                }
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("hysteria2"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            sb.insert("password".into(), json!(user));
            sb.insert("tls".into(), tls_obj);
            if !obfs.is_empty() {
                sb.insert("obfs".into(), json!({ "type": obfs, "password": obfs_pw }));
            }
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "tuic" => {
            let sni = q.get("sni").cloned().unwrap_or_default();
            let cc = q.get("congestion_control").cloned().unwrap_or_else(|| "bbr".to_owned());
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("tuic"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            clash.insert("uuid".into(), json!(user));
            clash.insert("password".into(), json!(pass));
            clash.insert("congestion-controller".into(), json!(cc));
            if !sni.is_empty() {
                clash.insert("sni".into(), json!(sni));
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("tuic"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            sb.insert("uuid".into(), json!(user));
            sb.insert("password".into(), json!(pass));
            sb.insert("congestion_control".into(), json!(cc));
            sb.insert("tls".into(), json!({ "enabled": true, "server_name": sni }));
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "anytls" => {
            let sni = q.get("sni").cloned().unwrap_or_default();
            let insecure = matches!(q.get("insecure").map(String::as_str), Some("1" | "true"));
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("anytls"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            clash.insert("password".into(), json!(user));
            if !sni.is_empty() {
                clash.insert("sni".into(), json!(sni));
            }
            if insecure {
                clash.insert("skip-cert-verify".into(), json!(true));
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("anytls"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            sb.insert("password".into(), json!(user));
            sb.insert("tls".into(), json!({ "enabled": true, "server_name": sni, "insecure": insecure }));
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "socks5" | "socks" => {
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("socks5"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            if !user.is_empty() {
                clash.insert("username".into(), json!(user));
                clash.insert("password".into(), json!(pass));
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("socks"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            if !user.is_empty() {
                sb.insert("username".into(), json!(user));
                sb.insert("password".into(), json!(pass));
            }
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        "http" | "https" => {
            let mut clash = Map::new();
            clash.insert("name".into(), json!(tag));
            clash.insert("type".into(), json!("http"));
            clash.insert("server".into(), json!(host));
            clash.insert("port".into(), json!(port));
            if scheme == "https" {
                clash.insert("tls".into(), json!(true));
            }
            if !user.is_empty() {
                clash.insert("username".into(), json!(user));
                clash.insert("password".into(), json!(pass));
            }
            let mut sb = Map::new();
            sb.insert("type".into(), json!("http"));
            sb.insert("tag".into(), json!(tag));
            sb.insert("server".into(), json!(host));
            sb.insert("server_port".into(), json!(port));
            if scheme == "https" {
                sb.insert("tls".into(), json!({ "enabled": true }));
            }
            if !user.is_empty() {
                sb.insert("username".into(), json!(user));
                sb.insert("password".into(), json!(pass));
            }
            Ok(NodeIr { clash, singbox: sb, tag })
        }
        _ => Err(format!("Unsupported URI scheme: {scheme}")),
    }
}

fn clash_node_to_singbox(obj: &Map<String, JsonValue>) -> Option<Map<String, JsonValue>> {
    let kind = obj.get("type")?.as_str()?.to_ascii_lowercase();
    let tag = obj.get("name")?.as_str()?.trim().to_owned();
    let server = obj.get("server")?.as_str()?.trim().to_owned();
    let port = obj.get("port")?.as_u64()? as u16;
    let mut sb = Map::new();
    sb.insert("tag".into(), json!(tag));
    sb.insert("server".into(), json!(server));
    sb.insert("server_port".into(), json!(port));
    match kind.as_str() {
        "ss" => {
            sb.insert("type".into(), json!("shadowsocks"));
            sb.insert("method".into(), obj.get("cipher").cloned().unwrap_or(json!("aes-128-gcm")));
            sb.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "vmess" => {
            sb.insert("type".into(), json!("vmess"));
            sb.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            sb.insert("alter_id".into(), obj.get("alterId").cloned().unwrap_or(json!(0)));
            sb.insert("security".into(), obj.get("cipher").cloned().unwrap_or(json!("auto")));
        }
        "vless" => {
            sb.insert("type".into(), json!("vless"));
            sb.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            if let Some(flow) = obj.get("flow") {
                sb.insert("flow".into(), flow.clone());
            }
        }
        "trojan" => {
            sb.insert("type".into(), json!("trojan"));
            sb.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "hysteria2" => {
            sb.insert("type".into(), json!("hysteria2"));
            sb.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "tuic" => {
            sb.insert("type".into(), json!("tuic"));
            sb.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            sb.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "anytls" => {
            sb.insert("type".into(), json!("anytls"));
            sb.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "socks5" => {
            sb.insert("type".into(), json!("socks"));
            if let Some(u) = obj.get("username") {
                sb.insert("username".into(), u.clone());
            }
            if let Some(p) = obj.get("password") {
                sb.insert("password".into(), p.clone());
            }
        }
        "http" => {
            sb.insert("type".into(), json!("http"));
            if let Some(u) = obj.get("username") {
                sb.insert("username".into(), u.clone());
            }
            if let Some(p) = obj.get("password") {
                sb.insert("password".into(), p.clone());
            }
        }
        _ => return None,
    }
    if obj.get("tls").and_then(JsonValue::as_bool) == Some(true)
        || matches!(kind.as_str(), "trojan" | "hysteria2" | "tuic" | "anytls")
    {
        let mut tls = Map::new();
        tls.insert("enabled".into(), json!(true));
        if let Some(sn) = obj.get("servername").or_else(|| obj.get("sni")) {
            tls.insert("server_name".into(), sn.clone());
        }
        if obj.get("skip-cert-verify").and_then(JsonValue::as_bool) == Some(true) {
            tls.insert("insecure".into(), json!(true));
        }
        if let Some(fp) = obj.get("client-fingerprint") {
            tls.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
        }
        if let Some(ro) = obj.get("reality-opts").and_then(JsonValue::as_object) {
            tls.insert(
                "reality".into(),
                json!({
                    "enabled": true,
                    "public_key": ro.get("public-key").cloned().unwrap_or(json!("")),
                    "short_id": ro.get("short-id").cloned().unwrap_or(json!("")),
                }),
            );
        }
        sb.insert("tls".into(), JsonValue::Object(tls));
    }
    if obj.get("network").and_then(JsonValue::as_str) == Some("ws") {
        let mut tr = Map::new();
        tr.insert("type".into(), json!("ws"));
        if let Some(ws) = obj.get("ws-opts").and_then(JsonValue::as_object) {
            if let Some(p) = ws.get("path") {
                tr.insert("path".into(), p.clone());
            }
            if let Some(h) = ws.get("headers") {
                tr.insert("headers".into(), h.clone());
            }
        }
        sb.insert("transport".into(), JsonValue::Object(tr));
    }
    Some(sb)
}

fn singbox_node_to_clash(obj: &Map<String, JsonValue>) -> Option<Map<String, JsonValue>> {
    let kind = obj.get("type")?.as_str()?.to_ascii_lowercase();
    let tag = obj.get("tag")?.as_str()?.trim().to_owned();
    let server = obj.get("server")?.as_str()?.trim().to_owned();
    let port = obj.get("server_port")?.as_u64()? as u16;
    let mut clash = Map::new();
    clash.insert("name".into(), json!(tag));
    clash.insert("server".into(), json!(server));
    clash.insert("port".into(), json!(port));
    clash.insert("udp".into(), json!(true));
    match kind.as_str() {
        "shadowsocks" => {
            clash.insert("type".into(), json!("ss"));
            clash.insert("cipher".into(), obj.get("method").cloned().unwrap_or(json!("aes-128-gcm")));
            clash.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "vmess" => {
            clash.insert("type".into(), json!("vmess"));
            clash.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            clash.insert("alterId".into(), obj.get("alter_id").cloned().unwrap_or(json!(0)));
            clash.insert("cipher".into(), obj.get("security").cloned().unwrap_or(json!("auto")));
        }
        "vless" => {
            clash.insert("type".into(), json!("vless"));
            clash.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            if let Some(flow) = obj.get("flow") {
                clash.insert("flow".into(), flow.clone());
            }
        }
        "trojan" => {
            clash.insert("type".into(), json!("trojan"));
            clash.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "hysteria2" => {
            clash.insert("type".into(), json!("hysteria2"));
            clash.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "tuic" => {
            clash.insert("type".into(), json!("tuic"));
            clash.insert("uuid".into(), obj.get("uuid").cloned().unwrap_or(json!("")));
            clash.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "anytls" => {
            clash.insert("type".into(), json!("anytls"));
            clash.insert("password".into(), obj.get("password").cloned().unwrap_or(json!("")));
        }
        "socks" => {
            clash.insert("type".into(), json!("socks5"));
            if let Some(u) = obj.get("username") {
                clash.insert("username".into(), u.clone());
            }
            if let Some(p) = obj.get("password") {
                clash.insert("password".into(), p.clone());
            }
        }
        "http" => {
            clash.insert("type".into(), json!("http"));
            if let Some(u) = obj.get("username") {
                clash.insert("username".into(), u.clone());
            }
            if let Some(p) = obj.get("password") {
                clash.insert("password".into(), p.clone());
            }
        }
        _ => return None,
    }
    if let Some(tls) = obj.get("tls").and_then(JsonValue::as_object)
        && tls.get("enabled").and_then(JsonValue::as_bool) == Some(true)
    {
        clash.insert("tls".into(), json!(true));
        if let Some(sn) = tls.get("server_name") {
            clash.insert("servername".into(), sn.clone());
        }
        if tls.get("insecure").and_then(JsonValue::as_bool) == Some(true) {
            clash.insert("skip-cert-verify".into(), json!(true));
        }
        if let Some(fp) = tls.get("utls").and_then(|u| u.get("fingerprint")) {
            clash.insert("client-fingerprint".into(), fp.clone());
        }
        if let Some(re) = tls.get("reality").and_then(JsonValue::as_object)
            && re.get("enabled").and_then(JsonValue::as_bool) == Some(true)
        {
            clash.insert(
                "reality-opts".into(),
                json!({
                    "public-key": re.get("public_key").cloned().unwrap_or(json!("")),
                    "short-id": re.get("short_id").cloned().unwrap_or(json!("")),
                }),
            );
        }
    }
    if let Some(tr) = obj.get("transport").and_then(JsonValue::as_object)
        && tr.get("type").and_then(JsonValue::as_str) == Some("ws")
    {
        clash.insert("network".into(), json!("ws"));
        let mut ws = Map::new();
        if let Some(p) = tr.get("path") {
            ws.insert("path".into(), p.clone());
        }
        if let Some(h) = tr.get("headers") {
            ws.insert("headers".into(), h.clone());
        }
        clash.insert("ws-opts".into(), JsonValue::Object(ws));
    }
    Some(clash)
}

fn parse_clash_rules(arr: &[JsonValue], skipped: &mut Vec<String>) -> Vec<RuleIr> {
    let mut out = Vec::new();
    for item in arr {
        let Some(raw) = item.as_str() else { continue };
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let kind = parts[0].to_ascii_uppercase();
        match kind.as_str() {
            "DOMAIN" if parts.len() >= 3 => out.push(RuleIr::Match {
                domain: vec![parts[1].to_owned()],
                domain_suffix: vec![],
                domain_keyword: vec![],
                ip_cidr: vec![],
                process_name: vec![],
                port: vec![],
                ip_is_private: false,
                target: parts[2].to_owned(),
            }),
            "DOMAIN-SUFFIX" if parts.len() >= 3 => out.push(RuleIr::Match {
                domain: vec![],
                domain_suffix: vec![parts[1].to_owned()],
                domain_keyword: vec![],
                ip_cidr: vec![],
                process_name: vec![],
                port: vec![],
                ip_is_private: false,
                target: parts[2].to_owned(),
            }),
            "DOMAIN-KEYWORD" if parts.len() >= 3 => out.push(RuleIr::Match {
                domain: vec![],
                domain_suffix: vec![],
                domain_keyword: vec![parts[1].to_owned()],
                ip_cidr: vec![],
                process_name: vec![],
                port: vec![],
                ip_is_private: false,
                target: parts[2].to_owned(),
            }),
            "IP-CIDR" | "IP-CIDR6" if parts.len() >= 3 => out.push(RuleIr::Match {
                domain: vec![],
                domain_suffix: vec![],
                domain_keyword: vec![],
                ip_cidr: vec![parts[1].to_owned()],
                process_name: vec![],
                port: vec![],
                ip_is_private: false,
                target: parts[2].to_owned(),
            }),
            "PROCESS-NAME" if parts.len() >= 3 => out.push(RuleIr::Match {
                domain: vec![],
                domain_suffix: vec![],
                domain_keyword: vec![],
                ip_cidr: vec![],
                process_name: vec![parts[1].to_owned()],
                port: vec![],
                ip_is_private: false,
                target: parts[2].to_owned(),
            }),
            "DST-PORT" if parts.len() >= 3 => {
                if let Ok(p) = parts[1].parse::<u16>() {
                    out.push(RuleIr::Match {
                        domain: vec![],
                        domain_suffix: vec![],
                        domain_keyword: vec![],
                        ip_cidr: vec![],
                        process_name: vec![],
                        port: vec![p],
                        ip_is_private: false,
                        target: parts[2].to_owned(),
                    });
                } else {
                    skipped.push(line.to_owned());
                }
            }
            "MATCH" if parts.len() >= 2 => out.push(RuleIr::Final {
                target: parts[1].to_owned(),
            }),
            _ => skipped.push(line.to_owned()),
        }
    }
    out
}

fn str_vec(obj: &Map<String, JsonValue>, key: &str) -> Vec<String> {
    obj.get(key)
        .and_then(JsonValue::as_array)
        .map(|a| {
            a.iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_singbox_rules(arr: &[JsonValue], route_final: Option<&str>, skipped: &mut Vec<String>) -> Vec<RuleIr> {
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        let action = obj.get("action").and_then(JsonValue::as_str).unwrap_or("");
        if matches!(action, "sniff" | "hijack-dns" | "resolve") {
            continue;
        }
        let target = if action == "reject" {
            "REJECT".to_owned()
        } else if let Some(ob) = obj.get("outbound").and_then(JsonValue::as_str) {
            ob.to_owned()
        } else {
            skipped.push(serde_json::to_string(item).unwrap_or_default());
            continue;
        };
        if obj.contains_key("rule_set") || obj.contains_key("rules") {
            skipped.push(serde_json::to_string(item).unwrap_or_default());
            continue;
        }
        let domain = str_vec(obj, "domain");
        let domain_suffix = str_vec(obj, "domain_suffix");
        let domain_keyword = str_vec(obj, "domain_keyword");
        let ip_cidr = str_vec(obj, "ip_cidr");
        let process_name = str_vec(obj, "process_name");
        let port: Vec<u16> = obj
            .get("port")
            .and_then(JsonValue::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_u64().map(|n| n as u16)).collect())
            .unwrap_or_default();
        let ip_is_private = obj.get("ip_is_private").and_then(JsonValue::as_bool) == Some(true);
        if domain.is_empty()
            && domain_suffix.is_empty()
            && domain_keyword.is_empty()
            && ip_cidr.is_empty()
            && process_name.is_empty()
            && port.is_empty()
            && !ip_is_private
        {
            skipped.push(serde_json::to_string(item).unwrap_or_default());
            continue;
        }
        out.push(RuleIr::Match {
            domain,
            domain_suffix,
            domain_keyword,
            ip_cidr,
            process_name,
            port,
            ip_is_private,
            target,
        });
    }
    if let Some(f) = route_final.filter(|s| !s.trim().is_empty()) {
        out.push(RuleIr::Final {
            target: f.to_owned(),
        });
    }
    out
}

fn build_auto_region_groups(nodes: &[NodeIr]) -> (Vec<GroupIr>, Vec<String>) {
    let mut region_buckets: Vec<(&'static str, Vec<String>)> = REGION_DEFS
        .iter()
        .map(|(label, _)| (*label, Vec::new()))
        .collect();
    for n in nodes {
        if let Some(label) = detect_region(&n.tag)
            && let Some((_, bucket)) = region_buckets.iter_mut().find(|(l, _)| *l == label)
        {
            bucket.push(n.tag.clone());
        }
    }
    let mut groups = Vec::new();
    let mut names = Vec::new();
    for (label, members) in region_buckets {
        if members.is_empty() {
            continue;
        }
        names.push(label.to_owned());
        groups.push(GroupIr {
            name: label.to_owned(),
            kind: "url-test".to_owned(),
            members,
            url: Some("https://www.gstatic.com/generate_204".to_owned()),
            interval: Some(300),
        });
    }
    (groups, names)
}

fn apply_mirror_to_url(url: &str, mirror: &str) -> String {
    let trimmed = url.trim();
    let m = mirror.trim();
    if m.is_empty() {
        return trimmed.to_owned();
    }
    if trimmed.starts_with("https://raw.githubusercontent.com/")
        || trimmed.starts_with("https://github.com/")
    {
        let prefix = if m.ends_with('/') {
            m.to_owned()
        } else {
            format!("{m}/")
        };
        return format!("{prefix}{trimmed}");
    }
    trimmed.to_owned()
}

fn emit_clash_yaml(
    nodes: &[NodeIr],
    groups: &[GroupIr],
    rules: &[RuleIr],
    overwrite_mode: bool,
    template: Option<&ConvertRuleTemplateSpec>,
) -> Result<(String, usize, usize), String> {
    let mut root = Map::new();
    root.insert("mixed-port".into(), json!(7890));
    root.insert("allow-lan".into(), json!(false));
    root.insert("mode".into(), json!("rule"));
    root.insert("log-level".into(), json!("info"));
    root.insert("unified-delay".into(), json!(true));
    root.insert(
        "proxies".into(),
        JsonValue::Array(nodes.iter().map(|n| JsonValue::Object(n.clash.clone())).collect()),
    );

    let mut out_groups = Vec::new();
    let group_names: HashSet<String> = groups.iter().map(|g| g.name.clone()).collect();
    for g in groups {
        let mut obj = Map::new();
        obj.insert("name".into(), json!(g.name));
        obj.insert("type".into(), json!(g.kind));
        obj.insert("proxies".into(), json!(g.members));
        if g.kind != "select" {
            obj.insert(
                "url".into(),
                json!(g.url.clone().unwrap_or_else(|| "https://www.gstatic.com/generate_204".to_owned())),
            );
            obj.insert("interval".into(), json!(g.interval.unwrap_or(300)));
        }
        out_groups.push(JsonValue::Object(obj));
    }
    root.insert("proxy-groups".into(), JsonValue::Array(out_groups));

    let mut rule_lines: Vec<String> = Vec::new();
    if overwrite_mode {
        let primary = groups.first().map(|g| g.name.as_str()).unwrap_or("Proxy");
        if let Some(tpl) = template
            && (!tpl.rule_sets.is_empty() || !tpl.inline_rules.is_empty())
        {
            let resolve_clash_target = |raw_target: &str| -> String {
                if raw_target.eq_ignore_ascii_case("DIRECT") {
                    "DIRECT".to_owned()
                } else if raw_target.eq_ignore_ascii_case("REJECT")
                    || raw_target.eq_ignore_ascii_case("block")
                {
                    "REJECT".to_owned()
                } else if raw_target.eq_ignore_ascii_case("PROXY") || raw_target.is_empty() {
                    primary.to_owned()
                } else if group_names.contains(raw_target) {
                    raw_target.to_owned()
                } else {
                    primary.to_owned()
                }
            };

            let mut inline_prepend = Vec::new();
            let mut inline_append = Vec::new();
            for ir in &tpl.inline_rules {
                if let Some(rule_str) = format_clash_custom_rule(ir, resolve_clash_target) {
                    if ir.position.eq_ignore_ascii_case("append") {
                        inline_append.push(rule_str);
                    } else {
                        inline_prepend.push(rule_str);
                    }
                }
            }
            rule_lines.extend(inline_prepend);

            let mut providers = Map::new();
            for rs in &tpl.rule_sets {
                let tag = rs.tag.trim();
                let raw_url = rs.url.trim();
                if tag.is_empty() || raw_url.is_empty() {
                    continue;
                }
                let final_url = apply_mirror_to_url(raw_url, &tpl.download_mirror);
                let lower_url = raw_url.to_ascii_lowercase();
                let (ext, fmt) = if lower_url.ends_with(".mrs") {
                    ("mrs", Some("mrs"))
                } else if lower_url.ends_with(".list") {
                    ("list", Some("text"))
                } else {
                    ("yaml", None)
                };
                let behavior = match rs.behavior.trim().to_ascii_lowercase().as_str() {
                    "domain" => "domain",
                    "ipcidr" | "ip-cidr" => "ipcidr",
                    _ => "classical",
                };
                let mut prov = Map::new();
                prov.insert("type".into(), json!("http"));
                prov.insert("behavior".into(), json!(behavior));
                if let Some(f) = fmt {
                    prov.insert("format".into(), json!(f));
                }
                prov.insert("url".into(), json!(final_url));
                prov.insert("path".into(), json!(format!("./ruleset/{tag}.{ext}")));
                prov.insert("interval".into(), json!(86400));
                providers.insert(tag.to_owned(), JsonValue::Object(prov));

                let mapped_target = resolve_clash_target(rs.target.trim());
                rule_lines.push(format!("RULE-SET,{tag},{mapped_target}"));
            }
            if !providers.is_empty() {
                root.insert("rule-providers".into(), JsonValue::Object(providers));
            }
            rule_lines.extend(inline_append);

            let raw_final = tpl.final_target.trim();
            let final_target = if raw_final.eq_ignore_ascii_case("DIRECT") {
                "DIRECT"
            } else if raw_final.eq_ignore_ascii_case("PROXY") || raw_final.is_empty() {
                primary
            } else if group_names.contains(raw_final) {
                raw_final
            } else {
                primary
            };
            rule_lines.push(format!("MATCH,{final_target}"));
        } else {
            rule_lines.extend([
                "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve".to_owned(),
                "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve".to_owned(),
                "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve".to_owned(),
                "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve".to_owned(),
                format!("MATCH,{primary}"),
            ]);
        }
    } else {
        for r in rules {
            match r {
                RuleIr::Match {
                    domain,
                    domain_suffix,
                    domain_keyword,
                    ip_cidr,
                    process_name,
                    port,
                    ip_is_private,
                    target,
                } => {
                    let mapped_target = if target.eq_ignore_ascii_case("direct") {
                        "DIRECT"
                    } else if target.eq_ignore_ascii_case("reject") || target.eq_ignore_ascii_case("block") {
                        "REJECT"
                    } else {
                        target.as_str()
                    };
                    for d in domain {
                        rule_lines.push(format!("DOMAIN,{d},{mapped_target}"));
                    }
                    for d in domain_suffix {
                        rule_lines.push(format!("DOMAIN-SUFFIX,{d},{mapped_target}"));
                    }
                    for d in domain_keyword {
                        rule_lines.push(format!("DOMAIN-KEYWORD,{d},{mapped_target}"));
                    }
                    for ip in ip_cidr {
                        let kw = if ip.contains(':') { "IP-CIDR6" } else { "IP-CIDR" };
                        rule_lines.push(format!("{kw},{ip},{mapped_target},no-resolve"));
                    }
                    for p in process_name {
                        rule_lines.push(format!("PROCESS-NAME,{p},{mapped_target}"));
                    }
                    for pt in port {
                        rule_lines.push(format!("DST-PORT,{pt},{mapped_target}"));
                    }
                    if *ip_is_private {
                        rule_lines.push(format!("IP-CIDR,10.0.0.0/8,{mapped_target},no-resolve"));
                        rule_lines.push(format!("IP-CIDR,172.16.0.0/12,{mapped_target},no-resolve"));
                        rule_lines.push(format!("IP-CIDR,192.168.0.0/16,{mapped_target},no-resolve"));
                    }
                }
                RuleIr::Final { target } => {
                    let mapped = if target.eq_ignore_ascii_case("direct") {
                        "DIRECT"
                    } else {
                        target.as_str()
                    };
                    rule_lines.push(format!("MATCH,{mapped}"));
                }
            }
        }
        if !rule_lines.iter().any(|l| l.starts_with("MATCH,")) {
            let primary = groups.first().map(|g| g.name.as_str()).unwrap_or("Proxy");
            rule_lines.push(format!("MATCH,{primary}"));
        }
    }
    let rule_count = rule_lines.len();
    root.insert(
        "rules".into(),
        JsonValue::Array(rule_lines.into_iter().map(JsonValue::String).collect()),
    );

    let yaml = yaml_serde::to_string(&JsonValue::Object(root))
        .map_err(|e| format!("Failed serializing converted YAML: {e}"))?;
    Ok((yaml, groups.len(), rule_count))
}

fn split_top_level_alternation(pattern: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut escaped = false;
    let mut start = 0usize;
    for (idx, ch) in pattern.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                parts.push(&pattern[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&pattern[start..]);
    parts
}

fn match_wildcard_segment(hay: &str, needle: &str) -> bool {
    let cleaned = needle
        .trim()
        .trim_start_matches('^')
        .trim_end_matches('$')
        .trim();
    if cleaned.is_empty() {
        return true;
    }
    let normalized = cleaned.replace(".+", ".*");
    let tokens: Vec<&str> = normalized
        .split(".*")
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }
    let mut cursor = hay;
    for tok in tokens {
        let lit = tok.replace("\\|", "|").replace("\\.", ".").replace("\\-", "-");
        if let Some(pos) = cursor.find(&lit) {
            cursor = &cursor[pos + lit.len()..];
        } else {
            return false;
        }
    }
    true
}

fn matches_clash_filter(text: &str, raw_pattern: &str) -> bool {
    let mut pat = raw_pattern.trim();
    if pat.is_empty() {
        return true;
    }
    let mut case_insensitive = true;
    while let Some(rest) = pat.strip_prefix("(?i)") {
        case_insensitive = true;
        pat = rest.trim_start();
    }
    while let Some(rest) = pat.strip_prefix("(?-i)") {
        case_insensitive = false;
        pat = rest.trim_start();
    }

    // Consume leading positive/negative lookaheads like (?=.*HK)(?!.*倍)
    let hay_owned = if case_insensitive {
        text.to_lowercase()
    } else {
        text.to_owned()
    };
    while pat.starts_with("(?=") || pat.starts_with("(?!") {
        let is_neg = pat.starts_with("(?!");
        let bytes = pat.as_bytes();
        let mut depth = 0usize;
        let mut end = None;
        let mut escaped = false;
        for (idx, &b) in bytes.iter().enumerate() {
            if escaped {
                escaped = false;
                continue;
            }
            match b {
                b'\\' => escaped = true,
                b'(' => depth += 1,
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close_idx) = end else { break };
        let inner = &pat[3..close_idx];
        let matched = matches_clash_filter(
            text,
            &if case_insensitive {
                format!("(?i){inner}")
            } else {
                format!("(?-i){inner}")
            },
        );
        if (!is_neg && !matched) || (is_neg && matched) {
            return false;
        }
        pat = pat[close_idx + 1..].trim_start();
        if pat.is_empty() {
            return true;
        }
    }

    // Strip a single balanced outer wrapping (...)
    while pat.starts_with('(') && pat.ends_with(')') && !pat.starts_with("(?") {
        let mut depth = 0usize;
        let mut wraps_all = true;
        let mut escaped = false;
        for (idx, ch) in pat.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && idx < pat.len() - 1 {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all {
            pat = &pat[1..pat.len() - 1];
        } else {
            break;
        }
    }

    let pat_owned = if case_insensitive {
        pat.to_lowercase()
    } else {
        pat.to_owned()
    };
    split_top_level_alternation(&pat_owned)
        .into_iter()
        .any(|branch| match_wildcard_segment(&hay_owned, branch))
}

fn emit_singbox_json(
    nodes: &[NodeIr],
    groups: &[GroupIr],
    rules: &[RuleIr],
    overwrite_mode: bool,
    reject_only_groups: &HashSet<String>,
    skipped_rules: &mut Vec<String>,
    template: Option<&ConvertRuleTemplateSpec>,
) -> Result<(String, usize, usize), String> {
    let mut outbounds = Vec::new();
    let mut emitted_outbounds: HashSet<String> = HashSet::new();
    emitted_outbounds.insert("direct".to_owned());

    let mut primary_selector = "direct".to_owned();
    if let Some(first_g) = groups.first() {
        primary_selector = first_g.name.clone();
    }

    for g in groups {
        let sb_type = if g.kind == "url-test" || g.kind == "fallback" {
            "urltest"
        } else {
            "selector"
        };
        let mapped_members: Vec<String> = g
            .members
            .iter()
            .map(|m| {
                if m.eq_ignore_ascii_case("DIRECT") {
                    "direct".to_owned()
                } else {
                    m.clone()
                }
            })
            .filter(|m| !m.eq_ignore_ascii_case("REJECT"))
            .collect();
        if mapped_members.is_empty() {
            continue;
        }
        let mut obj = Map::new();
        obj.insert("type".into(), json!(sb_type));
        obj.insert("tag".into(), json!(g.name));
        obj.insert("outbounds".into(), json!(mapped_members));
        if sb_type == "urltest" {
            obj.insert(
                "url".into(),
                json!(g.url.clone().unwrap_or_else(|| "https://www.gstatic.com/generate_204".to_owned())),
            );
            obj.insert("interval".into(), json!(format!("{}s", g.interval.unwrap_or(300))));
        }
        emitted_outbounds.insert(g.name.clone());
        outbounds.push(JsonValue::Object(obj));
    }

    for n in nodes {
        emitted_outbounds.insert(n.tag.clone());
        outbounds.push(JsonValue::Object(n.singbox.clone()));
    }
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));

    if !emitted_outbounds.contains(&primary_selector) {
        primary_selector = groups
            .iter()
            .find(|g| emitted_outbounds.contains(&g.name))
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "direct".to_owned());
    }

    let mut sb_rules = vec![
        json!({ "action": "sniff" }),
        json!({ "protocol": "dns", "action": "hijack-dns" }),
    ];
    let mut final_tag = primary_selector.clone();
    let mut sb_rule_sets: Vec<JsonValue> = Vec::new();
    if overwrite_mode {
        sb_rules.push(json!({ "ip_is_private": true, "outbound": "direct" }));
        if let Some(tpl) = template
            && (!tpl.rule_sets.is_empty() || !tpl.inline_rules.is_empty())
        {
            let resolve_sb_target = |raw_target: &str| -> Option<(&'static str, String)> {
                if raw_target.eq_ignore_ascii_case("REJECT")
                    || raw_target.eq_ignore_ascii_case("block")
                {
                    Some(("action", "reject".to_owned()))
                } else if raw_target.eq_ignore_ascii_case("DIRECT") {
                    Some(("outbound", "direct".to_owned()))
                } else if raw_target.eq_ignore_ascii_case("PROXY") || raw_target.is_empty() {
                    Some(("outbound", primary_selector.clone()))
                } else if emitted_outbounds.contains(raw_target) {
                    Some(("outbound", raw_target.to_owned()))
                } else {
                    Some(("outbound", primary_selector.clone()))
                }
            };

            let mut inline_prepend = Vec::new();
            let mut inline_append = Vec::new();
            for ir in &tpl.inline_rules {
                if let Some(rule_val) = format_singbox_custom_rule(ir, resolve_sb_target) {
                    if ir.position.eq_ignore_ascii_case("append") {
                        inline_append.push(rule_val);
                    } else {
                        inline_prepend.push(rule_val);
                    }
                }
            }
            sb_rules.extend(inline_prepend);

            for rs in &tpl.rule_sets {
                let tag = rs.tag.trim();
                let raw_url = rs.url.trim();
                if tag.is_empty() || raw_url.is_empty() {
                    continue;
                }
                let final_url = apply_mirror_to_url(raw_url, &tpl.download_mirror);
                let fmt = if raw_url.to_ascii_lowercase().ends_with(".srs") {
                    "binary"
                } else {
                    "source"
                };
                sb_rule_sets.push(json!({
                    "tag": tag,
                    "type": "remote",
                    "format": fmt,
                    "url": final_url,
                    "download_detour": primary_selector
                }));
                let raw_target = rs.target.trim();
                if raw_target.eq_ignore_ascii_case("REJECT") || raw_target.eq_ignore_ascii_case("block") {
                    sb_rules.push(json!({
                        "rule_set": [tag],
                        "action": "reject"
                    }));
                } else {
                    let outbound = if raw_target.eq_ignore_ascii_case("DIRECT") {
                        "direct"
                    } else if raw_target.eq_ignore_ascii_case("PROXY") || raw_target.is_empty() {
                        primary_selector.as_str()
                    } else if emitted_outbounds.contains(raw_target) {
                        raw_target
                    } else {
                        primary_selector.as_str()
                    };
                    sb_rules.push(json!({
                        "rule_set": [tag],
                        "outbound": outbound
                    }));
                }
            }
            sb_rules.extend(inline_append);

            let raw_final = tpl.final_target.trim();
            final_tag = if raw_final.eq_ignore_ascii_case("DIRECT") {
                "direct".to_owned()
            } else if raw_final.eq_ignore_ascii_case("PROXY") || raw_final.is_empty() {
                primary_selector.clone()
            } else if emitted_outbounds.contains(raw_final) {
                raw_final.to_owned()
            } else {
                primary_selector.clone()
            };
        }
    } else {
        for r in rules {
            match r {
                RuleIr::Match {
                    domain,
                    domain_suffix,
                    domain_keyword,
                    ip_cidr,
                    process_name,
                    port,
                    ip_is_private,
                    target,
                } => {
                    let mut obj = Map::new();
                    if !domain.is_empty() {
                        obj.insert("domain".into(), json!(domain));
                    }
                    if !domain_suffix.is_empty() {
                        obj.insert("domain_suffix".into(), json!(domain_suffix));
                    }
                    if !domain_keyword.is_empty() {
                        obj.insert("domain_keyword".into(), json!(domain_keyword));
                    }
                    if !ip_cidr.is_empty() {
                        obj.insert("ip_cidr".into(), json!(ip_cidr));
                    }
                    if !process_name.is_empty() {
                        obj.insert("process_name".into(), json!(process_name));
                    }
                    if !port.is_empty() {
                        obj.insert("port".into(), json!(port));
                    }
                    if *ip_is_private {
                        obj.insert("ip_is_private".into(), json!(true));
                    }
                    if target.eq_ignore_ascii_case("REJECT")
                        || target.eq_ignore_ascii_case("block")
                        || reject_only_groups.contains(target)
                    {
                        obj.insert("action".into(), json!("reject"));
                    } else if target.eq_ignore_ascii_case("DIRECT") {
                        obj.insert("outbound".into(), json!("direct"));
                    } else if emitted_outbounds.contains(target) {
                        obj.insert("outbound".into(), json!(target));
                    } else {
                        skipped_rules.push(format!(
                            "Rule target '{target}' not found in converted outbounds"
                        ));
                        continue;
                    }
                    sb_rules.push(JsonValue::Object(obj));
                }
                RuleIr::Final { target } => {
                    final_tag = if target.eq_ignore_ascii_case("DIRECT") {
                        "direct".to_owned()
                    } else if emitted_outbounds.contains(target) {
                        target.clone()
                    } else {
                        primary_selector.clone()
                    };
                }
            }
        }
    }

    let mut route_obj = Map::new();
    route_obj.insert("default_domain_resolver".into(), json!("dns-local"));
    route_obj.insert("auto_detect_interface".into(), json!(true));
    if !sb_rule_sets.is_empty() {
        route_obj.insert("rule_set".into(), JsonValue::Array(sb_rule_sets));
    }
    route_obj.insert("rules".into(), JsonValue::Array(sb_rules.clone()));
    route_obj.insert("final".into(), json!(final_tag));

    let doc = json!({
        "log": { "level": "info", "timestamp": true },
        "dns": {
            "servers": [
                { "type": "udp", "tag": "dns-bootstrap", "server": "223.5.5.5" },
                { "type": "https", "tag": "dns-local", "server": "dns.alidns.com", "domain_resolver": "dns-bootstrap" },
                { "type": "https", "tag": "dns-remote", "server": "1.1.1.1", "detour": primary_selector }
            ],
            "final": "dns-remote",
            "strategy": "ipv4_only"
        },
        "inbounds": [
            { "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 7890 }
        ],
        "outbounds": outbounds,
        "route": JsonValue::Object(route_obj)
    });

    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("Failed serializing converted sing-box JSON: {e}"))?;
    Ok((text, groups.len(), sb_rules.len()))
}

pub fn convert_subscription_config(req: &ConvertConfigRequest) -> Result<ConvertConfigResult, String> {
    let raw = req.raw_content.trim();
    if raw.is_empty() {
        return Err("Subscription content is empty".to_owned());
    }
    let target_yaml = req.target_format.eq_ignore_ascii_case("yaml");
    let overwrite_mode = !req.rule_mode.eq_ignore_ascii_case("preserve");

    let mut nodes: Vec<NodeIr> = Vec::new();
    let mut parsed_groups: Vec<GroupIr> = Vec::new();
    let mut parsed_rules: Vec<RuleIr> = Vec::new();
    let mut skipped_nodes: Vec<String> = Vec::new();
    let mut skipped_rules: Vec<String> = Vec::new();
    let mut reject_only_groups: HashSet<String> = HashSet::new();
    let mut used_tags: HashMap<String, usize> = HashMap::new();
    let detected_format: String;

    // 1. Detect JSON sing-box
    if raw.starts_with('{')
        && let Ok(JsonValue::Object(root)) = serde_json::from_str::<JsonValue>(raw)
        && let Some(outbounds) = root.get("outbounds").and_then(JsonValue::as_array)
    {
        detected_format = "singbox-json".to_owned();
        if !target_yaml && !overwrite_mode && !req.filter_info_nodes && !req.auto_region_groups {
            let node_count = outbounds.len();
            return Ok(ConvertConfigResult {
                detected_format,
                content: serde_json::to_string_pretty(&JsonValue::Object(root))
                    .map_err(|e| e.to_string())?,
                node_count,
                group_count: 0,
                rule_count: 0,
                skipped_nodes,
                skipped_rules,
            });
        }
        for ob in outbounds {
            let Some(obj) = ob.as_object() else { continue };
            let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("").to_ascii_lowercase();
            let tag = obj.get("tag").and_then(JsonValue::as_str).unwrap_or("").trim().to_owned();
            if matches!(kind.as_str(), "direct" | "block" | "dns") {
                continue;
            }
            if matches!(kind.as_str(), "selector" | "urltest") {
                let members = str_vec(obj, "outbounds");
                if !tag.is_empty() && !members.is_empty() {
                    parsed_groups.push(GroupIr {
                        name: tag,
                        kind: if kind == "urltest" { "url-test" } else { "select" }.to_owned(),
                        members,
                        url: obj.get("url").and_then(JsonValue::as_str).map(str::to_owned),
                        interval: None,
                    });
                }
                continue;
            }
            if req.filter_info_nodes && is_info_node(&tag) {
                skipped_nodes.push(tag);
                continue;
            }
            if !target_yaml {
                if !tag.is_empty() && !kind.is_empty() {
                    let final_tag = dedupe_node_tag(&tag, &mut used_tags);
                    let mut sb = obj.clone();
                    sb.insert("tag".into(), json!(final_tag));
                    nodes.push(NodeIr { clash: Map::new(), singbox: sb, tag: final_tag });
                }
            } else if let Some(mut clash) = singbox_node_to_clash(obj) {
                let final_tag = dedupe_node_tag(&tag, &mut used_tags);
                clash.insert("name".into(), json!(final_tag));
                let mut sb = obj.clone();
                sb.insert("tag".into(), json!(final_tag));
                nodes.push(NodeIr { clash, singbox: sb, tag: final_tag });
            } else if !tag.is_empty() {
                skipped_nodes.push(format!("{tag} ({kind})"));
            }
        }
        if !overwrite_mode
            && let Some(route) = root.get("route").and_then(JsonValue::as_object)
        {
            let arr = route.get("rules").and_then(JsonValue::as_array).cloned().unwrap_or_default();
            let route_final = route.get("final").and_then(JsonValue::as_str);
            parsed_rules = parse_singbox_rules(&arr, route_final, &mut skipped_rules);
        }
    } else if let Ok(yv) = yaml_serde::from_str::<YamlValue>(raw)
        && let JsonValue::Object(root) = yaml_value_to_json(yv)
        && (root.contains_key("proxies") || root.contains_key("proxy-groups"))
    {
        // 2. Detect Clash/Mihomo YAML
        detected_format = "clash-yaml".to_owned();
        if target_yaml && !overwrite_mode && !req.filter_info_nodes && !req.auto_region_groups {
            return Ok(ConvertConfigResult {
                detected_format,
                content: raw.to_owned(),
                node_count: root.get("proxies").and_then(JsonValue::as_array).map(|a| a.len()).unwrap_or(0),
                group_count: root.get("proxy-groups").and_then(JsonValue::as_array).map(|a| a.len()).unwrap_or(0),
                rule_count: root.get("rules").and_then(JsonValue::as_array).map(|a| a.len()).unwrap_or(0),
                skipped_nodes,
                skipped_rules,
            });
        }
        if let Some(proxies) = root.get("proxies").and_then(JsonValue::as_array) {
            for p in proxies {
                let Some(obj) = p.as_object() else { continue };
                let name = obj.get("name").and_then(JsonValue::as_str).unwrap_or("").trim().to_owned();
                if req.filter_info_nodes && is_info_node(&name) {
                    skipped_nodes.push(name);
                    continue;
                }
                if target_yaml {
                    if !name.is_empty() {
                        let final_tag = dedupe_node_tag(&name, &mut used_tags);
                        let mut clash = obj.clone();
                        clash.insert("name".into(), json!(final_tag));
                        nodes.push(NodeIr { clash, singbox: Map::new(), tag: final_tag });
                    }
                } else if let Some(mut sb) = clash_node_to_singbox(obj) {
                    let final_tag = dedupe_node_tag(&name, &mut used_tags);
                    let mut clash = obj.clone();
                    clash.insert("name".into(), json!(final_tag));
                    sb.insert("tag".into(), json!(final_tag));
                    nodes.push(NodeIr { clash, singbox: sb, tag: final_tag });
                } else if !name.is_empty() {
                    let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("unknown");
                    skipped_nodes.push(format!("{name} ({kind})"));
                }
            }
        }
        if !overwrite_mode {
            if let Some(groups) = root.get("proxy-groups").and_then(JsonValue::as_array) {
                for g in groups {
                    let Some(obj) = g.as_object() else { continue };
                    let name = obj.get("name").and_then(JsonValue::as_str).unwrap_or("").trim().to_owned();
                    let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("select").to_ascii_lowercase();
                    let mut members = str_vec(obj, "proxies");
                    let include_all = obj
                        .get("include-all")
                        .and_then(JsonValue::as_bool)
                        .unwrap_or(false)
                        || obj
                            .get("include-all-proxies")
                            .and_then(JsonValue::as_bool)
                            .unwrap_or(false);
                    let filter_pat = obj
                        .get("filter")
                        .and_then(JsonValue::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    let exclude_pat = obj
                        .get("exclude-filter")
                        .and_then(JsonValue::as_str)
                        .map(str::trim)
                        .unwrap_or("");

                    if include_all || (members.is_empty() && !filter_pat.is_empty()) {
                        let mut seen: HashSet<String> = members.iter().cloned().collect();
                        for n in &nodes {
                            if !filter_pat.is_empty() && !matches_clash_filter(&n.tag, filter_pat) {
                                continue;
                            }
                            if !exclude_pat.is_empty() && matches_clash_filter(&n.tag, exclude_pat) {
                                continue;
                            }
                            if seen.insert(n.tag.clone()) {
                                members.push(n.tag.clone());
                            }
                        }
                    }

                    if !name.is_empty() && !members.is_empty() {
                        if members
                            .iter()
                            .all(|m| m.eq_ignore_ascii_case("REJECT") || m.eq_ignore_ascii_case("block"))
                        {
                            reject_only_groups.insert(name.clone());
                        }
                        parsed_groups.push(GroupIr {
                            name,
                            kind,
                            members,
                            url: obj.get("url").and_then(JsonValue::as_str).map(str::to_owned),
                            interval: obj.get("interval").and_then(JsonValue::as_u64),
                        });
                    }
                }
            }
            if let Some(rules) = root.get("rules").and_then(JsonValue::as_array) {
                parsed_rules = parse_clash_rules(rules, &mut skipped_rules);
            }
        }
    } else {
        // 3. Share URI list (plain or Base64)
        let decoded = if raw.lines().any(|l| is_share_uri_line(l.trim())) {
            raw.to_owned()
        } else {
            decode_base64_flexible(raw)
                .ok_or_else(|| "Unrecognized subscription format (expected YAML, sing-box JSON, URI list, or Base64)".to_owned())?
        };
        detected_format = "uri-list".to_owned();
        for line in decoded.lines() {
            let l = line.trim();
            if l.is_empty() || !is_share_uri_line(l) {
                continue;
            }
            match parse_share_uri(l) {
                Ok(mut node) => {
                    if req.filter_info_nodes && is_info_node(&node.tag) {
                        skipped_nodes.push(node.tag);
                        continue;
                    }
                    let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                    node.clash.insert("name".into(), json!(final_tag));
                    node.singbox.insert("tag".into(), json!(final_tag));
                    node.tag = final_tag;
                    nodes.push(node);
                }
                Err(err) => skipped_nodes.push(err),
            }
        }
    }

    if nodes.is_empty() {
        return Err("No valid proxy nodes found in subscription".to_owned());
    }

    let valid_node_tags: HashSet<String> = nodes.iter().map(|n| n.tag.clone()).collect();
    let final_groups = if !overwrite_mode && !parsed_groups.is_empty() {
        let mut surviving = parsed_groups;
        loop {
            let valid_group_names: HashSet<String> = surviving.iter().map(|g| g.name.clone()).collect();
            let prev_len = surviving.len();
            let mut changed = false;
            surviving = surviving
                .into_iter()
                .filter_map(|mut g| {
                    let before = g.members.len();
                    g.members.retain(|m| {
                        m.eq_ignore_ascii_case("DIRECT")
                            || (target_yaml && m.eq_ignore_ascii_case("REJECT"))
                            || valid_node_tags.contains(m)
                            || valid_group_names.contains(m)
                    });
                    if g.members.len() != before {
                        changed = true;
                    }
                    if g.members.is_empty() { None } else { Some(g) }
                })
                .collect();
            if !changed && surviving.len() == prev_len {
                break;
            }
        }
        surviving
    } else {
        let all_tags: Vec<String> = nodes.iter().map(|n| n.tag.clone()).collect();
        let (region_groups, region_names) = if req.auto_region_groups {
            build_auto_region_groups(&nodes)
        } else {
            (Vec::new(), Vec::new())
        };
        let direct_tag = if target_yaml { "DIRECT" } else { "direct" }.to_owned();
        let auto_name = req
            .template
            .as_ref()
            .map(|t| t.auto_group_name.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| if target_yaml { "Auto" } else { "auto" }.to_owned());
        let proxy_name = req
            .template
            .as_ref()
            .map(|t| t.primary_group_name.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| if target_yaml { "Proxy" } else { "proxy" }.to_owned());
        let mut primary_members = vec![auto_name.clone()];
        primary_members.extend(region_names.iter().cloned());
        primary_members.extend(all_tags.iter().cloned());
        primary_members.push(direct_tag.clone());

        let mut built = vec![
            GroupIr {
                name: proxy_name.clone(),
                kind: "select".to_owned(),
                members: primary_members,
                url: None,
                interval: None,
            },
            GroupIr {
                name: auto_name.clone(),
                kind: "url-test".to_owned(),
                members: all_tags,
                url: Some("https://www.gstatic.com/generate_204".to_owned()),
                interval: Some(300),
            },
        ];
        if let Some(tpl) = &req.template {
            let mut existing_names: HashSet<String> = built.iter().map(|g| g.name.clone()).collect();
            for eg in &tpl.extra_groups {
                let gname = eg.name.trim();
                if gname.is_empty() || existing_names.contains(gname) {
                    continue;
                }
                existing_names.insert(gname.to_owned());
                let mut members = Vec::new();
                if eg.prefer_direct {
                    members.push(direct_tag.clone());
                    members.push(proxy_name.clone());
                    members.push(auto_name.clone());
                    members.extend(region_names.iter().cloned());
                } else {
                    members.push(proxy_name.clone());
                    members.push(auto_name.clone());
                    members.extend(region_names.iter().cloned());
                    members.push(direct_tag.clone());
                }
                built.push(GroupIr {
                    name: gname.to_owned(),
                    kind: "select".to_owned(),
                    members,
                    url: None,
                    interval: None,
                });
            }
        }
        built.extend(region_groups);
        built
    };

    let (content, group_count, rule_count) = if target_yaml {
        emit_clash_yaml(
            &nodes,
            &final_groups,
            &parsed_rules,
            overwrite_mode,
            req.template.as_ref(),
        )?
    } else {
        emit_singbox_json(
            &nodes,
            &final_groups,
            &parsed_rules,
            overwrite_mode,
            &reject_only_groups,
            &mut skipped_rules,
            req.template.as_ref(),
        )?
    };

    Ok(ConvertConfigResult {
        detected_format,
        content,
        node_count: nodes.len(),
        group_count,
        rule_count,
        skipped_nodes,
        skipped_rules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_base64_uri_list_to_clash_yaml_and_singbox_json() {
        let vmess_payload = STANDARD.encode(
            r#"{"v":"2","ps":"🇯🇵 Tokyo VMess","add":"jp.example.com","port":"443","id":"11111111-1111-1111-1111-111111111111","aid":"0","net":"ws","host":"jp.example.com","path":"/ws","tls":"tls"}"#,
        );
        let ss_creds = STANDARD_NO_PAD.encode("aes-128-gcm:pass123");
        let uris = [
            "vless://22222222-2222-2222-2222-222222222222@hk.example.com:443?security=reality&sni=apple.com&fp=chrome&pbk=PUBKEY&sid=abcd&flow=xtls-rprx-vision#🇭🇰%20HK-Reality".to_owned(),
            format!("vmess://{vmess_payload}"),
            "trojan://secret@sg.example.com:443?sni=sg.example.com#SG-Trojan".to_owned(),
            format!("ss://{ss_creds}@us.example.com:8388#US-SS"),
            "hysteria2://hy2pass@kr.example.com:443?sni=kr.example.com#剩余流量: 99GB".to_owned(),
        ]
        .join("\n");
        let b64 = STANDARD.encode(uris.as_bytes());

        let yaml_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: b64.clone(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        assert_eq!(yaml_res.detected_format, "uri-list");
        assert_eq!(yaml_res.node_count, 4);
        assert_eq!(yaml_res.skipped_nodes.len(), 1);
        assert!(yaml_res.content.contains("reality-opts"));
        assert!(yaml_res.content.contains("🇭🇰 香港"));
        assert!(yaml_res.content.contains("🇯🇵 日本"));

        let sb_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: b64,
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        let doc: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        assert_eq!(sb_res.node_count, 4);
        assert_eq!(doc["route"]["default_domain_resolver"], "dns-local");
        assert!(doc["outbounds"].as_array().unwrap().iter().any(|o| o["type"] == "vless" && o["tls"]["reality"]["enabled"] == true));
    }

    #[test]
    fn converts_clash_yaml_to_singbox_preserve_and_reports_skipped_rules() {
        let clash = r#"
proxies:
  - name: HK-01
    type: ss
    server: hk.example.com
    port: 8388
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies: [HK-01, DIRECT]
rules:
  - DOMAIN-SUFFIX,openai.com,Proxy
  - RULE-SET,ads,REJECT
  - GEOIP,CN,DIRECT
  - MATCH,Proxy
"#;
        let res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(res.detected_format, "clash-yaml");
        assert_eq!(res.skipped_rules.len(), 2);
        let doc: JsonValue = serde_json::from_str(&res.content).unwrap();
        let rules = doc["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r["domain_suffix"] == json!(["openai.com"])));
        assert_eq!(doc["route"]["final"], "Proxy");
    }

    #[test]
    fn converts_singbox_json_to_clash_yaml_preserve() {
        let sb = r#"{
  "outbounds": [
    { "type": "selector", "tag": "proxy", "outbounds": ["US-01", "direct"] },
    { "type": "shadowsocks", "tag": "US-01", "server": "us.example.com", "server_port": 443, "method": "aes-256-gcm", "password": "pw" },
    { "type": "direct", "tag": "direct" }
  ],
  "route": {
    "rules": [
      { "action": "sniff" },
      { "domain_suffix": ["github.com"], "outbound": "proxy" },
      { "rule_set": ["geosite-cn"], "outbound": "direct" }
    ],
    "final": "proxy"
  }
}"#;
        let res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: sb.into(),
            target_format: "yaml".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(res.detected_format, "singbox-json");
        assert_eq!(res.skipped_rules.len(), 1);
        assert!(res.content.contains("DOMAIN-SUFFIX,github.com,proxy"));
        assert!(res.content.contains("MATCH,proxy"));
    }

    #[test]
    fn preserves_clash_include_all_filter_and_reject_only_groups_to_singbox() {
        let clash = r#"
proxies:
  - { name: "🇭🇰 HK-01", type: ss, server: hk1.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇭🇰 HK-2倍", type: ss, server: hk2.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇺🇸 US-01", type: ss, server: us1.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
proxy-groups:
  - name: "节点选择"
    type: select
    proxies: ["香港分组", "广告拦截", "DIRECT"]
  - name: "香港分组"
    type: url-test
    include-all: true
    filter: "(?i)HK|香港"
    exclude-filter: "倍"
  - name: "广告拦截"
    type: select
    proxies: [REJECT]
rules:
  - DOMAIN-SUFFIX,ads.example.com,广告拦截
  - DOMAIN-SUFFIX,openai.com,香港分组
  - DOMAIN-SUFFIX,ghost.example.com,不存在的组
  - MATCH,节点选择
"#;
        let res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        let doc: JsonValue = serde_json::from_str(&res.content).unwrap();
        let outbounds = doc["outbounds"].as_array().unwrap();
        let hk_group = outbounds.iter().find(|o| o["tag"] == "香港分组").expect("香港分组 should survive");
        assert_eq!(hk_group["type"], "urltest");
        assert_eq!(hk_group["outbounds"], json!(["🇭🇰 HK-01"]));
        let main_group = outbounds.iter().find(|o| o["tag"] == "节点选择").expect("节点选择 should survive");
        assert_eq!(main_group["outbounds"], json!(["香港分组", "direct"]));
        assert!(outbounds.iter().all(|o| o["tag"] != "广告拦截"));

        let rules = doc["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r["domain_suffix"] == json!(["ads.example.com"]) && r["action"] == "reject"));
        assert!(rules.iter().any(|r| r["domain_suffix"] == json!(["openai.com"]) && r["outbound"] == "香港分组"));
        assert!(rules.iter().all(|r| r["domain_suffix"] != json!(["ghost.example.com"])));
        assert!(res.skipped_rules.iter().any(|s| s.contains("不存在的组")));
        assert_eq!(doc["route"]["final"], "节点选择");
    }

    #[test]
    fn perf_converts_300_nodes_within_budget() {
        use std::time::Instant;

        let mut yaml = String::from("proxies:\n");
        let mut uris = Vec::with_capacity(305);
        for i in 0..300 {
            match i % 3 {
                0 => {
                    yaml.push_str(&format!(
                        "  - name: \"🇭🇰 HK-{i:03}\"\n    type: vless\n    server: hk{i}.example.com\n    port: 443\n    uuid: 22222222-2222-2222-2222-222222222222\n    tls: true\n    servername: apple.com\n    reality-opts:\n      public-key: PUBKEY\n      short-id: abcd\n    client-fingerprint: chrome\n"
                    ));
                    uris.push(format!(
                        "vless://22222222-2222-2222-2222-222222222222@hk{i}.example.com:443?security=reality&sni=apple.com&fp=chrome&pbk=PUBKEY&sid=abcd&flow=xtls-rprx-vision#%F0%9F%87%AD%F0%9F%87%B0%20HK-{i:03}"
                    ));
                }
                1 => {
                    yaml.push_str(&format!(
                        "  - name: \"🇯🇵 JP-{i:03}\"\n    type: ss\n    server: jp{i}.example.com\n    port: 8388\n    cipher: aes-256-gcm\n    password: secret-{i}\n"
                    ));
                    let creds = STANDARD.encode(format!("aes-256-gcm:secret-{i}").as_bytes());
                    uris.push(format!("ss://{creds}@jp{i}.example.com:8388#JP-{i:03}"));
                }
                _ => {
                    yaml.push_str(&format!(
                        "  - name: \"🇺🇸 US-{i:03}\"\n    type: trojan\n    server: us{i}.example.com\n    port: 443\n    password: pw-{i}\n    sni: us.example.com\n"
                    ));
                    uris.push(format!("trojan://pw-{i}@us{i}.example.com:443?sni=us.example.com#US-{i:03}"));
                }
            }
        }
        yaml.push_str("proxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [DIRECT]\nrules:\n  - DOMAIN-SUFFIX,openai.com,Proxy\n  - MATCH,Proxy\n");
        let b64 = STANDARD.encode(uris.join("\n").as_bytes());

        let t0 = Instant::now();
        let yaml_preserve = convert_subscription_config(&ConvertConfigRequest {
            raw_content: yaml.clone(),
            target_format: "json".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        let yaml_preserve_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let yaml_overwrite = convert_subscription_config(&ConvertConfigRequest {
            raw_content: yaml,
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        let yaml_overwrite_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = Instant::now();
        let uri_yaml = convert_subscription_config(&ConvertConfigRequest {
            raw_content: b64.clone(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        let uri_yaml_ms = t2.elapsed().as_secs_f64() * 1000.0;

        let t3 = Instant::now();
        let uri_json = convert_subscription_config(&ConvertConfigRequest {
            raw_content: b64,
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: None,
        })
        .unwrap();
        let uri_json_ms = t3.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "[perf] converter 300 nodes: yaml->sb(preserve)={yaml_preserve_ms:.1}ms yaml->sb(overwrite)={yaml_overwrite_ms:.1}ms b64uri->yaml={uri_yaml_ms:.1}ms b64uri->sb={uri_json_ms:.1}ms"
        );
        assert_eq!(yaml_preserve.node_count, 300);
        assert_eq!(yaml_overwrite.node_count, 300);
        assert_eq!(uri_yaml.node_count, 300);
        assert_eq!(uri_json.node_count, 300);
        assert!(yaml_preserve_ms < 2000.0);
        assert!(yaml_overwrite_ms < 2000.0);
        assert!(uri_yaml_ms < 2000.0);
        assert!(uri_json_ms < 2000.0);
    }

    #[test]
    fn emits_acl4ssr_rule_template_for_clash_yaml_and_singbox_srs() {
        let clash = r#"
proxies:
  - { name: "🇭🇰 HK-01", type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇺🇸 US-01", type: ss, server: us.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
"#;
        let yaml_tpl = ConvertRuleTemplateSpec {
            primary_group_name: "🚀 节点选择".into(),
            auto_group_name: "♻️ 自动选择".into(),
            extra_groups: vec![
                ConvertExtraGroupSpec { name: "🤖 AI".into(), prefer_direct: false },
                ConvertExtraGroupSpec { name: "🐟 漏网之鱼".into(), prefer_direct: false },
            ],
            rule_sets: vec![
                ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/BanAD.yaml".into(),
                    target: "REJECT".into(),
                },
                ConvertRuleSetSpec {
                    tag: "AI".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/Ruleset/AI.yaml".into(),
                    target: "🤖 AI".into(),
                },
                ConvertRuleSetSpec {
                    tag: "ChinaDomain".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/ChinaDomain.yaml".into(),
                    target: "DIRECT".into(),
                },
            ],
            final_target: "🐟 漏网之鱼".into(),
            download_mirror: "https://gh-proxy.com/".into(),
            inline_rules: vec![],
        };
        let yres = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: Some(yaml_tpl),
        })
        .unwrap();
        assert!(yres.content.contains("rule-providers:"));
        assert!(yres.content.contains("https://gh-proxy.com/https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/BanAD.yaml"));
        assert!(yres.content.contains("RULE-SET,BanAD,REJECT"));
        assert!(yres.content.contains("RULE-SET,AI,🤖 AI"));
        assert!(yres.content.contains("MATCH,🐟 漏网之鱼"));

        let sb_tpl = ConvertRuleTemplateSpec {
            primary_group_name: "🚀 节点选择".into(),
            auto_group_name: "♻️ 自动选择".into(),
            extra_groups: vec![
                ConvertExtraGroupSpec { name: "🤖 AI".into(), prefer_direct: false },
                ConvertExtraGroupSpec { name: "🐟 漏网之鱼".into(), prefer_direct: false },
            ],
            rule_sets: vec![
                ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/BanAD.srs".into(),
                    target: "REJECT".into(),
                },
                ConvertRuleSetSpec {
                    tag: "AI".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/AI.srs".into(),
                    target: "🤖 AI".into(),
                },
                ConvertRuleSetSpec {
                    tag: "ChinaDomain".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/ChinaDomain.srs".into(),
                    target: "DIRECT".into(),
                },
            ],
            final_target: "🐟 漏网之鱼".into(),
            download_mirror: "https://gh-proxy.com/".into(),
            inline_rules: vec![],
        };
        let sres = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: Some(sb_tpl),
        })
        .unwrap();
        let doc: JsonValue = serde_json::from_str(&sres.content).unwrap();
        let rs_arr = doc["route"]["rule_set"].as_array().unwrap();
        assert_eq!(rs_arr.len(), 3);
        assert!(rs_arr.iter().any(|r| r["tag"] == "BanAD" && r["format"] == "binary"));
        let rules = doc["route"]["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r["rule_set"] == json!(["BanAD"]) && r["action"] == "reject"));
        assert!(rules.iter().any(|r| r["rule_set"] == json!(["AI"]) && r["outbound"] == "🤖 AI"));
        assert_eq!(doc["route"]["final"], "🐟 漏网之鱼");
    }

    #[test]
    fn preserves_all_native_nodes_losslessly_on_same_format_template_replace() {
        let sb_native = r#"{
  "outbounds": [
    { "type": "selector", "tag": "old-group", "outbounds": ["WG-01", "SSH-01", "SS-01", "direct"] },
    { "type": "wireguard", "tag": "WG-01", "server": "wg.example.com", "server_port": 51820, "local_address": ["10.0.0.2/32"], "private_key": "k1", "peer_public_key": "k2" },
    { "type": "ssh", "tag": "SSH-01", "server": "ssh.example.com", "server_port": 22, "user": "root" },
    { "type": "shadowsocks", "tag": "SS-01", "server": "ss.example.com", "server_port": 8388, "method": "aes-256-gcm", "password": "pw" },
    { "type": "direct", "tag": "direct" }
  ],
  "route": { "rules": [], "final": "old-group" }
}"#;
        let sb_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: sb_native.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![],
                rule_sets: vec![ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/BanAD.srs".into(),
                    target: "REJECT".into(),
                }],
                final_target: "PROXY".into(),
                download_mirror: String::new(),
                inline_rules: vec![],
            }),
        })
        .unwrap();
        assert_eq!(sb_res.node_count, 3);
        assert!(sb_res.skipped_nodes.is_empty());
        let sb_doc: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        let obs = sb_doc["outbounds"].as_array().unwrap();
        assert!(obs.iter().any(|o| o["tag"] == "WG-01" && o["type"] == "wireguard"));
        assert!(obs.iter().any(|o| o["tag"] == "SSH-01" && o["type"] == "ssh"));
        assert!(obs.iter().any(|o| o["tag"] == "🚀 节点选择"));

        let clash_native = r#"
proxies:
  - { name: "Snell-01", type: snell, server: sn.example.com, port: 443, psk: "secret", version: 4 }
  - { name: "SS-01", type: ss, server: ss.example.com, port: 8388, cipher: aes-256-gcm, password: "pw" }
proxy-groups:
  - { name: "Old", type: select, proxies: ["Snell-01", "SS-01"] }
rules:
  - MATCH,Old
"#;
        let clash_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash_native.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![],
                rule_sets: vec![ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/BanAD.yaml".into(),
                    target: "REJECT".into(),
                }],
                final_target: "PROXY".into(),
                download_mirror: String::new(),
                inline_rules: vec![],
            }),
        })
        .unwrap();
        assert_eq!(clash_res.node_count, 2);
        assert!(clash_res.skipped_nodes.is_empty());
        assert!(clash_res.content.contains("type: snell"));
        assert!(clash_res.content.contains("RULE-SET,BanAD,REJECT"));
    }

    #[test]
    fn emits_template_inline_rules_in_prepend_and_append_order() {
        let clash = r#"
proxies:
  - { name: "🇭🇰 HK-01", type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
"#;
        let inline_rules = vec![
            CustomRuleInput {
                id: "ir-1".into(),
                enabled: true,
                match_type: "domain-suffix".into(),
                value: "pre-direct.example".into(),
                target: "DIRECT".into(),
                position: "prepend".into(),
            },
            CustomRuleInput {
                id: "ir-2".into(),
                enabled: true,
                match_type: "domain".into(),
                value: "pre-ai.example".into(),
                target: "🤖 AI".into(),
                position: "prepend".into(),
            },
            CustomRuleInput {
                id: "ir-3".into(),
                enabled: false,
                match_type: "domain".into(),
                value: "disabled.example".into(),
                target: "DIRECT".into(),
                position: "prepend".into(),
            },
            CustomRuleInput {
                id: "ir-4".into(),
                enabled: true,
                match_type: "domain-keyword".into(),
                value: "post-block".into(),
                target: "REJECT".into(),
                position: "append".into(),
            },
        ];

        // Clash YAML: prepend -> rule_set -> append -> MATCH
        let yres = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![ConvertExtraGroupSpec {
                    name: "🤖 AI".into(),
                    prefer_direct: false,
                }],
                rule_sets: vec![ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/BanAD.yaml".into(),
                    target: "REJECT".into(),
                }],
                inline_rules: inline_rules.clone(),
                final_target: "DIRECT".into(),
                download_mirror: String::new(),
            }),
        })
        .unwrap();
        let ydoc: YamlValue = yaml_serde::from_str(&yres.content).unwrap();
        let yrules: Vec<String> = ydoc["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        assert!(!yrules.iter().any(|r| r.contains("disabled.example")));
        let y_pre_direct = yrules
            .iter()
            .position(|r| r == "DOMAIN-SUFFIX,pre-direct.example,DIRECT")
            .unwrap();
        let y_pre_ai = yrules
            .iter()
            .position(|r| r == "DOMAIN,pre-ai.example,🤖 AI")
            .unwrap();
        let y_rs = yrules
            .iter()
            .position(|r| r == "RULE-SET,BanAD,REJECT")
            .unwrap();
        let y_post = yrules
            .iter()
            .position(|r| r == "DOMAIN-KEYWORD,post-block,REJECT")
            .unwrap();
        let y_match = yrules.iter().position(|r| r == "MATCH,DIRECT").unwrap();
        assert!(y_pre_direct < y_pre_ai);
        assert!(y_pre_ai < y_rs);
        assert!(y_rs < y_post);
        assert!(y_post < y_match);

        // sing-box JSON: leading actions -> prepend -> rule_set -> append (final = DIRECT)
        let sres = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![ConvertExtraGroupSpec {
                    name: "🤖 AI".into(),
                    prefer_direct: false,
                }],
                rule_sets: vec![ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/BanAD.srs".into(),
                    target: "REJECT".into(),
                }],
                inline_rules: inline_rules.clone(),
                final_target: "DIRECT".into(),
                download_mirror: String::new(),
            }),
        })
        .unwrap();
        let sdoc: JsonValue = serde_json::from_str(&sres.content).unwrap();
        let srules = sdoc["route"]["rules"].as_array().unwrap();
        assert!(!srules.iter().any(|r| r["domain"] == json!(["disabled.example"])));
        let s_pre_direct = srules
            .iter()
            .position(|r| r["domain_suffix"] == json!(["pre-direct.example"]) && r["outbound"] == "direct")
            .unwrap();
        let s_pre_ai = srules
            .iter()
            .position(|r| r["domain"] == json!(["pre-ai.example"]) && r["outbound"] == "🤖 AI")
            .unwrap();
        let s_rs = srules
            .iter()
            .position(|r| r["rule_set"] == json!(["BanAD"]) && r["action"] == "reject")
            .unwrap();
        let s_post = srules
            .iter()
            .position(|r| r["domain_keyword"] == json!(["post-block"]) && r["action"] == "reject")
            .unwrap();
        assert!(s_pre_direct >= 3);
        assert!(s_pre_direct < s_pre_ai);
        assert!(s_pre_ai < s_rs);
        assert!(s_rs < s_post);
        assert_eq!(sdoc["route"]["final"], "direct");

        // Inline-only template (zero rule_sets) must NOT fall back to hardcoded LAN-only rules
        let y_only = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![ConvertExtraGroupSpec {
                    name: "🤖 AI".into(),
                    prefer_direct: false,
                }],
                rule_sets: vec![],
                inline_rules: inline_rules.clone(),
                final_target: "🤖 AI".into(),
                download_mirror: String::new(),
            }),
        })
        .unwrap();
        let y_only_doc: YamlValue = yaml_serde::from_str(&y_only.content).unwrap();
        assert!(y_only_doc.get("rule-providers").is_none());
        let y_only_rules: Vec<&str> = y_only_doc["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            y_only_rules,
            vec![
                "DOMAIN-SUFFIX,pre-direct.example,DIRECT",
                "DOMAIN,pre-ai.example,🤖 AI",
                "DOMAIN-KEYWORD,post-block,REJECT",
                "MATCH,🤖 AI",
            ]
        );

        let s_only = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "🚀 节点选择".into(),
                auto_group_name: "♻️ 自动选择".into(),
                extra_groups: vec![ConvertExtraGroupSpec {
                    name: "🤖 AI".into(),
                    prefer_direct: false,
                }],
                rule_sets: vec![],
                inline_rules,
                final_target: "🤖 AI".into(),
                download_mirror: String::new(),
            }),
        })
        .unwrap();
        let s_only_doc: JsonValue = serde_json::from_str(&s_only.content).unwrap();
        assert!(s_only_doc["route"].get("rule_set").is_none());
        assert_eq!(s_only_doc["route"]["final"], "🤖 AI");
        assert!(s_only_doc["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["domain_suffix"] == json!(["pre-direct.example"]) && r["outbound"] == "direct"));
    }
}
