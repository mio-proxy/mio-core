use base64::Engine;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const BUILTIN_MIRROR_FALLBACKS: [&str; 2] = [
    "https://gh-proxy.com/",
    "https://gh-proxy.org/",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum DownloadMirrorMode {
    #[default]
    MirrorFirst = 0,
    GithubDirect = 1,
}

impl DownloadMirrorMode {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::GithubDirect,
            _ => Self::MirrorFirst,
        }
    }
}

pub fn rewrite_github_raw_to_jsdelivr(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://raw.githubusercontent.com/")?;
    let mut parts = rest.splitn(4, '/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    let branch = parts.next()?.trim();
    let path = parts.next()?.trim();
    if owner.is_empty() || repo.is_empty() || branch.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!(
        "https://fastly.jsdelivr.net/gh/{owner}/{repo}@{branch}/{path}"
    ))
}
const PARALLEL_MIN_BYTES: u64 = 4 * 1024 * 1024;
const PARALLEL_CHUNK_COUNT: u64 = 6;
const MIN_CHUNK_BYTES: u64 = 1024 * 1024;
pub const KERNEL_CANCELLED_ERR: &str = "KERNEL_DOWNLOAD_CANCELLED";

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelDownloadProgress {
    pub active: bool,
    pub phase: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub version: String,
    pub source: String,
    pub attempt: u32,
    pub total_attempts: u32,
    pub cancelled: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelLatestCheckResult {
    pub kernel_type: String,
    pub current_version: String,
    pub latest_version: String,
    pub asset_name: String,
    pub has_update: bool,
    pub checked_at_ms: u64,
}

pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn kernel_versions_differ(current: &str, latest: &str) -> bool {
    let norm = |s: &str| {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .to_ascii_lowercase()
    };
    let cur = norm(current);
    let lat = norm(latest);
    if cur.is_empty() {
        return !lat.is_empty();
    }
    cur != lat
}

impl Default for KernelDownloadProgress {
    fn default() -> Self {
        Self {
            active: false,
            phase: "idle".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
            version: String::new(),
            source: String::new(),
            attempt: 0,
            total_attempts: 0,
            cancelled: false,
        }
    }
}

static KERNEL_PROGRESS: OnceLock<Mutex<KernelDownloadProgress>> = OnceLock::new();
static KERNEL_CANCELLED: AtomicBool = AtomicBool::new(false);

fn progress_lock() -> &'static Mutex<KernelDownloadProgress> {
    KERNEL_PROGRESS.get_or_init(|| Mutex::new(KernelDownloadProgress::default()))
}

pub fn begin_kernel_progress(phase: &str) {
    KERNEL_CANCELLED.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = progress_lock().lock() {
        *guard = KernelDownloadProgress {
            active: true,
            phase: phase.to_string(),
            ..KernelDownloadProgress::default()
        };
    }
}

pub fn set_kernel_progress_phase(phase: &str, version: Option<&str>) {
    if let Ok(mut guard) = progress_lock().lock() {
        guard.active = true;
        guard.phase = phase.to_string();
        if let Some(ver) = version {
            guard.version = ver.to_string();
        }
        if phase != "downloading" {
            guard.speed_bps = 0;
        }
    }
}

pub fn finish_kernel_progress() {
    KERNEL_CANCELLED.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = progress_lock().lock() {
        *guard = KernelDownloadProgress::default();
    }
}

pub fn cancel_kernel_download() -> bool {
    let was_active = progress_lock()
        .lock()
        .map(|mut guard| {
            if !guard.active {
                return false;
            }
            guard.cancelled = true;
            guard.phase = "cancelling".to_string();
            guard.speed_bps = 0;
            true
        })
        .unwrap_or(false);
    if was_active {
        KERNEL_CANCELLED.store(true, Ordering::SeqCst);
    }
    was_active
}

pub fn is_kernel_download_cancelled() -> bool {
    KERNEL_CANCELLED.load(Ordering::SeqCst)
}

pub fn get_kernel_download_progress() -> KernelDownloadProgress {
    progress_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub struct KernelProgressGuard;

impl Drop for KernelProgressGuard {
    fn drop(&mut self) {
        finish_kernel_progress();
    }
}

pub fn download_source_label(url: &str) -> String {
    let rest = url
        .split_once("://")
        .map(|(_, after)| after)
        .unwrap_or(url);
    let host = rest.split('/').next().unwrap_or(rest).trim();
    if host.eq_ignore_ascii_case("github.com")
        || host.ends_with(".githubusercontent.com")
        || host.eq_ignore_ascii_case("githubusercontent.com")
    {
        "GitHub".to_string()
    } else if host.is_empty() {
        "Mirror".to_string()
    } else {
        host.to_string()
    }
}

pub fn http_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build();
    config.into()
}

fn download_http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(180)))
        .build();
    config.into()
}

pub fn strip_known_mirror_prefix(url: &str) -> &str {
    let trimmed = url.trim();
    for prefix in BUILTIN_MIRROR_FALLBACKS {
        if trimmed.len() >= prefix.len()
            && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            return trimmed[prefix.len()..].trim_start_matches('/');
        }
    }
    trimmed
}

pub fn is_mirror_url(url: &str) -> bool {
    let trimmed = url.trim();
    for prefix in BUILTIN_MIRROR_FALLBACKS {
        if trimmed.len() >= prefix.len()
            && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            return true;
        }
    }
    let rest = trimmed
        .split_once("://")
        .map(|(_, after)| after)
        .unwrap_or(trimmed);
    let host = rest.split('/').next().unwrap_or(rest).trim();
    !(host.eq_ignore_ascii_case("github.com")
        || host.eq_ignore_ascii_case("githubusercontent.com")
        || host.to_ascii_lowercase().ends_with(".githubusercontent.com"))
}

pub fn build_mirror_candidate_urls(raw_url: &str, mode: DownloadMirrorMode) -> Vec<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let stripped = strip_known_mirror_prefix(trimmed);
    let canonical = if stripped.starts_with("http://") || stripped.starts_with("https://") {
        stripped.to_string()
    } else if !std::ptr::eq(stripped, trimmed) {
        format!("https://{stripped}")
    } else {
        trimmed.to_string()
    };

    if !(canonical.starts_with("https://github.com/")
        || canonical.starts_with("https://objects.githubusercontent.com/")
        || canonical.starts_with("https://raw.githubusercontent.com/"))
    {
        return vec![trimmed.to_string()];
    }

    let mut out = Vec::with_capacity(BUILTIN_MIRROR_FALLBACKS.len() + 1);
    let mut push_unique = |cand: String| {
        if !cand.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&cand))
        {
            out.push(cand);
        }
    };

    match mode {
        DownloadMirrorMode::MirrorFirst => {
            for fallback in BUILTIN_MIRROR_FALLBACKS {
                push_unique(apply_mirror_url(&canonical, fallback));
            }
            push_unique(canonical);
        }
        DownloadMirrorMode::GithubDirect => {
            push_unique(canonical.clone());
            for fallback in BUILTIN_MIRROR_FALLBACKS {
                push_unique(apply_mirror_url(&canonical, fallback));
            }
        }
    }
    out
}

fn is_html_content_type<B>(resp: &ureq::http::Response<B>) -> bool {
    resp.headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false)
}

fn lookup_http_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .build();
    config.into()
}

pub fn apply_mirror_url(raw_url: &str, mirror_base: &str) -> String {
    let trimmed = mirror_base.trim();
    if trimmed.is_empty() {
        return raw_url.to_string();
    }
    if !(raw_url.starts_with("https://github.com/")
        || raw_url.starts_with("https://objects.githubusercontent.com/")
        || raw_url.starts_with("https://raw.githubusercontent.com/"))
    {
        return raw_url.to_string();
    }
    if trimmed.ends_with('/') || trimmed.ends_with('=') {
        format!("{trimmed}{raw_url}")
    } else {
        format!("{trimmed}/{raw_url}")
    }
}

