pub use mio_os::archive::KernelLatestCheckResult;
use mio_os::archive::{
    DownloadMirrorMode, KERNEL_CANCELLED_ERR, KernelProgressGuard, begin_kernel_progress,
    clear_builtin_kernel_marker, copy_adjacent_sidecars, create_staging_dir, current_unix_ms,
    download_with_mirror, extract_to_staging, is_archive_file_name,
    is_kernel_download_cancelled, kernel_versions_differ, remove_managed_kernel_and_sidecars,
    resolve_latest_github_release_asset, set_kernel_progress_phase, swap_staged_kernel,
};
#[cfg(not(target_os = "android"))]
use mio_os::archive::{is_promoted_builtin_kernel, promote_builtin_kernel_if_needed};
use mio_os::process::{ConfigCheckResult, KernelInfo, cmd_no_window};
#[cfg(not(target_os = "android"))]
use mio_os::process::find_in_path;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClashKernelKind {
    Concord,
    Mihomo,
    ClashRs,
    Meow,
}

impl ClashKernelKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "concord" => Ok(Self::Concord),
            "mihomo" => Ok(Self::Mihomo),
            "clash-rs" => Ok(Self::ClashRs),
            "meow" => Ok(Self::Meow),
            other => Err(format!(
                "Unsupported kernel type '{other}'; expected concord, mihomo, clash-rs, or meow"
            )),
        }
    }

    pub fn from_binary_path(path: &Path) -> Self {
        let raw = path.to_string_lossy();
        let stem = raw
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
        match stem {
            "mihomo" | "clash-meta" => Self::Mihomo,
            "clash-rs" | "clash" => Self::ClashRs,
            "meow" => Self::Meow,
            "concord" => Self::Concord,
            _ => Self::Concord,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Concord => "concord",
            Self::Mihomo => "mihomo",
            Self::ClashRs => "clash-rs",
            Self::Meow => "meow",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Concord => "Concord",
            Self::Mihomo => "mihomo",
            Self::ClashRs => "clash-rs",
            Self::Meow => "meow",
        }
    }

    pub fn owner_repo(self) -> &'static str {
        match self {
            Self::Concord => "concord-net/concord",
            Self::Mihomo => "MetaCubeX/mihomo",
            Self::ClashRs => "oxi-proxy/clash-rs",
            Self::Meow => "meow-rs/meow-rs",
        }
    }

    pub fn binary_filename(self) -> &'static str {
        if cfg!(target_os = "windows") {
            match self {
                Self::Concord => "concord.exe",
                Self::Mihomo => "mihomo.exe",
                Self::ClashRs => "clash-rs.exe",
                Self::Meow => "meow.exe",
            }
        } else {
            self.id()
        }
    }

    pub fn target_names(self) -> &'static [&'static str] {
        if cfg!(target_os = "windows") {
            match self {
                Self::Concord => &["concord.exe"],
                Self::Mihomo => &["mihomo.exe", "clash-meta.exe"],
                Self::ClashRs => &["clash-rs.exe", "clash.exe"],
                Self::Meow => &["meow.exe"],
            }
        } else {
            match self {
                Self::Concord => &["concord"],
                Self::Mihomo => &["mihomo", "clash-meta"],
                Self::ClashRs => &["clash-rs", "clash"],
                Self::Meow => &["meow"],
            }
        }
    }
}

pub fn managed_binary_path(data_dir: &str, kind: ClashKernelKind) -> PathBuf {
    mio_os::storage::local_bin_dir(Path::new(data_dir)).join(kind.binary_filename())
}

fn concord_version_marker(bin_dir: &Path) -> PathBuf {
    bin_dir.join(".concord.version")
}

fn read_concord_version_marker(bin_path: &Path) -> Option<String> {
    let bin_dir = bin_path.parent()?;
    let raw = std::fs::read_to_string(concord_version_marker(bin_dir)).ok()?;
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn extract_concord_version_from_hint(hint: &str) -> Option<String> {
    let base = Path::new(hint)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(hint);
    let lower = base.to_ascii_lowercase();
    let idx = lower.find("concord-")?;
    let after = &base[idx + "concord-".len()..];
    let tok = after
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches(['v', 'V']);
    if tok.contains('.') && tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(tok.chars().take(48).collect())
    } else {
        None
    }
}

