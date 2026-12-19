//! Local-only cloud sync configuration (`local/cloud_sync.json`).
//!
//! Stored under `local/` alongside `locals.json` and never written into
//! backup `.zip` archives so each device keeps its own cloud endpoint and
//! DPAPI-protected credentials.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::secret::{protect_secret, unprotect_secret};
use crate::storage::local_dir;

pub const CLOUD_SYNC_FILE: &str = "cloud_sync.json";

/// Cloud sync provider stored as an integer enum in `local/cloud_sync.json` and `local/locals.json`:
/// `0` = WebDAV (default), `1` = S3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CloudSyncProvider {
    #[default]
    WebDav = 0,
    S3 = 1,
}

impl CloudSyncProvider {
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::WebDav),
            1 => Some(Self::S3),
            _ => None,
        }
    }

    pub const fn from_u32_or_default(value: u32) -> Self {
        match value {
            1 => Self::S3,
            _ => Self::WebDav,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WebDav => "webdav",
            Self::S3 => "s3",
        }
    }
}

impl Serialize for CloudSyncProvider {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.as_u8())
    }
}

impl<'de> Deserialize<'de> for CloudSyncProvider {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u8::deserialize(deserializer)?;
        Self::from_u8(raw).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "invalid CloudSyncProvider integer enum {raw} (expected 0 or 1)"
            ))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebDavConfig {
    pub server_url: String,
    pub remote_dir: String,
    pub username: String,
    pub password: String,
    pub last_synced_at_ms: u64,
    pub last_remote_bytes: Option<u64>,
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            remote_dir: String::new(),
            username: String::new(),
            password: String::new(),
            last_synced_at_ms: 0,
            last_remote_bytes: None,
        }
    }
}

impl WebDavConfig {
    pub fn default_for_app(app_name: &str) -> Self {
        Self {
            remote_dir: default_webdav_dir(app_name),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub path_style: bool,
    pub last_synced_at_ms: u64,
    pub last_remote_bytes: Option<u64>,
}

impl Default for S3Config {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            region: "auto".into(),
            bucket: String::new(),
            prefix: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            path_style: true,
            last_synced_at_ms: 0,
            last_remote_bytes: None,
        }
    }
}

