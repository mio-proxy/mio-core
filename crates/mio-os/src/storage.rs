use serde::Serialize;
use std::path::{Path, PathBuf};

pub const PORTABLE_MARKER_FILE: &str = ".mio_portable_data";

pub fn local_dir(root: &Path) -> PathBuf {
    root.join("local")
}

pub fn local_bin_dir(root: &Path) -> PathBuf {
    local_dir(root).join("bin")
}

pub fn local_runtime_dir(root: &Path) -> PathBuf {
    local_dir(root).join("runtime")
}

pub fn local_cache_dir(root: &Path) -> PathBuf {
    local_dir(root).join("cache")
}

pub fn local_logs_dir(root: &Path) -> PathBuf {
    local_dir(root).join("logs")
}

pub fn local_helper_dir(root: &Path) -> PathBuf {
    local_dir(root).join("helper")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataDirInfo {
    pub active_dir: String,
    pub default_dir: String,
    pub portable_dir: String,
    pub is_portable: bool,
    pub can_toggle_portable: bool,
}

#[cfg(not(target_os = "android"))]
fn is_dev_or_test_exe_dir(dir: &Path) -> bool {
    let norm = dir.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    norm.contains("\\target\\")
        || norm.contains("\\.nsh\\")
        || norm.ends_with("\\deps")
        || norm.contains(".app\\contents\\macos")
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(
        ".mio_write_probe_{}_{}",
        std::process::id(),
        crate::archive::current_unix_ms()
    ));
    match std::fs::write(&probe, b"1") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

pub fn get_data_dir_info(default_data_dir: &str) -> DataDirInfo {
    let default_trimmed = default_data_dir.trim().to_string();
    #[cfg(target_os = "android")]
    {
        DataDirInfo {
            active_dir: default_trimmed.clone(),
            default_dir: default_trimmed,
            portable_dir: String::new(),
            is_portable: false,
            can_toggle_portable: false,
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let Some(exe_dir) = resolve_exe_dir() else {
            return DataDirInfo {
                active_dir: default_trimmed.clone(),
                default_dir: default_trimmed,
                portable_dir: String::new(),
                is_portable: false,
                can_toggle_portable: false,
            };
        };

        let marker_path = exe_dir.join(PORTABLE_MARKER_FILE);
        let portable_dir = exe_dir.join("data");
        let portable_dir_str = portable_dir.to_string_lossy().to_string();
        let is_portable = marker_path.is_file();
        let can_toggle_portable = if is_dev_or_test_exe_dir(&exe_dir) {
            is_portable
        } else {
            is_dir_writable(&exe_dir)
        };

        let active_dir = if is_portable {
            portable_dir_str.clone()
        } else {
            default_trimmed.clone()
        };

        DataDirInfo {
            active_dir,
            default_dir: default_trimmed,
            portable_dir: portable_dir_str,
            is_portable,
            can_toggle_portable,
        }
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating dir '{}': {e}", dst.display()))?;
    let entries = std::fs::read_dir(src)
        .map_err(|e| format!("Failed listing dir '{}': {e}", src.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == PORTABLE_MARKER_FILE || name_str.ends_with(".tmp") || name_str.ends_with(".lock") {
            continue;
        }
        let target = dst.join(&name);
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            std::fs::copy(&path, &target)
                .map_err(|e| format!("Failed copying '{}': {e}", path.display()))?;
        }
    }
    Ok(())
}

pub fn migrate_user_data(src_root: &Path, dst_root: &Path) -> Result<(), String> {
    if src_root == dst_root || !src_root.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dst_root)
        .map_err(|e| format!("Failed creating '{}': {e}", dst_root.display()))?;
    let src_profiles = src_root.join("profiles");
    if src_profiles.is_dir() {
        copy_dir_recursive(&src_profiles, &dst_root.join("profiles"))?;
    }
    for file in ["preferences.json", "profiles.json"] {
        let src_file = src_root.join(file);
        if src_file.is_file() {
            std::fs::copy(&src_file, dst_root.join(file))
                .map_err(|e| format!("Failed copying '{file}': {e}"))?;
        }
    }

    let src_local = local_dir(src_root);
    let dst_local = local_dir(dst_root);
    let src_bin = local_bin_dir(src_root);
    if src_bin.is_dir() {
        copy_dir_recursive(&src_bin, &local_bin_dir(dst_root))?;
    }
    for file in ["locals.json", "cloud_sync.json"] {
        let src_file = src_local.join(file);
        if src_file.is_file() {
            std::fs::create_dir_all(&dst_local)
                .map_err(|e| format!("Failed creating '{}': {e}", dst_local.display()))?;
            std::fs::copy(&src_file, dst_local.join(file))
                .map_err(|e| format!("Failed copying 'local/{file}': {e}"))?;
        }
    }
    Ok(())
}

pub fn set_portable_mode(
    enable: bool,
    default_data_dir: &str,
    app_slug: &str,
) -> Result<DataDirInfo, String> {
    let info = get_data_dir_info(default_data_dir);
    let exe_dir = resolve_exe_dir().ok_or_else(|| "Unable to resolve executable directory".to_string())?;
    let marker_path = exe_dir.join(PORTABLE_MARKER_FILE);
    let src_root = PathBuf::from(&info.active_dir);
    let dst_root = if enable {
        exe_dir.join("data")
    } else {
        PathBuf::from(default_data_dir)
    };

    if enable {
        if !is_dir_writable(&exe_dir) {
            return Err("Executable directory is not writable for portable mode".to_string());
        }
        migrate_user_data(&src_root, &dst_root)?;
        std::fs::write(&marker_path, "true")
            .map_err(|e| format!("Failed writing portable marker: {e}"))?;
    } else {
        migrate_user_data(&src_root, &dst_root)?;
        if marker_path.exists() {
            std::fs::remove_file(&marker_path)
                .map_err(|e| format!("Failed removing portable marker: {e}"))?;
        }
    }

    let _ = crate::helper::delete_task(app_slug, &src_root.to_string_lossy());

    Ok(get_data_dir_info(default_data_dir))
}

pub fn ensure_data_dir(dir_path: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir_path)
        .map_err(|e| format!("Failed creating directory '{dir_path}': {e}"))
}

pub fn read_data_file(file_path: &str) -> Result<Option<String>, String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Ok(None);
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("Failed reading '{file_path}': {e}"))
}

