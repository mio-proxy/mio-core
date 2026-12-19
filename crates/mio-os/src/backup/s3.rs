//! S3-compatible AWS Signature Version 4 cloud sync transport aligned with `mioclip`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::time::Duration;

use sha2::{Digest, Sha256};
use url::Url;

use super::archive::{MAX_BACKUP_BYTES, format_amz_timestamps, now_millis, sync_archive_filename};
use super::config::{CloudSyncProvider, S3Config, default_s3_prefix};
use super::{CloudTestReport, agent_for};
use crate::secret::unprotect_secret;

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_slice());
    out
}

fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&sha256_bytes(data))
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_LEN: usize = 64;
    let mut key_block = [0u8; BLOCK_LEN];
    if key.len() > BLOCK_LEN {
        let hashed = sha256_bytes(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut o_key_pad = [0x5cu8; BLOCK_LEN];
    let mut i_key_pad = [0x36u8; BLOCK_LEN];
    for i in 0..BLOCK_LEN {
        o_key_pad[i] ^= key_block[i];
        i_key_pad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(i_key_pad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key_pad);
    outer.update(inner_hash.as_slice());
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(outer_hash.as_slice());
    out
}

fn derive_signing_key(secret: &str, date_stamp: &str, region: &str, service: &str) -> [u8; 32] {
    let k_secret = format!("AWS4{secret}");
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

/// AWS SigV4 URI component encoder (unreserved characters remain verbatim; everything else `%XX`).
fn aws_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let keep = matches!(
            *byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'~' | b'.'
        ) || (!encode_slash && *byte == b'/');
        if keep {
            out.push(*byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn normalize_prefix(raw: &str, app_slug: &str) -> Result<String, String> {
    let mut segments = Vec::new();
    for seg in raw.trim().replace('\\', "/").split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." {
            return Err("S3 prefix cannot contain `..`".into());
        }
        segments.push(s.to_owned());
    }
    if segments.is_empty() {
        Ok(default_s3_prefix(app_slug))
    } else {
        Ok(segments.join("/"))
    }
}

struct ResolvedS3Target {
    full_url: String,
    host_header: String,
    canonical_uri: String,
    canonical_query: String,
}

fn resolve_s3_target(
    cfg: &S3Config,
    object_key: Option<&str>,
    query_params: &[(&str, &str)],
) -> Result<ResolvedS3Target, String> {
    let endpoint_raw = cfg.endpoint.trim().trim_end_matches('/');
    if endpoint_raw.is_empty() {
        return Err("S3 endpoint URL is required".into());
    }
    if !(endpoint_raw.starts_with("https://") || endpoint_raw.starts_with("http://")) {
        return Err("S3 endpoint URL must start with http:// or https://".into());
    }
    let bucket = cfg.bucket.trim();
    if bucket.is_empty() {
        return Err("S3 bucket is required".into());
    }
    if bucket.contains('/') || bucket.contains('\\') {
        return Err("S3 bucket name cannot contain path separators".into());
    }

    let parsed =
        Url::parse(endpoint_raw).map_err(|e| format!("Invalid S3 endpoint URL: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "S3 endpoint URL missing host".to_owned())?;
    let scheme = parsed.scheme();
    let port_suffix = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    let base_path = parsed.path().trim_end_matches('/');

    let (host_header, raw_uri_path) = if cfg.path_style {
        let h = format!("{host}{port_suffix}");
        let mut p = format!("{base_path}/{}", aws_encode(bucket, true));
        if let Some(key) = object_key {
            let trimmed = key.trim_start_matches('/');
            if !trimmed.is_empty() {
                p.push('/');
                p.push_str(&aws_encode(trimmed, false));
            }
        }
        (h, p)
    } else {
        let h = format!("{bucket}.{host}{port_suffix}");
        let mut p = base_path.to_owned();
        if let Some(key) = object_key {
            let trimmed = key.trim_start_matches('/');
            if !trimmed.is_empty() {
                p.push('/');
                p.push_str(&aws_encode(trimmed, false));
            }
        }
        if p.is_empty() {
            p.push('/');
        }
        (h, p)
    };

    let canonical_uri = if raw_uri_path.starts_with('/') {
        raw_uri_path
    } else {
        format!("/{raw_uri_path}")
    };

    let mut sorted_query = query_params
        .iter()
        .map(|(k, v)| (aws_encode(k, true), aws_encode(v, true)))
        .collect::<Vec<_>>();
    sorted_query.sort();
    let canonical_query = sorted_query
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let full_url = if canonical_query.is_empty() {
        format!("{scheme}://{host_header}{canonical_uri}")
    } else {
        format!("{scheme}://{host_header}{canonical_uri}?{canonical_query}")
    };

    Ok(ResolvedS3Target {
        full_url,
        host_header,
        canonical_uri,
        canonical_query,
    })
}

fn sign_headers(
    method: &str,
    target: &ResolvedS3Target,
    region: &str,
    access_key: &str,
    secret_key: &str,
    content_type: Option<&str>,
    payload_hash: &str,
    millis: u64,
) -> Vec<(String, String)> {
    let (date_stamp, amz_date) = format_amz_timestamps(millis);
    let mut headers = BTreeMap::new();
    headers.insert("host".to_owned(), target.host_header.clone());
    headers.insert("x-amz-content-sha256".to_owned(), payload_hash.to_owned());
    headers.insert("x-amz-date".to_owned(), amz_date.clone());
    if let Some(ct) = content_type {
        headers.insert("content-type".to_owned(), ct.trim().to_owned());
    }

    let mut canonical_headers = String::new();
    let mut signed_headers_list = Vec::with_capacity(headers.len());
    for (k, v) in &headers {
        let _ = writeln!(canonical_headers, "{k}:{v}");
        signed_headers_list.push(k.as_str());
    }
    let signed_headers = signed_headers_list.join(";");

    let canonical_request = format!(
        "{method}\n{}\n{}\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
        target.canonical_uri, target.canonical_query
    );
    let scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let signing_key = derive_signing_key(secret_key, &date_stamp, region, "s3");
    let signature = hex_lower(&hmac_sha256(&signing_key, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    let mut out = vec![
        ("Authorization".to_owned(), authorization),
        ("x-amz-date".to_owned(), amz_date),
        ("x-amz-content-sha256".to_owned(), payload_hash.to_owned()),
    ];
    if let Some(ct) = content_type {
        out.push(("Content-Type".to_owned(), ct.to_owned()));
    }
    out
}

fn validate_credentials(cfg: &S3Config) -> Result<(String, String, String), String> {
    let access_key = cfg.access_key_id.trim();
    if access_key.is_empty() {
        return Err("S3 Access Key ID is required".into());
    }
    let secret_key = unprotect_secret(&cfg.secret_access_key)?;
    if secret_key.trim().is_empty() {
        return Err("S3 Secret Access Key is required".into());
    }
    let region = if cfg.region.trim().is_empty() {
        "us-east-1".to_owned()
    } else {
        cfg.region.trim().to_owned()
    };
    Ok((access_key.to_owned(), secret_key, region))
}

fn extract_s3_error_code(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let start = text.find("<Code>")? + 6;
    let end = text[start..].find("</Code>")? + start;
    let code = text[start..end].trim();
    if code.is_empty() {
        None
    } else {
        Some(code.to_owned())
    }
}

fn map_s3_error(status: u16, action: &str, body: &[u8]) -> String {
    let code = extract_s3_error_code(body);
    match (status, code.as_deref()) {
        (401 | 403, Some(c)) => format!("{action} failed (HTTP {status}, {c}): check S3 credentials/region"),
        (401 | 403, None) => format!("{action} failed (HTTP {status}): authentication error"),
        (404, Some(c)) => format!("{action} failed (HTTP 404, {c}): bucket or object not found"),
        (404, None) => format!("{action} failed (HTTP 404): bucket or object not found"),
        (_, Some(c)) => format!("{action} failed (HTTP {status}, {c})"),
        (_, None) => format!("{action} failed: server returned HTTP {status}"),
    }
}

fn run_s3_request(
    method: &str,
    target: &ResolvedS3Target,
    cfg: &S3Config,
    app_name: &str,
    content_type: Option<&str>,
    body: Option<&[u8]>,
) -> Result<(u16, Option<u64>, Vec<u8>), String> {
    let (access_key, secret_key, region) = validate_credentials(cfg)?;
    let payload_hash = sha256_hex(body.unwrap_or(&[]));
    let headers = sign_headers(
        method,
        target,
        &region,
        &access_key,
        &secret_key,
        content_type,
        &payload_hash,
        now_millis(),
    );

    let ua = format!("{}-S3/1.0", app_name.trim());
    let mut builder = ureq::http::Request::builder()
        .method(method)
        .uri(target.full_url.as_str())
        .header("User-Agent", ua.as_str())
        .header("Host", target.host_header.as_str());
    for (k, v) in &headers {
        builder = builder.header(k.as_str(), v.as_str());
    }

    let timeout = if matches!(method, "PUT" | "GET") {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(30)
    };
    let agent = agent_for(&target.full_url);
    let resp = match body {
        Some(bytes) => {
            let req = builder
                .body(bytes)
                .map_err(|e| format!("Failed building S3 request: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(timeout))
                .max_redirects(3)
                .build();
            agent
                .run(req)
                .map_err(|e| format!("S3 {method} request failed: {e}"))?
        }
        None => {
            let req = builder
                .body(())
                .map_err(|e| format!("Failed building S3 request: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(timeout))
                .max_redirects(3)
                .build();
            agent
                .run(req)
                .map_err(|e| format!("S3 {method} request failed: {e}"))?
        }
    };

    let status = resp.status().as_u16();
    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let mut data = Vec::new();
    resp.into_body()
        .into_reader()
        .take(MAX_BACKUP_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Failed reading S3 response: {e}"))?;
    if data.len() as u64 > MAX_BACKUP_BYTES {
        return Err("S3 remote backup exceeds 64 MB limit".into());
    }
    Ok((status, content_len, data))
}

fn object_key_for(cfg: &S3Config, app_slug: &str) -> Result<(String, String), String> {
    let prefix = normalize_prefix(&cfg.prefix, app_slug)?;
    let archive_name = sync_archive_filename(app_slug);
    let key = format!("{prefix}/{archive_name}");
    Ok((key, archive_name))
}

pub fn test_connection(
    cfg: &S3Config,
    app_slug: &str,
    app_name: &str,
) -> Result<CloudTestReport, String> {
    let (key, _) = object_key_for(cfg, app_slug)?;
    let obj_target = resolve_s3_target(cfg, Some(&key), &[])?;
    let (status, content_len, body) =
        run_s3_request("HEAD", &obj_target, cfg, app_name, None, None)?;

    if (200..300).contains(&status) {
        return Ok(CloudTestReport {
            ok: true,
            provider: CloudSyncProvider::S3.as_u8(),
            remote_exists: true,
            remote_bytes: content_len,
            target_url: obj_target.full_url,
            message: "Connected, remote backup found".into(),
        });
    }

    if status == 404 {
        let list_target = resolve_s3_target(
            cfg,
            None,
            &[("list-type", "2"), ("max-keys", "1"), ("prefix", &key)],
        )?;
        let (list_status, _, list_body) =
            run_s3_request("GET", &list_target, cfg, app_name, None, None)?;
        if (200..300).contains(&list_status) {
            return Ok(CloudTestReport {
                ok: true,
                provider: CloudSyncProvider::S3.as_u8(),
                remote_exists: false,
                remote_bytes: None,
                target_url: obj_target.full_url,
                message: "Connected, no remote backup yet".into(),
            });
        }
        return Err(map_s3_error(list_status, "S3 connect", &list_body));
    }

    Err(map_s3_error(status, "S3 connect", &body))
}

pub fn upload(
    cfg: &S3Config,
    app_slug: &str,
    app_name: &str,
    zip_bytes: &[u8],
) -> Result<String, String> {
    let (key, _) = object_key_for(cfg, app_slug)?;
    let target = resolve_s3_target(cfg, Some(&key), &[])?;
    let (status, _, body) = run_s3_request(
        "PUT",
        &target,
        cfg,
        app_name,
        Some("application/zip"),
        Some(zip_bytes),
    )?;
    if (200..300).contains(&status) {
        Ok(target.full_url)
    } else {
        Err(map_s3_error(status, "S3 upload", &body))
    }
}

pub fn download(
    cfg: &S3Config,
    app_slug: &str,
    app_name: &str,
) -> Result<(Vec<u8>, String), String> {
    let (key, archive_name) = object_key_for(cfg, app_slug)?;
    let target = resolve_s3_target(cfg, Some(&key), &[])?;
    let (status, _, data) = run_s3_request("GET", &target, cfg, app_name, None, None)?;
    if (200..300).contains(&status) {
        Ok((data, target.full_url))
    } else if status == 404 {
        Err(format!("Remote backup not found ({archive_name})"))
    } else {
        Err(map_s3_error(status, "S3 download", &data))
    }
}

pub fn delete_remote(cfg: &S3Config, app_slug: &str, app_name: &str) -> Result<(), String> {
    let (key, _) = object_key_for(cfg, app_slug)?;
    let target = resolve_s3_target(cfg, Some(&key), &[])?;
    let (status, _, body) = run_s3_request("DELETE", &target, cfg, app_name, None, None)?;
    if (200..300).contains(&status) || matches!(status, 204 | 404) {
        Ok(())
    } else {
        Err(map_s3_error(status, "S3 delete", &body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn hmac_sha256_matches_rfc4231_case_1() {
        let key = [0x0bu8; 20];
        let digest = hmac_sha256(&key, b"Hi There");
        assert_eq!(
            hex_lower(&digest),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn resolves_path_style_and_virtual_hosted_urls() {
        let mut cfg = S3Config::default_for_app("miobox");
        cfg.endpoint = "https://s3.example.com:9000/".into();
        cfg.bucket = "backups".into();
        cfg.path_style = true;
        let path_target = resolve_s3_target(&cfg, Some("miobox/miobox-sync.zip"), &[]).unwrap();
        assert_eq!(
            path_target.full_url,
            "https://s3.example.com:9000/backups/miobox/miobox-sync.zip"
        );
        assert_eq!(path_target.host_header, "s3.example.com:9000");

        cfg.path_style = false;
        let vhost_target = resolve_s3_target(&cfg, Some("miobox/miobox-sync.zip"), &[]).unwrap();
        assert_eq!(
            vhost_target.full_url,
            "https://backups.s3.example.com:9000/miobox/miobox-sync.zip"
        );
        assert_eq!(vhost_target.host_header, "backups.s3.example.com:9000");
    }

    #[test]
    fn s3_round_trip_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let auth_seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let store_c = Arc::clone(&store);
        let auth_c = Arc::clone(&auth_seen);

        let handle = thread::spawn(move || {
            for _ in 0..5 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                    break;
                }
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let t = line.trim();
                    if t.is_empty() {
                        break;
                    }
                    let lower = t.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        content_len = v.trim().parse().unwrap_or(0);
                    } else if lower.starts_with("authorization:") {
                        let (_, val) = t.split_once(':').unwrap();
                        *auth_c.lock().unwrap() = Some(val.trim().to_owned());
                    }
                }
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    reader.read_exact(&mut body).unwrap();
                }

                let method = req_line.split_whitespace().next().unwrap_or("");
                let (status_line, resp_body): (&str, Vec<u8>) = match method {
                    "HEAD" => {
                        if let Some(existing) = store_c.lock().unwrap().as_ref() {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                existing.len()
                            );
                            stream.write_all(hdr.as_bytes()).unwrap();
                            continue;
                        } else {
                            ("HTTP/1.1 404 Not Found", Vec::new())
                        }
                    }
                    "PUT" => {
                        *store_c.lock().unwrap() = Some(body);
                        ("HTTP/1.1 200 OK", Vec::new())
                    }
                    "GET" if req_line.contains("list-type=2") => (
                        "HTTP/1.1 200 OK",
                        b"<ListBucketResult></ListBucketResult>".to_vec(),
                    ),
                    "GET" => match store_c.lock().unwrap().clone() {
                        Some(b) => ("HTTP/1.1 200 OK", b),
                        None => ("HTTP/1.1 404 Not Found", Vec::new()),
                    },
                    "DELETE" => {
                        *store_c.lock().unwrap() = None;
                        ("HTTP/1.1 204 No Content", Vec::new())
                    }
                    _ => ("HTTP/1.1 405 Method Not Allowed", Vec::new()),
                };

                let hdr = format!(
                    "{status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                stream.write_all(hdr.as_bytes()).unwrap();
                stream.write_all(&resp_body).unwrap();
            }
        });

        let cfg = S3Config {
            endpoint: format!("http://{addr}"),
            region: "us-east-1".into(),
            bucket: "test-bucket".into(),
            prefix: "miobox".into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            path_style: true,
            last_synced_at_ms: 0,
            last_remote_bytes: None,
        };

        let first = test_connection(&cfg, "miobox", "MioBox").unwrap();
        assert!(first.ok);
        assert!(!first.remote_exists);
        assert!(
            auth_seen
                .lock()
                .unwrap()
                .as_deref()
                .unwrap_or("")
                .starts_with("AWS4-HMAC-SHA256 ")
        );

        let payload = b"PK\x03\x04mock-zip-data";
        upload(&cfg, "miobox", "MioBox", payload).unwrap();

        let (downloaded, _) = download(&cfg, "miobox", "MioBox").unwrap();
        assert_eq!(downloaded, payload);

        delete_remote(&cfg, "miobox", "MioBox").unwrap();
        let _ = handle.join();
    }
}
