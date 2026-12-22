//! Portable `.zip` backup archive creation, inspection, and safe restoration.
//!
//! Archive layout (`mio-proxy.backup/v1`):
//! - `manifest.json`: schema, appSlug, appVersion, createdAt, deviceName, profileCount
//! - `preferences.json`: synced preferences only (zero machine-local fields)
//! - `profiles.json`: profile metadata index
//! - `profiles/...`: saved profile configuration files
//! - `overrides.json`: JS/Merge override metadata index
//! - `overrides/...`: JS/Merge override script & merge files
//! - `rule_templates.json`: user-defined rule templates (for full-replacement conversion)
//!
//! Machine-local data under `local/` (`locals.json`, `cloud_sync.json`,
//! `subscription_meta.json`, `bin/`, `helper/`, `runtime/`, `cache/`, `logs/`)
//! is never included in backups or touched during restore.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const BACKUP_SCHEMA: &str = "mio-proxy.backup/v1";
pub const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub schema: String,
    pub app_slug: String,
    pub app_version: String,
    pub created_at: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub profile_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    pub bytes: u64,
    pub created_at: String,
    pub profile_count: usize,
    pub saved_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    pub source: String,
    pub app_slug: String,
    pub app_version: String,
    pub created_at: String,
    pub device_name: String,
    pub profile_count: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRestoreReport {
    pub profile_count: usize,
    pub app_version: String,
}

pub fn sync_archive_filename(app_slug: &str) -> String {
    let clean = app_slug.trim().to_ascii_lowercase();
    let slug = if clean.is_empty() { "mioproxy" } else { &clean };
    format!("{slug}-sync.zip")
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Converts epoch ms into `(year, month, day, hour, minute, second)` UTC using Howard Hinnant's algorithm.
fn civil_utc_parts(millis: u64) -> (i64, u64, u64, i64, i64, i64) {
    let total_secs = (millis / 1000) as i64;
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    (year, month, day, hour, minute, second)
}

/// Formats epoch ms as `(ISO-8601 UTC, YYYYMMDD-HHMMSS)`.
pub fn format_utc_timestamps(millis: u64) -> (String, String) {
    let (y, m, d, h, min, s) = civil_utc_parts(millis);
    (
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z"),
        format!("{y:04}{m:02}{d:02}-{h:02}{min:02}{s:02}"),
    )
}

/// Formats epoch ms as AWS SigV4 `(YYYYMMDD, YYYYMMDDTHHMMSSZ)`.
pub fn format_amz_timestamps(millis: u64) -> (String, String) {
    let (y, m, d, h, min, s) = civil_utc_parts(millis);
    (
        format!("{y:04}{m:02}{d:02}"),
        format!("{y:04}{m:02}{d:02}T{h:02}{min:02}{s:02}Z"),
    )
}

pub fn default_backup_filename(app_name: &str) -> String {
    let clean = if app_name.trim().is_empty() {
        "MioProxy"
    } else {
        app_name.trim()
    };
    let (_, stamp) = format_utc_timestamps(now_millis());
    format!("{clean}-Backup-{stamp}.zip")
}

fn current_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| std::env::consts::OS.to_owned())
}

fn should_skip_file(name: &str) -> bool {
    name.eq_ignore_ascii_case(".DS_Store")
        || name.eq_ignore_ascii_case("thumbs.db")
        || name.ends_with(".tmp")
}

fn add_dir_recursive<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    opts: SimpleFileOptions,
    base: &Path,
    prefix: &str,
) -> Result<(), String> {
    if !base.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(base)
        .map_err(|e| format!("Failed reading directory '{}': {e}", base.display()))?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if should_skip_file(&name) {
            continue;
        }
        let path = entry.path();
        let rel = format!("{prefix}/{name}");
        if path.is_dir() {
            add_dir_recursive(zip, opts, &path, &rel)?;
        } else if path.is_file() {
            let bytes = fs::read(&path).map_err(|e| format!("Failed reading '{rel}': {e}"))?;
            zip.start_file(&rel, opts)
                .map_err(|e| format!("Failed adding '{rel}' to zip: {e}"))?;
            zip.write_all(&bytes)
                .map_err(|e| format!("Failed writing '{rel}' to zip: {e}"))?;
        }
    }
    Ok(())
}

