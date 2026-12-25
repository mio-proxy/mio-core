use crate::version::validate_singbox_version;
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

const OFFICIAL_OWNER_REPO: &str = "SagerNet/sing-box";
const REF1ND_OWNER_REPO: &str = "reF1nd/sing-box-releases";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SingBoxKernelType {
    OfficialStable,
    OfficialPrerelease,
    Ref1ndStable,
    Ref1ndPrerelease,
}

fn parse_kernel_type(kernel_type: &str) -> Result<SingBoxKernelType, String> {
    match kernel_type {
        "stable" => Ok(SingBoxKernelType::OfficialStable),
        "prerelease" => Ok(SingBoxKernelType::OfficialPrerelease),
        "ref1nd-stable" => Ok(SingBoxKernelType::Ref1ndStable),
        "ref1nd-prerelease" => Ok(SingBoxKernelType::Ref1ndPrerelease),
        other => Err(format!("Unsupported sing-box kernel type: {other}")),
    }
}

fn supports_x64_v3() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("bmi1")
            && std::arch::is_x86_feature_detected!("bmi2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("lzcnt")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

fn is_likely_musl_linux() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    Path::new("/etc/alpine-release").exists()
        || Path::new("/lib/ld-musl-x86_64.so.1").exists()
        || Path::new("/lib/ld-musl-aarch64.so.1").exists()
}

fn build_official_asset_candidates(tag: &str, os: &str, arch: &str, ext: &str) -> Vec<String> {
    let ver = tag.trim_start_matches(['v', 'V']);
    vec![format!("sing-box-{ver}-{os}-{arch}.{ext}")]
}

fn build_linux_ref1nd_candidates(
    version: &str,
    primary_arch: &str,
    fallback_arch: Option<&str>,
    preferred_libc: &str,
    alternate_libc: &str,
) -> Vec<String> {
    let mut out = vec![
        format!("sing-box-{version}-linux-{primary_arch}-{preferred_libc}.tar.gz"),
        format!("sing-box-{version}-linux-{primary_arch}-purego.tar.gz"),
        format!("sing-box-{version}-linux-{primary_arch}-{alternate_libc}.tar.gz"),
    ];
    if let Some(fb) = fallback_arch {
        out.push(format!("sing-box-{version}-linux-{fb}-{preferred_libc}.tar.gz"));
        out.push(format!("sing-box-{version}-linux-{fb}-purego.tar.gz"));
        out.push(format!("sing-box-{version}-linux-{fb}-{alternate_libc}.tar.gz"));
    }
    out
}

fn build_ref1nd_asset_candidates(
    tag: &str,
    os: &str,
    arch: &str,
    prefer_v3: bool,
    prefer_musl: bool,
) -> Vec<String> {
    let version = tag.trim_start_matches(['v', 'V']);
    match (os, arch) {
        ("windows", "amd64") => {
            if prefer_v3 {
                vec![
                    format!("sing-box-{version}-windows-amd64v3.zip"),
                    format!("sing-box-{version}-windows-amd64.zip"),
                ]
            } else {
                vec![
                    format!("sing-box-{version}-windows-amd64.zip"),
                    format!("sing-box-{version}-windows-amd64v3.zip"),
                ]
            }
        }
        ("windows", "arm64") => vec![format!("sing-box-{version}-windows-arm64.zip")],
        ("darwin", "amd64") => {
            if prefer_v3 {
                vec![
                    format!("sing-box-{version}-darwin-amd64v3.tar.gz"),
                    format!("sing-box-{version}-darwin-amd64.tar.gz"),
                ]
            } else {
                vec![
                    format!("sing-box-{version}-darwin-amd64.tar.gz"),
                    format!("sing-box-{version}-darwin-amd64v3.tar.gz"),
                ]
            }
        }
        ("darwin", "arm64") => vec![format!("sing-box-{version}-darwin-arm64.tar.gz")],
        ("linux", "amd64") => {
            let preferred_libc = if prefer_musl { "musl" } else { "glibc" };
            let alternate_libc = if prefer_musl { "glibc" } else { "musl" };
            let (primary, fallback) = if prefer_v3 {
                ("amd64v3", Some("amd64"))
            } else {
                ("amd64", Some("amd64v3"))
            };
            build_linux_ref1nd_candidates(version, primary, fallback, preferred_libc, alternate_libc)
        }
        ("linux", "arm64") => {
            let preferred_libc = if prefer_musl { "musl" } else { "glibc" };
            let alternate_libc = if prefer_musl { "glibc" } else { "musl" };
            build_linux_ref1nd_candidates(version, "arm64", None, preferred_libc, alternate_libc)
        }
        _ => Vec::new(),
    }
}

