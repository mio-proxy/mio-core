use crate::version::validate_singbox_version;
use mio_os::archive::{
    KERNEL_CANCELLED_ERR, KernelProgressGuard, begin_kernel_progress, download_with_mirror,
    fetch_github_atom_latest_tag, github_release_asset, install_archive_or_binary_bytes,
    is_kernel_download_cancelled, set_kernel_progress_phase,
};
use mio_os::process::{ConfigCheckResult, KernelInfo, cmd_no_window, find_in_path};
use std::path::{Path, PathBuf};

const OWNER_REPO: &str = "SagerNet/sing-box";

pub fn binary_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "sing-box.exe"
    } else {
        "sing-box"
    }
}

pub fn managed_binary_path(data_dir: &str) -> PathBuf {
    Path::new(data_dir).join("bin").join(binary_filename())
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
    Some(parse_version_text(&combined))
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
    let managed = managed_binary_path(data_dir);
    if let Some(version) = query_binary_version(&managed) {
        return kernel_info_from_bin(&managed, "managed", version);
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

pub fn check_config(bin_path: &str, data_dir: &str, config_json: &str) -> ConfigCheckResult {
    let data_root = Path::new(data_dir);
    if let Err(e) = std::fs::create_dir_all(data_root) {
        return ConfigCheckResult {
            ok: false,
            message: format!("Failed creating data directory: {e}"),
        };
    }

    let temp_file = data_root.join(format!("validate-{}.json", std::process::id()));
    if let Err(e) = std::fs::write(&temp_file, config_json) {
        return ConfigCheckResult {
            ok: false,
            message: format!("Failed writing validation config: {e}"),
        };
    }

    let res = cmd_no_window(Path::new(bin_path))
        .args(["check", "-c"])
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

pub fn install_latest_kernel(
    data_dir: &str,
    channel: &str,
    mirror: Option<&str>,
) -> Result<KernelInfo, String> {
    let _progress_guard = KernelProgressGuard;
    begin_kernel_progress("checking");

    let (os, arch, ext) = target_asset_suffix();
    let expected_suffix = format!("-{os}-{arch}.{ext}");

    let (tag, asset_url, asset_name) = match github_release_asset(
        OWNER_REPO,
        "MioBox",
        channel,
        |name| {
            if name.ends_with(&expected_suffix)
                && !name.contains("legacy")
                && !name.contains("v8")
                && !name.contains("with_")
            {
                100
            } else if name.ends_with(&expected_suffix)
                && !name.contains("legacy")
                && !name.contains("v8")
            {
                80
            } else {
                0
            }
        },
    ) {
        Ok(found) => found,
        Err(_) => {
            if is_kernel_download_cancelled() {
                return Err(KERNEL_CANCELLED_ERR.to_string());
            }
            let tag = fetch_github_atom_latest_tag(OWNER_REPO, "MioBox")?;
            let ver = tag.trim_start_matches('v');
            let asset_name = format!("sing-box-{ver}-{os}-{arch}.{ext}");
            let asset_url =
                format!("https://github.com/{OWNER_REPO}/releases/download/{tag}/{asset_name}");
            (tag, asset_url, asset_name)
        }
    };

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("downloading", Some(&tag));
    let bytes = download_with_mirror(&asset_url, "MioBox", mirror)?;

    if is_kernel_download_cancelled() {
        return Err(KERNEL_CANCELLED_ERR.to_string());
    }

    set_kernel_progress_phase("extracting", Some(&tag));
    let dest = managed_binary_path(data_dir);
    let target_bin = binary_filename();
    install_archive_or_binary_bytes(&bytes, &asset_name, &[target_bin], &dest)?;

    set_kernel_progress_phase("verifying", Some(&tag));
    let info = detect_kernel(data_dir);
    if !info.installed {
        return Err("Extracted sing-box binary could not be verified".to_string());
    }
    Ok(info)
}

pub fn install_custom_kernel_path(data_dir: &str, source_path: &str) -> Result<KernelInfo, String> {
    let trimmed = source_path.trim().trim_matches('"').trim_matches('\'');
    let src = Path::new(trimmed);
    if trimmed.is_empty() || !src.is_file() {
        return Err(format!("File not found: {source_path}"));
    }

    let bytes = std::fs::read(src).map_err(|e| format!("Read failed: {e}"))?;
    let dest = managed_binary_path(data_dir);
    let target_bin = binary_filename();
    install_archive_or_binary_bytes(&bytes, trimmed, &[target_bin], &dest)?;

    let version = query_binary_version(&dest).ok_or_else(|| {
        let _ = std::fs::remove_file(&dest);
        "Selected file is not a valid sing-box executable".to_string()
    })?;

    Ok(kernel_info_from_bin(&dest, "managed", version))
}

pub fn install_custom_kernel_staged(
    data_dir: &str,
    staged_path: &str,
    original_name: &str,
) -> Result<KernelInfo, String> {
    let dest = managed_binary_path(data_dir);
    let staged = Path::new(staged_path);
    let target_bin = binary_filename();

    let res = (|| -> Result<KernelInfo, String> {
        let bytes = std::fs::read(staged).map_err(|e| format!("Failed reading staged file: {e}"))?;
        install_archive_or_binary_bytes(&bytes, original_name, &[target_bin], &dest)?;

        let version = query_binary_version(&dest).ok_or_else(|| {
            let _ = std::fs::remove_file(&dest);
            "Picked file is not a valid sing-box executable".to_string()
        })?;

        Ok(kernel_info_from_bin(&dest, "managed", version))
    })();

    let _ = std::fs::remove_file(staged);
    res
}

pub fn uninstall_kernel(data_dir: &str) -> Result<KernelInfo, String> {
    let dest = managed_binary_path(data_dir);
    if dest.exists() {
        std::fs::remove_file(&dest)
            .map_err(|e| format!("Failed removing managed kernel: {e}"))?;
    }
    Ok(detect_kernel(data_dir))
}
