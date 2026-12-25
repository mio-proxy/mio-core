use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::capabilities::{
    build_dsl_reference_json, capability_detail_json, compact_capabilities_json, find_capability,
    recommend_capabilities_json,
};
use super::skill::random_hex;
use super::{
    ApiHistoryEntry, DISPATCH_TIMEOUT, DispatchReply, MAX_HISTORY_DETAIL_BYTES,
    MAX_HTTP_BODY_BYTES, SOCKET_IO_TIMEOUT, active_brand, current_instance_id, enqueue_and_wait,
    record_history,
};

fn extract_host_name(authority: &str) -> &str {
    let trimmed = authority.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((v6, _)) = rest.split_once(']') {
            return v6;
        }
        return trimmed;
    }
    trimmed.split_once(':').map(|(h, _)| h).unwrap_or(trimmed)
}

pub(super) fn is_loopback_authority(authority: &str) -> bool {
    let host = extract_host_name(authority).to_ascii_lowercase();
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
}

pub(super) fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let Some((_, rest)) = trimmed.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    is_loopback_authority(authority)
}

pub(super) fn percent_decode(input: &str, query_plus: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if query_plus && b == b'+' {
            out.push(b' ');
            i += 1;
        } else if b == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
            out.push(b);
            i += 1;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k, true), percent_decode(v, true));
    }
    map
}

fn is_sensitive_key(key: &str) -> bool {
    const PARTS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "private_key",
        "privatekey",
        "passphrase",
        "token",
        "credential",
        "authorization",
        "api_key",
        "apikey",
        "api-key",
        "access_key",
        "accesskey",
        "secret_key",
        "secretkey",
        "uuid",
        "cookie",
        "set-cookie",
        "x-csrf-token",
        "x-xsrf-token",
        "admin_key",
        "adminkey",
    ];
    let lower = key.to_ascii_lowercase();
    if lower == "key" {
        return true;
    }
    PARTS.iter().any(|p| lower.contains(p))
}

pub fn redact_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let entry_name_sensitive = map
                .get("name")
                .and_then(|v| v.as_str())
                .is_some_and(is_sensitive_key);
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_key(k)
                    || (entry_name_sensitive && k.eq_ignore_ascii_case("value"))
                {
                    out.insert(k.clone(), Value::String("***".to_owned()));
                } else {
                    out.insert(k.clone(), redact_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(redact_value).collect()),
        _ => val.clone(),
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…[已截断，完整内容超过 16 KB]", &s[..end])
}

fn format_json_for_history(val: &Value) -> String {
    let redacted = redact_value(val);
    let pretty = serde_json::to_string_pretty(&redacted).unwrap_or_else(|_| redacted.to_string());
    truncate_utf8(&pretty, MAX_HISTORY_DETAIL_BYTES)
}

fn http_status_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "OK",
    }
}

fn epoch_ms_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn normalize_route_label(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed {
        "/api/ai"
        | "/api/ai/health"
        | "/api/ai/scope"
        | "/api/ai/capabilities"
        | "/api/ai/capabilities/recommend"
        | "/api/ai/dsl"
        | "/api/ai/invoke" => trimmed.to_owned(),
        p if p.starts_with("/api/ai/capabilities/") => "/api/ai/capabilities/{name}".to_owned(),
        _ => "(未知路径)".to_owned(),
    }
}