impl S3Config {
    pub fn default_for_app(app_slug: &str) -> Self {
        Self {
            prefix: default_s3_prefix(app_slug),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudSyncConfig {
    pub active_provider: CloudSyncProvider,
    pub webdav: WebDavConfig,
    pub s3: S3Config,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavPublicConfig {
    pub server_url: String,
    pub remote_dir: String,
    pub username: String,
    pub has_password: bool,
    pub last_synced_at_ms: u64,
    pub last_remote_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3PublicConfig {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub has_secret_key: bool,
    pub path_style: bool,
    pub last_synced_at_ms: u64,
    pub last_remote_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncPublicConfig {
    pub active_provider: u8,
    pub webdav: WebDavPublicConfig,
    pub s3: S3PublicConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveCloudSyncInput {
    pub active_provider: CloudSyncProvider,
    pub webdav_server_url: String,
    pub webdav_remote_dir: String,
    pub webdav_username: String,
    pub webdav_password: String,
    pub s3_endpoint: String,
    pub s3_region: String,
    pub s3_bucket: String,
    pub s3_prefix: String,
    pub s3_access_key_id: String,
    pub s3_secret_access_key: String,
    pub s3_path_style: bool,
}

pub fn default_webdav_dir(app_name: &str) -> String {
    let clean = app_name.trim();
    if clean.is_empty() {
        "/MioProxy".into()
    } else {
        format!("/{}", clean.trim_start_matches('/'))
    }
}

pub fn default_s3_prefix(app_slug: &str) -> String {
    let clean = app_slug.trim().to_ascii_lowercase();
    if clean.is_empty() {
        "mioproxy".into()
    } else {
        clean
    }
}

impl CloudSyncConfig {
    pub fn default_for_app(app_slug: &str, app_name: &str) -> Self {
        Self {
            active_provider: CloudSyncProvider::default(),
            webdav: WebDavConfig::default_for_app(app_name),
            s3: S3Config::default_for_app(app_slug),
        }
    }

    pub fn to_public(&self, app_slug: &str, app_name: &str) -> CloudSyncPublicConfig {
        let remote_dir = if self.webdav.remote_dir.trim().is_empty() {
            default_webdav_dir(app_name)
        } else {
            self.webdav.remote_dir.clone()
        };
        let region = if self.s3.region.trim().is_empty() {
            "auto".into()
        } else {
            self.s3.region.clone()
        };
        let prefix = if self.s3.prefix.trim().is_empty() {
            default_s3_prefix(app_slug)
        } else {
            self.s3.prefix.clone()
        };

        CloudSyncPublicConfig {
            active_provider: self.active_provider.as_u8(),
            webdav: WebDavPublicConfig {
                server_url: self.webdav.server_url.clone(),
                remote_dir,
                username: self.webdav.username.clone(),
                has_password: !self.webdav.password.is_empty(),
                last_synced_at_ms: self.webdav.last_synced_at_ms,
                last_remote_bytes: self.webdav.last_remote_bytes,
            },
            s3: S3PublicConfig {
                endpoint: self.s3.endpoint.clone(),
                region,
                bucket: self.s3.bucket.clone(),
                prefix,
                access_key_id: self.s3.access_key_id.clone(),
                has_secret_key: !self.s3.secret_access_key.is_empty(),
                path_style: self.s3.path_style,
                last_synced_at_ms: self.s3.last_synced_at_ms,
                last_remote_bytes: self.s3.last_remote_bytes,
            },
        }
    }

    pub fn apply_input(
        &mut self,
        input: SaveCloudSyncInput,
        app_slug: &str,
        app_name: &str,
    ) -> Result<(), String> {
        self.active_provider = input.active_provider;

        self.webdav.server_url = input.webdav_server_url.trim().to_owned();
        let wd_dir = input.webdav_remote_dir.trim();
        self.webdav.remote_dir = if wd_dir.is_empty() {
            default_webdav_dir(app_name)
        } else {
            wd_dir.to_owned()
        };
        self.webdav.username = input.webdav_username.trim().to_owned();
        if !input.webdav_password.is_empty() {
            self.webdav.password = protect_secret(&input.webdav_password)?;
        }

        self.s3.endpoint = input.s3_endpoint.trim().to_owned();
        let region = input.s3_region.trim();
        self.s3.region = if region.is_empty() {
            "auto".into()
        } else {
            region.to_owned()
        };
        self.s3.bucket = input.s3_bucket.trim().to_owned();
        let prefix = input.s3_prefix.trim().trim_matches('/');
        self.s3.prefix = if prefix.is_empty() {
            default_s3_prefix(app_slug)
        } else {
            prefix.to_owned()
        };
        self.s3.access_key_id = input.s3_access_key_id.trim().to_owned();
        if !input.s3_secret_access_key.is_empty() {
            self.s3.secret_access_key = protect_secret(&input.s3_secret_access_key)?;
        }
        self.s3.path_style = input.s3_path_style;
        Ok(())
    }

    pub fn webdav_password_plain(&self) -> Result<String, String> {
        unprotect_secret(&self.webdav.password)
    }

    pub fn s3_secret_plain(&self) -> Result<String, String> {
        unprotect_secret(&self.s3.secret_access_key)
    }
}

pub fn config_path_in(data_dir: &Path) -> PathBuf {
    local_dir(data_dir).join(CLOUD_SYNC_FILE)
}

pub fn load_from(data_dir: &Path, app_slug: &str, app_name: &str) -> CloudSyncConfig {
    let path = config_path_in(data_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return CloudSyncConfig::default_for_app(app_slug, app_name);
    };
    let mut cfg = serde_json::from_str::<CloudSyncConfig>(&raw)
        .unwrap_or_else(|_| CloudSyncConfig::default_for_app(app_slug, app_name));
    if cfg.webdav.remote_dir.trim().is_empty() {
        cfg.webdav.remote_dir = default_webdav_dir(app_name);
    }
    if cfg.s3.prefix.trim().is_empty() {
        cfg.s3.prefix = default_s3_prefix(app_slug);
    }
    if cfg.s3.region.trim().is_empty() {
        cfg.s3.region = "auto".into();
    }
    cfg
}

pub fn save_to(data_dir: &Path, cfg: &CloudSyncConfig) -> Result<(), String> {
    let path = config_path_in(data_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating local config dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed serializing cloud sync config: {e}"))?;
    fs::write(&tmp, text).map_err(|e| format!("Failed writing cloud sync temp file: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Failed saving cloud sync config: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn provider_serializes_and_deserializes_as_integer_enum() {
        let s3_json = serde_json::to_string(&CloudSyncProvider::S3).unwrap();
        let dav_json = serde_json::to_string(&CloudSyncProvider::WebDav).unwrap();
        assert_eq!(s3_json, "1");
        assert_eq!(dav_json, "0");

        assert_eq!(
            serde_json::from_str::<CloudSyncProvider>("1").unwrap(),
            CloudSyncProvider::S3
        );
        assert_eq!(
            serde_json::from_str::<CloudSyncProvider>("0").unwrap(),
            CloudSyncProvider::WebDav
        );
        assert!(serde_json::from_str::<CloudSyncProvider>("9").is_err());
        assert!(serde_json::from_str::<CloudSyncProvider>("\"s3\"").is_err());
    }

    #[test]
    fn config_round_trip_protects_secrets_and_uses_local_dir() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mio-cloud-cfg-{nanos}-{}", std::process::id()));
        let mut cfg = CloudSyncConfig::default_for_app("miobox", "MioBox");
        cfg.apply_input(
            SaveCloudSyncInput {
                active_provider: CloudSyncProvider::S3,
                webdav_server_url: "https://dav.example.com/dav/".into(),
                webdav_remote_dir: "/MioBox".into(),
                webdav_username: "alice".into(),
                webdav_password: "dav-secret-value".into(),
                s3_endpoint: "https://r2.example.com".into(),
                s3_region: "auto".into(),
                s3_bucket: "backups".into(),
                s3_prefix: "miobox".into(),
                s3_access_key_id: "AKIA123".into(),
                s3_secret_access_key: "s3-secret-value".into(),
                s3_path_style: false,
            },
            "miobox",
            "MioBox",
        )
        .unwrap();

        save_to(&dir, &cfg).unwrap();
        let saved_path = dir.join("local").join(CLOUD_SYNC_FILE);
        assert!(saved_path.is_file());
        let raw = fs::read_to_string(&saved_path).unwrap();
        assert!(raw.contains("\"activeProvider\": 1"));
        #[cfg(target_os = "windows")]
        {
            assert!(!raw.contains("dav-secret-value"));
            assert!(!raw.contains("s3-secret-value"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(raw.contains("\"plain:dav-secret-value\""));
            assert!(raw.contains("\"plain:s3-secret-value\""));
        }

        let loaded = load_from(&dir, "miobox", "MioBox");
        assert_eq!(loaded.active_provider, CloudSyncProvider::S3);
        assert_eq!(loaded.webdav_password_plain().unwrap(), "dav-secret-value");
        assert_eq!(loaded.s3_secret_plain().unwrap(), "s3-secret-value");

        let pub_cfg = loaded.to_public("miobox", "MioBox");
        assert_eq!(pub_cfg.active_provider, 1);
        assert!(pub_cfg.webdav.has_password);
        assert!(pub_cfg.s3.has_secret_key);
        let _ = fs::remove_dir_all(&dir);
    }
}
