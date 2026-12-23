//! Shared configuration override pipeline supporting:
//! - DNS anti-leak & custom presets (Mihomo/Concord YAML & sing-box 1.14+ JSON)
//! - Clash Verge Rev-compatible YAML/JSON Merge overrides (`prepend-*` / `append-*` + deep merge)
//! - Sandboxed JavaScript `main(config, profileName)` override scripts via `quickjs-jit`
//! - Structured custom routing rules (prepend / append)

use std::cell::RefCell;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rquickjs::{Context, Exception, Function, Runtime, Value as JsValue};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number as JsonNumber, Value as JsonValue, json};
use url::Url;
use yaml_serde::Value as YamlValue;

const JS_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
const JS_MAX_STACK_BYTES: usize = 1024 * 1024;
const JS_TIMEOUT_MS: u64 = 3_000;
const MAX_CONSOLE_LOGS: usize = 100;

const DEFAULT_DOMESTIC_DOH: &[&str] = &[
    "https://dns.alidns.com/dns-query",
    "https://doh.pub/dns-query",
];
const DEFAULT_OVERSEAS_DOH: &[&str] = &[
    "https://1.1.1.1/dns-query",
    "https://8.8.8.8/dns-query",
];
const DEFAULT_FAKE_IP_FILTER: &[&str] = &[
    "*.lan",
    "*.local",
    "+.msftconnecttest.com",
    "+.msftncsi.com",
    "time.*.com",
    "ntp.*.com",
    "+.pool.ntp.org",
    "localhost.ptlogin2.qq.com",
];
const DNS_CN_RULESET_TAG: &str = "mio-geosite-cn";
const DEFAULT_CLASH_CN_MRS_URL: &str =
    "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/cn.mrs";
const RAW_CLASH_CN_MRS_URL: &str =
    "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.mrs";
const DEFAULT_SINGBOX_CN_SRS_URL: &str =
    "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@sing/geo/geosite/cn.srs";
const RAW_SINGBOX_CN_SRS_URL: &str =
    "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geosite/cn.srs";

pub(crate) fn resolve_dns_cn_ruleset_url(format: &str, download_mirror: &str) -> String {
    let is_yaml = format.eq_ignore_ascii_case("yaml");
    let default_url = if is_yaml {
        DEFAULT_CLASH_CN_MRS_URL
    } else {
        DEFAULT_SINGBOX_CN_SRS_URL
    };
    let raw_url = if is_yaml {
        RAW_CLASH_CN_MRS_URL
    } else {
        RAW_SINGBOX_CN_SRS_URL
    };
    let m = download_mirror.trim();
    if m.is_empty() {
        return default_url.to_owned();
    }
    if m.contains("jsdelivr.net") {
        let base = if m.starts_with("http://") || m.starts_with("https://") {
            m.trim_end_matches('/').to_owned()
        } else {
            format!("https://{}", m.trim_end_matches('/'))
        };
        return default_url.replacen("https://fastly.jsdelivr.net", &base, 1);
    }
    let prefix = if m.ends_with('/') {
        m.to_owned()
    } else {
        format!("{m}/")
    };
    format!("{prefix}{raw_url}")
}

fn pin_clash_direct_dns(srv: &str) -> String {
    let trimmed = srv.trim();
    if trimmed.contains('#') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}#DIRECT")
    }
}

fn default_dns_mode() -> String {
    "follow".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_rule_position() -> String {
    "prepend".to_owned()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsOverrideConfig {
    #[serde(default = "default_dns_mode")]
    pub mode: String,
    #[serde(default = "default_true")]
    pub fake_ip: bool,
    #[serde(default)]
    pub ipv6: bool,
    #[serde(default = "default_true")]
    pub respect_rules: bool,
    #[serde(default)]
    pub domestic_servers: Vec<String>,
    #[serde(default)]
    pub overseas_servers: Vec<String>,
    #[serde(default)]
    pub fake_ip_filter: Vec<String>,
}

impl Default for DnsOverrideConfig {
    fn default() -> Self {
        Self {
            mode: default_dns_mode(),
            fake_ip: true,
            ipv6: false,
            respect_rules: true,
            domestic_servers: DEFAULT_DOMESTIC_DOH.iter().map(|s| (*s).to_owned()).collect(),
            overseas_servers: DEFAULT_OVERSEAS_DOH.iter().map(|s| (*s).to_owned()).collect(),
            fake_ip_filter: DEFAULT_FAKE_IP_FILTER.iter().map(|s| (*s).to_owned()).collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideStepInput {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomRuleInput {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub match_type: String,
    pub value: String,
    pub target: String,
    #[serde(default = "default_rule_position")]
    pub position: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverridePipelineRequest {
    pub format: String,
    pub raw_content: String,
    #[serde(default)]
    pub profile_name: String,
    #[serde(default)]
    pub dns_preset: DnsOverrideConfig,
    #[serde(default)]
    pub items: Vec<OverrideStepInput>,
    #[serde(default)]
    pub custom_rules: Vec<CustomRuleInput>,
    #[serde(default)]
    pub download_mirror: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OverrideLogLine {
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverridePipelineResult {
    pub content: String,
    pub logs: Vec<OverrideLogLine>,
    pub applied_overrides: usize,
    pub applied_rules: usize,
}

fn yaml_key_to_string(key: YamlValue) -> String {
    match key {
        YamlValue::String(s) => s,
        YamlValue::Bool(b) => b.to_string(),
        YamlValue::Number(n) => n.to_string(),
        YamlValue::Null => "null".to_owned(),
        YamlValue::Tagged(t) => yaml_key_to_string(t.value),
        other => yaml_serde::to_string(&other)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    }
}

pub fn yaml_value_to_json(val: YamlValue) -> JsonValue {
    match val {
        YamlValue::Null => JsonValue::Null,
        YamlValue::Bool(b) => JsonValue::Bool(b),
        YamlValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                JsonValue::Number(JsonNumber::from(i))
            } else if let Some(u) = n.as_u64() {
                JsonValue::Number(JsonNumber::from(u))
            } else if let Some(f) = n.as_f64() {
                JsonNumber::from_f64(f)
                    .map(JsonValue::Number)
                    .unwrap_or(JsonValue::Null)
            } else {
                JsonValue::Null
            }
        }
        YamlValue::String(s) => JsonValue::String(s),
        YamlValue::Sequence(seq) => {
            JsonValue::Array(seq.into_iter().map(yaml_value_to_json).collect())
        }
        YamlValue::Mapping(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(yaml_key_to_string(k), yaml_value_to_json(v));
            }
            JsonValue::Object(out)
        }
        YamlValue::Tagged(tagged) => yaml_value_to_json(tagged.value),
    }
}

fn parse_root_config(format: &str, raw: &str) -> Result<Map<String, JsonValue>, String> {
    let val = if format.eq_ignore_ascii_case("yaml") {
        let yv: YamlValue = yaml_serde::from_str(raw)
            .map_err(|e| format!("Invalid YAML config: {e}"))?;
        yaml_value_to_json(yv)
    } else {
        serde_json::from_str::<JsonValue>(raw)
            .map_err(|e| format!("Invalid JSON config: {e}"))?
    };
    match val {
        JsonValue::Object(map) => Ok(map),
        _ => Err("Root config must be an object/mapping".to_owned()),
    }
}

fn clean_list(items: &[String], fallback: &[&str]) -> Vec<String> {
    let out: Vec<String> = items
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if out.is_empty() {
        fallback.iter().map(|s| (*s).to_owned()).collect()
    } else {
        out
    }
}

fn is_ip_literal(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed.parse::<IpAddr>().is_ok()
}

fn resolve_primary_proxy_tag_yaml(root: &Map<String, JsonValue>) -> String {
    if let Some(groups) = root.get("proxy-groups").and_then(JsonValue::as_array) {
        let mut fallback: Option<String> = None;
        for g in groups {
            let Some(obj) = g.as_object() else { continue };
            let name = obj.get("name").and_then(JsonValue::as_str).unwrap_or("").trim();
            if name.is_empty() || name.eq_ignore_ascii_case("GLOBAL") {
                continue;
            }
            let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("");
            if kind.eq_ignore_ascii_case("select") {
                return name.to_owned();
            }
            if fallback.is_none() {
                fallback = Some(name.to_owned());
            }
        }
        if let Some(f) = fallback {
            return f;
        }
    }
    "PROXY".to_owned()
}

fn resolve_primary_proxy_tag_singbox(root: &Map<String, JsonValue>) -> Option<String> {
    let outbounds = root.get("outbounds").and_then(JsonValue::as_array)?;
    let mut fallback: Option<String> = None;
    for ob in outbounds {
        let Some(obj) = ob.as_object() else { continue };
        let tag = obj.get("tag").and_then(JsonValue::as_str).unwrap_or("").trim();
        if tag.is_empty() || tag.eq_ignore_ascii_case("global") {
            continue;
        }
        let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("");
        if kind.eq_ignore_ascii_case("selector") {
            return Some(tag.to_owned());
        }
        if kind.eq_ignore_ascii_case("urltest") && fallback.is_none() {
            fallback = Some(tag.to_owned());
        }
    }
    fallback
}

fn resolve_direct_outbound_tag_singbox(root: &Map<String, JsonValue>) -> String {
    if let Some(outbounds) = root.get("outbounds").and_then(JsonValue::as_array) {
        for ob in outbounds {
            let Some(obj) = ob.as_object() else { continue };
            if obj
                .get("type")
                .and_then(JsonValue::as_str)
                .is_some_and(|t| t.eq_ignore_ascii_case("direct"))
                && let Some(tag) = obj.get("tag").and_then(JsonValue::as_str)
                && !tag.trim().is_empty()
            {
                return tag.trim().to_owned();
            }
        }
    }
    "direct".to_owned()
}

fn parse_singbox_dns_server(
    raw: &str,
    tag: &str,
    domain_resolver: Option<&str>,
    detour: Option<&str>,
) -> JsonValue {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("local") || trimmed.eq_ignore_ascii_case("system") {
        return json!({ "type": "local", "tag": tag });
    }
    let mut obj = Map::new();
    obj.insert("tag".to_owned(), JsonValue::String(tag.to_owned()));

    let (server_host, is_domain) = if let Ok(url) = Url::parse(trimmed)
        && let Some(host) = url.host_str()
    {
        let scheme = url.scheme().to_ascii_lowercase();
        let host_clean = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        match scheme.as_str() {
            "https" | "h3" => {
                obj.insert("type".to_owned(), JsonValue::String("https".to_owned()));
                obj.insert("server".to_owned(), JsonValue::String(host_clean.clone()));
                if let Some(port) = url.port() {
                    obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(port)));
                }
                let path = url.path();
                if !path.is_empty() && path != "/dns-query" {
                    obj.insert("path".to_owned(), JsonValue::String(path.to_owned()));
                }
            }
            "tls" | "dot" => {
                obj.insert("type".to_owned(), JsonValue::String("tls".to_owned()));
                obj.insert("server".to_owned(), JsonValue::String(host_clean.clone()));
                if let Some(port) = url.port() {
                    obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(port)));
                }
            }
            "tcp" => {
                obj.insert("type".to_owned(), JsonValue::String("tcp".to_owned()));
                obj.insert("server".to_owned(), JsonValue::String(host_clean.clone()));
                if let Some(port) = url.port() {
                    obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(port)));
                }
            }
            "quic" => {
                obj.insert("type".to_owned(), JsonValue::String("quic".to_owned()));
                obj.insert("server".to_owned(), JsonValue::String(host_clean.clone()));
                if let Some(port) = url.port() {
                    obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(port)));
                }
            }
            _ => {
                obj.insert("type".to_owned(), JsonValue::String("udp".to_owned()));
                obj.insert("server".to_owned(), JsonValue::String(host_clean.clone()));
                if let Some(port) = url.port() {
                    obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(port)));
                }
            }
        }
        let domain = !is_ip_literal(&host_clean);
        (host_clean, domain)
    } else {
        obj.insert("type".to_owned(), JsonValue::String("udp".to_owned()));
        let (host, port) = if let Some((h, p)) = trimmed.rsplit_once(':')
            && let Ok(parsed_port) = p.parse::<u16>()
            && !h.contains(':')
        {
            (h.to_owned(), Some(parsed_port))
        } else {
            (trimmed.to_owned(), None)
        };
        obj.insert("server".to_owned(), JsonValue::String(host.clone()));
        if let Some(p) = port {
            obj.insert("server_port".to_owned(), JsonValue::Number(JsonNumber::from(p)));
        }
        let domain = !is_ip_literal(&host);
        (host, domain)
    };

    let _ = server_host;
    if is_domain && let Some(resolver) = domain_resolver {
        obj.insert("domain_resolver".to_owned(), JsonValue::String(resolver.to_owned()));
    }
    if let Some(det) = detour {
        obj.insert("detour".to_owned(), JsonValue::String(det.to_owned()));
    }
    JsonValue::Object(obj)
}

