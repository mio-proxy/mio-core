//! Built-in subscription & config converter backed by `easysub-codec`:
//! - Share URI lists / Base64 subscriptions (`ss`, `vmess`, `vmess1`, `vless`, `vless1`, `trojan`, `hysteria`, `hysteria2`, `tuic`, `anytls`, `snell`, `wireguard`, `ssh`, `socks5`, `http`, `tg://`, `Netch://`)
//! - Quantumult X & Loon single-line nodes, Surge `[Proxy]` INI, V2Ray/Xray native JSON, SIP008 JSON
//! - Clash/Mihomo YAML <-> sing-box 1.14+ JSON bidirectional conversion (`endpoints` + `http_clients` + `cache_file`)
//! - Two rule strategies: `overwrite` (clean native template + optional region groups) and `preserve` (map groups/rules + report skipped items)

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use easysub_codec::{
    export::{clash_proxy_map, singbox_proxy_map},
    model::Proxy as CodecProxy,
    parser::{looks_like_proxy as codec_looks_like_proxy, parse_node as codec_parse_node},
    structured::{
        parse_proxy as codec_parse_structured_proxy,
        parse_qx_proxies as codec_parse_qx_proxies,
        parse_sip008_json as codec_parse_sip008_json,
        parse_surge_proxies as codec_parse_surge_proxies,
        parse_v2ray_json as codec_parse_v2ray_json,
    },
    parser::parse_ssd as codec_parse_ssd,
};
use crate::archive::{
    BUILTIN_MIRROR_FALLBACKS, DownloadMirrorMode, rewrite_github_raw_to_jsdelivr,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue, json};
use yaml_serde::Value as YamlValue;

use crate::overrides::{
    CustomRuleInput, DnsOverrideConfig, apply_dns_preset, format_clash_custom_rule,
    format_singbox_custom_rule, yaml_value_to_json,
};

fn default_converter_anti_leak_dns() -> DnsOverrideConfig {
    DnsOverrideConfig {
        mode: "anti-leak".to_owned(),
        fake_ip: true,
        ipv6: false,
        respect_rules: true,
        ..DnsOverrideConfig::default()
    }
}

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
    pub download_mirror: u8,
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
    #[serde(default)]
    pub download_mirror: u8,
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
    is_singbox_endpoint: bool,
}

fn proxy_to_node_ir(proxy: &CodecProxy, target_yaml: bool) -> Option<NodeIr> {
    let mut clash = clash_proxy_map(proxy);
    clash.entry("udp".to_owned()).or_insert_with(|| json!(true));
    if target_yaml {
        return Some(NodeIr {
            clash,
            singbox: Map::new(),
            tag: proxy.name.clone(),
            is_singbox_endpoint: false,
        });
    }
    let (singbox, is_singbox_endpoint) = singbox_proxy_map(proxy)?;
    Some(NodeIr {
        clash,
        singbox,
        tag: proxy.name.clone(),
        is_singbox_endpoint,
    })
}