fn extract_semver_for_gate(tag: &str) -> &str {
    let stripped = tag.trim().trim_start_matches(['v', 'V']);
    if stripped.len() > "-reF1nd".len()
        && stripped[stripped.len() - "-reF1nd".len()..].eq_ignore_ascii_case("-ref1nd")
    {
        &stripped[..stripped.len() - "-reF1nd".len()]
    } else {
        stripped
    }
}

pub fn binary_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "sing-box.exe"
    } else {
        "sing-box"
    }
}

pub fn managed_binary_path(data_dir: &str) -> PathBuf {
    mio_os::storage::local_bin_dir(Path::new(data_dir)).join(binary_filename())
}

pub fn parse_version_text(stdout: &str) -> String {
    for token_pair in stdout.split_whitespace().collect::<Vec<_>>().windows(2) {
        if token_pair[0].eq_ignore_ascii_case("version") {
            let candidate = token_pair[1].trim();
            if !candidate.is_empty() {
                return candidate.chars().take(48).collect();
            }
        }
    }
    stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(40).collect())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn query_binary_version(bin_path: &Path) -> Option<String> {
    if !bin_path.is_file() {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, SystemTime, String)>>> = OnceLock::new();
    let meta_key = std::fs::metadata(bin_path)
        .ok()
        .and_then(|m| Some((m.len(), m.modified().ok()?)));
    if let Some((len, mtime)) = meta_key
        && let Ok(guard) = CACHE.get_or_init(Default::default).lock()
        && let Some((cached_len, cached_mtime, cached_ver)) = guard.get(bin_path)
        && *cached_len == len
        && *cached_mtime == mtime
    {
        return Some(cached_ver.clone());
    }
    let output = cmd_no_window(bin_path).arg("version").output().ok()?;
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
    let version = parse_version_text(&combined);
    if let Some((len, mtime)) = meta_key
        && let Ok(mut guard) = CACHE.get_or_init(Default::default).lock()
    {
        guard.insert(bin_path.to_path_buf(), (len, mtime, version.clone()));
    }
    Some(version)
}

fn kernel_info_from_bin(bin_path: &Path, source: &str, version: String) -> KernelInfo {
    let check = validate_singbox_version(&version);
    KernelInfo {
        installed: true,
        version,
        path: bin_path.to_string_lossy().into_owned(),
        source: source.to_string(),
        supported: check.is_ok(),
        version_error: check.err(),
    }
}