pub(crate) fn apply_dns_preset(
    format: &str,
    root: &mut Map<String, JsonValue>,
    dns_cfg: &DnsOverrideConfig,
    download_mirror: &str,
) {
    let mode = dns_cfg.mode.trim().to_ascii_lowercase();
    if mode != "anti-leak" && mode != "custom" {
        return;
    }

    let is_custom = mode == "custom";
    let domestic = if is_custom {
        clean_list(&dns_cfg.domestic_servers, DEFAULT_DOMESTIC_DOH)
    } else {
        DEFAULT_DOMESTIC_DOH.iter().map(|s| (*s).to_owned()).collect()
    };
    let overseas = if is_custom {
        clean_list(&dns_cfg.overseas_servers, DEFAULT_OVERSEAS_DOH)
    } else {
        DEFAULT_OVERSEAS_DOH.iter().map(|s| (*s).to_owned()).collect()
    };
    let fake_ip_filter = if is_custom {
        clean_list(&dns_cfg.fake_ip_filter, DEFAULT_FAKE_IP_FILTER)
    } else {
        DEFAULT_FAKE_IP_FILTER.iter().map(|s| (*s).to_owned()).collect()
    };

    if format.eq_ignore_ascii_case("yaml") {
        let mut providers = root
            .get("rule-providers")
            .and_then(JsonValue::as_object)
            .cloned()
            .unwrap_or_default();
        providers.insert(
            DNS_CN_RULESET_TAG.to_owned(),
            json!({
                "type": "http",
                "behavior": "domain",
                "format": "mrs",
                "path": "./ruleset/mio-geosite-cn.mrs",
                "url": resolve_dns_cn_ruleset_url("yaml", download_mirror),
                "interval": 86400
            }),
        );
        root.insert("rule-providers".to_owned(), JsonValue::Object(providers));

        let mut dns = Map::new();
        dns.insert("enable".to_owned(), JsonValue::Bool(true));
        dns.insert("ipv6".to_owned(), JsonValue::Bool(dns_cfg.ipv6));
        dns.insert(
            "enhanced-mode".to_owned(),
            JsonValue::String(if dns_cfg.fake_ip { "fake-ip" } else { "redir-host" }.to_owned()),
        );
        if dns_cfg.fake_ip {
            dns.insert("fake-ip-range".to_owned(), JsonValue::String("198.18.0.1/16".to_owned()));
            dns.insert(
                "fake-ip-filter".to_owned(),
                JsonValue::Array(fake_ip_filter.into_iter().map(JsonValue::String).collect()),
            );
        }
        dns.insert("respect-rules".to_owned(), JsonValue::Bool(dns_cfg.respect_rules));
        dns.insert(
            "default-nameserver".to_owned(),
            json!(["223.5.5.5", "119.29.29.29"]),
        );
        dns.insert(
            "proxy-server-nameserver".to_owned(),
            JsonValue::Array(domestic.iter().cloned().map(JsonValue::String).collect()),
        );
        let mut policy = Map::new();
        policy.insert(
            format!("rule-set:{DNS_CN_RULESET_TAG}"),
            JsonValue::Array(
                domestic
                    .iter()
                    .map(|s| JsonValue::String(pin_clash_direct_dns(s)))
                    .collect(),
            ),
        );
        dns.insert("nameserver-policy".to_owned(), JsonValue::Object(policy));
        dns.insert(
            "nameserver".to_owned(),
            JsonValue::Array(overseas.into_iter().map(JsonValue::String).collect()),
        );
        root.insert("dns".to_owned(), JsonValue::Object(dns));

        if !root.contains_key("sniffer") {
            root.insert(
                "sniffer".to_owned(),
                json!({
                    "enable": true,
                    "sniff": {
                        "HTTP": { "ports": [80, "8080-8880"] },
                        "TLS": { "ports": [443, 8443] },
                        "QUIC": { "ports": [443, 8443] }
                    }
                }),
            );
        }
        return;
    }

    // sing-box 1.14+ typed DNS schema
    let primary_proxy = resolve_primary_proxy_tag_singbox(root);
    let mut servers = Vec::new();
    servers.push(json!({
        "type": "udp",
        "tag": "dns-bootstrap",
        "server": "223.5.5.5"
    }));
    for (idx, srv) in domestic.iter().enumerate() {
        let tag = if idx == 0 {
            "dns-local".to_owned()
        } else {
            format!("dns-local-{}", idx + 1)
        };
        servers.push(parse_singbox_dns_server(srv, &tag, Some("dns-bootstrap"), None));
    }
    for (idx, srv) in overseas.iter().enumerate() {
        let tag = if idx == 0 {
            "dns-remote".to_owned()
        } else {
            format!("dns-remote-{}", idx + 1)
        };
        servers.push(parse_singbox_dns_server(
            srv,
            &tag,
            if primary_proxy.is_some() { None } else { Some("dns-bootstrap") },
            primary_proxy.as_deref(),
        ));
    }
    if dns_cfg.fake_ip {
        let mut fakeip = Map::new();
        fakeip.insert("type".to_owned(), JsonValue::String("fakeip".to_owned()));
        fakeip.insert("tag".to_owned(), JsonValue::String("dns-fakeip".to_owned()));
        fakeip.insert("inet4_range".to_owned(), JsonValue::String("198.18.0.0/15".to_owned()));
        if dns_cfg.ipv6 {
            fakeip.insert("inet6_range".to_owned(), JsonValue::String("fc00::/18".to_owned()));
        }
        servers.push(JsonValue::Object(fakeip));
    }

    let mut rules = Vec::new();
    if dns_cfg.fake_ip {
        let mut suffixes = Vec::new();
        let mut regexes = Vec::new();
        let to_domain_regex = |pattern: &str| -> String {
            let mut out = String::with_capacity(pattern.len() + 6);
            out.push('^');
            for ch in pattern.chars() {
                match ch {
                    '*' => out.push_str(".*"),
                    '.' => out.push_str("\\."),
                    '+' => out.push_str("\\+"),
                    '?' => out.push_str("\\?"),
                    _ => out.push(ch),
                }
            }
            out.push('$');
            out
        };
        for pat in &fake_ip_filter {
            let p = pat.trim();
            if p.is_empty() {
                continue;
            }
            if let Some(suf) = p.strip_prefix("+.") {
                suffixes.push(JsonValue::String(suf.to_owned()));
            } else if let Some(suf) = p.strip_prefix("*.") {
                if !suf.contains('*') {
                    suffixes.push(JsonValue::String(suf.to_owned()));
                } else {
                    regexes.push(JsonValue::String(to_domain_regex(p)));
                }
            } else if p.contains('*') {
                regexes.push(JsonValue::String(to_domain_regex(p)));
            } else {
                suffixes.push(JsonValue::String(p.to_owned()));
            }
        }
        if !suffixes.is_empty() || !regexes.is_empty() {
            let mut bypass_rule = Map::new();
            if !suffixes.is_empty() {
                bypass_rule.insert("domain_suffix".to_owned(), JsonValue::Array(suffixes));
            }
            if !regexes.is_empty() {
                bypass_rule.insert("domain_regex".to_owned(), JsonValue::Array(regexes));
            }
            bypass_rule.insert("server".to_owned(), JsonValue::String("dns-local".to_owned()));
            rules.push(JsonValue::Object(bypass_rule));
        }
    }
    rules.push(json!({
        "rule_set": [DNS_CN_RULESET_TAG],
        "server": "dns-local"
    }));
    if dns_cfg.fake_ip {
        let qtypes = if dns_cfg.ipv6 {
            json!(["A", "AAAA"])
        } else {
            json!(["A"])
        };
        rules.push(json!({
            "query_type": qtypes,
            "server": "dns-fakeip"
        }));
    }

    let mut dns = Map::new();
    dns.insert("servers".to_owned(), JsonValue::Array(servers));
    dns.insert("rules".to_owned(), JsonValue::Array(rules));
    dns.insert("final".to_owned(), JsonValue::String("dns-remote".to_owned()));
    dns.insert(
        "strategy".to_owned(),
        JsonValue::String(if dns_cfg.ipv6 { "prefer_ipv4" } else { "ipv4_only" }.to_owned()),
    );
    root.insert("dns".to_owned(), JsonValue::Object(dns));

    let route = root
        .entry("route".to_owned())
        .or_insert_with(|| JsonValue::Object(Map::new()));
    if let Some(route_map) = route.as_object_mut() {
        route_map.insert(
            "default_domain_resolver".to_owned(),
            JsonValue::String("dns-local".to_owned()),
        );
        let cn_srs_url = resolve_dns_cn_ruleset_url("json", download_mirror);
        let rule_sets = route_map
            .entry("rule_set".to_owned())
            .or_insert_with(|| JsonValue::Array(Vec::new()));
        if let Some(arr) = rule_sets.as_array_mut() {
            if let Some(existing) = arr.iter_mut().find(|item| {
                item.get("tag").and_then(JsonValue::as_str) == Some(DNS_CN_RULESET_TAG)
            }) {
                if let Some(obj) = existing.as_object_mut() {
                    obj.insert("type".to_owned(), JsonValue::String("remote".to_owned()));
                    obj.insert("format".to_owned(), JsonValue::String("binary".to_owned()));
                    obj.insert("url".to_owned(), JsonValue::String(cn_srs_url));
                }
            } else {
                arr.push(json!({
                    "tag": DNS_CN_RULESET_TAG,
                    "type": "remote",
                    "format": "binary",
                    "url": cn_srs_url
                }));
            }
        }
    }
}

