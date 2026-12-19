//! WebDAV cloud sync transport aligned with `mioclip`.

use std::fmt::Write as _;
use std::io::Read;
use std::time::Duration;

use base64::Engine as _;

use super::archive::{MAX_BACKUP_BYTES, sync_archive_filename};
use super::config::{CloudSyncProvider, WebDavConfig, default_webdav_dir};
use super::{CloudTestReport, agent_for};
use crate::secret::unprotect_secret;

const PROPFIND_ALLPROP_BODY: &[u8] =
    br#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:allprop/></d:propfind>"#;

fn validate_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("WebDAV server URL is required".into());
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("WebDAV server URL must start with http:// or https://".into());
    }
    Ok(trimmed.to_owned())
}

fn normalize_remote_segments(raw_dir: &str, app_name: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for seg in raw_dir.trim().replace('\\', "/").split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." {
            return Err("WebDAV remote directory cannot contain `..`".into());
        }
        out.push(s.to_owned());
    }
    if out.is_empty() {
        out.push(default_webdav_dir(app_name).trim_start_matches('/').to_owned());
    }
    Ok(out)
}

fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.as_bytes() {
        if matches!(
            *byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~'
        ) {
            out.push(*byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn encode_remote_path(segments: &[String]) -> String {
    segments
        .iter()
        .map(|s| percent_encode_segment(s))
        .collect::<Vec<_>>()
        .join("/")
}

fn basic_auth_header(cfg: &WebDavConfig) -> Result<Option<String>, String> {
    let password = unprotect_secret(&cfg.password)?;
    if cfg.username.trim().is_empty() && password.is_empty() {
        return Ok(None);
    }
    let creds = format!("{}:{}", cfg.username.trim(), password);
    let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
    Ok(Some(format!("Basic {encoded}")))
}

fn map_http_error(status: u16, action: &str) -> String {
    match status {
        401 | 403 => format!("{action} failed (HTTP {status}): authentication error"),
        404 => format!("{action} failed (HTTP 404): remote path not found"),
        _ => format!("{action} failed: server returned HTTP {status}"),
    }
}

fn run_request(
    method: &str,
    url: &str,
    app_name: &str,
    auth: Option<&str>,
    extra_headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<(u16, Option<u64>, Vec<u8>), String> {
    let ua = format!("{}-WebDAV/1.0", app_name.trim());
    let mut builder = ureq::http::Request::builder()
        .method(method)
        .uri(url)
        .header("User-Agent", ua.as_str());
    if let Some(auth_val) = auth {
        builder = builder.header("Authorization", auth_val);
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let timeout = if matches!(method, "PUT" | "GET") {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(30)
    };

    let agent = agent_for(url);
    let resp = match body {
        Some(bytes) => {
            let req = builder
                .body(bytes)
                .map_err(|e| format!("Failed building WebDAV request: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(timeout))
                .redirect_auth_headers(ureq::config::RedirectAuthHeaders::SameHost)
                .max_redirects(5)
                .build();
            agent
                .run(req)
                .map_err(|e| format!("WebDAV {method} request failed: {e}"))?
        }
        None => {
            let req = builder
                .body(())
                .map_err(|e| format!("Failed building WebDAV request: {e}"))?;
            let req = agent
                .configure_request(req)
                .timeout_global(Some(timeout))
                .redirect_auth_headers(ureq::config::RedirectAuthHeaders::SameHost)
                .max_redirects(5)
                .build();
            agent
                .run(req)
                .map_err(|e| format!("WebDAV {method} request failed: {e}"))?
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
        .map_err(|e| format!("Failed reading WebDAV response: {e}"))?;
    if data.len() as u64 > MAX_BACKUP_BYTES {
        return Err("WebDAV remote backup exceeds 64 MB limit".into());
    }
    Ok((status, content_len, data))
}

fn propfind(
    url: &str,
    app_name: &str,
    auth: Option<&str>,
    depth: &str,
) -> Result<(u16, Option<u64>, Vec<u8>), String> {
    run_request(
        "PROPFIND",
        url,
        app_name,
        auth,
        &[
            ("Depth", depth),
            ("Content-Type", "application/xml; charset=utf-8"),
        ],
        Some(PROPFIND_ALLPROP_BODY),
    )
}

fn resolve_target(
    cfg: &WebDavConfig,
    app_slug: &str,
    app_name: &str,
) -> Result<(String, Vec<String>, String, String), String> {
    let base = validate_server_url(&cfg.server_url)?;
    let segments = normalize_remote_segments(&cfg.remote_dir, app_name)?;
    let archive_name = sync_archive_filename(app_slug);
    let file_url = format!("{base}/{}/{archive_name}", encode_remote_path(&segments));
    Ok((base, segments, archive_name, file_url))
}

fn ensure_remote_dirs(
    base_url: &str,
    segments: &[String],
    archive_name: &str,
    app_name: &str,
    auth: Option<&str>,
) -> Result<String, String> {
    let target_dir = format!("{base_url}/{}", encode_remote_path(segments));
    let (probe, _, _) = propfind(&format!("{target_dir}/"), app_name, auth, "0")?;
    if matches!(probe, 401 | 403) {
        return Err(map_http_error(probe, "WebDAV access"));
    }
    if (200..300).contains(&probe) || probe == 207 {
        return Ok(format!("{target_dir}/{archive_name}"));
    }

    let mut cur = base_url.to_owned();
    for seg in segments {
        cur.push('/');
        cur.push_str(&percent_encode_segment(seg));
        let (status, _, _) = run_request("MKCOL", &cur, app_name, auth, &[], None)?;
        if (200..300).contains(&status) || matches!(status, 301 | 302 | 405) {
            continue;
        }
        if matches!(status, 403 | 409 | 412)
            && let Ok((exists, _, _)) = propfind(&format!("{cur}/"), app_name, auth, "0")
            && ((200..300).contains(&exists) || exists == 207)
        {
            continue;
        }
        return Err(map_http_error(status, "Create WebDAV directory"));
    }
    Ok(format!("{cur}/{archive_name}"))
}

fn parse_content_length_from_xml(xml: &str) -> Option<u64> {
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(open_rel) = lower[cursor..].find('<') {
        let open_start = cursor + open_rel;
        let Some(open_end_rel) = lower[open_start..].find('>') else {
            break;
        };
        let open_end = open_start + open_end_rel;
        let tag = lower[open_start + 1..open_end].trim();
        let tag_name = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_start_matches('/')
            .trim_end_matches('/');
        if !tag.starts_with('/')
            && !tag.ends_with('/')
            && tag_name.rsplit(':').next() == Some("getcontentlength")
        {
            let close_suffix = format!("</{tag_name}>");
            if let Some(close_rel) = lower[open_end + 1..].find(&close_suffix) {
                let inner = xml[open_end + 1..open_end + 1 + close_rel].trim();
                if let Ok(len) = inner.parse::<u64>() {
                    return Some(len);
                }
            }
        }
        cursor = open_end + 1;
    }
    None
}

pub fn test_connection(
    cfg: &WebDavConfig,
    app_slug: &str,
    app_name: &str,
) -> Result<CloudTestReport, String> {
    let (base, segments, _, file_url) = resolve_target(cfg, app_slug, app_name)?;
    let auth = basic_auth_header(cfg)?;
    let dir_url = format!("{base}/{}/", encode_remote_path(&segments));

    let (dir_status, _, _) = propfind(&dir_url, app_name, auth.as_deref(), "0")?;
    if matches!(dir_status, 401 | 403) {
        return Err(map_http_error(dir_status, "WebDAV connect"));
    }
    if dir_status == 404 || dir_status == 409 {
        let (root_status, _, _) = propfind(&format!("{base}/"), app_name, auth.as_deref(), "0")?;
        if matches!(root_status, 401 | 403) {
            return Err(map_http_error(root_status, "WebDAV connect"));
        }
        if !((200..300).contains(&root_status) || root_status == 207) {
            return Err(map_http_error(root_status, "WebDAV connect"));
        }
        return Ok(CloudTestReport {
            ok: true,
            provider: CloudSyncProvider::WebDav.as_u8(),
            remote_exists: false,
            remote_bytes: None,
            target_url: file_url,
            message: "Connected (remote folder will be created on first upload)".into(),
        });
    }
    if !((200..300).contains(&dir_status) || dir_status == 207) {
        return Err(map_http_error(dir_status, "WebDAV connect"));
    }

    let (file_status, header_len, file_body) =
        propfind(&file_url, app_name, auth.as_deref(), "0")?;
    let (remote_exists, remote_bytes) = if (200..300).contains(&file_status) || file_status == 207 {
        let len =
            parse_content_length_from_xml(&String::from_utf8_lossy(&file_body)).or(header_len);
        (true, len)
    } else {
        (false, None)
    };

    Ok(CloudTestReport {
        ok: true,
        provider: CloudSyncProvider::WebDav.as_u8(),
        remote_exists,
        remote_bytes,
        target_url: file_url,
        message: if remote_exists {
            "Connected, remote backup found".into()
        } else {
            "Connected, no remote backup yet".into()
        },
    })
}

pub fn upload(
    cfg: &WebDavConfig,
    app_slug: &str,
    app_name: &str,
    zip_bytes: &[u8],
) -> Result<String, String> {
    let (base, segments, archive_name, _) = resolve_target(cfg, app_slug, app_name)?;
    let auth = basic_auth_header(cfg)?;
    let file_url = ensure_remote_dirs(&base, &segments, &archive_name, app_name, auth.as_deref())?;
    let (status, _, _) = run_request(
        "PUT",
        &file_url,
        app_name,
        auth.as_deref(),
        &[("Content-Type", "application/zip")],
        Some(zip_bytes),
    )?;
    if (200..300).contains(&status) {
        Ok(file_url)
    } else {
        Err(map_http_error(status, "WebDAV upload"))
    }
}

pub fn download(
    cfg: &WebDavConfig,
    app_slug: &str,
    app_name: &str,
) -> Result<(Vec<u8>, String), String> {
    let (_, _, archive_name, file_url) = resolve_target(cfg, app_slug, app_name)?;
    let auth = basic_auth_header(cfg)?;
    let (status, _, data) = run_request("GET", &file_url, app_name, auth.as_deref(), &[], None)?;
    if (200..300).contains(&status) {
        Ok((data, file_url))
    } else if status == 404 {
        Err(format!("Remote backup not found ({archive_name})"))
    } else {
        Err(map_http_error(status, "WebDAV download"))
    }
}

pub fn delete_remote(cfg: &WebDavConfig, app_slug: &str, app_name: &str) -> Result<(), String> {
    let (_, _, _, file_url) = resolve_target(cfg, app_slug, app_name)?;
    let auth = basic_auth_header(cfg)?;
    let (status, _, _) = run_request("DELETE", &file_url, app_name, auth.as_deref(), &[], None)?;
    if (200..300).contains(&status) || matches!(status, 204 | 404) {
        Ok(())
    } else {
        Err(map_http_error(status, "WebDAV delete"))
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
    fn validates_and_encodes_remote_paths() {
        assert!(validate_server_url("ftp://example.com").is_err());
        assert!(normalize_remote_segments("../bad", "MioBox").is_err());
        assert_eq!(normalize_remote_segments(" / ", "MioBox").unwrap(), vec!["MioBox"]);
        assert_eq!(
            encode_remote_path(&["我的备份".into(), "MioBox".into()]),
            "%E6%88%91%E7%9A%84%E5%A4%87%E4%BB%BD/MioBox"
        );
    }

    #[test]
    fn webdav_round_trip_against_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let auth_seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let store_c = Arc::clone(&store);
        let auth_c = Arc::clone(&auth_seen);

        let handle = thread::spawn(move || {
            for _ in 0..8 {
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
                    }
                    if lower.starts_with("authorization:") {
                        let val = t.split_once(':').map(|x| x.1.trim().to_owned());
                        *auth_c.lock().unwrap() = val;
                    }
                }
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    let _ = reader.read_exact(&mut body);
                }

                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");

                match method {
                    "PROPFIND" if path.ends_with('/') => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 207 Multi-Status\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    "PROPFIND" => {
                        let maybe = store_c.lock().unwrap().clone();
                        if let Some(b) = maybe {
                            let xml = format!(
                                "<d:multistatus><d:response><d:propstat><d:prop><d:getcontentlength>{}</d:getcontentlength></d:prop></d:propstat></d:response></d:multistatus>",
                                b.len()
                            );
                            let resp = format!(
                                "HTTP/1.1 207 Multi-Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}",
                                xml.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                    "PUT" => {
                        *store_c.lock().unwrap() = Some(body);
                        let _ = stream.write_all(
                            b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    "GET" => {
                        if let Some(b) = store_c.lock().unwrap().clone() {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                b.len()
                            );
                            let _ = stream.write_all(hdr.as_bytes());
                            let _ = stream.write_all(&b);
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                    "DELETE" => {
                        *store_c.lock().unwrap() = None;
                        let _ = stream.write_all(
                            b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    _ => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                }
            }
        });

        let cfg = WebDavConfig {
            server_url: format!("http://{addr}"),
            remote_dir: "/MioBox".into(),
            username: "alice".into(),
            password: "secret".into(),
            ..Default::default()
        };

        upload(&cfg, "miobox", "MioBox", b"hello-zip").unwrap();
        let report = test_connection(&cfg, "miobox", "MioBox").unwrap();
        assert!(report.ok && report.remote_exists && report.provider == 0);
        assert_eq!(report.remote_bytes, Some(9));
        let (downloaded, _) = download(&cfg, "miobox", "MioBox").unwrap();
        assert_eq!(downloaded, b"hello-zip");
        delete_remote(&cfg, "miobox", "MioBox").unwrap();
        let report2 = test_connection(&cfg, "miobox", "MioBox").unwrap();
        assert!(!report2.remote_exists);
        assert!(auth_seen.lock().unwrap().as_deref().unwrap().starts_with("Basic "));
        let _ = handle.join();
    }
}