pub fn parse_kernel_version(stdout: &str) -> String {
    for tok in stdout.split_whitespace() {
        let cleaned = tok
            .trim()
            .trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '[' | ']'))
            .trim_start_matches(['v', 'V']);
        if cleaned.contains('.') && cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return cleaned.chars().take(48).collect();
        }
    }
    stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(40).collect())
        .unwrap_or_else(|| "unknown".to_string())
}

fn run_version_flag(bin_path: &Path, args: &[&str]) -> Option<String> {
    let output = cmd_no_window(bin_path).args(args).output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && stdout.trim().is_empty() {
        return None;
    }
    let combined = if !stdout.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    Some(parse_kernel_version(&combined))
}

pub fn query_binary_version(bin_path: &Path, kind: ClashKernelKind) -> Option<String> {
    if !bin_path.is_file() {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, ClashKernelKind), (u64, SystemTime, Option<String>)>>> =
        OnceLock::new();
    let meta_key = std::fs::metadata(bin_path)
        .ok()
        .and_then(|m| Some((m.len(), m.modified().ok()?)));
    let cache_key = (bin_path.to_path_buf(), kind);
    if let Some((len, mtime)) = meta_key
        && let Ok(guard) = CACHE.get_or_init(Default::default).lock()
        && let Some((cached_len, cached_mtime, cached_ver)) = guard.get(&cache_key)
        && *cached_len == len
        && *cached_mtime == mtime
    {
        return match kind {
            ClashKernelKind::Concord => {
                Some(read_concord_version_marker(bin_path).unwrap_or_else(|| "installed".to_string()))
            }
            _ => cached_ver.clone(),
        };
    }
    let result = match kind {
        ClashKernelKind::Concord => {
            // Concord's CLI has no `-v`/`--version` flag; `concord run --help` verifies the binary.
            let output = cmd_no_window(bin_path)
                .args(["run", "--help"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if !combined.to_ascii_lowercase().contains("concord") {
                return None;
            }
            if let Some((len, mtime)) = meta_key
                && let Ok(mut guard) = CACHE.get_or_init(Default::default).lock()
            {
                guard.insert(cache_key, (len, mtime, None));
            }
            return Some(
                read_concord_version_marker(bin_path).unwrap_or_else(|| "installed".to_string()),
            );
        }
        ClashKernelKind::Mihomo => run_version_flag(bin_path, &["-v"]),
        ClashKernelKind::ClashRs | ClashKernelKind::Meow => {
            run_version_flag(bin_path, &["--version"])
                .or_else(|| run_version_flag(bin_path, &["-v"]))
        }
    };
    if let Some(ref ver) = result
        && let Some((len, mtime)) = meta_key
        && let Ok(mut guard) = CACHE.get_or_init(Default::default).lock()
    {
        guard.insert(cache_key, (len, mtime, Some(ver.clone())));
    }
    result
}

#[cfg(not(target_os = "android"))]
fn sync_builtin_concord_version_marker(bin_dir: &Path, binary_filename: &str) {
    let Some(builtin_bin) = mio_os::archive::resolve_builtin_binary_path(binary_filename) else {
        return;
    };
    let mut candidates = Vec::with_capacity(2);
    if let Some(parent) = builtin_bin.parent() {
        candidates.push(parent.join(".concord.version"));
        if let Some(contents_dir) = parent.parent() {
            candidates.push(contents_dir.join("Resources").join(".concord.version"));
        }
    }
    for cand in candidates {
        if cand.is_file()
            && let Ok(ver) = std::fs::read_to_string(&cand)
        {
            let trimmed = ver.trim();
            if !trimmed.is_empty() {
                let _ = std::fs::write(concord_version_marker(bin_dir), trimmed.as_bytes());
                return;
            }
        }
    }
}

pub fn detect_kernel(data_dir: &str, kernel_type: &str) -> KernelInfo {
    #[cfg(target_os = "android")]
    {
        let _ = (data_dir, kernel_type);
        if let Some(version) = crate::android_core::embedded_version() {
            return KernelInfo {
                installed: true,
                version,
                path: "libconcord.so".to_string(),
                source: "builtin".to_string(),
                supported: true,
                version_error: None,
            };
        }
        return KernelInfo {
            installed: false,
            version: String::new(),
            path: String::new(),
            source: "none".to_string(),
            supported: true,
            version_error: None,
        };
    }

    #[cfg(not(target_os = "android"))]
    {
        let kind = ClashKernelKind::parse(kernel_type).unwrap_or(ClashKernelKind::Concord);
        let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
        let promoted = promote_builtin_kernel_if_needed(&bin_dir, kind.binary_filename()).unwrap_or(false);
        if kind == ClashKernelKind::Concord
            && (promoted
                || (is_promoted_builtin_kernel(&bin_dir, kind.binary_filename())
                    && !concord_version_marker(&bin_dir).is_file()))
        {
            sync_builtin_concord_version_marker(&bin_dir, kind.binary_filename());
        }

        let managed = managed_binary_path(data_dir, kind);
        if let Some(version) = query_binary_version(&managed, kind) {
            let source = if is_promoted_builtin_kernel(&bin_dir, kind.binary_filename()) {
                "builtin"
            } else {
                "managed"
            };
            return KernelInfo {
                installed: true,
                version,
                path: managed.to_string_lossy().into_owned(),
                source: source.to_string(),
                supported: true,
                version_error: None,
            };
        }

        if let Some(sys_bin) = find_in_path(kind.target_names())
            && let Some(version) = query_binary_version(&sys_bin, kind)
        {
            return KernelInfo {
                installed: true,
                version,
                path: sys_bin.to_string_lossy().into_owned(),
                source: "system".to_string(),
                supported: true,
                version_error: None,
            };
        }

        KernelInfo {
            installed: false,
            version: String::new(),
            path: String::new(),
            source: "none".to_string(),
            supported: true,
            version_error: None,
        }
    }
}

pub fn build_check_config_args(
    kind: ClashKernelKind,
    data_root: &Path,
    config_file: &Path,
) -> Vec<String> {
    let cfg = config_file.to_string_lossy().into_owned();
    match kind {
        // Concord's `-t` subcommand only accepts `-c <file>` and rejects `-d`/`-f`.
        ClashKernelKind::Concord => vec!["-t".to_string(), "-c".to_string(), cfg],
        ClashKernelKind::Mihomo | ClashKernelKind::ClashRs | ClashKernelKind::Meow => vec![
            "-t".to_string(),
            "-d".to_string(),
            data_root.to_string_lossy().into_owned(),
            "-f".to_string(),
            cfg,
        ],
    }
}

pub fn check_config(bin_path: &str, data_dir: &str, config_yaml: &str) -> ConfigCheckResult {
    #[cfg(target_os = "android")]
    {
        let _ = bin_path;
        return match crate::android_core::check_config(config_yaml, data_dir) {
            Ok(()) => ConfigCheckResult {
                ok: true,
                message: "OK".to_string(),
            },
            Err(message) => ConfigCheckResult { ok: false, message },
        };
    }

    #[cfg(not(target_os = "android"))]
    {
        let runtime_dir = mio_os::storage::local_runtime_dir(Path::new(data_dir));
        if let Err(e) = std::fs::create_dir_all(&runtime_dir) {
            return ConfigCheckResult {
                ok: false,
                message: format!("Failed creating runtime directory: {e}"),
            };
        }

        let bin = Path::new(bin_path);
        let kind = ClashKernelKind::from_binary_path(bin);
        let temp_file = runtime_dir.join(format!("validate-clash-{}.yaml", std::process::id()));
        if let Err(e) = std::fs::write(&temp_file, config_yaml) {
            return ConfigCheckResult {
                ok: false,
                message: format!("Failed writing validation YAML: {e}"),
            };
        }

        let args = build_check_config_args(kind, &runtime_dir, &temp_file);
        let res = cmd_no_window(bin)
            .args(&args)
            .current_dir(&runtime_dir)
            .output();

        let _ = std::fs::remove_file(&temp_file);

        match res {
            Ok(out) => {
                if out.status.success() {
                    ConfigCheckResult {
                        ok: true,
                        message: "OK".to_string(),
                    }
                } else {
                    let err = String::from_utf8_lossy(&out.stderr);
                    let out_s = String::from_utf8_lossy(&out.stdout);
                    let msg = if !err.trim().is_empty() {
                        err.trim().to_string()
                    } else {
                        out_s.trim().to_string()
                    };
                    ConfigCheckResult {
                        ok: false,
                        message: if msg.is_empty() {
                            format!("{} configuration check failed", kind.display_name())
                        } else {
                            msg
                        },
                    }
                }
            }
            Err(e) => ConfigCheckResult {
                ok: false,
                message: format!("Failed executing {} -t: {e}", kind.display_name()),
            },
        }
    }
}

fn host_os_arch() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "darwin",
        _ => "linux",
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "386",
        _ => "amd64",
    };
    (os, arch)
}