pub fn detect_kernel(data_dir: &str) -> KernelInfo {
    #[cfg(target_os = "android")]
    {
        let _ = data_dir;
        if let Some(version) = crate::android_core::embedded_version() {
            let check = validate_singbox_version(&version);
            return KernelInfo {
                installed: true,
                version,
                path: "libmio_singbox.so".to_string(),
                source: "builtin".to_string(),
                supported: check.is_ok(),
                version_error: check.err(),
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
        let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
        let _ = promote_builtin_kernel_if_needed(&bin_dir, binary_filename());

        let managed = managed_binary_path(data_dir);
        if let Some(version) = query_binary_version(&managed) {
            let source = if is_promoted_builtin_kernel(&bin_dir, binary_filename()) {
                "builtin"
            } else {
                "managed"
            };
            return kernel_info_from_bin(&managed, source, version);
        }

        if let Some(sys_bin) = find_in_path(&[binary_filename()])
            && let Some(version) = query_binary_version(&sys_bin)
        {
            return kernel_info_from_bin(&sys_bin, "system", version);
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

pub fn check_config(bin_path: &str, data_dir: &str, config_json: &str) -> ConfigCheckResult {
    #[cfg(target_os = "android")]
    {
        let _ = bin_path;
        return match crate::android_core::check_config(config_json, data_dir) {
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

        let temp_file = runtime_dir.join(format!("validate-{}.json", std::process::id()));
        if let Err(e) = std::fs::write(&temp_file, config_json) {
            return ConfigCheckResult {
                ok: false,
                message: format!("Failed writing validation config: {e}"),
            };
        }

        let res = cmd_no_window(Path::new(bin_path))
            .args(["check", "-c"])
            .arg(&temp_file)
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
                    let msg = if !err.trim().is_empty() {
                        err.trim().to_string()
                    } else {
                        String::from_utf8_lossy(&out.stdout).trim().to_string()
                    };
                    ConfigCheckResult {
                        ok: false,
                        message: if msg.is_empty() {
                            "Configuration check failed".to_string()
                        } else {
                            msg
                        },
                    }
                }
            }
            Err(e) => ConfigCheckResult {
                ok: false,
                message: format!("Failed executing sing-box check: {e}"),
            },
        }
    }
}

fn target_asset_suffix() -> (&'static str, &'static str, &'static str) {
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
    let ext = if os == "windows" { "zip" } else { "tar.gz" };
    (os, arch, ext)
}

fn install_bytes_staged(
    data_dir: &str,
    bytes: &[u8],
    hint_name: &str,
    source_file: Option<&Path>,
    update_progress: bool,
) -> Result<KernelInfo, String> {
    let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
    let target_bin = binary_filename();
    let staging = create_staging_dir(&bin_dir)?;

    let staged_bin = extract_to_staging(bytes, hint_name, &[target_bin], target_bin, &staging.0)?;
    if let Some(src) = source_file
        && !is_archive_file_name(hint_name)
    {
        copy_adjacent_sidecars(src, &staging.0);
    }

    if update_progress {
        set_kernel_progress_phase("verifying", None);
    }
    let version = query_binary_version(&staged_bin)
        .ok_or_else(|| "Selected file is not a valid sing-box executable".to_string())?;
    validate_singbox_version(&version)?;

    let dest = swap_staged_kernel(&staging.0, &bin_dir, target_bin)?;
    clear_builtin_kernel_marker(&bin_dir, target_bin);
    Ok(kernel_info_from_bin(&dest, "managed", version))
}

fn resolve_singbox_latest_asset(
    kernel_type: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<(String, String, String), String> {
    let (os, arch, ext) = target_asset_suffix();
    let parsed_type = parse_kernel_type(kernel_type)?;
    let (owner_repo, want_prerelease, is_ref1nd) = match parsed_type {
        SingBoxKernelType::OfficialStable => (OFFICIAL_OWNER_REPO, false, false),
        SingBoxKernelType::OfficialPrerelease => (OFFICIAL_OWNER_REPO, true, false),
        SingBoxKernelType::Ref1ndStable => (REF1ND_OWNER_REPO, false, true),
        SingBoxKernelType::Ref1ndPrerelease => (REF1ND_OWNER_REPO, true, true),
    };
    let prefer_v3 = supports_x64_v3();
    let prefer_musl = is_likely_musl_linux();

    let (tag, asset_url, asset_name) = resolve_latest_github_release_asset(
        owner_repo,
        want_prerelease,
        "MioBox",
        mirror_mode,
        4,
        |tag| {
            if is_ref1nd {
                build_ref1nd_asset_candidates(tag, os, arch, prefer_v3, prefer_musl)
            } else {
                build_official_asset_candidates(tag, os, arch, ext)
            }
        },
    )?;

    validate_singbox_version(extract_semver_for_gate(&tag))?;
    Ok((tag, asset_url, asset_name))
}

pub fn check_latest_kernel(
    data_dir: &str,
    kernel_type: &str,
    mirror_mode: DownloadMirrorMode,
) -> Result<KernelLatestCheckResult, String> {
    let current = detect_kernel(data_dir);
    let (tag, _asset_url, asset_name) = resolve_singbox_latest_asset(kernel_type, mirror_mode)?;
    let latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    let has_update = !current.installed || kernel_versions_differ(&current.version, &latest_version);
    Ok(KernelLatestCheckResult {
        kernel_type: kernel_type.to_string(),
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
    let _progress_guard = KernelProgressGuard;
    begin_kernel_progress("checking");

    let (tag, asset_url, asset_name) = resolve_singbox_latest_asset(kernel_type, mirror_mode)?;

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("downloading", Some(&tag));
    let bytes = download_with_mirror(&asset_url, "MioBox", mirror_mode)?;

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("extracting", Some(&tag));
    install_bytes_staged(data_dir, &bytes, &asset_name, None, true)
}

pub fn install_custom_kernel_path(data_dir: &str, source_path: &str) -> Result<KernelInfo, String> {
    let trimmed = source_path.trim().trim_matches('"').trim_matches('\'');
    let src = Path::new(trimmed);
    if trimmed.is_empty() || !src.is_file() {
        return Err(format!("File not found: {source_path}"));
    }

    let bytes = std::fs::read(src).map_err(|e| format!("Read failed: {e}"))?;
    install_bytes_staged(data_dir, &bytes, trimmed, Some(src), false)
}

pub fn install_custom_kernel_staged(
    data_dir: &str,
    staged_path: &str,
    original_name: &str,
) -> Result<KernelInfo, String> {
    let staged = Path::new(staged_path);
    let res = (|| -> Result<KernelInfo, String> {
        let bytes = std::fs::read(staged).map_err(|e| format!("Failed reading staged file: {e}"))?;
        install_bytes_staged(data_dir, &bytes, original_name, None, false)
    })();

    let _ = std::fs::remove_file(staged);
    res
}

pub fn uninstall_kernel(data_dir: &str) -> Result<KernelInfo, String> {
    let bin_dir = mio_os::storage::local_bin_dir(Path::new(data_dir));
    clear_builtin_kernel_marker(&bin_dir, binary_filename());
    remove_managed_kernel_and_sidecars(&bin_dir, binary_filename())?;
    Ok(detect_kernel(data_dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn invalid_custom_kernel_preserves_existing_managed_binary() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mio-sb-kernel-test-{nanos}-{}",
            std::process::id()
        ));
        let bin_dir = mio_os::storage::local_bin_dir(&dir);
        std::fs::create_dir_all(&bin_dir).unwrap();
        let existing = managed_binary_path(&dir.to_string_lossy());
        std::fs::write(&existing, b"existing-working-singbox").unwrap();

        let bad_file = dir.join("not-a-kernel.bin");
        std::fs::write(&bad_file, b"corrupt binary payload").unwrap();

        let err = install_custom_kernel_path(
            &dir.to_string_lossy(),
            &bad_file.to_string_lossy(),
        )
        .unwrap_err();
        assert!(err.contains("not a valid sing-box executable"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing-working-singbox");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_singbox_kernel_types_and_builds_ref1nd_candidates() {
        assert_eq!(
            parse_kernel_type("stable"),
            Ok(SingBoxKernelType::OfficialStable)
        );
        assert_eq!(
            parse_kernel_type("prerelease"),
            Ok(SingBoxKernelType::OfficialPrerelease)
        );
        assert_eq!(
            parse_kernel_type("ref1nd-stable"),
            Ok(SingBoxKernelType::Ref1ndStable)
        );
        assert_eq!(
            parse_kernel_type("ref1nd-prerelease"),
            Ok(SingBoxKernelType::Ref1ndPrerelease)
        );
        assert!(parse_kernel_type("legacy-alias").is_err());

        assert_eq!(
            build_official_asset_candidates("v1.14.9", "windows", "amd64", "zip"),
            vec!["sing-box-1.14.9-windows-amd64.zip"]
        );

        assert_eq!(
            build_ref1nd_asset_candidates("v1.14.9-reF1nd", "windows", "amd64", true, false),
            vec![
                "sing-box-1.14.9-reF1nd-windows-amd64v3.zip",
                "sing-box-1.14.9-reF1nd-windows-amd64.zip",
            ]
        );
        assert_eq!(
            build_ref1nd_asset_candidates("v1.14.9-reF1nd", "windows", "amd64", false, false),
            vec![
                "sing-box-1.14.9-reF1nd-windows-amd64.zip",
                "sing-box-1.14.9-reF1nd-windows-amd64v3.zip",
            ]
        );
    }

    #[test]
    fn extracts_semver_from_ref1nd_tags_for_version_gate() {
        assert_eq!(extract_semver_for_gate("v1.14.9-reF1nd"), "1.14.9");
        assert!(validate_singbox_version(extract_semver_for_gate("v1.14.9-reF1nd")).is_ok());
        assert!(validate_singbox_version(extract_semver_for_gate("v1.13.9-reF1nd")).is_err());
    }
}