pub fn ensure_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)
            .map_err(|e| format!("stat failed: {e}"))?
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).map_err(|e| format!("chmod failed: {e}"))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtomReleaseEntry {
    pub tag: String,
    pub title: String,
    pub is_prerelease: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetProbeOutcome {
    Available,
    NotFound,
    Unreachable,
}

pub fn is_likely_prerelease_tag(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    for token in lower.split(|c: char| matches!(c, '.' | '-' | '_' | '/') || c.is_whitespace()) {
        if matches!(token, "alpha" | "beta" | "preview" | "pre" | "rc") {
            return true;
        }
        for prefix in ["alpha", "beta", "preview", "pre", "rc"] {
            if let Some(rest) = token.strip_prefix(prefix)
                && !rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

fn percent_decode_tag(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_tag_text(block: &str, tag_name: &str) -> String {
    let open = format!("<{tag_name}");
    let close = format!("</{tag_name}>");
    let Some(open_pos) = block.find(&open) else {
        return String::new();
    };
    let after_open = &block[open_pos + open.len()..];
    let Some(gt_pos) = after_open.find('>') else {
        return String::new();
    };
    let content_start = &after_open[gt_pos + 1..];
    let Some(close_pos) = content_start.find(&close) else {
        return String::new();
    };
    decode_xml_entities(content_start[..close_pos].trim())
}

fn extract_release_tag_from_entry(entry_xml: &str) -> Option<String> {
    let marker = "releases/tag/";
    let mut search_from = 0usize;
    while let Some(pos) = entry_xml[search_from..].find(marker) {
        let start = search_from + pos + marker.len();
        let tail = &entry_xml[start..];
        let end_rel = tail
            .find(|c: char| matches!(c, '"' | '\'' | '<' | '&' | '#' | '?' | '/') || c.is_whitespace())
            .unwrap_or(tail.len());
        let raw_tag = tail[..end_rel].trim();
        if !raw_tag.is_empty() {
            return Some(percent_decode_tag(raw_tag));
        }
        search_from = start;
    }
    None
}

pub fn parse_github_releases_atom(xml: &str) -> Vec<AtomReleaseEntry> {
    if !xml.to_ascii_lowercase().contains("<feed") {
        return Vec::new();
    }
    let mut entries = Vec::new();
    let mut seen_tags = HashSet::new();
    let mut cursor = 0usize;

    while let Some(start_rel) = xml[cursor..].find("<entry") {
        let entry_start = cursor + start_rel;
        let Some(end_rel) = xml[entry_start..].find("</entry>") else {
            break;
        };
        let entry_end = entry_start + end_rel + "</entry>".len();
        let entry_xml = &xml[entry_start..entry_end];
        cursor = entry_end;

        let Some(tag) = extract_release_tag_from_entry(entry_xml) else {
            continue;
        };
        if !seen_tags.insert(tag.to_ascii_lowercase()) {
            continue;
        }
        let raw_title = extract_tag_text(entry_xml, "title");
        let title = if raw_title.is_empty() {
            tag.clone()
        } else {
            raw_title
        };
        let is_prerelease = is_likely_prerelease_tag(&tag) || is_likely_prerelease_tag(&title);
        entries.push(AtomReleaseEntry {
            tag,
            title,
            is_prerelease,
        });
    }

    entries
}

pub fn fetch_github_releases_atom_page(
    owner_repo: &str,
    after_tag: Option<&str>,
    user_agent: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<Vec<AtomReleaseEntry>, String> {
    let base = format!("https://github.com/{owner_repo}/releases.atom");
    let page_url = match after_tag {
        Some(tag) if !tag.trim().is_empty() => format!("{base}?after={}", tag.trim()),
        _ => base,
    };

    let agent = lookup_http_agent(10);
    let mut last_err = String::new();
    for candidate in build_mirror_candidate_urls(&page_url, mirror_mode) {
        if is_kernel_download_cancelled() {
            return Err(KERNEL_CANCELLED_ERR.to_string());
        }
        match agent
            .get(&candidate)
            .header("User-Agent", user_agent)
            .header("Accept", "application/atom+xml, application/xml")
            .call()
        {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if !(200..300).contains(&status) || is_html_content_type(&resp) {
                    last_err = format!("HTTP {status} from {}", download_source_label(&candidate));
                    continue;
                }
                if let Ok(xml) = resp.body_mut().read_to_string() {
                    let parsed = parse_github_releases_atom(&xml);
                    if xml.to_ascii_lowercase().contains("<feed") {
                        return Ok(parsed);
                    }
                }
                last_err = format!("Invalid Atom feed from {}", download_source_label(&candidate));
            }
            Err(e) => {
                last_err = format!("{e}");
            }
        }
    }

    Err(if last_err.is_empty() {
        format!("Failed fetching releases feed for {owner_repo}")
    } else {
        format!("Failed fetching releases feed for {owner_repo}: {last_err}")
    })
}

pub fn fetch_github_text_with_mirror(
    raw_url: &str,
    user_agent: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<String, String> {
    let agent = lookup_http_agent(10);
    let mut last_err = String::new();
    for candidate in build_mirror_candidate_urls(raw_url, mirror_mode) {
        if is_kernel_download_cancelled() {
            return Err(KERNEL_CANCELLED_ERR.to_string());
        }
        match agent.get(&candidate).header("User-Agent", user_agent).call() {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if !(200..300).contains(&status) || is_html_content_type(&resp) {
                    last_err = format!("HTTP {status}");
                    continue;
                }
                if let Ok(text) = resp.body_mut().read_to_string() {
                    let trimmed = text.trim().to_string();
                    if !trimmed.is_empty() {
                        return Ok(trimmed);
                    }
                }
            }
            Err(e) => last_err = format!("{e}"),
        }
    }
    Err(if last_err.is_empty() {
        format!("Failed fetching {raw_url}")
    } else {
        last_err
    })
}

pub fn probe_github_asset_url(
    asset_url: &str,
    user_agent: &str,
    mirror_mode: DownloadMirrorMode,
) -> AssetProbeOutcome {
    let agent = lookup_http_agent(8);
    let mut saw_not_found = false;

    for candidate in build_mirror_candidate_urls(asset_url, mirror_mode) {
        if is_kernel_download_cancelled() {
            return AssetProbeOutcome::Unreachable;
        }
        let head_res = agent.head(&candidate).header("User-Agent", user_agent).call();
        let resp_opt = match head_res {
            Ok(resp) if matches!(resp.status().as_u16(), 403 | 405 | 501) => agent
                .get(&candidate)
                .header("User-Agent", user_agent)
                .header("Range", "bytes=0-0")
                .call()
                .ok(),
            Ok(resp) => Some(resp),
            Err(_) => None,
        };

        let Some(resp) = resp_opt else {
            continue;
        };
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            if is_html_content_type(&resp) {
                continue;
            }
            return AssetProbeOutcome::Available;
        }
        if status == 404 {
            saw_not_found = true;
            if !is_mirror_url(&candidate) || resp.headers().contains_key("x-github-request-id") {
                return AssetProbeOutcome::NotFound;
            }
        }
    }

    if saw_not_found {
        AssetProbeOutcome::NotFound
    } else {
        AssetProbeOutcome::Unreachable
    }
}

pub fn resolve_latest_github_release_asset<F>(
    owner_repo: &str,
    want_prerelease: bool,
    user_agent: &str,
    mirror_mode: DownloadMirrorMode,
    max_pages: usize,
    mut build_candidates: F,
) -> Result<(String, String, String), String>
where
    F: FnMut(&str) -> Vec<String>,
{
    let pages = max_pages.max(1);
    let mut seen_tags = HashSet::new();
    let mut after_tag: Option<String> = None;
    let mut last_feed_err: Option<String> = None;
    let mut saw_unreachable = false;

    for _page in 0..pages {
        if is_kernel_download_cancelled() {
            return Err(KERNEL_CANCELLED_ERR.to_string());
        }

        let entries = match fetch_github_releases_atom_page(
            owner_repo,
            after_tag.as_deref(),
            user_agent,
            mirror_mode,
        ) {
            Ok(list) => list,
            Err(err) => {
                if err.contains(KERNEL_CANCELLED_ERR) {
                    return Err(err);
                }
                last_feed_err = Some(err);
                break;
            }
        };

        let mut added_any = false;
        for entry in entries {
            if !seen_tags.insert(entry.tag.to_ascii_lowercase()) {
                continue;
            }
            added_any = true;
            after_tag = Some(entry.tag.clone());

            if entry.is_prerelease != want_prerelease {
                continue;
            }

            let candidates = build_candidates(&entry.tag);
            for asset_name in candidates {
                if is_kernel_download_cancelled() {
                    return Err(KERNEL_CANCELLED_ERR.to_string());
                }
                let asset_url = format!(
                    "https://github.com/{owner_repo}/releases/download/{}/{asset_name}",
                    entry.tag
                );
                match probe_github_asset_url(&asset_url, user_agent, mirror_mode) {
                    AssetProbeOutcome::Available => {
                        return Ok((entry.tag, asset_url, asset_name));
                    }
                    AssetProbeOutcome::NotFound => {}
                    AssetProbeOutcome::Unreachable => {
                        saw_unreachable = true;
                    }
                }
            }
        }

        if !added_any || after_tag.is_none() {
            break;
        }
    }

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }
    if let Some(err) = last_feed_err {
        return Err(err);
    }
    if saw_unreachable {
        return Err(format!(
            "Kernel release assets for {owner_repo} are unreachable across GitHub and mirrors"
        ));
    }
    Err(format!(
        "No downloadable release asset found for {owner_repo} ({})",
        if want_prerelease { "prerelease" } else { "stable" }
    ))
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_part) = header_val.trim().rsplit_once('/')?;
    let total = total_part.trim().parse::<u64>().ok()?;
    (total > 0).then_some(total)
}

fn compute_byte_ranges(total_bytes: u64, chunk_count: u64) -> Vec<(u64, u64)> {
    let n = chunk_count.max(1).min(total_bytes.max(1));
    let base = total_bytes / n;
    let rem = total_bytes % n;
    let mut out = Vec::with_capacity(n as usize);
    let mut offset = 0u64;
    for i in 0..n {
        let len = base + u64::from(i < rem);
        if len > 0 {
            out.push((offset, offset + len - 1));
            offset += len;
        }
    }
    out
}

fn probe_range_support(agent: &ureq::Agent, url: &str, user_agent: &str) -> Option<u64> {
    let resp = agent
        .get(url)
        .header("User-Agent", user_agent)
        .header("Range", "bytes=0-0")
        .call()
        .ok()?;
    if resp.status().as_u16() != 206 || is_html_content_type(&resp) {
        return None;
    }
    let cr = resp
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())?;
    let total = parse_content_range_total(cr)?;
    (total >= PARALLEL_MIN_BYTES).then_some(total)
}

fn fetch_single_range_chunk(
    agent: &ureq::Agent,
    url: &str,
    user_agent: &str,
    start: u64,
    end: u64,
    aggregate_bytes: &AtomicU64,
    abort_flag: &AtomicBool,
    speed_window: &Mutex<(Instant, u64, Instant)>,
) -> Result<Vec<u8>, String> {
    let expected_len = (end - start + 1) as usize;
    let range_hdr = format!("bytes={start}-{end}");
    let mut resp = agent
        .get(url)
        .header("User-Agent", user_agent)
        .header("Range", &range_hdr)
        .call()
        .map_err(|e| format!("Range request failed: {e}"))?;
    if resp.status().as_u16() != 206 || is_html_content_type(&resp) {
        return Err("Server did not honor 206 Partial Content".to_string());
    }

    let mut out = Vec::with_capacity(expected_len);
    let mut buf = [0u8; 64 * 1024];
    let mut reader = resp.body_mut().as_reader();
    loop {
        if is_kernel_download_cancelled() {
            return Err(KERNEL_CANCELLED_ERR.to_string());
        }
        if abort_flag.load(Ordering::Relaxed) {
            return Err("Aborted due to sibling chunk error".to_string());
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                let total_dl = aggregate_bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                if let Ok(mut win) = speed_window.try_lock() {
                    win.1 = win.1.saturating_add(n as u64);
                    if win.2.elapsed() >= Duration::from_millis(80) || win.1 >= 256 * 1024 {
                        let elapsed = win.0.elapsed().as_secs_f64();
                        let speed_bps = if elapsed > 0.05 {
                            (win.1 as f64 / elapsed) as u64
                        } else {
                            0
                        };
                        if let Ok(mut guard) = progress_lock().lock() {
                            guard.downloaded_bytes = total_dl;
                            if speed_bps > 0 {
                                guard.speed_bps = speed_bps;
                            }
                        }
                        win.2 = Instant::now();
                        if elapsed >= 1.5 {
                            win.0 = Instant::now();
                            win.1 = 0;
                        }
                    }
                }
            }
            Err(e) => return Err(format!("Range chunk read failed: {e}")),
        }
    }
    if out.len() != expected_len {
        return Err(format!(
            "Range chunk size mismatch: got {} expected {}",
            out.len(),
            expected_len
        ));
    }
    Ok(out)
}

