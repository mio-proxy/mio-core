use base64::Engine;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BUILTIN_MIRROR_FALLBACKS: [&str; 2] = ["https://ghfast.top/", "https://gh-proxy.com/"];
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

pub fn github_release_asset<F>(
    owner_repo: &str,
    user_agent: &str,
    channel: &str,
    score_asset: F,
) -> Result<(String, String, String), String>
where
    F: Fn(&str) -> i32,
{
    let agent = http_agent(25);
    let is_prerelease = channel.trim().eq_ignore_ascii_case("prerelease");

    if is_prerelease {
        let url = format!("https://api.github.com/repos/{owner_repo}/releases?per_page=10");
        if let Ok(mut resp) = agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", user_agent)
            .call()
            && let Ok(text) = resp.body_mut().read_to_string()
            && let Ok(serde_json::Value::Array(releases)) = serde_json::from_str(&text)
        {
            for rel in releases {
                if rel.get("draft").and_then(|v| v.as_bool()) == Some(true) {
                    continue;
                }
                if let Some(found) = pick_best_asset(&rel, &score_asset) {
                    return Ok(found);
                }
            }
        }
    }

    let latest_url = format!("https://api.github.com/repos/{owner_repo}/releases/latest");
    if let Ok(mut resp) = agent
        .get(&latest_url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent)
        .call()
        && let Ok(text) = resp.body_mut().read_to_string()
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(found) = pick_best_asset(&val, &score_asset)
    {
        return Ok(found);
    }

    Err(format!(
        "Failed finding matching release asset for {owner_repo} ({channel})"
    ))
}

fn pick_best_asset<F>(
    release: &serde_json::Value,
    score_asset: &F,
) -> Option<(String, String, String)>
where
    F: Fn(&str) -> i32,
{
    let tag = release.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    if tag.is_empty() {
        return None;
    }
    let assets = release.get("assets").and_then(|v| v.as_array())?;
    let mut best: Option<(i32, String, String, String)> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if name.is_empty() || url.is_empty() {
            continue;
        }
        let score = score_asset(name);
        if score <= 0 {
            continue;
        }
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, tag.to_string(), url.to_string(), name.to_string()));
        }
    }
    best.map(|(_, tag, url, name)| (tag, url, name))
}

pub fn fetch_github_atom_latest_tag(owner_repo: &str, user_agent: &str) -> Result<String, String> {
    let agent = http_agent(20);
    let atom_url = format!("https://github.com/{owner_repo}/releases.atom");
    let mut resp = agent
        .get(&atom_url)
        .header("User-Agent", user_agent)
        .call()
        .map_err(|e| format!("Failed fetching releases feed: {e}"))?;
    let xml = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading releases feed: {e}"))?;

    let marker = "releases/tag/";
    let mut search_from = 0usize;
    while let Some(pos) = xml[search_from..].find(marker) {
        let start = search_from + pos + marker.len();
        if let Some(end_rel) = xml[start..].find(['"', '<', '&']) {
            let candidate = xml[start..start + end_rel].trim();
            if candidate.starts_with('v') && candidate.contains('.') {
                return Ok(candidate.to_string());
            }
        }
        search_from = start;
    }
    Err(format!("Could not locate latest release tag for {owner_repo}"))
}