pub fn write_data_file(file_path: &str, content: &str) -> Result<(), String> {
    let path = Path::new(file_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent for '{file_path}': {e}"))?;
    }
    std::fs::write(path, content).map_err(|e| format!("Failed writing '{file_path}': {e}"))
}

pub fn remove_data_file(file_path: &str) -> Result<bool, String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(path).map_err(|e| format!("Failed removing '{file_path}': {e}"))?;
    Ok(true)
}

pub fn clear_app_logs_files(data_dir: &str) -> Result<u32, String> {
    let root = Path::new(data_dir);
    if !root.exists() {
        return Ok(0);
    }
    let mut removed = 0u32;
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if (name.starts_with("crash-") && name.ends_with(".log")) || name.ends_with(".log") {
                    if std::fs::remove_file(&path).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    let logs_dir = local_logs_dir(root);
    if logs_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&logs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && std::fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mio-storage-test-{label}-{}-{}",
            std::process::id(),
            crate::archive::current_unix_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrate_and_clear_logs_round_trip() {
        let root = temp_dir("roundtrip");
        let src = root.join("src_data");
        let dst = root.join("dst_data");
        ensure_data_dir(&src.join("profiles").to_string_lossy()).unwrap();
        ensure_data_dir(&local_bin_dir(&src).to_string_lossy()).unwrap();
        ensure_data_dir(&local_logs_dir(&src).to_string_lossy()).unwrap();

        write_data_file(&src.join("preferences.json").to_string_lossy(), "{}").unwrap();
        write_data_file(&local_dir(&src).join("locals.json").to_string_lossy(), "{\"theme\":\"dark\"}").unwrap();
        write_data_file(&local_dir(&src).join("cloud_sync.json").to_string_lossy(), "{\"activeProvider\":1}").unwrap();
        write_data_file(&src.join("profiles.json").to_string_lossy(), "[]").unwrap();
        write_data_file(&src.join("profiles/a.json").to_string_lossy(), "{\"ok\":true}").unwrap();
        write_data_file(&local_bin_dir(&src).join("tool.bin").to_string_lossy(), "bin").unwrap();
        write_data_file(&src.join("crash-2026.log").to_string_lossy(), "err").unwrap();
        write_data_file(&local_logs_dir(&src).join("app.log").to_string_lossy(), "log").unwrap();

        migrate_user_data(&src, &dst).unwrap();
        assert_eq!(
            read_data_file(&dst.join("profiles/a.json").to_string_lossy()).unwrap(),
            Some("{\"ok\":true}".to_string())
        );
        assert!(local_bin_dir(&dst).join("tool.bin").is_file());
        assert_eq!(
            read_data_file(&local_dir(&dst).join("locals.json").to_string_lossy()).unwrap(),
            Some("{\"theme\":\"dark\"}".to_string())
        );
        assert_eq!(
            read_data_file(&local_dir(&dst).join("cloud_sync.json").to_string_lossy()).unwrap(),
            Some("{\"activeProvider\":1}".to_string())
        );
        assert!(!dst.join("crash-2026.log").exists());

        let cleared = clear_app_logs_files(&src.to_string_lossy()).unwrap();
        assert_eq!(cleared, 2);
        assert!(!src.join("crash-2026.log").exists());
        assert!(!local_logs_dir(&src).join("app.log").exists());

        assert!(remove_data_file(&dst.join("preferences.json").to_string_lossy()).unwrap());
        assert!(!remove_data_file(&dst.join("preferences.json").to_string_lossy()).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }
}