fn install_bytes_staged(
    data_dir: &str,
    kind: ClashKernelKind,
    bytes: &[u8],
    hint_name: &str,
    source_file: Option<&Path>,
    installed_version: Option<&str>,
    update_progress: bool,
) -> Result<KernelInfo, String> {
    let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
    let canonical = kind.binary_filename();
    let staging = create_staging_dir(&bin_dir)?;

    let staged_bin =
        extract_to_staging(bytes, hint_name, kind.target_names(), canonical, &staging.0)?;
    if let Some(src) = source_file
        && !is_archive_file_name(hint_name)
    {
        copy_adjacent_sidecars(src, &staging.0);
    }

    if update_progress {
        set_kernel_progress_phase("verifying", None);
    }
    let probed_version = query_binary_version(&staged_bin, kind).ok_or_else(|| {
        format!(
            "Selected file is not a valid {} executable",
            kind.display_name()
        )
    })?;

    let dest = swap_staged_kernel(&staging.0, &bin_dir, canonical)?;
    clear_builtin_kernel_marker(&bin_dir, canonical);

    let final_version = if kind == ClashKernelKind::Concord {
        let resolved = installed_version
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches(['v', 'V']).to_string())
            .or_else(|| extract_concord_version_from_hint(hint_name));
        let marker = concord_version_marker(&bin_dir);
        if let Some(ver) = resolved {
            let _ = std::fs::write(&marker, &ver);
            ver
        } else {
            let _ = std::fs::remove_file(&marker);
            probed_version
        }
    } else {
        probed_version
    };

    Ok(KernelInfo {
        installed: true,
        version: final_version,
        path: dest.to_string_lossy().into_owned(),
        source: "managed".to_string(),
        supported: true,
        version_error: None,
    })
}