fn deep_merge_objects(target: &mut Map<String, JsonValue>, patch: Map<String, JsonValue>) {
    for (key, value) in patch {
        match (target.get_mut(&key), value) {
            (Some(JsonValue::Object(t_map)), JsonValue::Object(p_map)) => {
                deep_merge_objects(t_map, p_map);
            }
            (_, v) => {
                target.insert(key, v);
            }
        }
    }
}

fn singbox_leading_action_count(rules: &[JsonValue]) -> usize {
    let mut idx = 0usize;
    for r in rules {
        let Some(obj) = r.as_object() else { break };
        let action = obj
            .get("action")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(action.as_str(), "sniff" | "hijack-dns" | "resolve") {
            idx += 1;
        } else {
            break;
        }
    }
    idx
}

fn apply_merge_override(
    format: &str,
    root: &mut Map<String, JsonValue>,
    raw_merge: &str,
    name: &str,
) -> Result<(), String> {
    if raw_merge.trim().is_empty() {
        return Ok(());
    }
    let yv: YamlValue = yaml_serde::from_str(raw_merge)
        .map_err(|e| format!("Merge override '{name}' invalid YAML/JSON: {e}"))?;
    let JsonValue::Object(mut patch) = yaml_value_to_json(yv) else {
        return Err(format!("Merge override '{name}' root must be an object/mapping"));
    };

    let prepend_rules = patch.remove("prepend-rules").and_then(|v| v.as_array().cloned());
    let append_rules = patch.remove("append-rules").and_then(|v| v.as_array().cloned());

    if format.eq_ignore_ascii_case("yaml") {
        for (directive, key, is_prepend) in [
            ("prepend-proxies", "proxies", true),
            ("append-proxies", "proxies", false),
            ("prepend-proxy-groups", "proxy-groups", true),
            ("append-proxy-groups", "proxy-groups", false),
        ] {
            if let Some(items) = patch.remove(directive).and_then(|v| v.as_array().cloned()) {
                let entry = root
                    .entry(key.to_owned())
                    .or_insert_with(|| JsonValue::Array(Vec::new()));
                if let Some(arr) = entry.as_array_mut() {
                    if is_prepend {
                        let mut next = items;
                        next.extend(std::mem::take(arr));
                        *arr = next;
                    } else {
                        arr.extend(items);
                    }
                }
            }
        }
        if let Some(items) = prepend_rules {
            let entry = root
                .entry("rules".to_owned())
                .or_insert_with(|| JsonValue::Array(Vec::new()));
            if let Some(arr) = entry.as_array_mut() {
                let mut next = items;
                next.extend(std::mem::take(arr));
                *arr = next;
            }
        }
        if let Some(items) = append_rules {
            let entry = root
                .entry("rules".to_owned())
                .or_insert_with(|| JsonValue::Array(Vec::new()));
            if let Some(arr) = entry.as_array_mut() {
                let match_idx = arr.iter().position(|item| {
                    item.as_str()
                        .is_some_and(|s| s.trim_start().to_ascii_uppercase().starts_with("MATCH,"))
                });
                if let Some(pos) = match_idx {
                    let tail = arr.split_off(pos);
                    arr.extend(items);
                    arr.extend(tail);
                } else {
                    arr.extend(items);
                }
            }
        }
    } else {
        for (directive, key, is_prepend) in [
            ("prepend-outbounds", "outbounds", true),
            ("append-outbounds", "outbounds", false),
        ] {
            if let Some(items) = patch.remove(directive).and_then(|v| v.as_array().cloned()) {
                let entry = root
                    .entry(key.to_owned())
                    .or_insert_with(|| JsonValue::Array(Vec::new()));
                if let Some(arr) = entry.as_array_mut() {
                    if is_prepend {
                        let mut next = items;
                        next.extend(std::mem::take(arr));
                        *arr = next;
                    } else {
                        arr.extend(items);
                    }
                }
            }
        }
        if prepend_rules.is_some() || append_rules.is_some() {
            let route = root
                .entry("route".to_owned())
                .or_insert_with(|| JsonValue::Object(Map::new()));
            if let Some(route_map) = route.as_object_mut() {
                let rules_entry = route_map
                    .entry("rules".to_owned())
                    .or_insert_with(|| JsonValue::Array(Vec::new()));
                if let Some(arr) = rules_entry.as_array_mut() {
                    if let Some(items) = prepend_rules {
                        let insert_at = singbox_leading_action_count(arr);
                        let tail = arr.split_off(insert_at);
                        arr.extend(items);
                        arr.extend(tail);
                    }
                    if let Some(items) = append_rules {
                        arr.extend(items);
                    }
                }
            }
        }
    }

    deep_merge_objects(root, patch);
    Ok(())
}