fn write_http_envelope(
    stream: &mut TcpStream,
    request_id: &str,
    status_code: u16,
    envelope: &Value,
) {
    let body = envelope.to_string();
    let bytes = body.as_bytes();
    let phrase = http_status_phrase(status_code);
    let header = format!(
        "HTTP/1.1 {status_code} {phrase}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         X-Request-Id: {request_id}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(bytes);
    let _ = stream.flush();
}

struct RequestMeta {
    route: String,
    capability: Option<String>,
    target: Option<String>,
    request_detail: String,
}

pub(super) fn handle_client(mut stream: TcpStream, bound_port: u16) {
    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.trim_end_matches(&['\r', '\n'][..]).split_whitespace();
    let raw_method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");

    let (raw_path, raw_query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let method = raw_method.to_ascii_uppercase();
    let query_params = parse_query_params(raw_query);

    let mut content_length: usize = 0;
    let mut host_header: Option<String> = None;
    let mut origin_header: Option<String> = None;

    for _ in 0..128 {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("content-length") {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key.eq_ignore_ascii_case("host") {
                host_header = Some(val.to_owned());
            } else if key.eq_ignore_ascii_case("origin") {
                origin_header = Some(val.to_owned());
            }
        }
    }

    let brand = active_brand();
    let port_range = format!("{}-{}", brand.port_start, brand.port_end);
    let started = Instant::now();
    let request_id = format!("req_{}", random_hex(8));
    let route = normalize_route_label(raw_path);
    let mut meta = RequestMeta {
        route,
        capability: None,
        target: None,
        request_detail: String::new(),
    };

    let (status_code, envelope) = 'dispatch: {
        if content_length > MAX_HTTP_BODY_BYTES {
            break 'dispatch (
                413,
                json!({
                    "ok": false,
                    "request_id": request_id,
                    "data": null,
                    "error": { "code": "payload_too_large", "message": "请求体超过 1 MiB 上限", "details": {} }
                }),
            );
        }

        let mut body_bytes = vec![0u8; content_length];
        if content_length > 0 && reader.read_exact(&mut body_bytes).is_err() {
            break 'dispatch (
                400,
                json!({
                    "ok": false,
                    "request_id": request_id,
                    "data": null,
                    "error": { "code": "invalid_request", "message": "请求体未完整接收", "details": {} }
                }),
            );
        }

        let host_ok = host_header
            .as_deref()
            .map(is_loopback_authority)
            .unwrap_or(false);
        if !host_ok {
            break 'dispatch (
                403,
                json!({
                    "ok": false,
                    "request_id": request_id,
                    "data": null,
                    "error": { "code": "forbidden_host", "message": "仅允许从本机回环 Host（127.0.0.1 / localhost）访问", "details": {} }
                }),
            );
        }
        if let Some(origin) = origin_header.as_deref() {
            if !is_allowed_origin(origin) {
                break 'dispatch (
                    403,
                    json!({
                        "ok": false,
                        "request_id": request_id,
                        "data": null,
                        "error": { "code": "forbidden_origin", "message": "已拒绝非本机来源（Origin）请求", "details": {} }
                    }),
                );
            }
        }

        let norm_path = raw_path.trim_end_matches('/');

        if method == "GET" {
            match norm_path {
                "/api/ai" => {
                    break 'dispatch (
                        200,
                        json!({
                            "ok": true,
                            "request_id": request_id,
                            "data": {
                                "service": brand.service,
                                "api_version": "1",
                                "config_format": brand.config_format,
                                "port_range": port_range,
                                "health": "/api/ai/health",
                                "scope": "/api/ai/scope",
                                "capabilities": "/api/ai/capabilities",
                                "recommend": "/api/ai/capabilities/recommend?intent=...",
                                "dsl": "/api/ai/dsl",
                                "invoke": "/api/ai/invoke"
                            },
                            "error": null
                        }),
                    );
                }
                "/api/ai/health" => {
                    let instance_id = current_instance_id();
                    break 'dispatch (
                        200,
                        json!({
                            "ok": true,
                            "request_id": request_id,
                            "data": {
                                "service": brand.service,
                                "display_name": brand.display_name,
                                "api_version": "1",
                                "app_version": brand.app_version,
                                "config_format": brand.config_format,
                                "status": "ready",
                                "instance_id": instance_id,
                                "port": bound_port,
                                "port_range": port_range
                            },
                            "error": null
                        }),
                    );
                }
                "/api/ai/scope" => {
                    let reply =
                        enqueue_and_wait("__scope".to_owned(), "execute".to_owned(), "{}".to_owned());
                    break 'dispatch finish_dispatched_reply(&request_id, reply);
                }
                "/api/ai/capabilities" => {
                    break 'dispatch (
                        200,
                        json!({
                            "ok": true,
                            "request_id": request_id,
                            "data": {
                                "api_version": "1",
                                "service": brand.service,
                                "config_format": brand.config_format,
                                "capabilities": compact_capabilities_json(brand)
                            },
                            "error": null
                        }),
                    );
                }
                "/api/ai/capabilities/recommend" => {
                    let intent = query_params.get("intent").cloned().unwrap_or_default();
                    let trimmed_intent = intent.trim().to_owned();
                    if !trimmed_intent.is_empty() {
                        meta.target = Some(format!("intent={trimmed_intent}"));
                    }
                    let matched = recommend_capabilities_json(&trimmed_intent, brand);
                    break 'dispatch (
                        200,
                        json!({
                            "ok": true,
                            "request_id": request_id,
                            "data": {
                                "intent": trimmed_intent,
                                "capabilities": matched
                            },
                            "error": null
                        }),
                    );
                }
                "/api/ai/dsl" => {
                    break 'dispatch (
                        200,
                        json!({
                            "ok": true,
                            "request_id": request_id,
                            "data": build_dsl_reference_json(brand),
                            "error": null
                        }),
                    );
                }
                p if p.starts_with("/api/ai/capabilities/") => {
                    let raw_name = &p["/api/ai/capabilities/".len()..];
                    let cap_name = percent_decode(raw_name, false);
                    meta.target = Some(cap_name.clone());
                    if let Some(detail) = capability_detail_json(&cap_name, brand) {
                        meta.capability = Some(cap_name);
                        break 'dispatch (
                            200,
                            json!({
                                "ok": true,
                                "request_id": request_id,
                                "data": detail,
                                "error": null
                            }),
                        );
                    }
                    break 'dispatch (
                        404,
                        json!({
                            "ok": false,
                            "request_id": request_id,
                            "data": null,
                            "error": {
                                "code": "capability_not_found",
                                "message": format!("能力不存在：{cap_name}"),
                                "details": { "capability": cap_name }
                            }
                        }),
                    );
                }
                _ => {}
            }
        }

        if method == "POST" && norm_path == "/api/ai/invoke" {
            let body_str = String::from_utf8_lossy(&body_bytes).trim().to_owned();
            let parsed_body: Value = if body_str.is_empty() {
                meta.request_detail = "(空请求体)".to_owned();
                break 'dispatch (
                    400,
                    json!({
                        "ok": false,
                        "request_id": request_id,
                        "data": null,
                        "error": { "code": "validation_error", "message": "请求体不能为空，需要 JSON 对象 { capability, arguments }", "details": {} }
                    }),
                );
            } else {
                match serde_json::from_str::<Value>(&body_str) {
                    Ok(v) => {
                        meta.request_detail = format_json_for_history(&v);
                        v
                    }
                    Err(e) => {
                        meta.request_detail = "(无效 JSON 请求体)".to_owned();
                        break 'dispatch (
                            400,
                            json!({
                                "ok": false,
                                "request_id": request_id,
                                "data": null,
                                "error": { "code": "invalid_json", "message": format!("请求 JSON 无效: {e}"), "details": {} }
                            }),
                        );
                    }
                }
            };

            let Some(obj) = parsed_body.as_object() else {
                break 'dispatch (
                    400,
                    json!({
                        "ok": false,
                        "request_id": request_id,
                        "data": null,
                        "error": { "code": "validation_error", "message": "请求 JSON 必须是对象", "details": {} }
                    }),
                );
            };

            if let Some(req_inst) = obj.get("instance_id").and_then(|v| v.as_str()) {
                let actual_inst = current_instance_id();
                if !req_inst.trim().is_empty() && req_inst.trim() != actual_inst {
                    break 'dispatch (
                        409,
                        json!({
                            "ok": false,
                            "request_id": request_id,
                            "data": null,
                            "error": {
                                "code": "instance_mismatch",
                                "message": format!("目标实例不匹配（请求 {req_inst}，当前 {actual_inst}）；请重新发现服务地址"),
                                "details": { "expected_instance_id": actual_inst, "requested_instance_id": req_inst }
                            }
                        }),
                    );
                }
            }

            let cap_name = match obj.get("capability").and_then(|v| v.as_str()) {
                Some(c) if !c.trim().is_empty() => c.trim().to_owned(),
                _ => {
                    break 'dispatch (
                        400,
                        json!({
                            "ok": false,
                            "request_id": request_id,
                            "data": null,
                            "error": { "code": "validation_error", "message": "需要非空字符串 capability", "details": {} }
                        }),
                    );
                }
            };

            if find_capability(&cap_name).is_none() {
                meta.target = Some(cap_name.clone());
                break 'dispatch (
                    404,
                    json!({
                        "ok": false,
                        "request_id": request_id,
                        "data": null,
                        "error": {
                            "code": "capability_not_found",
                            "message": format!("能力不存在：{cap_name}；请先调用 GET /api/ai/capabilities 查看全部能力"),
                            "details": { "capability": cap_name }
                        }
                    }),
                );
            }
            meta.capability = Some(cap_name.clone());

            let arguments = match obj.get("arguments") {
                Some(Value::Object(map)) => Value::Object(map.clone()),
                None => Value::Object(serde_json::Map::new()),
                _ => {
                    break 'dispatch (
                        400,
                        json!({
                            "ok": false,
                            "request_id": request_id,
                            "data": null,
                            "error": { "code": "validation_error", "message": "arguments 必须是 JSON 对象", "details": {} }
                        }),
                    );
                }
            };

            let dry_run = query_params
                .get("mode")
                .map(|m| m.eq_ignore_ascii_case("dryRun"))
                .unwrap_or(false)
                || obj
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .map(|m| m.eq_ignore_ascii_case("dryRun"))
                    .unwrap_or(false);

            meta.target = if dry_run {
                Some("dryRun".to_owned())
            } else {
                extract_target_hint(&arguments)
            };

            let mode = if dry_run { "dryRun" } else { "execute" }.to_owned();
            let reply = enqueue_and_wait(cap_name, mode, arguments.to_string());
            break 'dispatch finish_dispatched_reply(&request_id, reply);
        }

        (
            404,
            json!({
                "ok": false,
                "request_id": request_id,
                "data": null,
                "error": {
                    "code": "not_found",
                    "message": "API 路径不存在；请先访问 GET /api/ai/health 与 GET /api/ai/capabilities",
                    "details": { "path": norm_path, "method": method }
                }
            }),
        )
    };

    write_http_envelope(&mut stream, &request_id, status_code, &envelope);

    let duration_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let resp_detail = format_json_for_history(&envelope);
    let req_detail = if meta.request_detail.is_empty() && !raw_query.is_empty() {
        truncate_utf8(&format!("query: {raw_query}"), MAX_HISTORY_DETAIL_BYTES)
    } else {
        meta.request_detail
    };

    record_history(ApiHistoryEntry {
        request_id,
        timestamp_ms: epoch_ms_now(),
        method,
        route: meta.route,
        capability: meta.capability,
        target: meta.target,
        status: status_code as u32,
        duration_ms,
        request_detail: req_detail,
        response_detail: resp_detail,
    });
}