fn build_concord_asset_candidates(tag: &str, os: &str, arch: &str) -> Vec<String> {
    let raw = tag.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    let triple = match (os, arch) {
        ("windows", "amd64") => "x86_64-pc-windows-msvc",
        ("windows", "arm64") => "aarch64-pc-windows-msvc",
        ("darwin", "arm64") => "aarch64-apple-darwin",
        ("darwin", "amd64") => "x86_64-apple-darwin",
        ("linux", "amd64") => "x86_64-unknown-linux-gnu",
        ("linux", "arm64") => "aarch64-unknown-linux-gnu",
        _ => return Vec::new(),
    };
    let archive_ext = if os == "windows" { ".zip" } else { ".tar.gz" };
    let bin_ext = if os == "windows" { ".exe" } else { "" };
    // Concord asset filenames replace `+` build metadata separator with `.` (e.g. v0.1.0+3 -> v0.1.0.3).
    let normalized = raw.replace('+', ".");
    let mut versions = vec![normalized];
    if !versions.iter().any(|v| v == raw) {
        versions.push(raw.to_string());
    }
    let mut out = Vec::new();
    for ver in versions {
        out.push(format!("concord-{ver}-{triple}{archive_ext}"));
        out.push(format!("concord-{ver}-{triple}{bin_ext}"));
    }
    out
}

fn build_mihomo_asset_candidates_for_version(
    version_token: &str,
    os: &str,
    arch: &str,
) -> Vec<String> {
    let ver = version_token.trim();
    let ext = if os == "windows" { ".zip" } else { ".gz" };
    match (os, arch) {
        ("windows", "amd64") => vec![
            format!("mihomo-windows-amd64-{ver}.zip"),
            format!("mihomo-windows-amd64-compatible-{ver}.zip"),
            format!("mihomo-windows-amd64-v1-{ver}.zip"),
        ],
        ("darwin", "amd64") => vec![
            format!("mihomo-darwin-amd64-{ver}.gz"),
            format!("mihomo-darwin-amd64-compatible-{ver}.gz"),
        ],
        ("linux", "amd64") => vec![
            format!("mihomo-linux-amd64-{ver}.gz"),
            format!("mihomo-linux-amd64-compatible-{ver}.gz"),
            format!("mihomo-linux-amd64-v1-{ver}.gz"),
        ],
        _ => vec![format!("mihomo-{os}-{arch}-{ver}{ext}")],
    }
}