fn download_parallel_chunks(
    agent: &ureq::Agent,
    url: &str,
    user_agent: &str,
    total_bytes: u64,
) -> Result<Vec<u8>, String> {
    if let Ok(mut guard) = progress_lock().lock() {
        guard.total_bytes = Some(total_bytes);
        guard.downloaded_bytes = 0;
    }

    let chunk_count = (total_bytes / MIN_CHUNK_BYTES).clamp(2, PARALLEL_CHUNK_COUNT);
    let ranges = compute_byte_ranges(total_bytes, chunk_count);
    let aggregate_bytes = AtomicU64::new(0);
    let abort_flag = AtomicBool::new(false);
    let speed_window = Mutex::new((Instant::now(), 0u64, Instant::now()));

    let agg_ref = &aggregate_bytes;
    let abort_ref = &abort_flag;
    let win_ref = &speed_window;

    let parts: Vec<Result<Vec<u8>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = ranges
            .into_iter()
            .map(|(start, end)| {
                scope.spawn(move || {
                    let mut last_err = String::new();
                    for _attempt in 0..2 {
                        if is_kernel_download_cancelled() {
                            return Err(KERNEL_CANCELLED_ERR.to_string());
                        }
                        if abort_ref.load(Ordering::Relaxed) {
                            return Err(last_err);
                        }
                        match fetch_single_range_chunk(
                            agent,
                            url,
                            user_agent,
                            start,
                            end,
                            agg_ref,
                            abort_ref,
                            win_ref,
                        ) {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => {
                                if e == KERNEL_CANCELLED_ERR {
                                    abort_ref.store(true, Ordering::Relaxed);
                                    return Err(e);
                                }
                                last_err = e;
                            }
                        }
                    }
                    abort_ref.store(true, Ordering::Relaxed);
                    Err(last_err)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("Chunk worker panicked".to_string()))
            })
            .collect()
    });

    let mut assembled = Vec::with_capacity(usize::try_from(total_bytes).unwrap_or(0));
    for part in parts {
        assembled.extend_from_slice(&part?);
    }
    if assembled.len() as u64 != total_bytes {
        return Err(format!(
            "Assembled download size mismatch: {} != {}",
            assembled.len(),
            total_bytes
        ));
    }
    if let Ok(mut guard) = progress_lock().lock() {
        guard.downloaded_bytes = total_bytes;
    }
    Ok(assembled)
}