fn finish_dispatched_reply(request_id: &str, reply: DispatchReply) -> (u16, Value) {
    if reply.ok {
        let data = serde_json::from_str::<Value>(&reply.payload_json)
            .unwrap_or(Value::String(reply.payload_json));
        (
            200,
            json!({
                "ok": true,
                "request_id": request_id,
                "data": data,
                "error": null
            }),
        )
    } else {
        let status = if reply.status_code >= 400 {
            reply.status_code
        } else {
            400
        };
        let code = if reply.error_code.trim().is_empty() {
            "operation_failed".to_owned()
        } else {
            reply.error_code
        };
        (
            status,
            json!({
                "ok": false,
                "request_id": request_id,
                "data": null,
                "error": {
                    "code": code,
                    "message": reply.payload_json,
                    "details": {}
                }
            }),
        )
    }
}

fn extract_target_hint(args: &Value) -> Option<String> {
    let obj = args.as_object()?;
    for key in [
        "profile_name",
        "profile_id",
        "override_name",
        "override_id",
        "template_name",
        "template_id",
        "group",
        "node",
        "name",
        "value",
        "url",
        "action",
        "mode",
        "kernel_type",
        "search",
        "connection_id",
        "rule_id",
    ] {
        if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.chars().take(48).collect());
            }
        }
    }
    None
}