fn format_js_exception(ctx: &rquickjs::Ctx<'_>, err: rquickjs::Error, timed_out: bool, name: &str) -> String {
    if timed_out {
        return format!("Script override '{name}' timed out");
    }
    let caught = ctx.catch();
    if let Some(exc) = caught.into_object().and_then(Exception::from_object) {
        let msg = exc.message().unwrap_or_default();
        let stack = exc.stack().unwrap_or_default();
        if !stack.trim().is_empty() {
            return format!("Script override '{name}' error: {msg}\n{stack}");
        }
        if !msg.trim().is_empty() {
            return format!("Script override '{name}' error: {msg}");
        }
    }
    format!("Script override '{name}' error: {err}")
}

fn apply_script_override_with_timeout(
    root: &mut Map<String, JsonValue>,
    script: &str,
    profile_name: &str,
    override_name: &str,
    timeout_ms: u64,
    logs: &mut Vec<OverrideLogLine>,
) -> Result<(), String> {
    if script.trim().is_empty() {
        return Ok(());
    }

    let runtime = Runtime::new().map_err(|e| format!("Failed initializing JS runtime: {e}"))?;
    runtime.set_memory_limit(JS_MEMORY_LIMIT_BYTES);
    runtime.set_max_stack_size(JS_MAX_STACK_BYTES);

    let started = Instant::now();
    let timed_out = Arc::new(AtomicBool::new(false));
    let timed_out_flag = Arc::clone(&timed_out);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let hit = started.elapsed().as_millis() as u64 >= timeout_ms;
        if hit {
            timed_out_flag.store(true, Ordering::Release);
        }
        hit
    })));

    let context = Context::full(&runtime).map_err(|e| format!("Failed creating JS context: {e}"))?;
    let captured: Rc<RefCell<Vec<OverrideLogLine>>> = Rc::new(RefCell::new(Vec::new()));
    let captured_in = Rc::clone(&captured);
    let source_label = override_name.to_owned();

    let config_json = serde_json::to_string(&JsonValue::Object(root.clone()))
        .map_err(|e| format!("Failed serializing config for JS: {e}"))?;
    let profile_json = serde_json::to_string(profile_name)
        .unwrap_or_else(|_| "\"\"".to_owned());

    let out_json: String = context.with(|ctx| {
        let globals = ctx.globals();
        let log_fn = Function::new(ctx.clone(), move |level: String, message: String| {
            let mut list = captured_in.borrow_mut();
            if list.len() < MAX_CONSOLE_LOGS {
                list.push(OverrideLogLine {
                    level,
                    source: source_label.clone(),
                    message,
                });
            }
        })
        .map_err(|e| format!("Failed creating console bridge: {e}"))?;
        globals
            .set("__mio_log", log_fn)
            .map_err(|e| format!("Failed registering console bridge: {e}"))?;

        let wrapper = format!(
            r#"(function() {{
  var __fmt = function(args) {{
    var out = [];
    for (var i = 0; i < args.length; i++) {{
      var v = args[i];
      if (typeof v === "string") {{
        out.push(v);
      }} else {{
        try {{ out.push(JSON.stringify(v)); }} catch (_) {{ out.push(String(v)); }}
      }}
    }}
    return out.join(" ");
  }};
  globalThis.console = {{
    log: function() {{ __mio_log("info", __fmt(arguments)); }},
    info: function() {{ __mio_log("info", __fmt(arguments)); }},
    debug: function() {{ __mio_log("info", __fmt(arguments)); }},
    warn: function() {{ __mio_log("warn", __fmt(arguments)); }},
    error: function() {{ __mio_log("error", __fmt(arguments)); }}
  }};
  var module = {{ exports: {{}} }};
  var exports = module.exports;
  var __cfg = {config_json};
  var __profileName = {profile_json};
  {script}
  var __entry =
    typeof main === "function"
      ? main
      : module.exports && typeof module.exports.main === "function"
        ? module.exports.main
        : module.exports && typeof module.exports.default === "function"
          ? module.exports.default
          : typeof module.exports === "function"
            ? module.exports
            : null;
  if (!__entry) {{
    throw new Error("Override script must define a main(config, profileName) function");
  }}
  var __res = __entry(__cfg, __profileName);
  var __final = __res === undefined ? __cfg : __res;
  if (__final === null || typeof __final !== "object" || Array.isArray(__final)) {{
    throw new Error("main(config) must return a configuration object");
  }}
  return JSON.stringify(__final);
}})()"#
        );

        let eval_res: rquickjs::Result<JsValue<'_>> = ctx.eval(wrapper);
        match eval_res {
            Ok(val) => {
                if timed_out.load(Ordering::Acquire) {
                    return Err(format!("Script override '{override_name}' timed out"));
                }
                val.as_string()
                    .and_then(|s| s.to_string().ok())
                    .ok_or_else(|| format!("Script override '{override_name}' did not return JSON"))
            }
            Err(err) => Err(format_js_exception(
                &ctx,
                err,
                timed_out.load(Ordering::Acquire),
                override_name,
            )),
        }
    })?;

    logs.extend(captured.borrow().iter().cloned());

    let parsed: JsonValue = serde_json::from_str(&out_json)
        .map_err(|e| format!("Script override '{override_name}' produced invalid JSON: {e}"))?;
    let JsonValue::Object(next_map) = parsed else {
        return Err(format!(
            "Script override '{override_name}' must return an object/mapping"
        ));
    };
    *root = next_map;
    Ok(())
}

pub(crate) fn normalize_ip_cidr(raw: &str) -> (String, bool) {
    let trimmed = raw.trim();
    if let Some((ip_part, _prefix)) = trimmed.split_once('/') {
        let is_v6 = ip_part.trim().contains(':');
        return (trimmed.to_owned(), is_v6);
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => (format!("{v4}/32"), false),
            IpAddr::V6(v6) => (format!("{v6}/128"), true),
        };
    }
    (trimmed.to_owned(), trimmed.contains(':'))
}

pub(crate) fn format_clash_custom_rule(
    r: &CustomRuleInput,
    resolve_target: impl Fn(&str) -> String,
) -> Option<String> {
    if !r.enabled {
        return None;
    }
    let val = r.value.trim();
    if val.is_empty() {
        return None;
    }
    let target = resolve_target(r.target.trim());
    let rule_str = match r.match_type.trim().to_ascii_lowercase().as_str() {
        "domain" => format!("DOMAIN,{val},{target}"),
        "domain-suffix" => format!("DOMAIN-SUFFIX,{val},{target}"),
        "domain-keyword" => format!("DOMAIN-KEYWORD,{val},{target}"),
        "ip-cidr" => {
            let (cidr, is_v6) = normalize_ip_cidr(val);
            let kind = if is_v6 { "IP-CIDR6" } else { "IP-CIDR" };
            format!("{kind},{cidr},{target},no-resolve")
        }
        "process-name" => format!("PROCESS-NAME,{val},{target}"),
        "raw" => val.to_owned(),
        _ => return None,
    };
    Some(rule_str)
}