pub fn download_with_mirror(
    asset_url: &str,
    user_agent: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<Vec<u8>, String> {
    let agent = download_http_agent();
    let candidates = build_mirror_candidate_urls(asset_url, mirror_mode);

    let total_attempts = u32::try_from(candidates.len()).unwrap_or(1);
    let mut last_err = String::new();

    for (idx, url) in candidates.into_iter().enumerate() {
        if is_kernel_download_cancelled() {
            return Err(KERNEL_CANCELLED_ERR.to_string());
        }

        let attempt = u32::try_from(idx + 1).unwrap_or(1);
        let source_label = download_source_label(&url);
        if let Ok(mut guard) = progress_lock().lock() {
            guard.active = true;
            guard.phase = "downloading".to_string();
            guard.downloaded_bytes = 0;
            guard.total_bytes = None;
            guard.speed_bps = 0;
            guard.source = source_label;
            guard.attempt = attempt;
            guard.total_attempts = total_attempts;
        }

        if let Some(total_bytes) = probe_range_support(&agent, &url, user_agent) {
            match download_parallel_chunks(&agent, &url, user_agent, total_bytes) {
                Ok(buf) => return Ok(buf),
                Err(err) if err == KERNEL_CANCELLED_ERR => return Err(err),
                Err(_) => {
                    if let Ok(mut guard) = progress_lock().lock() {
                        guard.downloaded_bytes = 0;
                    }
                }
            }
        }

        match agent.get(&url).header("User-Agent", user_agent).call() {
            Ok(mut resp) => {
                if is_html_content_type(&resp) {
                    last_err = "Unexpected HTML response from download source".to_string();
                    continue;
                }
                let total_bytes = resp
                    .headers()
                    .get("content-length")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0);

                if let Ok(mut guard) = progress_lock().lock() {
                    guard.total_bytes = total_bytes;
                }

                let cap = total_bytes
                    .and_then(|n| usize::try_from(n).ok())
                    .map(|n| n.min(256 * 1024 * 1024))
                    .unwrap_or(16 * 1024 * 1024);
                let mut buf = Vec::with_capacity(cap);
                let mut chunk = vec![0u8; 64 * 1024];
                let mut reader = resp.body_mut().as_reader();

                let mut downloaded: u64 = 0;
                let mut window_start = Instant::now();
                let mut window_bytes: u64 = 0;
                let mut last_publish = Instant::now();
                let mut stream_err: Option<String> = None;

                loop {
                    if is_kernel_download_cancelled() {
                        return Err(KERNEL_CANCELLED_ERR.to_string());
                    }

                    match reader.read(&mut chunk) {
                        Ok(0) => {
                            let elapsed = window_start.elapsed().as_secs_f64();
                            let speed_bps = if elapsed > 0.05 {
                                (window_bytes as f64 / elapsed) as u64
                            } else {
                                0
                            };
                            if let Ok(mut guard) = progress_lock().lock() {
                                guard.downloaded_bytes = downloaded;
                                if speed_bps > 0 {
                                    guard.speed_bps = speed_bps;
                                }
                            }
                            break;
                        }
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            downloaded = downloaded.saturating_add(n as u64);
                            window_bytes = window_bytes.saturating_add(n as u64);

                            if last_publish.elapsed() >= Duration::from_millis(80)
                                || window_bytes >= 256 * 1024
                            {
                                let elapsed = window_start.elapsed().as_secs_f64();
                                let speed_bps = if elapsed > 0.05 {
                                    (window_bytes as f64 / elapsed) as u64
                                } else {
                                    0
                                };
                                if let Ok(mut guard) = progress_lock().lock() {
                                    guard.downloaded_bytes = downloaded;
                                    if speed_bps > 0 {
                                        guard.speed_bps = speed_bps;
                                    }
                                }
                                last_publish = Instant::now();
                                if elapsed >= 1.5 {
                                    window_start = Instant::now();
                                    window_bytes = 0;
                                }
                            }
                        }
                        Err(e) => {
                            stream_err = Some(format!("Stream read failed: {e}"));
                            break;
                        }
                    }
                }

                if let Some(err_msg) = stream_err {
                    last_err = err_msg;
                } else if !buf.is_empty() {
                    return Ok(buf);
                } else {
                    last_err = "Empty archive response".to_string();
                }
            }
            Err(e) => {
                last_err = format!("{e}");
            }
        }
    }

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    Err(format!("Download failed: {last_err}"))
}

fn is_matching_binary_name(file_name: &str, target_names: &[&str]) -> bool {
    if target_names
        .iter()
        .any(|cand| file_name.eq_ignore_ascii_case(cand))
    {
        return true;
    }
    if cfg!(target_os = "windows") {
        let lower = file_name.to_ascii_lowercase();
        if let Some(stem) = lower.strip_suffix(".exe") {
            let allows_cli = target_names
                .iter()
                .any(|cand| cand.to_ascii_lowercase().contains("-cli"));
            if stem.ends_with("-cli") && !allows_cli {
                return false;
            }
            return target_names.iter().any(|cand| {
                let cand_stem = cand.to_ascii_lowercase();
                let cand_stem = cand_stem.strip_suffix(".exe").unwrap_or(&cand_stem);
                stem.starts_with(cand_stem)
            });
        }
    }
    false
}

pub fn is_sidecar_runtime_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if cfg!(target_os = "windows") {
        lower == "libcronet.dll"
            || lower == "wintun.dll"
            || (lower.contains("tsnet") && lower.ends_with(".dll"))
    } else if cfg!(target_os = "macos") {
        (lower.starts_with("libcronet") && lower.contains(".dylib"))
            || (lower.contains("tsnet") && lower.contains(".dylib"))
    } else {
        (lower.starts_with("libcronet") && lower.contains(".so"))
            || (lower.contains("tsnet") && lower.contains(".so"))
    }
}

pub fn is_archive_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        || lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".gz")
}

pub struct StagingDirGuard(pub PathBuf);

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn create_staging_dir(bin_dir: &Path) -> Result<StagingDirGuard, String> {
    std::fs::create_dir_all(bin_dir).map_err(|e| format!("Failed creating bin dir: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = bin_dir.join(format!(".staging-{nanos}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed creating staging dir: {e}"))?;
    Ok(StagingDirGuard(dir))
}

fn write_reader_to_file(reader: &mut impl Read, dest_path: &Path, executable: bool) -> Result<(), String> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating target dir: {e}"))?;
    }
    let mut out = std::fs::File::create(dest_path)
        .map_err(|e| format!("Failed creating file '{}': {e}", dest_path.display()))?;
    std::io::copy(reader, &mut out)
        .map_err(|e| format!("Failed writing file '{}': {e}", dest_path.display()))?;
    if executable {
        ensure_executable(dest_path)?;
    }
    Ok(())
}

pub fn extract_to_staging(
    bytes: &[u8],
    hint_name: &str,
    target_names: &[&str],
    canonical_binary_name: &str,
    staging_dir: &Path,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(staging_dir)
        .map_err(|e| format!("Failed creating staging dir: {e}"))?;
    let staged_binary = staging_dir.join(canonical_binary_name);
    let lower = hint_name.to_ascii_lowercase();

    if lower.ends_with(".zip") {
        let cursor = std::io::Cursor::new(bytes);
        let mut archive =
            zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid zip archive: {e}"))?;
        let mut found_binary = false;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("Zip read error: {e}"))?;
            if entry.is_dir() {
                continue;
            }
            let Ok(entry_name) = entry.name() else {
                continue;
            };
            let file_name = Path::new(entry_name.as_ref())
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if file_name.is_empty() {
                continue;
            }
            if !found_binary && is_matching_binary_name(&file_name, target_names) {
                write_reader_to_file(&mut entry, &staged_binary, true)?;
                found_binary = true;
            } else if is_sidecar_runtime_file(&file_name) {
                let sidecar_dest = staging_dir.join(&file_name);
                write_reader_to_file(&mut entry, &sidecar_dest, false)?;
            }
        }
        if !found_binary {
            return Err(format!(
                "{} not found inside zip archive",
                target_names.first().copied().unwrap_or("binary")
            ));
        }
        return Ok(staged_binary);
    }

    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let gz = flate2::read::GzDecoder::new(std::io::Cursor::new(bytes));
        let mut archive = tar::Archive::new(gz);
        let entries = archive
            .entries()
            .map_err(|e| format!("Tar read error: {e}"))?;
        let mut found_binary = false;
        for entry_res in entries {
            let mut entry = entry_res.map_err(|e| format!("Tar entry error: {e}"))?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let file_name = {
                let path = entry.path().map_err(|e| format!("Tar path error: {e}"))?;
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string()
            };
            if file_name.is_empty() {
                continue;
            }
            if !found_binary && is_matching_binary_name(&file_name, target_names) {
                write_reader_to_file(&mut entry, &staged_binary, true)?;
                found_binary = true;
            } else if is_sidecar_runtime_file(&file_name) {
                let sidecar_dest = staging_dir.join(&file_name);
                write_reader_to_file(&mut entry, &sidecar_dest, false)?;
            }
        }
        if !found_binary {
            return Err(format!(
                "{} not found inside tar.gz archive",
                target_names.first().copied().unwrap_or("binary")
            ));
        }
        return Ok(staged_binary);
    }

    if lower.ends_with(".gz") {
        let mut gz = flate2::read::GzDecoder::new(std::io::Cursor::new(bytes));
        write_reader_to_file(&mut gz, &staged_binary, true)?;
        return Ok(staged_binary);
    }

    let mut reader = std::io::Cursor::new(bytes);
    write_reader_to_file(&mut reader, &staged_binary, true)?;
    Ok(staged_binary)
}