pub(super) fn local_http_call_sync(
    port: u16,
    custom_host_header: Option<&str>,
    method: &str,
    path: &str,
    body: &str,
) -> String {
    let mut stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "status": 0,
                "request_id": "",
                "body": { "ok": false, "error": { "code": "connect_error", "message": e.to_string() } }
            })
            .to_string();
        }
    };
    let _ = stream.set_read_timeout(Some(DISPATCH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let host_val = custom_host_header
        .map(|h| h.to_owned())
        .unwrap_or_else(|| format!("127.0.0.1:{port}"));
    let body_bytes = body.as_bytes();
    let req = format!(
        "{method} {path} HTTP/1.1\r\n\
         Host: {host_val}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body_bytes.len()
    );
    if stream.write_all(req.as_bytes()).is_err() || stream.write_all(body_bytes).is_err() {
        return json!({ "status": 0, "request_id": "", "body": { "error": "write failed" } })
            .to_string();
    }
    let _ = stream.flush();

    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    if let Some((head, raw_body)) = resp.split_once("\r\n\r\n") {
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let mut req_id = String::new();
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                if k.trim().eq_ignore_ascii_case("x-request-id") {
                    req_id = v.trim().to_owned();
                }
            }
        }
        let parsed_body = serde_json::from_str::<Value>(raw_body)
            .unwrap_or_else(|_| Value::String(raw_body.to_owned()));
        json!({ "status": status, "request_id": req_id, "body": parsed_body }).to_string()
    } else {
        json!({ "status": 0, "request_id": "", "body": { "error": "empty HTTP response" } })
            .to_string()
    }
}