pub(crate) fn format_singbox_custom_rule(
    r: &CustomRuleInput,
    resolve_target: impl Fn(&str) -> Option<(&'static str, String)>,
) -> Option<JsonValue> {
    if !r.enabled {
        return None;
    }
    let val = r.value.trim();
    if val.is_empty() {
        return None;
    }
    let mut obj = Map::new();
    let is_raw = r.match_type.trim().eq_ignore_ascii_case("raw");
    match r.match_type.trim().to_ascii_lowercase().as_str() {
        "domain" => {
            obj.insert("domain".to_owned(), json!([val]));
        }
        "domain-suffix" => {
            obj.insert("domain_suffix".to_owned(), json!([val]));
        }
        "domain-keyword" => {
            obj.insert("domain_keyword".to_owned(), json!([val]));
        }
        "ip-cidr" => {
            let (cidr, _) = normalize_ip_cidr(val);
            obj.insert("ip_cidr".to_owned(), json!([cidr]));
        }
        "process-name" => {
            obj.insert("process_name".to_owned(), json!([val]));
        }
        "raw" => {
            let Ok(JsonValue::Object(raw_obj)) = serde_json::from_str::<JsonValue>(val) else {
                return None;
            };
            obj = raw_obj;
        }
        _ => return None,
    }
    if !is_raw {
        let (key, target_val) = resolve_target(r.target.trim())?;
        obj.insert(key.to_owned(), JsonValue::String(target_val));
    }
    Some(JsonValue::Object(obj))
}

fn apply_custom_rules(
    format: &str,
    root: &mut Map<String, JsonValue>,
    rules: &[CustomRuleInput],
) -> usize {
    let enabled: Vec<&CustomRuleInput> = rules
        .iter()
        .filter(|r| r.enabled && !r.value.trim().is_empty())
        .collect();
    if enabled.is_empty() {
        return 0;
    }

    if format.eq_ignore_ascii_case("yaml") {
        let primary_proxy = resolve_primary_proxy_tag_yaml(root);
        let mut prepend = Vec::new();
        let mut append = Vec::new();
        let mut applied = 0usize;

        for r in enabled {
            let Some(rule_str) = format_clash_custom_rule(r, |raw_target| {
                match raw_target.to_ascii_uppercase().as_str() {
                    "DIRECT" => "DIRECT".to_owned(),
                    "REJECT" => "REJECT".to_owned(),
                    "PROXY" | "" => primary_proxy.clone(),
                    _ => raw_target.to_owned(),
                }
            }) else {
                continue;
            };
            applied += 1;
            if r.position.eq_ignore_ascii_case("append") {
                append.push(JsonValue::String(rule_str));
            } else {
                prepend.push(JsonValue::String(rule_str));
            }
        }

        let entry = root
            .entry("rules".to_owned())
            .or_insert_with(|| JsonValue::Array(Vec::new()));
        if let Some(arr) = entry.as_array_mut() {
            if !prepend.is_empty() {
                let mut next = prepend;
                next.extend(std::mem::take(arr));
                *arr = next;
            }
            if !append.is_empty() {
                let match_idx = arr.iter().position(|item| {
                    item.as_str()
                        .is_some_and(|s| s.trim_start().to_ascii_uppercase().starts_with("MATCH,"))
                });
                if let Some(pos) = match_idx {
                    let tail = arr.split_off(pos);
                    arr.extend(append);
                    arr.extend(tail);
                } else {
                    arr.extend(append);
                }
            }
        }
        return applied;
    }

    // sing-box 1.14+ route.rules
    let proxy_tag = resolve_primary_proxy_tag_singbox(root);
    let direct_tag = resolve_direct_outbound_tag_singbox(root);
    let mut prepend = Vec::new();
    let mut append = Vec::new();
    let mut applied = 0usize;

    for r in enabled {
        let Some(rule_val) = format_singbox_custom_rule(r, |raw_target| {
            match raw_target.to_ascii_uppercase().as_str() {
                "DIRECT" => Some(("outbound", direct_tag.clone())),
                "REJECT" => Some(("action", "reject".to_owned())),
                "PROXY" | "" => proxy_tag.clone().map(|tag| ("outbound", tag)),
                _ => Some(("outbound", raw_target.to_owned())),
            }
        }) else {
            continue;
        };
        applied += 1;
        if r.position.eq_ignore_ascii_case("append") {
            append.push(rule_val);
        } else {
            prepend.push(rule_val);
        }
    }

    let route = root
        .entry("route".to_owned())
        .or_insert_with(|| JsonValue::Object(Map::new()));
    if let Some(route_map) = route.as_object_mut() {
        let rules_entry = route_map
            .entry("rules".to_owned())
            .or_insert_with(|| JsonValue::Array(Vec::new()));
        if let Some(arr) = rules_entry.as_array_mut() {
            if !prepend.is_empty() {
                let insert_at = singbox_leading_action_count(arr);
                let tail = arr.split_off(insert_at);
                arr.extend(prepend);
                arr.extend(tail);
            }
            if !append.is_empty() {
                arr.extend(append);
            }
        }
    }
    applied
}

pub fn apply_override_pipeline(req: &OverridePipelineRequest) -> Result<OverridePipelineResult, String> {
    let mut root = parse_root_config(&req.format, &req.raw_content)?;
    let mut logs = Vec::new();
    let mut applied_overrides = 0usize;

    apply_dns_preset(&req.format, &mut root, &req.dns_preset, &req.download_mirror);

    for step in &req.items {
        match step.kind.trim().to_ascii_lowercase().as_str() {
            "merge" => {
                apply_merge_override(&req.format, &mut root, &step.content, &step.name)?;
                applied_overrides += 1;
            }
            "script" => {
                apply_script_override_with_timeout(
                    &mut root,
                    &step.content,
                    &req.profile_name,
                    &step.name,
                    JS_TIMEOUT_MS,
                    &mut logs,
                )?;
                applied_overrides += 1;
            }
            other => {
                return Err(format!(
                    "Unsupported override kind '{other}' in '{}'",
                    step.name
                ));
            }
        }
    }

    let applied_rules = apply_custom_rules(&req.format, &mut root, &req.custom_rules);

    let content = if req.format.eq_ignore_ascii_case("yaml") {
        yaml_serde::to_string(&JsonValue::Object(root))
            .map_err(|e| format!("Failed serializing YAML config: {e}"))?
    } else {
        serde_json::to_string_pretty(&JsonValue::Object(root))
            .map_err(|e| format!("Failed serializing JSON config: {e}"))?
    };

    Ok(OverridePipelineResult {
        content,
        logs,
        applied_overrides,
        applied_rules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_YAML: &str = r#"
mixed-port: 7890
proxies:
  - name: HK-01
    type: ss
    server: 1.2.3.4
    port: 443
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies: [HK-01, DIRECT]
rules:
  - DOMAIN-SUFFIX,google.com,Proxy
  - MATCH,Proxy
"#;

    const SAMPLE_SINGBOX: &str = r#"{
  "inbounds": [{ "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 7890 }],
  "outbounds": [
    { "type": "selector", "tag": "proxy", "outbounds": ["direct"] },
    { "type": "direct", "tag": "direct" }
  ],
  "route": {
    "rules": [
      { "action": "sniff" },
      { "protocol": "dns", "action": "hijack-dns" },
      { "domain_suffix": ["google.com"], "outbound": "proxy" }
    ]
  }
}"#;

    #[test]
    fn js_script_transforms_clash_yaml_and_captures_console() {
        let req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "TestSub".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "s1".into(),
                name: "TestScript".into(),
                kind: "script".into(),
                content: r#"
                    function main(config, profileName) {
                        console.log("Running for", profileName);
                        config["unified-delay"] = true;
                        config.rules.unshift("DOMAIN-SUFFIX,openai.com,Proxy");
                        return config;
                    }
                "#
                .into(),
            }],
            custom_rules: vec![],
        };

        let res = apply_override_pipeline(&req).unwrap();
        assert_eq!(res.applied_overrides, 1);
        assert_eq!(res.logs.len(), 1);
        assert_eq!(res.logs[0].message, "Running for TestSub");
        assert!(res.content.contains("unified-delay: true"));
        assert!(res.content.contains("DOMAIN-SUFFIX,openai.com,Proxy"));
    }

    #[test]
    fn js_script_transforms_singbox_json_in_place() {
        let req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "json".into(),
            raw_content: SAMPLE_SINGBOX.into(),
            profile_name: "BoxSub".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "s1".into(),
                name: "InPlace".into(),
                kind: "script".into(),
                content: r#"
                    function main(config) {
                        config.log = { level: "debug" };
                    }
                "#
                .into(),
            }],
            custom_rules: vec![],
        };

        let res = apply_override_pipeline(&req).unwrap();
        let doc: JsonValue = serde_json::from_str(&res.content).unwrap();
        assert_eq!(doc["log"]["level"], "debug");
    }

    #[test]
    fn js_script_timeout_interrupts_infinite_loop() {
        let mut root = parse_root_config("json", SAMPLE_SINGBOX).unwrap();
        let mut logs = Vec::new();
        let err = apply_script_override_with_timeout(
            &mut root,
            "function main(c) { while (true) {} }",
            "Test",
            "LoopScript",
            60,
            &mut logs,
        )
        .unwrap_err();
        assert!(err.contains("timed out"), "unexpected err: {err}");
    }

    #[test]
    fn js_script_reports_syntax_error() {
        let req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "json".into(),
            raw_content: SAMPLE_SINGBOX.into(),
            profile_name: "BoxSub".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "s1".into(),
                name: "Broken".into(),
                kind: "script".into(),
                content: "function main( { invalid".into(),
            }],
            custom_rules: vec![],
        };
        let err = apply_override_pipeline(&req).unwrap_err();
        assert!(err.contains("Broken"), "unexpected err: {err}");
    }

    #[test]
    fn merge_override_supports_prepend_append_and_deep_merge() {
        let merge_yaml = r#"
prepend-rules:
  - DOMAIN-SUFFIX,example.com,DIRECT
append-rules:
  - DOMAIN-KEYWORD,internal,DIRECT
tun:
  mtu: 1400
"#;
        let req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "MergeTest".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "m1".into(),
                name: "MyMerge".into(),
                kind: "merge".into(),
                content: merge_yaml.into(),
            }],
            custom_rules: vec![],
        };
        let res = apply_override_pipeline(&req).unwrap();
        let val: YamlValue = yaml_serde::from_str(&res.content).unwrap();
        let rules = val["rules"].as_sequence().unwrap();
        assert_eq!(rules[0].as_str().unwrap(), "DOMAIN-SUFFIX,example.com,DIRECT");
        assert_eq!(rules[rules.len() - 2].as_str().unwrap(), "DOMAIN-KEYWORD,internal,DIRECT");
        assert_eq!(rules.last().unwrap().as_str().unwrap(), "MATCH,Proxy");
        assert_eq!(val["tun"]["mtu"].as_u64(), Some(1400));
    }

    #[test]
    fn custom_rules_respect_match_and_singbox_sniff_order() {
        let yaml_req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "RuleYaml".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![],
            custom_rules: vec![
                CustomRuleInput {
                    id: "r1".into(),
                    enabled: true,
                    match_type: "ip-cidr".into(),
                    value: "1.1.1.1".into(),
                    target: "PROXY".into(),
                    position: "prepend".into(),
                },
                CustomRuleInput {
                    id: "r2".into(),
                    enabled: true,
                    match_type: "domain-suffix".into(),
                    value: "cn.example.com".into(),
                    target: "DIRECT".into(),
                    position: "append".into(),
                },
            ],
        };
        let yaml_res = apply_override_pipeline(&yaml_req).unwrap();
        assert_eq!(yaml_res.applied_rules, 2);
        let yv: YamlValue = yaml_serde::from_str(&yaml_res.content).unwrap();
        let yrules = yv["rules"].as_sequence().unwrap();
        assert_eq!(yrules[0].as_str().unwrap(), "IP-CIDR,1.1.1.1/32,Proxy,no-resolve");
        assert_eq!(
            yrules[yrules.len() - 2].as_str().unwrap(),
            "DOMAIN-SUFFIX,cn.example.com,DIRECT"
        );
        assert_eq!(yrules.last().unwrap().as_str().unwrap(), "MATCH,Proxy");

        let sb_req = OverridePipelineRequest {
            download_mirror: String::new(),
            format: "json".into(),
            raw_content: SAMPLE_SINGBOX.into(),
            profile_name: "RuleBox".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![],
            custom_rules: vec![
                CustomRuleInput {
                    id: "r1".into(),
                    enabled: true,
                    match_type: "domain".into(),
                    value: "ads.example.com".into(),
                    target: "REJECT".into(),
                    position: "prepend".into(),
                },
                CustomRuleInput {
                    id: "r2".into(),
                    enabled: true,
                    match_type: "ip-cidr".into(),
                    value: "10.0.0.1".into(),
                    target: "DIRECT".into(),
                    position: "append".into(),
                },
            ],
        };
        let sb_res = apply_override_pipeline(&sb_req).unwrap();
        let sv: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        let srules = sv["route"]["rules"].as_array().unwrap();
        assert_eq!(srules[0]["action"], "sniff");
        assert_eq!(srules[1]["action"], "hijack-dns");
        assert_eq!(srules[2]["domain"], json!(["ads.example.com"]));
        assert_eq!(srules[2]["action"], "reject");
        assert_eq!(srules.last().unwrap()["ip_cidr"], json!(["10.0.0.1/32"]));
        assert_eq!(srules.last().unwrap()["outbound"], "direct");
    }

    #[test]
    fn dns_anti_leak_preset_generates_valid_yaml_and_singbox_1_14_schema() {
        let dns_cfg = DnsOverrideConfig {
            mode: "anti-leak".into(),
            fake_ip: true,
            ipv6: false,
            respect_rules: true,
            ..DnsOverrideConfig::default()
        };

        let yaml_res = apply_override_pipeline(&OverridePipelineRequest {
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "DnsYaml".into(),
            dns_preset: dns_cfg.clone(),
            items: vec![],
            custom_rules: vec![],
            download_mirror: String::new(),
        })
        .unwrap();
        let yv: YamlValue = yaml_serde::from_str(&yaml_res.content).unwrap();
        assert_eq!(yv["dns"]["enable"].as_bool(), Some(true));
        assert_eq!(yv["dns"]["enhanced-mode"].as_str(), Some("fake-ip"));
        assert_eq!(yv["dns"]["respect-rules"].as_bool(), Some(true));
        assert!(yv["dns"]["fallback-filter"].is_null());
        assert_eq!(yv["rule-providers"]["mio-geosite-cn"]["format"].as_str(), Some("mrs"));
        assert!(
            yv["rule-providers"]["mio-geosite-cn"]["url"]
                .as_str()
                .unwrap()
                .contains("fastly.jsdelivr.net")
        );
        assert!(
            yv["dns"]["nameserver"]
                .as_sequence()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("https://1.1.1.1/dns-query"))
        );
        assert!(
            yv["dns"]["nameserver-policy"]["rule-set:mio-geosite-cn"]
                .as_sequence()
                .unwrap()
                .iter()
                .all(|v| v.as_str().is_some_and(|s| s.ends_with("#DIRECT")))
        );
        assert!(yv["sniffer"]["enable"].as_bool() == Some(true));

        let sb_res = apply_override_pipeline(&OverridePipelineRequest {
            format: "json".into(),
            raw_content: SAMPLE_SINGBOX.into(),
            profile_name: "DnsBox".into(),
            dns_preset: dns_cfg,
            items: vec![],
            custom_rules: vec![],
            download_mirror: "https://gh-proxy.org/".into(),
        })
        .unwrap();
        let sv: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        let servers = sv["dns"]["servers"].as_array().unwrap();
        assert!(servers.iter().any(|s| s["tag"] == "dns-bootstrap" && s["type"] == "udp"));
        assert!(servers.iter().any(|s| s["tag"] == "dns-local" && s["type"] == "https" && s["domain_resolver"] == "dns-bootstrap"));
        assert!(servers.iter().any(|s| s["tag"] == "dns-remote" && s["type"] == "https" && s["detour"] == "proxy"));
        assert!(servers.iter().any(|s| s["tag"] == "dns-fakeip" && s["type"] == "fakeip"));
        assert_eq!(sv["route"]["default_domain_resolver"], "dns-local");
        let rs = sv["route"]["rule_set"].as_array().unwrap();
        let cn_rs = rs.iter().find(|r| r["tag"] == "mio-geosite-cn").unwrap();
        assert_eq!(cn_rs["format"], "binary");
        assert!(
            cn_rs["url"]
                .as_str()
                .unwrap()
                .starts_with("https://gh-proxy.org/https://raw.githubusercontent.com/")
        );
        let dns_rules = sv["dns"]["rules"].as_array().unwrap();
        assert!(dns_rules.iter().any(|r| {
            r["server"] == "dns-local"
                && r["rule_set"].as_array().is_some_and(|a| a.iter().any(|t| t == "mio-geosite-cn"))
        }));
    }

    #[test]
    fn perf_override_pipeline_300_nodes_within_budget() {
        let mut yaml = String::from("mixed-port: 7890\nproxies:\n");
        let mut members = Vec::with_capacity(300);
        let mut sb_outbounds = Vec::with_capacity(302);
        for i in 0..300 {
            let tag = format!("Node-{i:03}");
            yaml.push_str(&format!(
                "  - name: {tag}\n    type: ss\n    server: s{i}.example.com\n    port: 8388\n    cipher: aes-256-gcm\n    password: pw\n"
            ));
            sb_outbounds.push(json!({
                "type": "shadowsocks",
                "tag": tag,
                "server": format!("s{i}.example.com"),
                "server_port": 8388,
                "method": "aes-256-gcm",
                "password": "pw"
            }));
            members.push(tag);
        }
        yaml.push_str(&format!(
            "proxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [{}]\nrules:\n  - MATCH,Proxy\n",
            members.join(", ")
        ));
        sb_outbounds.push(json!({ "type": "selector", "tag": "proxy", "outbounds": members }));
        sb_outbounds.push(json!({ "type": "direct", "tag": "direct" }));
        let sb_raw = serde_json::to_string(&json!({
            "log": { "level": "info" },
            "outbounds": sb_outbounds,
            "route": { "rules": [{ "action": "sniff" }], "final": "proxy" }
        }))
        .unwrap();

        let custom_rules: Vec<CustomRuleInput> = (0..20)
            .map(|i| CustomRuleInput {
                id: format!("r{i}"),
                enabled: true,
                match_type: "domain-suffix".into(),
                value: format!("site{i}.example.com"),
                target: if i % 2 == 0 { "PROXY" } else { "DIRECT" }.into(),
                position: if i < 10 { "prepend" } else { "append" }.into(),
            })
            .collect();
        let dns_cfg = DnsOverrideConfig {
            mode: "anti-leak".into(),
            fake_ip: true,
            ipv6: false,
            respect_rules: true,
            ..DnsOverrideConfig::default()
        };

        let t0 = Instant::now();
        let yaml_res = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: yaml,
            profile_name: "PerfYaml".into(),
            dns_preset: dns_cfg.clone(),
            items: vec![
                OverrideStepInput {
                    id: "m1".into(),
                    name: "PerfMerge".into(),
                    kind: "merge".into(),
                    content: "prepend-rules:\n  - DOMAIN-SUFFIX,merge.example,DIRECT\n".into(),
                },
                OverrideStepInput {
                    id: "s1".into(),
                    name: "PerfScript".into(),
                    kind: "script".into(),
                    content: "function main(cfg) { cfg['unified-delay'] = true; return cfg; }".into(),
                },
            ],
            custom_rules: custom_rules.clone(),
        })
        .unwrap();
        let yaml_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let sb_res = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "json".into(),
            raw_content: sb_raw,
            profile_name: "PerfBox".into(),
            dns_preset: dns_cfg,
            items: vec![
                OverrideStepInput {
                    id: "m2".into(),
                    name: "PerfMerge".into(),
                    kind: "merge".into(),
                    content: r#"{"prepend-rules":[{"domain_suffix":["merge.example"],"outbound":"direct"}]}"#.into(),
                },
                OverrideStepInput {
                    id: "s2".into(),
                    name: "PerfScript".into(),
                    kind: "script".into(),
                    content: "function main(cfg) { cfg.log = { level: 'warn' }; return cfg; }".into(),
                },
            ],
            custom_rules,
        })
        .unwrap();
        let sb_ms = t1.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "[perf] override pipeline (Merge + QuickJS + 20 rules + DNS anti-leak, 300 nodes): yaml={yaml_ms:.1}ms singbox={sb_ms:.1}ms"
        );
        assert_eq!(yaml_res.applied_overrides, 2);
        assert_eq!(yaml_res.applied_rules, 20);
        assert_eq!(sb_res.applied_overrides, 2);
        assert_eq!(sb_res.applied_rules, 20);
        assert!(yaml_ms < 2000.0);
        assert!(sb_ms < 2000.0);
    }

    #[test]
    fn js_script_real_world_clash_verge_rev_suite() {
        let clash_raw = r#"
mixed-port: 7890
allow-lan: false
mode: rule
log-level: info
proxies:
  - { name: "剩余流量: 99GB", type: ss, server: info.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇺🇸 US-3x", type: ss, server: us3.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇭🇰 HK-01", type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇯🇵 JP-01", type: ss, server: jp.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
  - { name: "🇺🇸 US-01", type: ss, server: us.example.com, port: 8388, cipher: aes-128-gcm, password: pw }
proxy-groups:
  - { name: "🚀 Proxy", type: select, proxies: ["🇭🇰 HK-01", "🇯🇵 JP-01", "🇺🇸 US-01"] }
rules:
  - DOMAIN-SUFFIX,orig.example,DIRECT
  - MATCH,🚀 Proxy
"#;

        let script1 = r#"
function main(config, profileName) {
  console.log("transforming", profileName);
  const badRe = /(剩余流量|到期|官网|3x)/i;
  const proxies = (config.proxies || []).filter((p) => !badRe.test(p.name)).map((p) => {
    return Object.assign({}, p, { udp: true, "client-fingerprint": "chrome" });
  });
  const hk = proxies.filter((p) => /HK|香港/i.test(p.name)).map((p) => p.name);
  const jp = proxies.filter((p) => /JP|日本/i.test(p.name)).map((p) => p.name);
  const us = proxies.filter((p) => /US|美国/i.test(p.name)).map((p) => p.name);
  if (hk.length === 0) console.warn("no HK nodes");

  // Chained landing proxy (dialer-proxy)
  proxies.push({
    name: "🏠 住宅落地",
    type: "socks5",
    server: "198.51.100.10",
    port: 1080,
    udp: true,
    "dialer-proxy": "🇭🇰 香港",
  });
  config.proxies = proxies;

  config["proxy-groups"] = [
    { name: "🚀 Proxy", type: "select", proxies: ["🇭🇰 香港", "🇯🇵 日本", "🇺🇸 美国", "DIRECT"] },
    { name: "🇭🇰 香港", type: "url-test", url: "https://www.gstatic.com/generate_204", interval: 300, proxies: hk },
    { name: "🇯🇵 日本", type: "url-test", url: "https://www.gstatic.com/generate_204", interval: 300, proxies: jp },
    { name: "🇺🇸 美国", type: "url-test", url: "https://www.gstatic.com/generate_204", interval: 300, proxies: us },
    { name: "🤖 AI", type: "select", proxies: ["🏠 住宅落地", "🇺🇸 美国", "🇯🇵 日本"] },
  ];

  config.sniffer = {
    enable: true,
    sniff: {
      HTTP: { ports: [80, "8080-8880"] },
      TLS: { ports: [443, 8443] },
    },
  };
  config["rule-providers"] = {
    OpenAI: {
      type: "http",
      behavior: "classical",
      url: "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/Ruleset/OpenAi.yaml",
      path: "./ruleset/OpenAI.yaml",
      interval: 86400,
    },
  };
  config.rules = ["RULE-SET,OpenAI,🤖 AI"].concat(config.rules || []);
  return config;
}
"#;

        let script2 = r#"
module.exports.main = function(config, name) {
  console.info("chain2", name);
  config["unified-delay"] = true;
  const rules = config.rules || [];
  const idx = rules.findIndex((r) => String(r).startsWith("MATCH,"));
  const extra = "DOMAIN-SUFFIX,chain-check.example,🤖 AI";
  if (idx >= 0) rules.splice(idx, 0, extra);
  else rules.push(extra);
  config.rules = rules;
  return config;
};
"#;

        let merge_yaml = r#"
prepend-rules:
  - DOMAIN-SUFFIX,merge-pre.example,DIRECT
append-rules:
  - DOMAIN-SUFFIX,merge-post.example,REJECT
"#;

        let res = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: clash_raw.into(),
            profile_name: "ClashRealWorld".into(),
            dns_preset: DnsOverrideConfig {
                mode: "anti-leak".into(),
                fake_ip: true,
                ipv6: false,
                respect_rules: true,
                domestic_servers: vec![],
                overseas_servers: vec![],
                fake_ip_filter: vec![],
            },
            items: vec![
                OverrideStepInput {
                    id: "s1".into(),
                    name: "VergeMain".into(),
                    kind: "script".into(),
                    content: script1.into(),
                },
                OverrideStepInput {
                    id: "s2".into(),
                    name: "VergeChain".into(),
                    kind: "script".into(),
                    content: script2.into(),
                },
                OverrideStepInput {
                    id: "m1".into(),
                    name: "MergeStep".into(),
                    kind: "merge".into(),
                    content: merge_yaml.into(),
                },
            ],
            custom_rules: vec![
                CustomRuleInput {
                    id: "c1".into(),
                    enabled: true,
                    match_type: "domain-suffix".into(),
                    value: "custom-pre.example".into(),
                    target: "DIRECT".into(),
                    position: "prepend".into(),
                },
                CustomRuleInput {
                    id: "c2".into(),
                    enabled: true,
                    match_type: "domain-suffix".into(),
                    value: "custom-post.example".into(),
                    target: "REJECT".into(),
                    position: "append".into(),
                },
            ],
        })
        .unwrap();

        assert_eq!(res.applied_overrides, 3);
        assert_eq!(res.applied_rules, 2);
        assert!(res.logs.iter().any(|l| l.message == "transforming ClashRealWorld"));
        assert!(res.logs.iter().any(|l| l.message == "chain2 ClashRealWorld"));

        let doc: JsonValue = yaml_value_to_json(yaml_serde::from_str(&res.content).unwrap());
        let proxies = doc["proxies"].as_array().unwrap();
        assert!(!proxies.iter().any(|p| p["name"].as_str().unwrap_or("").contains("剩余流量")));
        assert!(!proxies.iter().any(|p| p["name"].as_str().unwrap_or("").contains("3x")));
        assert!(proxies.iter().any(|p| p["name"] == "🇭🇰 HK-01" && p["udp"] == true && p["client-fingerprint"] == "chrome"));
        assert!(proxies.iter().any(|p| p["name"] == "🏠 住宅落地" && p["dialer-proxy"] == "🇭🇰 香港"));
        assert_eq!(doc["unified-delay"], true);
        assert_eq!(doc["sniffer"]["enable"], true);
        assert!(doc["rule-providers"]["OpenAI"].is_object());

        let rules: Vec<&str> = doc["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let i_custom_pre = rules.iter().position(|r| *r == "DOMAIN-SUFFIX,custom-pre.example,DIRECT").unwrap();
        let i_merge_pre = rules.iter().position(|r| *r == "DOMAIN-SUFFIX,merge-pre.example,DIRECT").unwrap();
        let i_s1 = rules.iter().position(|r| *r == "RULE-SET,OpenAI,🤖 AI").unwrap();
        let i_s2 = rules.iter().position(|r| *r == "DOMAIN-SUFFIX,chain-check.example,🤖 AI").unwrap();
        let i_merge_post = rules.iter().position(|r| *r == "DOMAIN-SUFFIX,merge-post.example,REJECT").unwrap();
        let i_custom_post = rules.iter().position(|r| *r == "DOMAIN-SUFFIX,custom-post.example,REJECT").unwrap();
        let i_match = rules.iter().position(|r| *r == "MATCH,🚀 Proxy").unwrap();
        assert!(i_custom_pre < i_merge_pre);
        assert!(i_merge_pre < i_s1);
        assert!(i_s1 < i_s2);
        assert!(i_s2 < i_merge_post);
        assert!(i_merge_post < i_custom_post);
        assert!(i_custom_post < i_match);

        // Validate against real installed concord.exe if available (offline-safe copy without rule-providers download)
        if let Ok(appdata) = std::env::var("APPDATA") {
            let concord = std::path::PathBuf::from(appdata)
                .join("com.mioproxy.miocat")
                .join("local")
                .join("bin")
                .join("concord.exe");
            if concord.is_file() {
                let mut check_doc = doc.clone();
                if let Some(m) = check_doc.as_object_mut() {
                    m.remove("rule-providers");
                    if let Some(rs) = m.get_mut("rules").and_then(|v| v.as_array_mut()) {
                        rs.retain(|r| !r.as_str().unwrap_or("").starts_with("RULE-SET,"));
                    }
                }
                let check_path = std::env::temp_dir().join(format!("mio-js-concord-{}.yaml", std::process::id()));
                let yaml_text = yaml_serde::to_string(&check_doc).unwrap();
                std::fs::write(&check_path, yaml_text).unwrap();
                let out = std::process::Command::new(&concord)
                    .args(["-t", "-c"])
                    .arg(&check_path)
                    .output();
                let _ = std::fs::remove_file(&check_path);
                if let Ok(o) = out {
                    eprintln!(
                        "[kernel-check] concord exit={:?} stdout={} stderr={}",
                        o.status.code(),
                        String::from_utf8_lossy(&o.stdout).trim(),
                        String::from_utf8_lossy(&o.stderr).trim()
                    );
                    assert!(o.status.success(), "concord -t failed: {}", String::from_utf8_lossy(&o.stderr));
                }
            }
        }
    }

    #[test]
    fn js_script_real_world_singbox_1_14_suite() {
        let sb_raw = r#"{
  "log": { "level": "info" },
  "inbounds": [
    { "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 7890 }
  ],
  "outbounds": [
    { "type": "selector", "tag": "proxy", "outbounds": ["hk-01", "us-01", "direct"] },
    { "type": "shadowsocks", "tag": "剩余流量: 50GB", "server": "info.example.com", "server_port": 8388, "method": "aes-128-gcm", "password": "pw" },
    { "type": "shadowsocks", "tag": "hk-01", "server": "hk.example.com", "server_port": 8388, "method": "aes-128-gcm", "password": "pw" },
    { "type": "trojan", "tag": "us-01", "server": "us.example.com", "server_port": 443, "password": "tpw", "tls": { "enabled": true, "server_name": "us.example.com" } },
    { "type": "direct", "tag": "direct" }
  ],
  "route": {
    "default_domain_resolver": "dns-local",
    "rules": [
      { "action": "sniff" },
      { "protocol": "dns", "action": "hijack-dns" }
    ],
    "final": "proxy"
  }
}"#;

        let script = r#"
module.exports = function(config, profileName) {
  console.info("singbox transform", profileName);
  const infoRe = /剩余流量|到期|官网/i;
  const outbounds = (config.outbounds || []).filter((o) => !infoRe.test(o.tag || ""));
  outbounds.push({
    type: "urltest",
    tag: "hk-auto",
    outbounds: ["hk-01"],
    url: "https://www.gstatic.com/generate_204",
    interval: "5m",
  });
  outbounds.push({
    type: "socks",
    tag: "home-us",
    server: "198.51.100.20",
    server_port: 1080,
    detour: "hk-auto",
  });
  outbounds.push({
    type: "selector",
    tag: "ai-group",
    outbounds: ["home-us", "us-01", "hk-auto"],
  });
  config.outbounds = outbounds;
  config.route = config.route || {};
  config.route.default_domain_resolver = "dns-local";
  config.route.rules = (config.route.rules || []).concat([
    { domain_suffix: ["openai.com"], outbound: "ai-group" }
  ]);
  return config;
};
"#;

        let res = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "json".into(),
            raw_content: sb_raw.into(),
            profile_name: "BoxRealWorld".into(),
            dns_preset: DnsOverrideConfig {
                mode: "anti-leak".into(),
                fake_ip: true,
                ipv6: false,
                respect_rules: true,
                domestic_servers: vec![],
                overseas_servers: vec![],
                fake_ip_filter: vec![],
            },
            items: vec![
                OverrideStepInput {
                    id: "s1".into(),
                    name: "SingboxReal".into(),
                    kind: "script".into(),
                    content: script.into(),
                },
                OverrideStepInput {
                    id: "m1".into(),
                    name: "SingboxMerge".into(),
                    kind: "merge".into(),
                    content: r#"{"prepend-rules":[{"domain_suffix":["sb-merge.example"],"outbound":"direct"}]}"#.into(),
                },
            ],
            custom_rules: vec![
                CustomRuleInput {
                    id: "c1".into(),
                    enabled: true,
                    match_type: "domain-suffix".into(),
                    value: "sb-pre.example".into(),
                    target: "ai-group".into(),
                    position: "prepend".into(),
                },
                CustomRuleInput {
                    id: "c2".into(),
                    enabled: true,
                    match_type: "domain-keyword".into(),
                    value: "sb-block".into(),
                    target: "REJECT".into(),
                    position: "append".into(),
                },
            ],
        })
        .unwrap();

        assert_eq!(res.applied_overrides, 2);
        assert_eq!(res.applied_rules, 2);
        assert!(res.logs.iter().any(|l| l.message == "singbox transform BoxRealWorld"));

        let doc: JsonValue = serde_json::from_str(&res.content).unwrap();
        let obs = doc["outbounds"].as_array().unwrap();
        assert!(!obs.iter().any(|o| o["tag"].as_str().unwrap_or("").contains("剩余流量")));
        assert!(obs.iter().any(|o| o["tag"] == "home-us" && o["detour"] == "hk-auto"));
        assert!(obs.iter().any(|o| o["tag"] == "ai-group" && o["type"] == "selector"));
        let rules = doc["route"]["rules"].as_array().unwrap();
        let i_pre = rules.iter().position(|r| r["domain_suffix"] == json!(["sb-pre.example"]) && r["outbound"] == "ai-group").unwrap();
        let i_merge = rules.iter().position(|r| r["domain_suffix"] == json!(["sb-merge.example"]) && r["outbound"] == "direct").unwrap();
        let i_ai = rules.iter().position(|r| r["domain_suffix"] == json!(["openai.com"]) && r["outbound"] == "ai-group").unwrap();
        let i_post = rules.iter().position(|r| r["domain_keyword"] == json!(["sb-block"]) && r["action"] == "reject").unwrap();
        assert!(i_pre >= 2);
        assert!(i_pre < i_merge);
        assert!(i_merge < i_ai);
        assert!(i_ai < i_post);

        // Validate against real installed sing-box 1.14+ if available on PATH
        let check_path = std::env::temp_dir().join(format!("mio-js-singbox-{}.json", std::process::id()));
        std::fs::write(&check_path, &res.content).unwrap();
        let out = std::process::Command::new("sing-box")
            .args(["check", "-c"])
            .arg(&check_path)
            .output();
        let _ = std::fs::remove_file(&check_path);
        if let Ok(o) = out {
            eprintln!(
                "[kernel-check] sing-box exit={:?} stderr={}",
                o.status.code(),
                String::from_utf8_lossy(&o.stderr).trim()
            );
            assert!(
                o.status.success(),
                "sing-box check failed: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }

    #[test]
    fn js_script_handles_runtime_errors_and_invalid_returns_cleanly() {
        let mk = |script: &str| {
            apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
                format: "yaml".into(),
                raw_content: SAMPLE_YAML.into(),
                profile_name: "ErrTest".into(),
                dns_preset: DnsOverrideConfig::default(),
                items: vec![OverrideStepInput {
                    id: "e1".into(),
                    name: "BadScript".into(),
                    kind: "script".into(),
                    content: script.into(),
                }],
                custom_rules: vec![],
            })
        };

        let e_runtime = mk("function main(cfg) { cfg.missing.nested = 1; return cfg; }").unwrap_err();
        assert!(e_runtime.contains("BadScript"), "got: {e_runtime}");

        let e_array = mk("function main() { return [1, 2, 3]; }").unwrap_err();
        assert!(e_array.contains("configuration object"), "got: {e_array}");

        let e_str = mk("function main() { return 'nope'; }").unwrap_err();
        assert!(e_str.contains("configuration object"), "got: {e_str}");

        let e_nomain = mk("const x = 1;").unwrap_err();
        assert!(e_nomain.contains("main(config, profileName)"), "got: {e_nomain}");
    }

    #[test]
    fn remote_js_override_fetch_and_apply_from_http_server() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let current_body = Arc::new(Mutex::new(
            r#"function main(cfg) { cfg["external-ui-name"] = "v1"; return cfg; }"#.to_owned(),
        ));
        let body_srv = Arc::clone(&current_body);
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf);
                    let body = body_srv.lock().unwrap().clone();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let url = format!("http://{addr}/override.js");
        let f1 = crate::connectivity::fetch_subscription(&url, None, 3000, Some("MioTest/1.0")).unwrap();
        let r1 = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "RemoteTest".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "rm1".into(),
                name: "RemoteJS".into(),
                kind: "script".into(),
                content: f1.content,
            }],
            custom_rules: vec![],
        })
        .unwrap();
        assert!(r1.content.contains("external-ui-name: v1"), "got: {}", r1.content);

        *current_body.lock().unwrap() =
            r#"function main(cfg) { cfg["external-ui-name"] = "v2"; return cfg; }"#.to_owned();
        let f2 = crate::connectivity::fetch_subscription(&url, None, 3000, Some("MioTest/1.0")).unwrap();
        let r2 = apply_override_pipeline(&OverridePipelineRequest {
            download_mirror: String::new(),
            format: "yaml".into(),
            raw_content: SAMPLE_YAML.into(),
            profile_name: "RemoteTest".into(),
            dns_preset: DnsOverrideConfig::default(),
            items: vec![OverrideStepInput {
                id: "rm1".into(),
                name: "RemoteJS".into(),
                kind: "script".into(),
                content: f2.content,
            }],
            custom_rules: vec![],
        })
        .unwrap();
        assert!(r2.content.contains("external-ui-name: v2"), "got: {}", r2.content);
        let _ = handle.join();
    }
}