fn build_clash_rs_asset_candidates(tag: &str, os: &str, arch: &str) -> Vec<String> {
    if tag.trim().eq_ignore_ascii_case("latest") {
        return Vec::new();
    }
    match (os, arch) {
        ("windows", "amd64") => vec![
            "clash-rs-x86_64-pc-windows-msvc.exe".to_string(),
            "clash-rs-x86_64-pc-windows-msvc-static-crt.exe".to_string(),
        ],
        ("windows", "arm64") => vec![
            "clash-rs-aarch64-pc-windows-msvc.exe".to_string(),
            "clash-rs-aarch64-pc-windows-msvc-static-crt.exe".to_string(),
        ],
        ("windows", "386") => vec![
            "clash-rs-i686-pc-windows-msvc.exe".to_string(),
            "clash-rs-i686-pc-windows-msvc-static-crt.exe".to_string(),
        ],
        ("darwin", "arm64") => vec![
            "clash-rs-aarch64-apple-darwin".to_string(),
            "clash-rs-aarch64-apple-darwin-static-crt".to_string(),
        ],
        ("darwin", "amd64") => vec![
            "clash-rs-x86_64-apple-darwin".to_string(),
            "clash-rs-x86_64-apple-darwin-static-crt".to_string(),
        ],
        ("linux", "amd64") => vec![
            "clash-rs-x86_64-unknown-linux-gnu".to_string(),
            "clash-rs-x86_64-unknown-linux-musl".to_string(),
        ],
        ("linux", "arm64") => vec![
            "clash-rs-aarch64-unknown-linux-gnu".to_string(),
            "clash-rs-aarch64-unknown-linux-musl".to_string(),
        ],
        _ => Vec::new(),
    }
}

fn build_meow_asset_candidates(tag: &str, os: &str, arch: &str) -> Vec<String> {
    let ver = tag.trim();
    if ver.is_empty() {
        return Vec::new();
    }
    match (os, arch) {
        ("windows", "amd64") => vec![format!("meow-{ver}-x86_64-pc-windows-msvc.zip")],
        ("windows", "arm64") => vec![format!("meow-{ver}-aarch64-pc-windows-msvc.zip")],
        ("windows", "386") => vec![format!("meow-{ver}-i686-pc-windows-msvc.zip")],
        ("darwin", "arm64") => vec![format!("meow-{ver}-aarch64-apple-darwin.tar.gz")],
        ("darwin", "amd64") => vec![format!("meow-{ver}-x86_64-apple-darwin.tar.gz")],
        ("linux", "amd64") => vec![
            format!("meow-{ver}-x86_64-unknown-linux-gnu.tar.gz"),
            format!("meow-{ver}-x86_64-unknown-linux-musl.tar.gz"),
        ],
        ("linux", "arm64") => vec![
            format!("meow-{ver}-aarch64-unknown-linux-gnu.tar.gz"),
            format!("meow-{ver}-aarch64-unknown-linux-musl.tar.gz"),
        ],
        _ => Vec::new(),
    }
}

pub fn build_asset_candidates(
    kind: ClashKernelKind,
    tag: &str,
    os: &str,
    arch: &str,
) -> Vec<String> {
    match kind {
        ClashKernelKind::Concord => build_concord_asset_candidates(tag, os, arch),
        ClashKernelKind::Mihomo => build_mihomo_asset_candidates_for_version(tag, os, arch),
        ClashKernelKind::ClashRs => build_clash_rs_asset_candidates(tag, os, arch),
        ClashKernelKind::Meow => build_meow_asset_candidates(tag, os, arch),
    }
}

fn resolve_latest_asset(
    kind: ClashKernelKind,
    mirror_mode: DownloadMirrorMode,
) -> Result<(String, String, String), String> {
    let (os, arch) = host_os_arch();
    let (tag, asset_url, asset_name) = resolve_latest_github_release_asset(
        kind.owner_repo(),
        false,
        "MioCat",
        mirror_mode,
        4,
        |tag| build_asset_candidates(kind, tag, os, arch),
    )?;

    Ok((
        tag.trim_start_matches(['v', 'V']).to_string(),
        asset_url,
        asset_name,
    ))
}