fn is_share_uri_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if codec_looks_like_proxy(trimmed) {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    (low.starts_with("http://") || low.starts_with("https://"))
        && !trimmed.contains(' ')
        && trimmed.contains('@')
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
        if obj.contains_key("clash_mode") {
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

fn apply_mirror_to_url(url: &str, mode: DownloadMirrorMode) -> String {
    let trimmed = url.trim();
    if mode == DownloadMirrorMode::GithubDirect {
        return trimmed.to_owned();
    }
    if let Some(cdn) = rewrite_github_raw_to_jsdelivr(trimmed) {
        return cdn;
    }
    if trimmed.starts_with("https://raw.githubusercontent.com/")
        || trimmed.starts_with("https://github.com/")
    {
        return format!("{}{trimmed}", BUILTIN_MIRROR_FALLBACKS[0]);
    }
    trimmed.to_owned()
}

fn emit_clash_yaml(
    nodes: &[NodeIr],
    groups: &[GroupIr],
    rules: &[RuleIr],
    overwrite_mode: bool,
    template: Option<&ConvertRuleTemplateSpec>,
    mirror_mode: DownloadMirrorMode,
) -> Result<(String, usize, usize), String> {
    let mut root = Map::new();
    root.insert("mixed-port".into(), json!(7890));
    root.insert("allow-lan".into(), json!(false));
    root.insert("mode".into(), json!("rule"));
    root.insert("log-level".into(), json!("info"));
    root.insert("unified-delay".into(), json!(true));
    root.insert(
        "profile".into(),
        json!({
            "store-selected": true,
            "store-fake-ip": true
        }),
    );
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
                let final_url =
                    apply_mirror_to_url(raw_url, DownloadMirrorMode::from_code(tpl.download_mirror));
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
    apply_dns_preset(
        "yaml",
        &mut root,
        &default_converter_anti_leak_dns(),
        mirror_mode,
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
    mirror_mode: DownloadMirrorMode,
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

    let mut endpoints: Vec<JsonValue> = Vec::new();
    for n in nodes {
        emitted_outbounds.insert(n.tag.clone());
        if n.is_singbox_endpoint {
            endpoints.push(JsonValue::Object(n.singbox.clone()));
        } else {
            outbounds.push(JsonValue::Object(n.singbox.clone()));
        }
    }
    outbounds.push(json!({ "type": "direct", "tag": "direct" }));

    if !emitted_outbounds.contains(&primary_selector) {
        primary_selector = groups
            .iter()
            .find(|g| emitted_outbounds.contains(&g.name))
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "direct".to_owned());
    }

    let global_target = if emitted_outbounds.contains("GLOBAL") {
        "GLOBAL"
    } else {
        primary_selector.as_str()
    };
    let mut sb_rules = vec![
        json!({ "action": "sniff" }),
        json!({ "protocol": "dns", "action": "hijack-dns" }),
        json!({ "clash_mode": "global", "outbound": global_target }),
        json!({ "clash_mode": "direct", "outbound": "direct" }),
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
                let final_url =
                    apply_mirror_to_url(raw_url, DownloadMirrorMode::from_code(tpl.download_mirror));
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
                    "http_client": "ruleset-http"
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

    let has_remote_rule_sets = !sb_rule_sets.is_empty();
    let mut route_obj = Map::new();
    route_obj.insert("default_domain_resolver".into(), json!("dns-local"));
    route_obj.insert("auto_detect_interface".into(), json!(true));
    if has_remote_rule_sets {
        route_obj.insert("rule_set".into(), JsonValue::Array(sb_rule_sets));
    }
    route_obj.insert("rules".into(), JsonValue::Array(sb_rules.clone()));
    route_obj.insert("final".into(), json!(final_tag));

    let mut doc_map = Map::new();
    doc_map.insert("log".into(), json!({ "level": "info", "timestamp": true }));
    if has_remote_rule_sets {
        doc_map.insert(
            "http_clients".into(),
            json!([{ "tag": "ruleset-http", "detour": primary_selector }]),
        );
    }
    doc_map.insert(
        "inbounds".into(),
        json!([
            { "type": "mixed", "tag": "mixed-in", "listen": "127.0.0.1", "listen_port": 7890 }
        ]),
    );
    if !endpoints.is_empty() {
        doc_map.insert("endpoints".into(), JsonValue::Array(endpoints));
    }
    doc_map.insert("outbounds".into(), JsonValue::Array(outbounds));
    doc_map.insert("route".into(), JsonValue::Object(route_obj));
    apply_dns_preset(
        "json",
        &mut doc_map,
        &default_converter_anti_leak_dns(),
        mirror_mode,
    );
    doc_map.insert(
        "experimental".into(),
        json!({
            "clash_api": {
                "external_controller": "",
                "default_mode": "rule"
            },
            "cache_file": {
                "enabled": true,
                "path": "cache.db",
                "store_fakeip": true,
                "store_dns": true
            }
        }),
    );
    let doc = JsonValue::Object(doc_map);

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
    let effective_mirror = if req.download_mirror == 1 {
        DownloadMirrorMode::GithubDirect
    } else if let Some(tpl) = req.template.as_ref() {
        DownloadMirrorMode::from_code(tpl.download_mirror)
    } else {
        DownloadMirrorMode::from_code(req.download_mirror)
    };

    let mut nodes: Vec<NodeIr> = Vec::new();
    let mut parsed_groups: Vec<GroupIr> = Vec::new();
    let mut parsed_rules: Vec<RuleIr> = Vec::new();
    let mut skipped_nodes: Vec<String> = Vec::new();
    let mut skipped_rules: Vec<String> = Vec::new();
    let mut reject_only_groups: HashSet<String> = HashSet::new();
    let mut used_tags: HashMap<String, usize> = HashMap::new();
    let detected_format: String;

    // 1. Detect JSON (V2Ray/Xray native JSON, SIP008 Shadowsocks JSON, or sing-box JSON)
    let parsed_json_root = if raw.starts_with('{') {
        serde_json::from_str::<JsonValue>(raw)
            .ok()
            .and_then(|v| match v {
                JsonValue::Object(map) => Some(map),
                _ => None,
            })
    } else {
        None
    };

    if let Some(mut root) = parsed_json_root
        && (root.contains_key("outbounds")
            || root.contains_key("endpoints")
            || root.contains_key("servers"))
    {
        if let Some(v2_proxies) = codec_parse_v2ray_json(&root, 0) {
            detected_format = "v2ray-json".to_owned();
            for p in v2_proxies {
                if req.filter_info_nodes && is_info_node(&p.name) {
                    skipped_nodes.push(p.name);
                    continue;
                }
                if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                    let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                    node.clash.insert("name".into(), json!(final_tag));
                    if !target_yaml {
                        node.singbox.insert("tag".into(), json!(final_tag));
                    }
                    node.tag = final_tag;
                    nodes.push(node);
                } else {
                    skipped_nodes.push(format!("{} ({})", p.name, p.kind.label()));
                }
            }
        } else if let Some(sip_proxies) = codec_parse_sip008_json(&root, 0) {
            detected_format = "sip008-json".to_owned();
            for p in sip_proxies {
                if req.filter_info_nodes && is_info_node(&p.name) {
                    skipped_nodes.push(p.name);
                    continue;
                }
                if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                    let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                    node.clash.insert("name".into(), json!(final_tag));
                    if !target_yaml {
                        node.singbox.insert("tag".into(), json!(final_tag));
                    }
                    node.tag = final_tag;
                    nodes.push(node);
                }
            }
        } else if root.get("outbounds").is_some_and(JsonValue::is_array)
            || root.get("endpoints").is_some_and(JsonValue::is_array)
        {
            detected_format = "singbox-json".to_owned();
            let outbounds = root
                .get("outbounds")
                .and_then(JsonValue::as_array)
                .cloned()
                .unwrap_or_default();
            let endpoints = root
                .get("endpoints")
                .and_then(JsonValue::as_array)
                .cloned()
                .unwrap_or_default();
            if !target_yaml && !overwrite_mode && !req.filter_info_nodes && !req.auto_region_groups {
                let node_count = outbounds.len() + endpoints.len();
                if !root.contains_key("dns") {
                    apply_dns_preset(
                        "json",
                        &mut root,
                        &default_converter_anti_leak_dns(),
                        effective_mirror,
                    );
                }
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
            for ob in &outbounds {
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
                        nodes.push(NodeIr {
                            clash: Map::new(),
                            singbox: sb,
                            tag: final_tag,
                            is_singbox_endpoint: false,
                        });
                    }
                } else if let Some(proxy) = codec_parse_structured_proxy(obj, 0) {
                    let mut clash = clash_proxy_map(&proxy);
                    clash.entry("udp".to_owned()).or_insert_with(|| json!(true));
                    let final_tag = dedupe_node_tag(&proxy.name, &mut used_tags);
                    clash.insert("name".into(), json!(final_tag));
                    let mut sb = obj.clone();
                    sb.insert("tag".into(), json!(final_tag));
                    nodes.push(NodeIr {
                        clash,
                        singbox: sb,
                        tag: final_tag,
                        is_singbox_endpoint: false,
                    });
                } else if !tag.is_empty() {
                    skipped_nodes.push(format!("{tag} ({kind})"));
                }
            }
            for ep in &endpoints {
                let Some(obj) = ep.as_object() else { continue };
                let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("").to_ascii_lowercase();
                let tag = obj.get("tag").and_then(JsonValue::as_str).unwrap_or("").trim().to_owned();
                if req.filter_info_nodes && is_info_node(&tag) {
                    skipped_nodes.push(tag);
                    continue;
                }
                if !target_yaml {
                    if !tag.is_empty() && !kind.is_empty() {
                        let final_tag = dedupe_node_tag(&tag, &mut used_tags);
                        let mut sb = obj.clone();
                        sb.insert("tag".into(), json!(final_tag));
                        nodes.push(NodeIr {
                            clash: Map::new(),
                            singbox: sb,
                            tag: final_tag,
                            is_singbox_endpoint: true,
                        });
                    }
                } else if let Some(proxy) = codec_parse_structured_proxy(obj, 0) {
                    let mut clash = clash_proxy_map(&proxy);
                    clash.entry("udp".to_owned()).or_insert_with(|| json!(true));
                    let final_tag = dedupe_node_tag(&proxy.name, &mut used_tags);
                    clash.insert("name".into(), json!(final_tag));
                    let mut sb = obj.clone();
                    sb.insert("tag".into(), json!(final_tag));
                    nodes.push(NodeIr {
                        clash,
                        singbox: sb,
                        tag: final_tag,
                        is_singbox_endpoint: true,
                    });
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
        } else {
            return Err("Unrecognized JSON subscription format (expected sing-box JSON, V2Ray/Xray JSON, or SIP008)".to_owned());
        }
    } else if raw.lines().any(|l| l.trim().eq_ignore_ascii_case("[server_local]")) {
        // 2a. Detect Quantumult X `[server_local]` profile
        detected_format = "quanx".to_owned();
        for p in codec_parse_qx_proxies(raw, 0) {
            if req.filter_info_nodes && is_info_node(&p.name) {
                skipped_nodes.push(p.name);
                continue;
            }
            if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                node.clash.insert("name".into(), json!(final_tag));
                if !target_yaml {
                    node.singbox.insert("tag".into(), json!(final_tag));
                }
                node.tag = final_tag;
                nodes.push(node);
            } else {
                skipped_nodes.push(format!("{} ({})", p.name, p.kind.label()));
            }
        }
    } else if raw.lines().any(|l| l.trim().eq_ignore_ascii_case("[proxy]")) {
        // 2b. Detect Surge / Surfboard / Loon `[Proxy]` profile
        detected_format = "surge".to_owned();
        for p in codec_parse_surge_proxies(raw, 0) {
            if req.filter_info_nodes && is_info_node(&p.name) {
                skipped_nodes.push(p.name);
                continue;
            }
            if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                node.clash.insert("name".into(), json!(final_tag));
                if !target_yaml {
                    node.singbox.insert("tag".into(), json!(final_tag));
                }
                node.tag = final_tag;
                nodes.push(node);
            } else {
                skipped_nodes.push(format!("{} ({})", p.name, p.kind.label()));
            }
        }
    } else if let Ok(yv) = yaml_serde::from_str::<YamlValue>(raw)
        && let JsonValue::Object(root) = yaml_value_to_json(yv)
        && (root.contains_key("proxies") || root.contains_key("proxy-groups"))
    {
        // 3. Detect Clash/Mihomo YAML
        detected_format = "clash-yaml".to_owned();
        if target_yaml && !overwrite_mode && !req.filter_info_nodes && !req.auto_region_groups {
            let content = if !root.contains_key("dns") {
                let mut next_root = root.clone();
                apply_dns_preset(
                    "yaml",
                    &mut next_root,
                    &default_converter_anti_leak_dns(),
                    effective_mirror,
                );
                yaml_serde::to_string(&JsonValue::Object(next_root))
                    .map_err(|e| format!("Failed serializing converted YAML: {e}"))?
            } else {
                raw.to_owned()
            };
            return Ok(ConvertConfigResult {
                detected_format,
                content,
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
                        nodes.push(NodeIr {
                            clash,
                            singbox: Map::new(),
                            tag: final_tag,
                            is_singbox_endpoint: false,
                        });
                    }
                } else if let Some(parsed) = codec_parse_structured_proxy(obj, 0)
                    && let Some((mut sb, is_ep)) = singbox_proxy_map(&parsed)
                {
                    let final_tag = dedupe_node_tag(&name, &mut used_tags);
                    let mut clash = obj.clone();
                    clash.insert("name".into(), json!(final_tag));
                    sb.insert("tag".into(), json!(final_tag));
                    nodes.push(NodeIr {
                        clash,
                        singbox: sb,
                        tag: final_tag,
                        is_singbox_endpoint: is_ep,
                    });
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
    } else if raw.trim_start().starts_with("- ")
        && let Ok(yv) = yaml_serde::from_str::<YamlValue>(raw)
        && let JsonValue::Array(items) = yaml_value_to_json(yv)
    {
        // 3b. Detect bare Clash/Mihomo YAML proxy list (`- name: ...`)
        detected_format = "clash-yaml-list".to_owned();
        for item in &items {
            let Some(obj) = item.as_object() else { continue };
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
                    nodes.push(NodeIr {
                        clash,
                        singbox: Map::new(),
                        tag: final_tag,
                        is_singbox_endpoint: false,
                    });
                }
            } else if let Some(parsed) = codec_parse_structured_proxy(obj, 0)
                && let Some((mut sb, is_ep)) = singbox_proxy_map(&parsed)
            {
                let final_tag = dedupe_node_tag(&parsed.name, &mut used_tags);
                let mut clash = obj.clone();
                clash.insert("name".into(), json!(final_tag));
                sb.insert("tag".into(), json!(final_tag));
                nodes.push(NodeIr {
                    clash,
                    singbox: sb,
                    tag: final_tag,
                    is_singbox_endpoint: is_ep,
                });
            } else if !name.is_empty() {
                let kind = obj.get("type").and_then(JsonValue::as_str).unwrap_or("unknown");
                skipped_nodes.push(format!("{name} ({kind})"));
            }
        }
        if nodes.is_empty() {
            return Err("Bare YAML list contains no valid proxy entries".to_owned());
        }
    } else {
        // 4. Share URI / SSD / QX / Loon / Netch list (plain or Base64)
        let decoded = if raw.lines().any(|l| is_share_uri_line(l.trim())) {
            raw.to_owned()
        } else {
            decode_base64_flexible(raw).ok_or_else(|| {
                "Unrecognized subscription format (expected Clash YAML, sing-box JSON, V2Ray/Xray JSON, Surge, Quantumult X, Loon, SIP008, SSD, URI list, or Base64)".to_owned()
            })?
        };
        detected_format = if decoded.lines().any(|l| l.trim().starts_with("ssd://")) {
            "ssd".to_owned()
        } else {
            "uri-list".to_owned()
        };
        for line in decoded.lines() {
            let l = line.trim();
            if l.is_empty() || !is_share_uri_line(l) {
                continue;
            }
            if l.starts_with("ssd://") {
                match codec_parse_ssd(l, 0) {
                    Ok(ssd_nodes) => {
                        for p in ssd_nodes {
                            if req.filter_info_nodes && is_info_node(&p.name) {
                                skipped_nodes.push(p.name);
                                continue;
                            }
                            if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                                let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                                node.clash.insert("name".into(), json!(final_tag));
                                if !target_yaml {
                                    node.singbox.insert("tag".into(), json!(final_tag));
                                }
                                node.tag = final_tag;
                                nodes.push(node);
                            }
                        }
                    }
                    Err(err) => skipped_nodes.push(err.to_string()),
                }
                continue;
            }
            match codec_parse_node(l, 0) {
                Ok(p) => {
                    if req.filter_info_nodes && is_info_node(&p.name) {
                        skipped_nodes.push(p.name);
                        continue;
                    }
                    if let Some(mut node) = proxy_to_node_ir(&p, target_yaml) {
                        let final_tag = dedupe_node_tag(&node.tag, &mut used_tags);
                        node.clash.insert("name".into(), json!(final_tag));
                        if !target_yaml {
                            node.singbox.insert("tag".into(), json!(final_tag));
                        }
                        node.tag = final_tag;
                        nodes.push(node);
                    } else {
                        skipped_nodes.push(format!("{} ({})", p.name, p.kind.label()));
                    }
                }
                Err(err) => skipped_nodes.push(err.to_string()),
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
            effective_mirror,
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
            effective_mirror,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
    fn emits_three_clash_modes_for_converted_singbox_and_skips_on_reverse() {
        let clash = r#"
proxies:
  - name: "HK-01"
    type: ss
    server: hk.example.com
    port: 8388
    cipher: aes-256-gcm
    password: pw
proxy-groups:
  - name: "Proxy"
    type: select
    proxies: [HK-01, DIRECT]
rules:
  - DOMAIN-SUFFIX,openai.com,Proxy
  - MATCH,Proxy
"#;
        for rule_mode in ["preserve", "overwrite"] {
            let res = convert_subscription_config(&ConvertConfigRequest {
                download_mirror: 0,
                raw_content: clash.into(),
                target_format: "json".into(),
                rule_mode: rule_mode.into(),
                auto_region_groups: false,
                filter_info_nodes: false,
                template: None,
            })
            .unwrap();
            let doc: JsonValue = serde_json::from_str(&res.content).unwrap();
            assert_eq!(doc["experimental"]["clash_api"]["external_controller"], "");
            assert_eq!(doc["experimental"]["clash_api"]["default_mode"], "rule");
            let rules = doc["route"]["rules"].as_array().unwrap();
            let hijack_idx = rules.iter().position(|r| r["action"] == "hijack-dns").unwrap();
            let global_idx = rules.iter().position(|r| r["clash_mode"] == "global").unwrap();
            let direct_idx = rules.iter().position(|r| r["clash_mode"] == "direct").unwrap();
            assert!(hijack_idx < global_idx && global_idx < direct_idx);
            assert_eq!(rules[global_idx]["outbound"], if rule_mode == "preserve" { "Proxy" } else { doc["outbounds"][0]["tag"].as_str().unwrap() });
            assert_eq!(rules[direct_idx]["outbound"], "direct");

            let back = convert_subscription_config(&ConvertConfigRequest {
                download_mirror: 0,
                raw_content: res.content.clone(),
                target_format: "yaml".into(),
                rule_mode: "preserve".into(),
                auto_region_groups: false,
                filter_info_nodes: false,
                template: None,
            })
            .unwrap();
            assert!(
                back.skipped_rules.is_empty(),
                "clash_mode rules should be ignored on reverse conversion, got: {:?}",
                back.skipped_rules
            );
        }

        // Uses GLOBAL outbound when present
        let clash_with_global = r#"
proxies:
  - { name: "US-01", type: ss, server: us.example.com, port: 8388, cipher: aes-256-gcm, password: pw }
proxy-groups:
  - { name: "Proxy", type: select, proxies: [US-01, DIRECT] }
  - { name: "GLOBAL", type: select, proxies: [Proxy, US-01, DIRECT] }
rules:
  - MATCH,Proxy
"#;
        let res_global = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: clash_with_global.into(),
            target_format: "json".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        let doc_global: JsonValue = serde_json::from_str(&res_global.content).unwrap();
        let rules_global = doc_global["route"]["rules"].as_array().unwrap();
        let global_rule = rules_global.iter().find(|r| r["clash_mode"] == "global").unwrap();
        assert_eq!(global_rule["outbound"], "GLOBAL");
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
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
            download_mirror: 0,
            inline_rules: vec![],
        };
        let yres = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: clash.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: Some(yaml_tpl),
        })
        .unwrap();
        assert!(yres.content.contains("rule-providers:"));
        let ydoc: JsonValue = yaml_serde::from_str(&yres.content).unwrap();
        assert_eq!(ydoc["profile"]["store-selected"], true);
        assert_eq!(ydoc["profile"]["store-fake-ip"], true);
        assert!(yres.content.contains("https://fastly.jsdelivr.net/gh/ACL4SSR/ACL4SSR@master/Clash/Providers/BanAD.yaml"));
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
            download_mirror: 0,
            inline_rules: vec![],
        };
        let sres = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: clash.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: true,
            filter_info_nodes: true,
            template: Some(sb_tpl),
        })
        .unwrap();
        let doc: JsonValue = serde_json::from_str(&sres.content).unwrap();
        assert_eq!(doc["experimental"]["cache_file"]["enabled"], true);
        assert_eq!(doc["experimental"]["cache_file"]["path"], "cache.db");
        assert_eq!(doc["experimental"]["cache_file"]["store_fakeip"], true);
        assert_eq!(doc["experimental"]["cache_file"]["store_dns"], true);
        let rs_arr = doc["route"]["rule_set"].as_array().unwrap();
        assert_eq!(rs_arr.len(), 4);
        assert!(rs_arr.iter().any(|r| r["tag"] == "BanAD" && r["format"] == "binary"));
        assert!(rs_arr.iter().any(|r| r["tag"] == "mio-geosite-cn" && r["format"] == "binary"));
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
            download_mirror: 0,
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
                download_mirror: 0,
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
            download_mirror: 0,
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
                download_mirror: 0,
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
            download_mirror: 0,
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
                download_mirror: 0,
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
            download_mirror: 0,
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
                download_mirror: 0,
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
            download_mirror: 0,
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
                download_mirror: 0,
            }),
        })
        .unwrap();
        let y_only_doc: YamlValue = yaml_serde::from_str(&y_only.content).unwrap();
        let y_only_providers = y_only_doc["rule-providers"].as_mapping().unwrap();
        assert_eq!(y_only_providers.len(), 1);
        assert!(y_only_providers.contains_key("mio-geosite-cn"));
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
            download_mirror: 0,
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
                download_mirror: 0,
            }),
        })
        .unwrap();
        let s_only_doc: JsonValue = serde_json::from_str(&s_only.content).unwrap();
        let s_only_rs = s_only_doc["route"]["rule_set"].as_array().unwrap();
        assert_eq!(s_only_rs.len(), 1);
        assert_eq!(s_only_rs[0]["tag"], "mio-geosite-cn");
        assert_eq!(s_only_doc["route"]["final"], "🤖 AI");
        assert!(s_only_doc["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["domain_suffix"] == json!(["pre-direct.example"]) && r["outbound"] == "direct"));
    }

    #[test]
    fn converts_v2ray_json_surge_sip008_and_qx_loon_via_easysub_codec() {
        let v2ray = r#"{
  "outbounds": [
    {
      "tag": "VLESS-Reality-gRPC",
      "protocol": "vless",
      "settings": { "vnext": [{ "address": "reality.example.com", "port": 443, "users": [{ "id": "11111111-1111-1111-1111-111111111111" }] }] },
      "streamSettings": {
        "network": "grpc",
        "security": "reality",
        "realitySettings": { "serverName": "www.microsoft.com", "publicKey": "pubKey123", "shortId": "abcd" },
        "grpcSettings": { "serviceName": "grpc-svc" }
      }
    },
    {
      "tag": "Trojan-HU",
      "protocol": "trojan",
      "settings": { "servers": [{ "address": "hu.example.com", "port": 443, "password": "pw" }] },
      "streamSettings": {
        "network": "httpupgrade",
        "security": "tls",
        "tlsSettings": { "serverName": "hu.example.com" },
        "httpupgradeSettings": { "path": "/upgrade", "host": "cdn.example.com" }
      }
    },
    {
      "tag": "WG-Home",
      "protocol": "wireguard",
      "settings": {
        "secretKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "address": ["10.0.0.2/32"],
        "mtu": 1420,
        "peers": [{ "endpoint": "wg.example.com:51820", "publicKey": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=", "allowedIPs": ["0.0.0.0/0"] }]
      }
    },
    { "tag": "direct", "protocol": "freedom" },
    { "tag": "block", "protocol": "blackhole" }
  ]
}"#;
        let sb_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: v2ray.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: Some(ConvertRuleTemplateSpec {
                primary_group_name: "Proxy".into(),
                auto_group_name: "Auto".into(),
                extra_groups: vec![],
                rule_sets: vec![ConvertRuleSetSpec {
                    tag: "BanAD".into(),
                    behavior: "classical".into(),
                    url: "https://raw.githubusercontent.com/KaringX/karing-ruleset/sing/ACL4SSR/BanAD.srs".into(),
                    target: "REJECT".into(),
                }],
                inline_rules: vec![],
                final_target: "Proxy".into(),
                download_mirror: 0,
            }),
        })
        .unwrap();
        assert_eq!(sb_res.detected_format, "v2ray-json");
        assert_eq!(sb_res.node_count, 3);
        let sb_doc: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        assert_eq!(sb_doc["endpoints"][0]["tag"], "WG-Home");
        assert_eq!(sb_doc["http_clients"][0]["tag"], "ruleset-http");
        assert_eq!(sb_doc["route"]["rule_set"][0]["http_client"], "ruleset-http");
        assert!(sb_doc["route"]["rule_set"][0].get("download_detour").is_none());
        let obs = sb_doc["outbounds"].as_array().unwrap();
        let vless = obs.iter().find(|o| o["tag"] == "VLESS-Reality-gRPC").unwrap();
        assert_eq!(vless["transport"]["type"], "grpc");
        assert_eq!(vless["tls"]["reality"]["enabled"], true);
        assert_eq!(vless["tls"]["utls"]["fingerprint"], "chrome");
        let trojan = obs.iter().find(|o| o["tag"] == "Trojan-HU").unwrap();
        assert_eq!(trojan["transport"]["type"], "httpupgrade");

        let clash_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: v2ray.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        let clash_doc: YamlValue = yaml_serde::from_str(&clash_res.content).unwrap();
        assert_eq!(clash_doc["proxies"].as_sequence().unwrap().len(), 3);

        // Surge `[Proxy]` with Snell (kept in Clash, skipped in sing-box)
        let surge = "[Proxy]\nss = ss, ss.example.com, 8388, encrypt-method=aes-128-gcm, password=pw\nsnell = snell, snell.example.com, 44046, psk=pw, version=3\n";
        let surge_sb = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: surge.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(surge_sb.detected_format, "surge");
        assert_eq!(surge_sb.node_count, 1);
        assert_eq!(surge_sb.skipped_nodes.len(), 1);
        let surge_clash = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: surge.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(surge_clash.node_count, 2);

        // SIP008 JSON
        let sip008 = r#"{"version":1,"servers":[{"remarks":"SIP-HK","server":"hk.example.com","server_port":8388,"method":"aes-256-gcm","password":"pw"}]}"#;
        let sip_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: sip008.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(sip_res.detected_format, "sip008-json");
        assert_eq!(sip_res.node_count, 1);

        // Multi-line QX + Loon + wireguard:// + ssh:// + hysteria2://
        let mixed_lines = [
            "shadowsocks=ss1.example.com:8388, method=aes-256-gcm, password=pw, tag=QX-SS",
            "Loon-HY2 = hysteria2, hy2.example.com, 443, pw, sni=hy2.example.com",
            "wireguard://AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=@wg2.example.com:51820?publickey=BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=&address=10.0.0.3/32#WG-URI",
            "ssh://root:secret@ssh.example.com:22#SSH-URI",
            "hy2://pw@hyhop.example.com:443?mport=20000-30000&obfs=salamander&obfs-password=ob&sni=hyhop.example.com#HY2-Hop",
        ].join("\n");
        let mixed_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: mixed_lines,
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(mixed_res.detected_format, "uri-list");
        assert_eq!(mixed_res.node_count, 5);

        // Quantumult X `[server_local]`
        let qx_sub = "[server_local]\nshadowsocks=qx.example.com:8388, method=aes-256-gcm, password=pw, tag=QX-1\n";
        let qx_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: qx_sub.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(qx_res.detected_format, "quanx");
        assert_eq!(qx_res.node_count, 1);

        // SSD subscription
        let ssd_payload = json!({
            "airport": "Demo",
            "port": 8388,
            "encryption": "aes-256-gcm",
            "password": "pw",
            "servers": [{ "server": "ssd.example.com", "remarks": "SSD-HK" }]
        });
        let ssd_uri = format!("ssd://{}", URL_SAFE_NO_PAD.encode(ssd_payload.to_string()));
        let ssd_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: ssd_uri,
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(ssd_res.detected_format, "ssd");
        assert_eq!(ssd_res.node_count, 1);

        // SSR kept in Clash, skipped in sing-box
        let ssr_inner = format!(
            "ssr.example.com:8388:auth_aes128_md5:aes-256-cfb:tls1.2_ticket_auth:{}/?remarks={}",
            URL_SAFE_NO_PAD.encode("pw"),
            URL_SAFE_NO_PAD.encode("SSR-1"),
        );
        let ssr_uri = format!("ssr://{}", URL_SAFE_NO_PAD.encode(ssr_inner));
        let ssr_clash = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: ssr_uri.clone(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(ssr_clash.node_count, 1);
        assert!(ssr_clash.content.contains("type: ssr"));
        assert!(
            convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
                raw_content: ssr_uri,
                target_format: "json".into(),
                rule_mode: "overwrite".into(),
                auto_region_groups: false,
                filter_info_nodes: false,
                template: None,
            })
            .is_err()
        );
    }

    #[test]
    fn converts_bare_yaml_list_and_singbox_wireguard_endpoints_roundtrip() {
        let bare = r#"
- name: Bare-SS
  type: ss
  server: bare.example.com
  port: 8388
  cipher: aes-256-gcm
  password: pw
- name: Bare-STLS
  type: shadowtls
  server: stls.example.com
  port: 443
  password: pw
  version: 3
  sni: www.microsoft.com
- name: Bare-HY1
  type: hysteria
  server: hy1.example.com
  port: 443
  auth-str: auth
  up: "50 Mbps"
  down: "100 Mbps"
  sni: hy1.example.com
- name: Bare-SSH
  type: ssh
  server: ssh.example.com
  port: 22
  username: root
  password: secret
"#;
        let sb_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: bare.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(sb_res.detected_format, "clash-yaml-list");
        assert_eq!(sb_res.node_count, 4);
        let sb_doc: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        let obs = sb_doc["outbounds"].as_array().unwrap();
        assert!(obs.iter().any(|o| o["tag"] == "Bare-STLS" && o["type"] == "shadowtls"));
        assert!(obs.iter().any(|o| o["tag"] == "Bare-HY1" && o["type"] == "hysteria"));
        assert!(obs.iter().any(|o| o["tag"] == "Bare-SSH" && o["type"] == "ssh"));

        let yaml_res = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: bare.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(yaml_res.detected_format, "clash-yaml-list");
        assert_eq!(yaml_res.node_count, 4);

        // sing-box with WireGuard `endpoints` -> Clash YAML & same-format overwrite
        let sb_ep = r#"{
  "outbounds": [
    { "type": "shadowsocks", "tag": "SS-1", "server": "ss.example.com", "server_port": 8388, "method": "aes-128-gcm", "password": "pw" },
    { "type": "direct", "tag": "direct" }
  ],
  "endpoints": [
    {
      "type": "wireguard",
      "tag": "WG-EP",
      "address": ["10.0.0.2/32"],
      "private_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
      "mtu": 1420,
      "peers": [{
        "address": "wg.example.com",
        "port": 51820,
        "public_key": "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=",
        "allowed_ips": ["0.0.0.0/0"],
        "reserved": [1, 2, 3]
      }]
    }
  ]
}"#;
        let to_yaml = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: sb_ep.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(to_yaml.node_count, 2);
        let ydoc: YamlValue = yaml_serde::from_str(&to_yaml.content).unwrap();
        let proxies = ydoc["proxies"].as_sequence().unwrap();
        let wg = proxies.iter().find(|p| p["name"] == "WG-EP").unwrap();
        assert_eq!(wg["type"], "wireguard");
        assert_eq!(wg["ip"], "10.0.0.2/32");
        assert_eq!(wg["public-key"], "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=");

        let keep_ep = convert_subscription_config(&ConvertConfigRequest {
            download_mirror: 0,
            raw_content: sb_ep.into(),
            target_format: "json".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
        })
        .unwrap();
        assert_eq!(keep_ep.node_count, 2);
        let keep_doc: JsonValue = serde_json::from_str(&keep_ep.content).unwrap();
        assert_eq!(keep_doc["endpoints"][0]["tag"], "WG-EP");
    }

    #[test]
    fn converter_injects_anti_leak_dns_for_clash_and_singbox_outputs() {
        let uri_sub = "vless://11111111-1111-1111-1111-111111111111@hk.example.com:443?encryption=none&security=tls&sni=hk.example.com#HK-01";
        let yaml_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: uri_sub.into(),
            target_format: "yaml".into(),
            rule_mode: "overwrite".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
            download_mirror: 0,
        })
        .unwrap();
        let ydoc: YamlValue = yaml_serde::from_str(&yaml_res.content).unwrap();
        assert_eq!(ydoc["dns"]["enable"], true);
        assert_eq!(ydoc["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(ydoc["dns"]["respect-rules"], true);
        assert!(ydoc["dns"]["fallback-filter"].is_null());
        assert_eq!(ydoc["rule-providers"]["mio-geosite-cn"]["format"], "mrs");
        assert!(
            ydoc["rule-providers"]["mio-geosite-cn"]["url"]
                .as_str()
                .unwrap()
                .contains("fastly.jsdelivr.net")
        );
        assert!(
            ydoc["dns"]["nameserver"]
                .as_sequence()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("https://1.1.1.1/dns-query"))
        );
        assert!(
            ydoc["dns"]["nameserver-policy"]["rule-set:mio-geosite-cn"]
                .as_sequence()
                .unwrap()
                .iter()
                .all(|v| v.as_str().is_some_and(|s| s.ends_with("#DIRECT")))
        );
        assert_eq!(ydoc["sniffer"]["enable"], true);

        let clash_no_dns = r#"
proxies:
  - name: JP-01
    type: ss
    server: jp.example.com
    port: 8388
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies: [JP-01, DIRECT]
rules:
  - MATCH,Proxy
"#;
        let sb_res = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash_no_dns.into(),
            target_format: "json".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
            download_mirror: 1,
        })
        .unwrap();
        let sdoc: JsonValue = serde_json::from_str(&sb_res.content).unwrap();
        assert_eq!(sdoc["dns"]["final"], "dns-remote");
        assert!(sdoc["dns"].get("independent_cache").is_none());
        assert_eq!(sdoc["route"]["default_domain_resolver"], "dns-local");
        let servers = sdoc["dns"]["servers"].as_array().unwrap();
        let tags: Vec<&str> = servers.iter().filter_map(|s| s["tag"].as_str()).collect();
        for expected in ["dns-bootstrap", "dns-local", "dns-remote", "dns-fakeip"] {
            assert!(tags.contains(&expected), "missing dns tag {expected}: {tags:?}");
        }
        let remote = servers.iter().find(|s| s["tag"] == "dns-remote").unwrap();
        assert_eq!(remote["detour"], "Proxy");
        let rs = sdoc["route"]["rule_set"].as_array().unwrap();
        let cn_rs = rs.iter().find(|r| r["tag"] == "mio-geosite-cn").unwrap();
        assert_eq!(cn_rs["format"], "binary");
        assert!(
            cn_rs["url"]
                .as_str()
                .unwrap()
                .starts_with("https://raw.githubusercontent.com/")
        );
        assert!(sdoc["dns"]["rules"].as_array().unwrap().iter().any(|r| {
            r["server"] == "dns-local"
                && r["rule_set"].as_array().is_some_and(|a| a.iter().any(|t| t == "mio-geosite-cn"))
        }));

        // Same-format passthrough: missing dns gets anti-leak dns with MRS mirror
        let clash_pass_injected = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash_no_dns.into(),
            target_format: "yaml".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
            download_mirror: 1,
        })
        .unwrap();
        let y_pass: YamlValue = yaml_serde::from_str(&clash_pass_injected.content).unwrap();
        assert_eq!(y_pass["dns"]["enable"], true);
        assert_eq!(y_pass["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(y_pass["dns"]["respect-rules"], true);
        assert!(
            y_pass["rule-providers"]["mio-geosite-cn"]["url"]
                .as_str()
                .unwrap()
                .starts_with("https://raw.githubusercontent.com/")
        );

        // Same-format passthrough: explicit custom dns is preserved untouched
        let clash_with_dns = format!(
            "dns:\n  enable: true\n  nameserver:\n    - 9.9.9.9\n{clash_no_dns}"
        );
        let clash_pass_keep = convert_subscription_config(&ConvertConfigRequest {
            raw_content: clash_with_dns.clone(),
            target_format: "yaml".into(),
            rule_mode: "preserve".into(),
            auto_region_groups: false,
            filter_info_nodes: false,
            template: None,
            download_mirror: 0,
        })
        .unwrap();
        assert_eq!(clash_pass_keep.content, clash_with_dns.trim());
    }
}