pub fn copy_adjacent_sidecars(source_file: &Path, staging_dir: &Path) {
    let Some(parent) = source_file.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str())
            && is_sidecar_runtime_file(name)
        {
            let _ = std::fs::copy(&path, staging_dir.join(name));
        }
    }
}

fn is_managed_runtime_file(file_name: &str, canonical_binary_name: &str) -> bool {
    file_name.eq_ignore_ascii_case(canonical_binary_name) || is_sidecar_runtime_file(file_name)
}

pub fn swap_staged_kernel(
    staging_dir: &Path,
    bin_dir: &Path,
    canonical_binary_name: &str,
) -> Result<PathBuf, String> {
    swap_staged_kernel_with_mover(staging_dir, bin_dir, canonical_binary_name, |src, dst| {
        if dst.exists() {
            let _ = std::fs::remove_file(dst);
        }
        std::fs::rename(src, dst).map_err(|e| format!("Failed moving '{}': {e}", src.display()))
    })
}

pub fn swap_staged_kernel_with_mover<F>(
    staging_dir: &Path,
    bin_dir: &Path,
    canonical_binary_name: &str,
    mut move_file: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&Path, &Path) -> Result<(), String>,
{
    std::fs::create_dir_all(bin_dir).map_err(|e| format!("Failed creating bin dir: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let rollback_dir = bin_dir.join(format!(".rollback-{nanos}-{}", std::process::id()));
    std::fs::create_dir_all(&rollback_dir)
        .map_err(|e| format!("Failed creating rollback dir: {e}"))?;

    let mut moved_to_rollback: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut installed_paths: Vec<PathBuf> = Vec::new();

    let swap_res: Result<PathBuf, String> = (|| {
        if let Ok(existing_entries) = std::fs::read_dir(bin_dir) {
            for entry in existing_entries.flatten() {
                let existing_path = entry.path();
                if !existing_path.is_file() {
                    continue;
                }
                let Some(file_name) = existing_path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !is_managed_runtime_file(file_name, canonical_binary_name) {
                    continue;
                }
                let backup_path = rollback_dir.join(file_name);
                move_file(&existing_path, &backup_path)?;
                moved_to_rollback.push((backup_path, existing_path));
            }
        }

        let staged_entries = std::fs::read_dir(staging_dir)
            .map_err(|e| format!("Failed reading staging dir: {e}"))?;
        for entry in staged_entries.flatten() {
            let staged_path = entry.path();
            if !staged_path.is_file() {
                continue;
            }
            let Some(file_name) = staged_path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let dest_path = bin_dir.join(file_name);
            move_file(&staged_path, &dest_path)?;
            if file_name.eq_ignore_ascii_case(canonical_binary_name) {
                ensure_executable(&dest_path)?;
            }
            installed_paths.push(dest_path);
        }

        let final_bin = bin_dir.join(canonical_binary_name);
        if !final_bin.is_file() {
            return Err(format!(
                "Staged binary missing after swap: {}",
                final_bin.display()
            ));
        }
        Ok(final_bin)
    })();

    match swap_res {
        Ok(final_bin) => {
            let _ = std::fs::remove_dir_all(&rollback_dir);
            Ok(final_bin)
        }
        Err(swap_err) => {
            for installed in &installed_paths {
                let _ = std::fs::remove_file(installed);
            }
            let mut rollback_complete = true;
            for (backup_path, original_path) in &moved_to_rollback {
                if backup_path.exists() && move_file(backup_path, original_path).is_err() {
                    rollback_complete = false;
                }
                if backup_path.exists() {
                    rollback_complete = false;
                }
            }
            if rollback_complete {
                let _ = std::fs::remove_dir_all(&rollback_dir);
                Err(swap_err)
            } else {
                Err(format!(
                    "{swap_err} (rollback incomplete; backup preserved at '{}')",
                    rollback_dir.display()
                ))
            }
        }
    }
}

pub fn remove_managed_kernel_and_sidecars(
    bin_dir: &Path,
    canonical_binary_name: &str,
) -> Result<(), String> {
    if !bin_dir.is_dir() {
        return Ok(());
    }
    let entries = std::fs::read_dir(bin_dir)
        .map_err(|e| format!("Failed scanning bin directory: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str())
            && is_managed_runtime_file(name, canonical_binary_name)
        {
            std::fs::remove_file(&path)
                .map_err(|e| format!("Failed removing '{}': {e}", path.display()))?;
        }
    }
    Ok(())
}

fn builtin_marker_path(bin_dir: &Path, canonical_binary_name: &str) -> PathBuf {
    bin_dir.join(format!(".{canonical_binary_name}.builtin-marker"))
}

fn file_identity_string(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed reading metadata '{}': {e}", path.display()))?;
    let modified_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Ok(format!("{}:{modified_nanos}", meta.len()))
}

pub fn resolve_builtin_archive_path() -> Option<PathBuf> {
    let exe_path = std::env::current_exe().ok()?;
    let exe_dir = exe_path.parent()?;
    let mut candidates = Vec::with_capacity(3);
    if let Some(contents_dir) = exe_dir.parent() {
        candidates.push(
            contents_dir
                .join("Resources")
                .join("kernels")
                .join("builtin-kernel.zip"),
        );
    }
    candidates.push(exe_dir.join("kernels").join("builtin-kernel.zip"));
    candidates.push(exe_dir.join("builtin-kernel.zip"));
    candidates.into_iter().find(|cand| cand.is_file())
}

pub fn resolve_builtin_binary_path(canonical_binary_name: &str) -> Option<PathBuf> {
    let exe_path = std::env::current_exe().ok()?;
    let exe_dir = exe_path.parent()?;
    let candidates = [
        exe_dir.join("kernels").join(canonical_binary_name),
        exe_dir.join(canonical_binary_name),
    ];
    candidates.into_iter().find(|cand| cand.is_file())
}

pub fn is_promoted_builtin_kernel(bin_dir: &Path, canonical_binary_name: &str) -> bool {
    builtin_marker_path(bin_dir, canonical_binary_name).is_file()
}

pub fn clear_builtin_kernel_marker(bin_dir: &Path, canonical_binary_name: &str) {
    let marker = builtin_marker_path(bin_dir, canonical_binary_name);
    let _ = std::fs::remove_file(marker);
}

pub fn promote_builtin_kernel_from_source(
    source_bin: &Path,
    bin_dir: &Path,
    canonical_binary_name: &str,
) -> Result<bool, String> {
    if !source_bin.is_file() {
        return Ok(false);
    }

    let managed_bin = bin_dir.join(canonical_binary_name);
    let marker_path = builtin_marker_path(bin_dir, canonical_binary_name);
    let identity = file_identity_string(source_bin)?;

    if managed_bin.is_file() {
        if !marker_path.is_file() {
            // User-installed or downloaded kernel present; never overwrite with bundled binary.
            return Ok(false);
        }
        if let Ok(existing) = std::fs::read_to_string(&marker_path)
            && existing.trim() == identity
        {
            return Ok(false);
        }
    }

    let staging = create_staging_dir(bin_dir)?;
    let promote_res: Result<(), String> = (|| {
        let staged_bin = staging.0.join(canonical_binary_name);
        std::fs::copy(source_bin, &staged_bin).map_err(|e| {
            format!(
                "Failed copying builtin kernel '{}': {e}",
                source_bin.display()
            )
        })?;
        ensure_executable(&staged_bin)?;
        copy_adjacent_sidecars(source_bin, &staging.0);
        swap_staged_kernel(&staging.0, bin_dir, canonical_binary_name)?;
        std::fs::write(&marker_path, identity.as_bytes()).map_err(|e| {
            format!(
                "Failed writing builtin marker '{}': {e}",
                marker_path.display()
            )
        })?;
        Ok(())
    })();

    promote_res?;
    Ok(true)
}

pub fn promote_builtin_kernel_from_zip(
    archive_path: &Path,
    bin_dir: &Path,
    canonical_binary_name: &str,
) -> Result<bool, String> {
    if !archive_path.is_file() {
        return Ok(false);
    }

    let managed_bin = bin_dir.join(canonical_binary_name);
    let marker_path = builtin_marker_path(bin_dir, canonical_binary_name);
    let identity = file_identity_string(archive_path)?;

    if managed_bin.is_file() {
        if !marker_path.is_file() {
            // User-installed or downloaded kernel present; never overwrite with bundled archive.
            return Ok(false);
        }
        if let Ok(existing) = std::fs::read_to_string(&marker_path)
            && existing.trim() == identity
        {
            return Ok(false);
        }
    }

    let file = std::fs::File::open(archive_path)
        .map_err(|e| format!("Failed opening builtin archive '{}': {e}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Invalid builtin kernel archive '{}': {e}", archive_path.display()))?;

    let mut matched_idx: Option<usize> = None;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let base = raw_name.rsplit(['/', '\\']).next().unwrap_or("");
        if base.eq_ignore_ascii_case(canonical_binary_name) {
            matched_idx = Some(i);
            break;
        }
    }

    // Archive does not contain this kernel (e.g. user selected a different kernelType).
    let Some(bin_idx) = matched_idx else {
        return Ok(false);
    };

    let staging = create_staging_dir(bin_dir)?;
    let promote_res: Result<(), String> = (|| {
        let staged_bin = staging.0.join(canonical_binary_name);
        {
            let mut entry = archive
                .by_index(bin_idx)
                .map_err(|e| format!("Failed reading builtin kernel entry: {e}"))?;
            let mut out = std::fs::File::create(&staged_bin).map_err(|e| {
                format!("Failed creating staged kernel '{}': {e}", staged_bin.display())
            })?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("Failed extracting builtin kernel: {e}"))?;
        }
        ensure_executable(&staged_bin)?;

        let mut has_concord_version = false;
        for i in 0..archive.len() {
            if i == bin_idx {
                continue;
            }
            let Ok(mut entry) = archive.by_index(i) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            let Ok(raw_name) = entry.name() else {
                continue;
            };
            let base = raw_name.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
            if is_sidecar_runtime_file(&base) || base.eq_ignore_ascii_case(".concord.version") {
                let dst = staging.0.join(&base);
                let mut out = std::fs::File::create(&dst).map_err(|e| {
                    format!("Failed creating staged builtin file '{}': {e}", dst.display())
                })?;
                std::io::copy(&mut entry, &mut out)
                    .map_err(|e| format!("Failed extracting builtin file '{base}': {e}"))?;
                if base.eq_ignore_ascii_case(".concord.version") {
                    has_concord_version = true;
                }
            }
        }

        swap_staged_kernel(&staging.0, bin_dir, canonical_binary_name)?;
        if has_concord_version {
            let staged_ver = staging.0.join(".concord.version");
            if staged_ver.is_file() {
                let _ = std::fs::copy(&staged_ver, bin_dir.join(".concord.version"));
            }
        }
        std::fs::write(&marker_path, identity.as_bytes()).map_err(|e| {
            format!(
                "Failed writing builtin marker '{}': {e}",
                marker_path.display()
            )
        })?;
        Ok(())
    })();

    promote_res?;
    Ok(true)
}

pub fn promote_builtin_kernel_if_needed(
    bin_dir: &Path,
    canonical_binary_name: &str,
) -> Result<bool, String> {
    if let Some(zip_path) = resolve_builtin_archive_path()
        && promote_builtin_kernel_from_zip(&zip_path, bin_dir, canonical_binary_name)?
    {
        return Ok(true);
    }
    let Some(source_bin) = resolve_builtin_binary_path(canonical_binary_name) else {
        return Ok(false);
    };
    promote_builtin_kernel_from_source(&source_bin, bin_dir, canonical_binary_name)
}

pub fn clear_kernel_cache_db(data_dir: &Path) -> Result<u32, String> {
    let mut dirs = vec![data_dir.to_path_buf()];
    let runtime_dir = crate::storage::local_runtime_dir(data_dir);
    if runtime_dir.is_dir() {
        dirs.push(runtime_dir);
    }
    let mut removed = 0u32;
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower == "cache.db"
                || lower.starts_with("cache.db-")
                || lower.starts_with("cache.db.")
                || lower == "selected.bin"
            {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("Failed removing cache file '{}': {e}", path.display()))?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

pub fn write_binary_chunk(file_path: &str, base64_data: &str, append: bool) -> Result<(), String> {
    use std::io::Write;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data.as_bytes())
        .map_err(|e| format!("Invalid base64 chunk: {e}"))?;

    let target = Path::new(file_path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent dir: {e}"))?;
    }

    let mut file = if append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(target)
            .map_err(|e| format!("Failed opening staged file: {e}"))?
    } else {
        std::fs::File::create(target)
            .map_err(|e| format!("Failed creating staged file: {e}"))?
    };

    file.write_all(&bytes)
        .map_err(|e| format!("Failed writing chunk: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_mirror_urls_cleanly() {
        let raw = "https://github.com/SagerNet/sing-box/releases/download/v1.14.6/sb.zip";
        assert_eq!(apply_mirror_url(raw, ""), raw);
        assert_eq!(
            apply_mirror_url(raw, "https://gh-proxy.com"),
            format!("https://gh-proxy.com/{raw}")
        );
        assert_eq!(
            apply_mirror_url(raw, "https://hk.gh-proxy.org/"),
            format!("https://hk.gh-proxy.org/{raw}")
        );
        assert_eq!(
            apply_mirror_url("https://example.com/file.zip", "https://hk.gh-proxy.org/"),
            "https://example.com/file.zip"
        );
    }

    #[test]
    fn tracks_source_labels_and_progress_lifecycle() {
        assert_eq!(
            download_source_label("https://github.com/SagerNet/sing-box/releases/download/v1.14.6/sb.zip"),
            "GitHub"
        );
        assert_eq!(
            download_source_label("https://objects.githubusercontent.com/github-production-release-asset/foo"),
            "GitHub"
        );
        assert_eq!(
            download_source_label("https://hk.gh-proxy.org/https://github.com/foo/bar.zip"),
            "hk.gh-proxy.org"
        );

        begin_kernel_progress("checking");
        let p0 = get_kernel_download_progress();
        assert!(p0.active);
        assert_eq!(p0.phase, "checking");
        assert!(!p0.cancelled);

        set_kernel_progress_phase("downloading", Some("v1.14.6"));
        let p1 = get_kernel_download_progress();
        assert_eq!(p1.phase, "downloading");
        assert_eq!(p1.version, "v1.14.6");

        assert!(cancel_kernel_download());
        assert!(is_kernel_download_cancelled());
        let p2 = get_kernel_download_progress();
        assert!(p2.cancelled);
        assert_eq!(p2.phase, "cancelling");

        finish_kernel_progress();
        let p3 = get_kernel_download_progress();
        assert!(!p3.active);
        assert_eq!(p3.phase, "idle");
        assert!(!is_kernel_download_cancelled());
    }

    fn test_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mio-archive-test-{name}-{nanos}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_sidecar_name() -> &'static str {
        if cfg!(target_os = "windows") {
            "libcronet.dll"
        } else if cfg!(target_os = "macos") {
            "libcronet.dylib"
        } else {
            "libcronet.so"
        }
    }

    #[test]
    fn extract_to_staging_picks_main_binary_over_cli_companion() {
        use std::io::Write;
        let dir = test_temp_dir("zip-meow-cli");
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("meow-cli.exe", opts).unwrap();
            zw.write_all(b"cli-tool").unwrap();
            zw.start_file("meow.exe", opts).unwrap();
            zw.write_all(b"meow-daemon").unwrap();
            zw.finish().unwrap();
        }

        let staging = create_staging_dir(&dir).unwrap();
        let staged_bin =
            extract_to_staging(&buf, "meow.zip", &["meow.exe"], "meow.exe", &staging.0).unwrap();
        assert_eq!(std::fs::read(&staged_bin).unwrap(), b"meow-daemon");
        drop(staging);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_to_staging_zip_extracts_binary_and_sidecar() {
        use std::io::Write;
        let dir = test_temp_dir("zip-sidecar");
        let sidecar_name = test_sidecar_name();
        let bin_name = if cfg!(target_os = "windows") {
            "sing-box.exe"
        } else {
            "sing-box"
        };

        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("sing-box-1.14.0/readme.txt", opts).unwrap();
            zw.write_all(b"ignored").unwrap();
            zw.start_file(format!("sing-box-1.14.0/{sidecar_name}"), opts)
                .unwrap();
            zw.write_all(b"cronet-runtime").unwrap();
            zw.start_file(format!("sing-box-1.14.0/{bin_name}"), opts)
                .unwrap();
            zw.write_all(b"binary-bytes").unwrap();
            zw.finish().unwrap();
        }

        let staging = create_staging_dir(&dir).unwrap();
        let staged_bin =
            extract_to_staging(&buf, "sing-box.zip", &[bin_name], bin_name, &staging.0).unwrap();
        assert_eq!(std::fs::read(&staged_bin).unwrap(), b"binary-bytes");
        assert_eq!(
            std::fs::read(staging.0.join(sidecar_name)).unwrap(),
            b"cronet-runtime"
        );
        assert!(!staging.0.join("readme.txt").exists());
        drop(staging);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_staged_kernel_replaces_existing_and_cleans_stale_sidecar() {
        let dir = test_temp_dir("swap-ok");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin_name = if cfg!(target_os = "windows") {
            "sing-box.exe"
        } else {
            "sing-box"
        };
        let sidecar_name = test_sidecar_name();

        std::fs::write(bin_dir.join(bin_name), b"old-kernel").unwrap();
        std::fs::write(bin_dir.join(sidecar_name), b"stale-sidecar").unwrap();

        let staging = create_staging_dir(&bin_dir).unwrap();
        std::fs::write(staging.0.join(bin_name), b"new-kernel").unwrap();
        let swapped = swap_staged_kernel(&staging.0, &bin_dir, bin_name).unwrap();

        assert_eq!(std::fs::read(&swapped).unwrap(), b"new-kernel");
        assert!(!bin_dir.join(sidecar_name).exists());
        drop(staging);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_staged_kernel_rolls_back_on_move_failure_preserving_existing_binary() {
        let dir = test_temp_dir("swap-rollback");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let bin_name = if cfg!(target_os = "windows") {
            "sing-box.exe"
        } else {
            "sing-box"
        };

        std::fs::write(bin_dir.join(bin_name), b"working-kernel").unwrap();
        let staging = create_staging_dir(&bin_dir).unwrap();
        std::fs::write(staging.0.join(bin_name), b"broken-new-kernel").unwrap();

        let err = swap_staged_kernel_with_mover(&staging.0, &bin_dir, bin_name, |src, dst| {
            if src.starts_with(&staging.0) {
                return Err("simulated file lock during swap".to_string());
            }
            if dst.exists() {
                let _ = std::fs::remove_file(dst);
            }
            std::fs::rename(src, dst).map_err(|e| e.to_string())
        })
        .unwrap_err();

        assert!(err.contains("simulated file lock during swap"));
        assert_eq!(std::fs::read(bin_dir.join(bin_name)).unwrap(), b"working-kernel");
        drop(staging);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_managed_kernel_and_sidecars_cleans_both() {
        let dir = test_temp_dir("uninstall");
        let bin_name = "sing-box.exe";
        let sidecar_name = test_sidecar_name();
        std::fs::write(dir.join(bin_name), b"k").unwrap();
        std::fs::write(dir.join(sidecar_name), b"s").unwrap();
        std::fs::write(dir.join("keep.txt"), b"user").unwrap();

        remove_managed_kernel_and_sidecars(&dir, bin_name).unwrap();
        assert!(!dir.join(bin_name).exists());
        assert!(!dir.join(sidecar_name).exists());
        assert!(dir.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_mirror_candidate_urls_for_mirror_first_and_github_direct() {
        let raw = "https://github.com/SagerNet/sing-box/releases.atom";

        let mirror_first = build_mirror_candidate_urls(raw, DownloadMirrorMode::MirrorFirst);
        assert_eq!(mirror_first.len(), 3);
        assert_eq!(mirror_first[0], format!("https://gh-proxy.com/{raw}"));
        assert_eq!(mirror_first[1], format!("https://gh-proxy.org/{raw}"));
        assert_eq!(mirror_first[2], raw);

        let direct = build_mirror_candidate_urls(raw, DownloadMirrorMode::GithubDirect);
        assert_eq!(direct.len(), 3);
        assert_eq!(direct[0], raw);
        assert_eq!(direct[1], format!("https://gh-proxy.com/{raw}"));
        assert_eq!(direct[2], format!("https://gh-proxy.org/{raw}"));

        assert_eq!(
            rewrite_github_raw_to_jsdelivr(
                "https://raw.githubusercontent.com/ACL4SSR/ACL4SSR/master/Clash/Providers/BanAD.yaml"
            ),
            Some(
                "https://fastly.jsdelivr.net/gh/ACL4SSR/ACL4SSR@master/Clash/Providers/BanAD.yaml"
                    .to_string()
            )
        );
    }

    #[test]
    fn classifies_prerelease_tags_accurately() {
        assert!(!is_likely_prerelease_tag("v1.14.9"));
        assert!(!is_likely_prerelease_tag("v1.14.9-reF1nd"));
        assert!(is_likely_prerelease_tag("v1.15.0-beta.1"));
        assert!(is_likely_prerelease_tag("v1.15.0-rc2"));
        assert!(is_likely_prerelease_tag("Prerelease-Alpha"));
        assert!(is_likely_prerelease_tag("v1.15.0-alpha.1-reF1nd"));
    }

    #[test]
    fn parses_github_releases_atom_feed_entries() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Release notes from sing-box</title>
  <entry>
    <id>tag:github.com,2008:Repository/1/v1.15.0-beta.1</id>
    <link rel="alternate" type="text/html" href="https://github.com/SagerNet/sing-box/releases/tag/v1.15.0-beta.1"/>
    <title>1.15.0-beta.1</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1/v1.14.9</id>
    <link rel="alternate" type="text/html" href="https://github.com/SagerNet/sing-box/releases/tag/v1.14.9"/>
    <title>1.14.9 &amp; fixes</title>
  </entry>
</feed>"#;

        let parsed = parse_github_releases_atom(xml);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].tag, "v1.15.0-beta.1");
        assert!(parsed[0].is_prerelease);
        assert_eq!(parsed[1].tag, "v1.14.9");
        assert_eq!(parsed[1].title, "1.14.9 & fixes");
        assert!(!parsed[1].is_prerelease);
    }

    #[test]
    fn promotes_builtin_kernel_respecting_custom_override_and_refreshes_update() {
        let root = test_temp_dir("builtin-promote");
        let bundled_dir = root.join("bundled");
        let bin_dir = root.join("bin");
        std::fs::create_dir_all(&bundled_dir).unwrap();
        let sidecar = test_sidecar_name();
        let src_bin = bundled_dir.join("sing-box.exe");
        std::fs::write(&src_bin, b"builtin-v1").unwrap();
        std::fs::write(bundled_dir.join(sidecar), b"sidecar-v1").unwrap();

        assert!(promote_builtin_kernel_from_source(&src_bin, &bin_dir, "sing-box.exe").unwrap());
        assert_eq!(std::fs::read(bin_dir.join("sing-box.exe")).unwrap(), b"builtin-v1");
        assert_eq!(std::fs::read(bin_dir.join(sidecar)).unwrap(), b"sidecar-v1");
        assert!(is_promoted_builtin_kernel(&bin_dir, "sing-box.exe"));

        // Re-running with unchanged identity is a no-op
        assert!(!promote_builtin_kernel_from_source(&src_bin, &bin_dir, "sing-box.exe").unwrap());

        // App update replaces bundled binary (different size) -> updates managed copy
        std::fs::write(&src_bin, b"builtin-v2-longer").unwrap();
        assert!(promote_builtin_kernel_from_source(&src_bin, &bin_dir, "sing-box.exe").unwrap());
        assert_eq!(
            std::fs::read(bin_dir.join("sing-box.exe")).unwrap(),
            b"builtin-v2-longer"
        );

        // User installs custom binary and clears builtin marker -> promotion does not overwrite
        clear_builtin_kernel_marker(&bin_dir, "sing-box.exe");
        std::fs::write(bin_dir.join("sing-box.exe"), b"custom-user").unwrap();
        assert!(!is_promoted_builtin_kernel(&bin_dir, "sing-box.exe"));
        assert!(!promote_builtin_kernel_from_source(&src_bin, &bin_dir, "sing-box.exe").unwrap());
        assert_eq!(
            std::fs::read(bin_dir.join("sing-box.exe")).unwrap(),
            b"custom-user"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clear_kernel_cache_db_removes_db_and_sidecars_only() {
        let dir = test_temp_dir("cache-clean");
        let runtime_dir = crate::storage::local_runtime_dir(&dir);
        std::fs::create_dir_all(&runtime_dir).unwrap();
        std::fs::write(dir.join("cache.db"), b"1").unwrap();
        std::fs::write(runtime_dir.join("cache.db-wal"), b"2").unwrap();
        std::fs::write(runtime_dir.join("cache.db.lock"), b"3").unwrap();
        std::fs::write(runtime_dir.join("selected.bin"), b"4").unwrap();
        std::fs::write(runtime_dir.join("runtime.json"), b"keep").unwrap();

        let removed = clear_kernel_cache_db(&dir).unwrap();
        assert_eq!(removed, 4);
        assert!(!dir.join("cache.db").exists());
        assert!(!runtime_dir.join("cache.db-wal").exists());
        assert!(!runtime_dir.join("cache.db.lock").exists());
        assert!(!runtime_dir.join("selected.bin").exists());
        assert!(runtime_dir.join("runtime.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_range_download_assembles_chunks_byte_for_byte() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let payload: Vec<u8> = (0..(4 * 1024 * 1024 + 12345))
            .map(|i| ((i * 31 + 7) % 251) as u8)
            .collect();
        let expected = payload.clone();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            // Expect 1 probe + 4 parallel chunks = 5 requests
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let data = payload.clone();
                std::thread::spawn(move || {
                    let mut req_buf = [0u8; 2048];
                    let n = stream.read(&mut req_buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let range_line = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .unwrap_or("");
                    if let Some((_, spec)) = range_line.split_once("bytes=") {
                        let (s, e) = spec.trim().split_once('-').unwrap();
                        let start: usize = s.parse().unwrap();
                        let end: usize = e.parse::<usize>().unwrap().min(data.len() - 1);
                        let slice = &data[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            data.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(slice);
                    }
                });
            }
        });

        let url = format!("http://{addr}/kernel.zip");
        let downloaded = download_with_mirror(&url, "mio-test", DownloadMirrorMode::GithubDirect).unwrap();
        assert_eq!(downloaded.len(), expected.len());
        assert_eq!(downloaded, expected);
        drop(server);
    }

    #[test]
    fn promotes_builtin_kernel_from_zip_and_skips_unrelated_kernels() {
        use std::io::Write;
        let root = test_temp_dir("builtin-zip-promote");
        let bin_dir = root.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let sidecar = test_sidecar_name();
        let archive_path = root.join("builtin-kernel.zip");

        let write_archive = |payload: &[u8], version: &str| {
            let file = std::fs::File::create(&archive_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("concord", opts).unwrap();
            zw.write_all(payload).unwrap();
            zw.start_file(sidecar, opts).unwrap();
            zw.write_all(b"sidecar-bytes").unwrap();
            zw.start_file(".concord.version", opts).unwrap();
            zw.write_all(version.as_bytes()).unwrap();
            zw.finish().unwrap();
        };

        write_archive(b"concord-v1", "0.1.0+3");
        // Unrelated kernel request is safely skipped without touching bin_dir.
        assert!(!promote_builtin_kernel_from_zip(&archive_path, &bin_dir, "mihomo").unwrap());
        assert!(!bin_dir.join("mihomo").exists());

        assert!(promote_builtin_kernel_from_zip(&archive_path, &bin_dir, "concord").unwrap());
        assert_eq!(std::fs::read(bin_dir.join("concord")).unwrap(), b"concord-v1");
        assert_eq!(std::fs::read(bin_dir.join(sidecar)).unwrap(), b"sidecar-bytes");
        assert_eq!(
            std::fs::read_to_string(bin_dir.join(".concord.version")).unwrap(),
            "0.1.0+3"
        );
        assert!(is_promoted_builtin_kernel(&bin_dir, "concord"));

        // Same archive identity is a no-op.
        assert!(!promote_builtin_kernel_from_zip(&archive_path, &bin_dir, "concord").unwrap());

        // Updated archive (different size) refreshes managed builtin copy.
        write_archive(b"concord-v2-updated", "0.1.0+4");
        assert!(promote_builtin_kernel_from_zip(&archive_path, &bin_dir, "concord").unwrap());
        assert_eq!(
            std::fs::read(bin_dir.join("concord")).unwrap(),
            b"concord-v2-updated"
        );
        assert_eq!(
            std::fs::read_to_string(bin_dir.join(".concord.version")).unwrap(),
            "0.1.0+4"
        );

        // User-replaced binary (no marker) must never be overwritten.
        clear_builtin_kernel_marker(&bin_dir, "concord");
        std::fs::write(bin_dir.join("concord"), b"custom-user-concord").unwrap();
        assert!(!promote_builtin_kernel_from_zip(&archive_path, &bin_dir, "concord").unwrap());
        assert_eq!(
            std::fs::read(bin_dir.join("concord")).unwrap(),
            b"custom-user-concord"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn range_probe_ignores_200_and_parses_content_range() {
        assert_eq!(parse_content_range_total("bytes 0-0/5242880"), Some(5_242_880));
        assert_eq!(parse_content_range_total("bytes */0"), None);
        let ranges = compute_byte_ranges(5_242_880, 4);
        assert_eq!(ranges.len(), 4);
        assert_eq!(ranges[0].0, 0);
        assert_eq!(ranges[3].1, 5_242_879);
    }
}