pub fn check_latest_kernel(
    data_dir: &str,
    kernel_type: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<KernelLatestCheckResult, String> {
    let kind = ClashKernelKind::parse(kernel_type)?;
    let current = detect_kernel(data_dir, kind.id());
    let (latest_version, _asset_url, asset_name) = resolve_latest_asset(kind, mirror_mode)?;
    let has_update = !current.installed || kernel_versions_differ(&current.version, &latest_version);
    Ok(KernelLatestCheckResult {
        kernel_type: kind.id().to_string(),
        current_version: current.version,
        latest_version,
        asset_name,
        has_update,
        checked_at_ms: current_unix_ms(),
    })
}

pub fn install_latest_kernel(
    data_dir: &str,
    kernel_type: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<KernelInfo, String> {
    let kind = ClashKernelKind::parse(kernel_type)?;
    let _progress_guard = KernelProgressGuard;
    begin_kernel_progress("checking");

    let (latest_version, asset_url, asset_name) = resolve_latest_asset(kind, mirror_mode)?;

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("downloading", Some(&latest_version));
    let bytes = download_with_mirror(&asset_url, "MioCat", mirror_mode)?;

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("extracting", Some(&latest_version));
    install_bytes_staged(
        data_dir,
        kind,
        &bytes,
        &asset_name,
        None,
        Some(&latest_version),
        true,
    )
}

pub fn install_custom_kernel_path(
    data_dir: &str,
    source_path: &str,
    kernel_type: &str,
) -> Result<KernelInfo, String> {
    let kind = ClashKernelKind::parse(kernel_type)?;
    let trimmed = source_path.trim().trim_matches('"').trim_matches('\'');
    let src = Path::new(trimmed);
    if trimmed.is_empty() || !src.is_file() {
        return Err(format!("File not found: {source_path}"));
    }

    let bytes = std::fs::read(src).map_err(|e| format!("Read failed: {e}"))?;
    install_bytes_staged(data_dir, kind, &bytes, trimmed, Some(src), None, false)
}

pub fn install_custom_kernel_staged(
    data_dir: &str,
    staged_path: &str,
    original_name: &str,
    kernel_type: &str,
) -> Result<KernelInfo, String> {
    let kind = ClashKernelKind::parse(kernel_type)?;
    let staged = Path::new(staged_path);
    let res = (|| -> Result<KernelInfo, String> {
        let bytes =
            std::fs::read(staged).map_err(|e| format!("Failed reading staged file: {e}"))?;
        install_bytes_staged(data_dir, kind, &bytes, original_name, None, None, false)
    })();

    let _ = std::fs::remove_file(staged);
    res
}

pub fn uninstall_kernel(data_dir: &str, kernel_type: &str) -> Result<KernelInfo, String> {
    let kind = ClashKernelKind::parse(kernel_type)?;
    let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
    clear_builtin_kernel_marker(&bin_dir, kind.binary_filename());
    if kind == ClashKernelKind::Concord {
        let _ = std::fs::remove_file(concord_version_marker(&bin_dir));
    }
    remove_managed_kernel_and_sidecars(&bin_dir, kind.binary_filename())?;
    Ok(detect_kernel(data_dir, kind.id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_supported_clash_kernel_kinds_and_rejects_legacy_types() {
        assert_eq!(ClashKernelKind::parse("").unwrap(), ClashKernelKind::Concord);
        assert_eq!(ClashKernelKind::parse("Concord").unwrap(), ClashKernelKind::Concord);
        assert_eq!(ClashKernelKind::parse("mihomo").unwrap(), ClashKernelKind::Mihomo);
        assert_eq!(ClashKernelKind::parse("clash-rs").unwrap(), ClashKernelKind::ClashRs);
        assert_eq!(ClashKernelKind::parse("meow").unwrap(), ClashKernelKind::Meow);
        assert!(ClashKernelKind::parse("stable").is_err());
        assert!(ClashKernelKind::parse("prerelease").is_err());
    }

    #[test]
    fn detects_kernel_kind_from_binary_path() {
        assert_eq!(
            ClashKernelKind::from_binary_path(Path::new("/bin/concord.exe")),
            ClashKernelKind::Concord
        );
        assert_eq!(
            ClashKernelKind::from_binary_path(Path::new("/bin/mihomo")),
            ClashKernelKind::Mihomo
        );
        assert_eq!(
            ClashKernelKind::from_binary_path(Path::new("C:\\bin\\clash-rs.exe")),
            ClashKernelKind::ClashRs
        );
        assert_eq!(
            ClashKernelKind::from_binary_path(Path::new("/usr/local/bin/meow")),
            ClashKernelKind::Meow
        );
    }

    #[test]
    fn parses_kernel_cli_versions() {
        assert_eq!(
            parse_kernel_version("Mihomo Meta v1.19.2 windows amd64 with go1.24.0"),
            "1.19.2"
        );
        assert_eq!(parse_kernel_version("clash-rs 0.13.0"), "0.13.0");
        assert_eq!(parse_kernel_version("meow 0.32.0"), "0.32.0");
    }

    #[test]
    fn builds_check_config_args_per_kernel() {
        let data = Path::new("data");
        let cfg = Path::new("cfg.yaml");
        assert_eq!(
            build_check_config_args(ClashKernelKind::Concord, data, cfg),
            vec!["-t", "-c", "cfg.yaml"]
        );
        assert_eq!(
            build_check_config_args(ClashKernelKind::Mihomo, data, cfg),
            vec!["-t", "-d", "data", "-f", "cfg.yaml"]
        );
        assert_eq!(
            build_check_config_args(ClashKernelKind::ClashRs, data, cfg),
            vec!["-t", "-d", "data", "-f", "cfg.yaml"]
        );
        assert_eq!(
            build_check_config_args(ClashKernelKind::Meow, data, cfg),
            vec!["-t", "-d", "data", "-f", "cfg.yaml"]
        );
    }

    #[test]
    fn invalid_custom_kernel_preserves_existing_managed_binary() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mio-mh-kernel-test-{nanos}-{}",
            std::process::id()
        ));
        let bin_dir = mio_os::storage::local_bin_dir(&dir);
        std::fs::create_dir_all(&bin_dir).unwrap();
        let existing = managed_binary_path(&dir.to_string_lossy(), ClashKernelKind::Concord);
        std::fs::write(&existing, b"existing-working-concord").unwrap();

        let bad_file = dir.join("not-a-kernel.bin");
        std::fs::write(&bad_file, b"corrupt binary payload").unwrap();

        let err = install_custom_kernel_path(
            &dir.to_string_lossy(),
            &bad_file.to_string_lossy(),
            "concord",
        )
        .unwrap_err();
        assert!(err.contains("not a valid Concord executable"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing-working-concord");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_release_asset_candidates_for_all_four_kernels() {
        assert_eq!(
            build_asset_candidates(ClashKernelKind::Concord, "v0.1.0+3", "windows", "amd64"),
            vec![
                "concord-v0.1.0.3-x86_64-pc-windows-msvc.zip",
                "concord-v0.1.0.3-x86_64-pc-windows-msvc.exe",
                "concord-v0.1.0+3-x86_64-pc-windows-msvc.zip",
                "concord-v0.1.0+3-x86_64-pc-windows-msvc.exe",
            ]
        );
        assert_eq!(
            build_asset_candidates(ClashKernelKind::Mihomo, "v1.19.34", "windows", "amd64"),
            vec![
                "mihomo-windows-amd64-v1.19.34.zip",
                "mihomo-windows-amd64-compatible-v1.19.34.zip",
                "mihomo-windows-amd64-v1-v1.19.34.zip",
            ]
        );
        assert!(build_asset_candidates(ClashKernelKind::ClashRs, "latest", "windows", "amd64").is_empty());
        assert_eq!(
            build_asset_candidates(ClashKernelKind::ClashRs, "v0.13.0", "windows", "amd64"),
            vec![
                "clash-rs-x86_64-pc-windows-msvc.exe",
                "clash-rs-x86_64-pc-windows-msvc-static-crt.exe",
            ]
        );
        assert_eq!(
            build_asset_candidates(ClashKernelKind::Meow, "v0.32.0", "windows", "amd64"),
            vec!["meow-v0.32.0-x86_64-pc-windows-msvc.zip"]
        );
    }
}
