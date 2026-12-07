use mio_os::archive::{
    KERNEL_CANCELLED_ERR, KernelProgressGuard, begin_kernel_progress, copy_adjacent_sidecars,
    create_staging_dir, download_with_mirror, extract_to_staging, fetch_github_atom_latest_tag,
    github_release_asset, is_archive_file_name, is_kernel_download_cancelled,
    remove_managed_kernel_and_sidecars, set_kernel_progress_phase, swap_staged_kernel,
};
use mio_os::process::{ConfigCheckResult, KernelInfo, cmd_no_window, find_in_path};
use std::path::{Path, PathBuf};

const OWNER_REPO: &str = "MetaCubeX/mihomo";

pub fn binary_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "mihomo.exe"
    } else {
        "mihomo"
    }
}

pub fn managed_binary_path(data_dir: &str) -> PathBuf {
    Path::new(data_dir).join("bin").join(binary_filename())
}

pub fn parse_mihomo_version(stdout: &str) -> String {
    // e.g. "Mihomo Meta v1.19.2 windows amd64 with go1.24.0 ..."
    for tok in stdout.split_whitespace() {
        let cleaned = tok.trim().trim_start_matches('v');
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

pub fn query_binary_version(bin_path: &Path) -> Option<String> {
    if !bin_path.is_file() {
        return None;
    }
    let output = cmd_no_window(bin_path).arg("-v").output().ok()?;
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
    Some(parse_mihomo_version(&combined))
}

pub fn detect_kernel(data_dir: &str) -> KernelInfo {
    let managed = managed_binary_path(data_dir);
    if let Some(version) = query_binary_version(&managed) {
        return KernelInfo {
            installed: true,
            version,
            path: managed.to_string_lossy().into_owned(),
            source: "managed".to_string(),
            supported: true,
            version_error: None,
        };
    }

    let sys_candidates: &[&str] = if cfg!(target_os = "windows") {
        &["mihomo.exe", "clash-meta.exe"]
    } else {
        &["mihomo", "clash-meta"]
    };

    if let Some(sys_bin) = find_in_path(sys_candidates)
        && let Some(version) = query_binary_version(&sys_bin)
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

pub fn check_config(bin_path: &str, data_dir: &str, config_yaml: &str) -> ConfigCheckResult {
    let data_root = Path::new(data_dir);
    if let Err(e) = std::fs::create_dir_all(data_root) {
        return ConfigCheckResult {
            ok: false,
            message: format!("Failed creating data directory: {e}"),
        };
    }

    let temp_file = data_root.join(format!("validate-mihomo-{}.yaml", std::process::id()));
    if let Err(e) = std::fs::write(&temp_file, config_yaml) {
        return ConfigCheckResult {
            ok: false,
            message: format!("Failed writing validation YAML: {e}"),
        };
    }

    let res = cmd_no_window(Path::new(bin_path))
        .args(["-t", "-d"])
        .arg(data_root)
        .arg("-f")
        .arg(&temp_file)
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
                        "mihomo configuration check failed".to_string()
                    } else {
                        msg
                    },
                }
            }
        }
        Err(e) => ConfigCheckResult {
            ok: false,
            message: format!("Failed executing mihomo -t: {e}"),
        },
    }
}

fn target_os_arch_ext() -> (&'static str, &'static str, &'static str) {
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
    let ext = if os == "windows" { ".zip" } else { ".gz" };
    (os, arch, ext)
}

fn mihomo_target_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["mihomo.exe", "clash-meta.exe"]
    } else {
        &["mihomo", "clash-meta"]
    }
}

fn install_bytes_staged(
    data_dir: &str,
    bytes: &[u8],
    hint_name: &str,
    source_file: Option<&Path>,
    update_progress: bool,
) -> Result<KernelInfo, String> {
    let bin_dir = Path::new(data_dir).join("bin");
    let canonical = binary_filename();
    let staging = create_staging_dir(&bin_dir)?;

    let staged_bin =
        extract_to_staging(bytes, hint_name, mihomo_target_names(), canonical, &staging.0)?;
    if let Some(src) = source_file
        && !is_archive_file_name(hint_name)
    {
        copy_adjacent_sidecars(src, &staging.0);
    }

    if update_progress {
        set_kernel_progress_phase("verifying", None);
    }
    let version = query_binary_version(&staged_bin)
        .ok_or_else(|| "Selected file is not a valid mihomo executable".to_string())?;

    let dest = swap_staged_kernel(&staging.0, &bin_dir, canonical)?;
    Ok(KernelInfo {
        installed: true,
        version,
        path: dest.to_string_lossy().into_owned(),
        source: "managed".to_string(),
        supported: true,
        version_error: None,
    })
}

pub fn install_latest_kernel(
    data_dir: &str,
    channel: &str,
    mirror: Option<&str>,
) -> Result<KernelInfo, String> {
    let _progress_guard = KernelProgressGuard;
    begin_kernel_progress("checking");

    let (os, arch, ext) = target_os_arch_ext();
    let platform_prefix = format!("mihomo-{os}-{arch}-");

    let (tag, asset_url, asset_name) = match github_release_asset(
        OWNER_REPO,
        "MioCat",
        channel,
        |name| {
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with(&platform_prefix) || !lower.ends_with(ext) {
                return 0;
            }
            if lower.contains("v1") || lower.contains("v2") || lower.contains("v3") {
                return 30;
            }
            if lower.contains("compatible") {
                return 80;
            }
            if lower.contains("go120") || lower.contains("go121") {
                return 40;
            }
            100
        },
    ) {
        Ok(found) => found,
        Err(_) => {
            if is_kernel_download_cancelled() {
                return Err(KERNEL_CANCELLED_ERR.to_string());
            }
            let tag = fetch_github_atom_latest_tag(OWNER_REPO, "MioCat")?;
            let compat = if os == "windows" && arch == "amd64" {
                "compatible-"
            } else {
                ""
            };
            let asset_name = format!("mihomo-{os}-{arch}-{compat}{tag}{ext}");
            let asset_url =
                format!("https://github.com/{OWNER_REPO}/releases/download/{tag}/{asset_name}");
            (tag, asset_url, asset_name)
        }
    };

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("downloading", Some(&tag));
    let bytes = download_with_mirror(&asset_url, "MioCat", mirror)?;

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
        let bytes =
            std::fs::read(staged).map_err(|e| format!("Failed reading staged file: {e}"))?;
        install_bytes_staged(data_dir, &bytes, original_name, None, false)
    })();

    let _ = std::fs::remove_file(staged);
    res
}

pub fn uninstall_kernel(data_dir: &str) -> Result<KernelInfo, String> {
    let bin_dir = Path::new(data_dir).join("bin");
    remove_managed_kernel_and_sidecars(&bin_dir, binary_filename())?;
    Ok(detect_kernel(data_dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_mihomo_cli_version() {
        assert_eq!(
            parse_mihomo_version("Mihomo Meta v1.19.2 windows amd64 with go1.24.0"),
            "1.19.2"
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
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let existing = managed_binary_path(&dir.to_string_lossy());
        std::fs::write(&existing, b"existing-working-mihomo").unwrap();

        let bad_file = dir.join("not-a-kernel.bin");
        std::fs::write(&bad_file, b"corrupt binary payload").unwrap();

        let err = install_custom_kernel_path(
            &dir.to_string_lossy(),
            &bad_file.to_string_lossy(),
        )
        .unwrap_err();
        assert!(err.contains("not a valid mihomo executable"));
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing-working-mihomo");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
