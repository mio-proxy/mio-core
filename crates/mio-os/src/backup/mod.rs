//! Portable `.zip` backup and WebDAV / S3 cloud synchronization aligned with `mioclip`.

pub mod archive;
pub mod config;
pub mod s3;
pub mod webdav;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::Serialize;

use archive::{
    BackupPreview, BackupRestoreReport, BackupSummary, create_backup_bytes,
    default_backup_filename, inspect_backup_bytes, now_millis, restore_backup_bytes,
};
use config::{
    CloudSyncConfig, CloudSyncProvider, CloudSyncPublicConfig, SaveCloudSyncInput, load_from,
    save_to,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudTestReport {
    pub ok: bool,
    pub provider: u8,
    pub remote_exists: bool,
    pub remote_bytes: Option<u64>,
    pub target_url: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudUploadReport {
    pub provider: u8,
    pub remote_url: String,
    pub summary: BackupSummary,
    pub synced_at_ms: u64,
}

static DIRECT_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .build()
        .new_agent()
});

static PROXIED_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .build()
        .new_agent()
});

pub(crate) fn agent_for(url: &str) -> &'static ureq::Agent {
    if url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_owned()))
        .is_some_and(|h| h == "127.0.0.1" || h == "localhost" || h == "::1")
    {
        &DIRECT_AGENT
    } else {
        &PROXIED_AGENT
    }
}

struct PendingCloudBackup {
    app_slug: String,
    bytes: Vec<u8>,
    preview: BackupPreview,
}

static PENDING_CLOUD: LazyLock<Mutex<HashMap<String, PendingCloudBackup>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cache_key(data_dir: &Path, app_slug: &str) -> String {
    format!("{}:{}", app_slug, data_dir.display())
}

pub fn load_public_config(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
) -> Result<CloudSyncPublicConfig, String> {
    Ok(load_from(data_dir, app_slug, app_name).to_public(app_slug, app_name))
}

pub fn save_config(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: SaveCloudSyncInput,
) -> Result<CloudSyncPublicConfig, String> {
    let mut cfg = load_from(data_dir, app_slug, app_name);
    cfg.apply_input(input, app_slug, app_name)?;
    save_to(data_dir, &cfg)?;
    Ok(cfg.to_public(app_slug, app_name))
}

pub fn export_local(
    data_dir: &Path,
    app_slug: &str,
    app_version: &str,
    dest_path: &Path,
) -> Result<BackupSummary, String> {
    let (bytes, mut summary) = create_backup_bytes(data_dir, app_slug, app_version)?;
    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating export directory '{}': {e}", parent.display()))?;
    }
    std::fs::write(dest_path, &bytes)
        .map_err(|e| format!("Failed writing backup archive '{}': {e}", dest_path.display()))?;
    summary.saved_path = Some(dest_path.to_string_lossy().into_owned());
    Ok(summary)
}

pub fn inspect_local(expected_app_slug: &str, zip_path: &Path) -> Result<BackupPreview, String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("Failed reading backup file '{}': {e}", zip_path.display()))?;
    if meta.len() > archive::MAX_BACKUP_BYTES {
        return Err("Backup archive exceeds 64 MB limit".into());
    }
    let bytes = std::fs::read(zip_path)
        .map_err(|e| format!("Failed reading backup file '{}': {e}", zip_path.display()))?;
    inspect_backup_bytes(expected_app_slug, "local", &bytes)
}

pub fn restore_local(
    data_dir: &Path,
    expected_app_slug: &str,
    zip_path: &Path,
) -> Result<BackupRestoreReport, String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("Failed reading backup file '{}': {e}", zip_path.display()))?;
    if meta.len() > archive::MAX_BACKUP_BYTES {
        return Err("Backup archive exceeds 64 MB limit".into());
    }
    let bytes = std::fs::read(zip_path)
        .map_err(|e| format!("Failed reading backup file '{}': {e}", zip_path.display()))?;
    restore_backup_bytes(data_dir, expected_app_slug, &bytes)
}