pub fn download_with_mirror(
    asset_url: &str,
    user_agent: &str,
    preferred_mirror: Option<&str>,
) -> Result<Vec<u8>, String> {
    let agent = download_http_agent();
    let mut candidates: Vec<String> = Vec::new();
    let custom = preferred_mirror.map(str::trim).unwrap_or("");

    if !custom.is_empty() {
        candidates.push(apply_mirror_url(asset_url, custom));
        candidates.push(asset_url.to_string());
    } else {
        candidates.push(asset_url.to_string());
        for prefix in BUILTIN_MIRROR_FALLBACKS {
            candidates.push(apply_mirror_url(asset_url, prefix));
        }
    }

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

        match agent.get(&url).header("User-Agent", user_agent).call() {
            Ok(mut resp) => {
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
    target_names
        .iter()
        .any(|cand| file_name.eq_ignore_ascii_case(cand))
        || (cfg!(target_os = "windows")
            && file_name.to_ascii_lowercase().ends_with(".exe")
            && target_names.iter().any(|cand| {
                file_name
                    .to_ascii_lowercase()
                    .starts_with(cand.trim_end_matches(".exe"))
            }))
}

pub fn is_sidecar_runtime_file(name: &str) -> bool {
    if cfg!(target_os = "windows") {
        name.eq_ignore_ascii_case("libcronet.dll")
    } else {
        let lower = name.to_ascii_lowercase();
        lower.starts_with("libcronet") && lower.contains(".so")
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
            let file_name = Path::new(entry.name())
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

pub fn extract_zip_binary(
    archive_bytes: &[u8],
    target_names: &[&str],
    dest_path: &Path,
) -> Result<(), String> {
    let cursor = std::io::Cursor::new(archive_bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid zip archive: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Zip read error: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = Path::new(entry.name())
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if is_matching_binary_name(name, target_names) {
            write_reader_atomic(&mut entry, dest_path)?;
            return Ok(());
        }
    }

    Err(format!(
        "{} not found inside zip archive",
        target_names.first().copied().unwrap_or("binary")
    ))
}

pub fn extract_targz_binary(
    archive_bytes: &[u8],
    target_names: &[&str],
    dest_path: &Path,
) -> Result<(), String> {
    let gz = flate2::read::GzDecoder::new(std::io::Cursor::new(archive_bytes));
    let mut archive = tar::Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("Tar read error: {e}"))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("Tar entry error: {e}"))?;
        let path = entry
            .path()
            .map_err(|e| format!("Tar path error: {e}"))?;
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if target_names.iter().any(|cand| file_name == *cand) {
            write_reader_atomic(&mut entry, dest_path)?;
            return Ok(());
        }
    }

    Err(format!(
        "{} not found inside tar.gz archive",
        target_names.first().copied().unwrap_or("binary")
    ))
}

pub fn extract_single_gz_binary(archive_bytes: &[u8], dest_path: &Path) -> Result<(), String> {
    let mut gz = flate2::read::GzDecoder::new(std::io::Cursor::new(archive_bytes));
    write_reader_atomic(&mut gz, dest_path)
}

pub fn install_archive_or_binary_bytes(
    bytes: &[u8],
    hint_name: &str,
    target_names: &[&str],
    dest_path: &Path,
) -> Result<(), String> {
    let lower = hint_name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        extract_zip_binary(bytes, target_names, dest_path)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_targz_binary(bytes, target_names, dest_path)
    } else if lower.ends_with(".gz") {
        extract_single_gz_binary(bytes, dest_path)
    } else {
        let mut reader = std::io::Cursor::new(bytes);
        write_reader_atomic(&mut reader, dest_path)
    }
}

fn write_reader_atomic(reader: &mut impl Read, dest_path: &Path) -> Result<(), String> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating bin dir: {e}"))?;
    }
    let tmp_dest = dest_path.with_extension("tmp");
    {
        let mut out = std::fs::File::create(&tmp_dest)
            .map_err(|e| format!("Failed creating binary file: {e}"))?;
        std::io::copy(reader, &mut out)
            .map_err(|e| format!("Failed writing extracted binary: {e}"))?;
    }
    ensure_executable(&tmp_dest)?;
    if dest_path.exists() {
        let _ = std::fs::remove_file(dest_path);
    }
    std::fs::rename(&tmp_dest, dest_path)
        .map_err(|e| format!("Failed replacing managed binary: {e}"))?;
    Ok(())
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
            apply_mirror_url(raw, "https://ghfast.top/"),
            format!("https://ghfast.top/{raw}")
        );
        assert_eq!(
            apply_mirror_url("https://example.com/file.zip", "https://ghfast.top/"),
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
            download_source_label("https://ghfast.top/https://github.com/foo/bar.zip"),
            "ghfast.top"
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

    #[test]
    fn extract_to_staging_zip_extracts_binary_and_sidecar() {
        use std::io::Write;
        let dir = test_temp_dir("zip-sidecar");
        let sidecar_name = if cfg!(target_os = "windows") {
            "libcronet.dll"
        } else {
            "libcronet.so"
        };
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
        let sidecar_name = if cfg!(target_os = "windows") {
            "libcronet.dll"
        } else {
            "libcronet.so"
        };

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
        let sidecar_name = if cfg!(target_os = "windows") {
            "libcronet.dll"
        } else {
            "libcronet.so"
        };
        std::fs::write(dir.join(bin_name), b"k").unwrap();
        std::fs::write(dir.join(sidecar_name), b"s").unwrap();
        std::fs::write(dir.join("keep.txt"), b"user").unwrap();

        remove_managed_kernel_and_sidecars(&dir, bin_name).unwrap();
        assert!(!dir.join(bin_name).exists());
        assert!(!dir.join(sidecar_name).exists());
        assert!(dir.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