fn count_profiles(data_dir: &Path) -> usize {
    let index_path = data_dir.join("profiles.json");
    if let Ok(raw) = fs::read_to_string(&index_path)
        && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw)
    {
        return arr.len();
    }
    let Ok(rd) = fs::read_dir(data_dir.join("profiles")) else {
        return 0;
    };
    rd.filter_map(|e| e.ok())
        .filter(|e| e.path().is_file() && !should_skip_file(&e.file_name().to_string_lossy()))
        .count()
}

/// Validates that a ZIP entry name is a strictly relative path with no traversal or drive prefix.
pub fn sanitize_zip_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return Err(format!("Unsafe archive entry path: {name}"));
    }
    let normalized = name.replace('\\', "/");
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(format!("Path traversal in archive entry: {name}"));
        }
        let p = Path::new(part);
        if p.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(format!("Invalid archive entry path component: {name}"));
        }
        out.push(part);
    }
    Ok(out)
}

/// Creates a portable backup archive in memory containing only root syncable configuration.
pub fn create_backup_bytes(
    data_dir: &Path,
    app_slug: &str,
    app_version: &str,
) -> Result<(Vec<u8>, BackupSummary), String> {
    let profile_count = count_profiles(data_dir);
    let (created_at, _) = format_utc_timestamps(now_millis());
    let manifest = BackupManifest {
        schema: BACKUP_SCHEMA.into(),
        app_slug: app_slug.trim().to_ascii_lowercase(),
        app_version: app_version.to_owned(),
        created_at: created_at.clone(),
        device_name: current_device_name(),
        profile_count,
    };

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| format!("Failed serializing manifest.json: {e}"))?;
        zip.start_file("manifest.json", opts)
            .map_err(|e| format!("Failed writing manifest.json: {e}"))?;
        zip.write_all(&manifest_bytes)
            .map_err(|e| format!("Failed writing manifest.json payload: {e}"))?;

        for file in ["preferences.json", "profiles.json", "overrides.json", "rule_templates.json"] {
            let p = data_dir.join(file);
            if p.is_file() {
                let data = fs::read(&p).map_err(|e| format!("Failed reading '{file}': {e}"))?;
                zip.start_file(file, opts)
                    .map_err(|e| format!("Failed adding '{file}': {e}"))?;
                zip.write_all(&data)
                    .map_err(|e| format!("Failed writing '{file}': {e}"))?;
            }
        }

        add_dir_recursive(&mut zip, opts, &data_dir.join("profiles"), "profiles")?;
        add_dir_recursive(&mut zip, opts, &data_dir.join("overrides"), "overrides")?;
        zip.finish()
            .map_err(|e| format!("Failed finalizing backup archive: {e}"))?;
    }

    let bytes = cursor.into_inner();
    if bytes.len() as u64 > MAX_BACKUP_BYTES {
        return Err("Backup archive exceeds 64 MB limit".into());
    }
    let summary = BackupSummary {
        bytes: bytes.len() as u64,
        created_at,
        profile_count,
        saved_path: None,
    };
    Ok((bytes, summary))
}

fn read_bounded<R: Read>(reader: R, limit: u64, label: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading archive entry '{label}': {e}"))?;
    if buf.len() as u64 > limit {
        return Err(format!("Archive entry exceeds size limit: {label}"));
    }
    Ok(buf)
}

fn validate_and_read_manifest(expected_app_slug: &str, bytes: &[u8]) -> Result<BackupManifest, String> {
    if bytes.len() as u64 > MAX_BACKUP_BYTES {
        return Err("Backup archive exceeds 64 MB limit".into());
    }
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Invalid backup zip file: {e}"))?;

    let mut total_uncompressed = 0u64;
    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed reading zip index: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Failed reading zip entry name: {e}"))?
            .into_owned();
        if !name.ends_with('/') {
            let _ = sanitize_zip_path(&name)?;
        }
        total_uncompressed = total_uncompressed.saturating_add(entry.size());
        if total_uncompressed > MAX_BACKUP_BYTES {
            return Err("Uncompressed archive size exceeds 64 MB limit".into());
        }
    }

    let manifest_file = archive
        .by_name("manifest.json")
        .map_err(|_| "Archive is missing manifest.json".to_string())?;
    let manifest_bytes = read_bounded(manifest_file, 1024 * 1024, "manifest.json")?;
    let manifest: BackupManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Failed parsing manifest.json: {e}"))?;
    if manifest.schema != BACKUP_SCHEMA {
        return Err(format!(
            "Unsupported backup schema '{}' (expected '{BACKUP_SCHEMA}')",
            manifest.schema
        ));
    }
    let expected = expected_app_slug.trim().to_ascii_lowercase();
    if !expected.is_empty() && !manifest.app_slug.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "Backup belongs to '{}', cannot restore into '{}'",
            manifest.app_slug, expected
        ));
    }
    Ok(manifest)
}