fn load_and_merge_input(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<CloudSyncConfig, String> {
    let mut cfg = load_from(data_dir, app_slug, app_name);
    if let Some(inp) = input {
        cfg.apply_input(inp, app_slug, app_name)?;
    }
    Ok(cfg)
}

pub fn test_cloud(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<CloudTestReport, String> {
    let cfg = load_and_merge_input(data_dir, app_slug, app_name, input)?;
    match cfg.active_provider {
        CloudSyncProvider::WebDav => webdav::test_connection(&cfg.webdav, app_slug, app_name),
        CloudSyncProvider::S3 => s3::test_connection(&cfg.s3, app_slug, app_name),
    }
}

pub fn upload_cloud(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    app_version: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<CloudUploadReport, String> {
    let mut cfg = load_and_merge_input(data_dir, app_slug, app_name, input)?;
    let (bytes, summary) = create_backup_bytes(data_dir, app_slug, app_version)?;
    let remote_url = match cfg.active_provider {
        CloudSyncProvider::WebDav => webdav::upload(&cfg.webdav, app_slug, app_name, &bytes)?,
        CloudSyncProvider::S3 => s3::upload(&cfg.s3, app_slug, app_name, &bytes)?,
    };

    let synced_at_ms = now_millis();
    match cfg.active_provider {
        CloudSyncProvider::WebDav => {
            cfg.webdav.last_synced_at_ms = synced_at_ms;
            cfg.webdav.last_remote_bytes = Some(summary.bytes);
        }
        CloudSyncProvider::S3 => {
            cfg.s3.last_synced_at_ms = synced_at_ms;
            cfg.s3.last_remote_bytes = Some(summary.bytes);
        }
    }
    save_to(data_dir, &cfg)?;

    Ok(CloudUploadReport {
        provider: cfg.active_provider.as_u8(),
        remote_url,
        summary,
        synced_at_ms,
    })
}

pub fn inspect_cloud(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<BackupPreview, String> {
    let cfg = load_and_merge_input(data_dir, app_slug, app_name, input)?;
    let (bytes, _) = match cfg.active_provider {
        CloudSyncProvider::WebDav => webdav::download(&cfg.webdav, app_slug, app_name)?,
        CloudSyncProvider::S3 => s3::download(&cfg.s3, app_slug, app_name)?,
    };
    let preview = inspect_backup_bytes(app_slug, cfg.active_provider.as_str(), &bytes)?;
    let mut cache = PENDING_CLOUD
        .lock()
        .map_err(|_| "Cloud backup cache lock poisoned".to_owned())?;
    cache.insert(
        cache_key(data_dir, app_slug),
        PendingCloudBackup {
            app_slug: app_slug.to_owned(),
            bytes,
            preview: preview.clone(),
        },
    );
    Ok(preview)
}

pub fn restore_cloud(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<BackupRestoreReport, String> {
    let key = cache_key(data_dir, app_slug);
    let cached = {
        let mut cache = PENDING_CLOUD
            .lock()
            .map_err(|_| "Cloud backup cache lock poisoned".to_owned())?;
        cache.remove(&key)
    };

    let bytes = match cached {
        Some(entry) if entry.app_slug == app_slug => {
            let _ = entry.preview;
            entry.bytes
        }
        _ => {
            let cfg = load_and_merge_input(data_dir, app_slug, app_name, input)?;
            let (downloaded, _) = match cfg.active_provider {
                CloudSyncProvider::WebDav => webdav::download(&cfg.webdav, app_slug, app_name)?,
                CloudSyncProvider::S3 => s3::download(&cfg.s3, app_slug, app_name)?,
            };
            downloaded
        }
    };

    restore_backup_bytes(data_dir, app_slug, &bytes)
}

pub fn clear_cloud(
    data_dir: &Path,
    app_slug: &str,
    app_name: &str,
    input: Option<SaveCloudSyncInput>,
) -> Result<(), String> {
    let mut cfg = load_and_merge_input(data_dir, app_slug, app_name, input)?;
    match cfg.active_provider {
        CloudSyncProvider::WebDav => webdav::delete_remote(&cfg.webdav, app_slug, app_name)?,
        CloudSyncProvider::S3 => s3::delete_remote(&cfg.s3, app_slug, app_name)?,
    }
    match cfg.active_provider {
        CloudSyncProvider::WebDav => {
            cfg.webdav.last_synced_at_ms = 0;
            cfg.webdav.last_remote_bytes = None;
        }
        CloudSyncProvider::S3 => {
            cfg.s3.last_synced_at_ms = 0;
            cfg.s3.last_remote_bytes = None;
        }
    }
    save_to(data_dir, &cfg)?;
    if let Ok(mut cache) = PENDING_CLOUD.lock() {
        cache.remove(&cache_key(data_dir, app_slug));
    }
    Ok(())
}

/// Opens a native OS "Save File" dialog for `.zip` backup archives (`None` if cancelled).
pub fn pick_save_backup_path(app_name: &str) -> Result<Option<PathBuf>, String> {
    let suggested = default_backup_filename(app_name);
    pick_save_zip_impl(&suggested)
}

#[cfg(windows)]
fn pick_save_zip_impl(suggested: &str) -> Result<Option<PathBuf>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut file_buf = vec![0u16; 1024];
    let suggested_utf16: Vec<u16> = suggested.encode_utf16().collect();
    let copy_len = suggested_utf16.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&suggested_utf16[..copy_len]);

    let filter: Vec<u16> = "ZIP Backup (*.zip)\0*.zip\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let def_ext: Vec<u16> = "zip\0".encode_utf16().collect();

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let accepted = unsafe { GetSaveFileNameW(&mut ofn) };
    if accepted == 0 {
        return Ok(None);
    }
    let nul_pos = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let chosen = String::from_utf16_lossy(&file_buf[..nul_pos]);
    let trimmed = chosen.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(trimmed)))
    }
}

#[cfg(target_os = "macos")]
fn pick_save_zip_impl(suggested: &str) -> Result<Option<PathBuf>, String> {
    let escaped = suggested.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "POSIX path of (choose file name with prompt \"Export Backup\" default name \"{escaped}\")"
    );
    let output = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("Failed launching save dialog: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(path)))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn pick_save_zip_impl(suggested: &str) -> Result<Option<PathBuf>, String> {
    if let Ok(output) = std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--filename",
            suggested,
            "--file-filter=ZIP Backup (*.zip) | *.zip",
        ])
        .output()
    {
        if output.status.success() {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !path.is_empty() {
                return Ok(Some(PathBuf::from(path)));
            }
        }
        if output.status.code() == Some(1) {
            return Ok(None);
        }
    }

    if let Ok(output) = std::process::Command::new("kdialog")
        .args(["--getsavefilename", suggested, "*.zip"])
        .output()
    {
        if output.status.success() {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !path.is_empty() {
                return Ok(Some(PathBuf::from(path)));
            }
        }
        return Ok(None);
    }

    Err("No native file save dialog available (install zenity or kdialog)".into())
}