/// Validates and summarizes a backup archive without modifying disk state.
pub fn inspect_backup_bytes(
    expected_app_slug: &str,
    source: &str,
    bytes: &[u8],
) -> Result<BackupPreview, String> {
    let manifest = validate_and_read_manifest(expected_app_slug, bytes)?;
    Ok(BackupPreview {
        source: source.to_owned(),
        app_slug: manifest.app_slug,
        app_version: manifest.app_version,
        created_at: manifest.created_at,
        device_name: manifest.device_name,
        profile_count: manifest.profile_count,
        bytes: bytes.len() as u64,
    })
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed serializing JSON: {e}"))?;
    fs::write(&tmp, text).map_err(|e| format!("Failed writing temp JSON: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("Failed replacing '{}': {e}", path.display()))?;
    Ok(())
}

/// Restores root syncable configuration (`preferences.json`, `profiles.json`, `profiles/`).
/// Anything under `local/` is strictly untouched.
pub fn restore_backup_bytes(
    data_dir: &Path,
    expected_app_slug: &str,
    bytes: &[u8],
) -> Result<BackupRestoreReport, String> {
    let manifest = validate_and_read_manifest(expected_app_slug, bytes)?;
    fs::create_dir_all(data_dir).map_err(|e| format!("Failed creating data dir: {e}"))?;

    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Failed opening zip: {e}"))?;

    let incoming_prefs: Option<Value> = archive
        .by_name("preferences.json")
        .ok()
        .map(|f| read_bounded(f, MAX_ENTRY_BYTES, "preferences.json"))
        .transpose()?
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.is_object());

    let incoming_profiles_idx: Option<Value> = archive
        .by_name("profiles.json")
        .ok()
        .map(|f| read_bounded(f, MAX_ENTRY_BYTES, "profiles.json"))
        .transpose()?
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.is_array());

    let incoming_overrides_idx: Option<Value> = archive
        .by_name("overrides.json")
        .ok()
        .map(|f| read_bounded(f, MAX_ENTRY_BYTES, "overrides.json"))
        .transpose()?
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.is_array());

    let incoming_rule_templates: Option<Value> = archive
        .by_name("rule_templates.json")
        .ok()
        .map(|f| read_bounded(f, MAX_ENTRY_BYTES, "rule_templates.json"))
        .transpose()?
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.is_array());

    let staging_profiles = data_dir.join("profiles.restore.tmp");
    let backup_profiles = data_dir.join("profiles.restore.prev");
    let target_profiles = data_dir.join("profiles");
    let staging_overrides = data_dir.join("overrides.restore.tmp");
    let backup_overrides = data_dir.join("overrides.restore.prev");
    let target_overrides = data_dir.join("overrides");
    for tmp in [&staging_profiles, &backup_profiles, &staging_overrides, &backup_overrides] {
        if tmp.exists() {
            let _ = fs::remove_dir_all(tmp);
        }
    }

    let mut has_profiles_payload = false;
    let mut has_overrides_payload = false;
    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed reading zip entry: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| format!("Failed reading zip entry name: {e}"))?
            .into_owned();
        let (prefix, staging, is_override) = if name.starts_with("profiles/") {
            ("profiles", &staging_profiles, false)
        } else if name.starts_with("overrides/") {
            ("overrides", &staging_overrides, true)
        } else {
            continue;
        };
        let rel_full = sanitize_zip_path(&name)?;
        let rel = rel_full
            .strip_prefix(prefix)
            .map_err(|_| format!("Invalid archive path: {name}"))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if is_override {
            has_overrides_payload = true;
        } else {
            has_profiles_payload = true;
        }
        let out_path = staging.join(rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {e}"))?;
        }
        let data = read_bounded(entry, MAX_ENTRY_BYTES, &name)?;
        let mut f = File::create(&out_path).map_err(|e| format!("Failed creating file: {e}"))?;
        f.write_all(&data)
            .map_err(|e| format!("Failed writing file: {e}"))?;
    }

    if !has_profiles_payload {
        fs::create_dir_all(&staging_profiles)
            .map_err(|e| format!("Failed creating empty profiles dir: {e}"))?;
    }
    if target_profiles.exists() {
        fs::rename(&target_profiles, &backup_profiles).map_err(|e| {
            let _ = fs::remove_dir_all(&staging_profiles);
            format!("Failed backing up existing profiles dir: {e}")
        })?;
    }
    if let Err(e) = fs::rename(&staging_profiles, &target_profiles) {
        if backup_profiles.exists() {
            let _ = fs::rename(&backup_profiles, &target_profiles);
        }
        let _ = fs::remove_dir_all(&staging_profiles);
        return Err(format!("Failed replacing profiles dir: {e}"));
    }
    if backup_profiles.exists() {
        let _ = fs::remove_dir_all(&backup_profiles);
    }

    if !has_overrides_payload {
        fs::create_dir_all(&staging_overrides)
            .map_err(|e| format!("Failed creating empty overrides dir: {e}"))?;
    }
    if target_overrides.exists() {
        fs::rename(&target_overrides, &backup_overrides).map_err(|e| {
            let _ = fs::remove_dir_all(&staging_overrides);
            format!("Failed backing up existing overrides dir: {e}")
        })?;
    }
    if let Err(e) = fs::rename(&staging_overrides, &target_overrides) {
        if backup_overrides.exists() {
            let _ = fs::rename(&backup_overrides, &target_overrides);
        }
        let _ = fs::remove_dir_all(&staging_overrides);
        return Err(format!("Failed replacing overrides dir: {e}"));
    }
    if backup_overrides.exists() {
        let _ = fs::remove_dir_all(&backup_overrides);
    }

    if let Some(prefs_val) = incoming_prefs {
        write_json_atomic(&data_dir.join("preferences.json"), &prefs_val)?;
    }
    if let Some(idx_val) = incoming_profiles_idx {
        write_json_atomic(&data_dir.join("profiles.json"), &idx_val)?;
    } else {
        let p = data_dir.join("profiles.json");
        if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
    if let Some(ov_idx_val) = incoming_overrides_idx {
        write_json_atomic(&data_dir.join("overrides.json"), &ov_idx_val)?;
    } else {
        let p = data_dir.join("overrides.json");
        if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
    if let Some(rt_val) = incoming_rule_templates {
        write_json_atomic(&data_dir.join("rule_templates.json"), &rt_val)?;
    } else {
        let p = data_dir.join("rule_templates.json");
        if p.is_file() {
            let _ = fs::remove_file(p);
        }
    }

    Ok(BackupRestoreReport {
        profile_count: manifest.profile_count,
        app_version: manifest.app_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_local_dir_and_rejects_wrong_app_slug() {
        let nanos = now_millis();
        let src = std::env::temp_dir().join(format!("mio-backup-src-{nanos}-{}", std::process::id()));
        let dst = std::env::temp_dir().join(format!("mio-backup-dst-{nanos}-{}", std::process::id()));
        fs::create_dir_all(src.join("profiles")).unwrap();
        fs::create_dir_all(src.join("overrides")).unwrap();
        fs::create_dir_all(src.join("local").join("bin")).unwrap();
        fs::write(src.join("preferences.json"), "{\"mixedPort\":7890}").unwrap();
        fs::write(src.join("profiles.json"), "[{\"id\":\"p1\",\"fileName\":\"p1.json\"}]").unwrap();
        fs::write(src.join("profiles/p1.json"), "{\"inbounds\":[]}").unwrap();
        fs::write(src.join("overrides.json"), "[{\"id\":\"o1\",\"fileName\":\"o1.js\"}]").unwrap();
        fs::write(src.join("overrides/o1.js"), "function main(c){return c;}").unwrap();
        fs::write(src.join("rule_templates.json"), "[{\"id\":\"tpl-1\",\"name\":\"Custom\"}]").unwrap();
        fs::write(src.join("local/locals.json"), "{\"theme\":\"dark\"}").unwrap();
        fs::write(src.join("local/bin/sing-box.exe"), "binary").unwrap();

        let (zip_bytes, summary) = create_backup_bytes(&src, "miobox", "0.0.1").unwrap();
        assert_eq!(summary.profile_count, 1);

        let mut z = ZipArchive::new(Cursor::new(&zip_bytes)).unwrap();
        assert!(z.by_name("manifest.json").is_ok());
        assert!(z.by_name("preferences.json").is_ok());
        assert!(z.by_name("profiles.json").is_ok());
        assert!(z.by_name("profiles/p1.json").is_ok());
        assert!(z.by_name("overrides.json").is_ok());
        assert!(z.by_name("overrides/o1.js").is_ok());
        assert!(z.by_name("rule_templates.json").is_ok());
        assert!(z.by_name("local/locals.json").is_err());
        assert!(z.by_name("local/bin/sing-box.exe").is_err());

        assert!(inspect_backup_bytes("miocat", "local", &zip_bytes).is_err());
        let preview = inspect_backup_bytes("miobox", "local", &zip_bytes).unwrap();
        assert_eq!(preview.profile_count, 1);
        assert_eq!(preview.app_slug, "miobox");

        fs::create_dir_all(dst.join("local")).unwrap();
        fs::create_dir_all(dst.join("profiles")).unwrap();
        fs::write(dst.join("local/locals.json"), "{\"theme\":\"light\"}").unwrap();
        fs::write(dst.join("profiles/stale.json"), "old").unwrap();

        let rep = restore_backup_bytes(&dst, "miobox", &zip_bytes).unwrap();
        assert_eq!(rep.profile_count, 1);
        assert!(dst.join("profiles/p1.json").is_file());
        assert!(!dst.join("profiles/stale.json").exists());
        assert!(dst.join("overrides/o1.js").is_file());
        assert!(dst.join("overrides.json").is_file());
        assert!(dst.join("rule_templates.json").is_file());
        assert_eq!(
            fs::read_to_string(dst.join("local/locals.json")).unwrap(),
            "{\"theme\":\"light\"}"
        );
        assert_eq!(
            fs::read_to_string(dst.join("preferences.json")).unwrap(),
            "{\n  \"mixedPort\": 7890\n}"
        );

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dst);
    }

    #[test]
    fn restore_clears_stale_overrides_and_rule_templates_when_absent_in_archive() {
        let nanos = now_millis();
        let src = std::env::temp_dir().join(format!("mio-backup-clean-src-{nanos}-{}", std::process::id()));
        let dst = std::env::temp_dir().join(format!("mio-backup-clean-dst-{nanos}-{}", std::process::id()));
        fs::create_dir_all(src.join("profiles")).unwrap();
        fs::write(src.join("preferences.json"), "{\"mixedPort\":7890}").unwrap();
        fs::write(src.join("profiles.json"), "[]").unwrap();

        let (zip_bytes, _) = create_backup_bytes(&src, "miobox", "0.0.4").unwrap();

        fs::create_dir_all(dst.join("local")).unwrap();
        fs::create_dir_all(dst.join("overrides")).unwrap();
        fs::write(dst.join("overrides.json"), "[{\"id\":\"old\",\"fileName\":\"old.js\"}]").unwrap();
        fs::write(dst.join("overrides/old.js"), "function main(c){return c;}").unwrap();
        fs::write(dst.join("rule_templates.json"), "[{\"id\":\"old-tpl\"}]").unwrap();
        fs::write(dst.join("local/locals.json"), "{\"theme\":\"dark\"}").unwrap();

        restore_backup_bytes(&dst, "miobox", &zip_bytes).unwrap();
        assert!(!dst.join("overrides.json").exists());
        assert!(!dst.join("overrides/old.js").exists());
        assert!(!dst.join("rule_templates.json").exists());
        assert_eq!(
            fs::read_to_string(dst.join("local/locals.json")).unwrap(),
            "{\"theme\":\"dark\"}"
        );

        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dst);
    }

    #[test]
    fn sanitize_zip_path_blocks_traversal_and_formats_timestamps() {
        assert!(sanitize_zip_path("../evil.txt").is_err());
        assert!(sanitize_zip_path("profiles/../../evil.txt").is_err());
        assert!(sanitize_zip_path("/etc/passwd").is_err());
        assert!(sanitize_zip_path("C:\\Windows\\win.ini").is_err());
        assert_eq!(
            sanitize_zip_path("profiles/a.yaml").unwrap(),
            PathBuf::from("profiles/a.yaml")
        );

        let (iso, stamp) = format_utc_timestamps(0);
        assert_eq!(iso, "1970-01-01T00:00:00Z");
        assert_eq!(stamp, "19700101-000000");
        let (d, dt) = format_amz_timestamps(0);
        assert_eq!(d, "19700101");
        assert_eq!(dt, "19700101T000000Z");
    }
}
