//! Android `:vpn` process facade for embedded Concord (`libconcord.so`).
//!
//! The UI process NEVER loads `libconcord.so`; all execution happens inside `:vpn`
//! via `libmio_vpn.so`.

#[cfg(target_os = "android")]
mod imp {
    use yaml_serde::{Mapping, Value as YamlValue};

    pub fn embedded_version() -> Option<String> {
        mio_os::android_vpn::core_version()
            .ok()
            .filter(|v| !v.trim().is_empty())
    }

    pub fn check_config(config_yaml: &str, data_dir: &str) -> Result<(), String> {
        mio_os::android_vpn::check_config(config_yaml, data_dir)
    }

    pub fn normalize_android_runtime_yaml(raw_yaml: &str) -> Result<String, String> {
        let mut doc: YamlValue = yaml_serde::from_str(raw_yaml)
            .map_err(|e| format!("Invalid Concord runtime YAML: {e}"))?;
        let Some(root) = doc.as_mapping_mut() else {
            return Err("Concord config root must be a YAML mapping".to_string());
        };

        // Keep `tun.enable: false` in the applied profile; Android starts the inherited VPN fd via `tun.start`.
        let tun_key = YamlValue::String("tun".to_string());
        let tun_val = root
            .entry(tun_key)
            .or_insert_with(|| YamlValue::Mapping(Mapping::new()));
        if !tun_val.is_mapping() {
            *tun_val = YamlValue::Mapping(Mapping::new());
        }
        if let Some(tun) = tun_val.as_mapping_mut() {
            tun.insert(YamlValue::String("enable".to_string()), YamlValue::Bool(false));
            tun.remove(YamlValue::String("device".to_string()));
            let hijack_key = YamlValue::String("dns-hijack".to_string());
            let has_hijack = tun
                .get(&hijack_key)
                .and_then(|v| v.as_sequence())
                .is_some_and(|seq| !seq.is_empty());
            if !has_hijack {
                tun.insert(
                    hijack_key,
                    YamlValue::Sequence(vec![YamlValue::String("any:53".to_string())]),
                );
            }
        }

        // Ensure minimal Clash profiles resolve DNS over Android TUN.
        let dns_key = YamlValue::String("dns".to_string());
        let needs_dns = match root.get(&dns_key).and_then(|v| v.as_mapping()) {
            None => true,
            Some(dns_map) => {
                dns_map
                    .get(YamlValue::String("enable".to_string()))
                    .and_then(|v| v.as_bool())
                    == Some(false)
            }
        };
        if needs_dns {
            let mut dns_map = root
                .get(&dns_key)
                .and_then(|v| v.as_mapping())
                .cloned()
                .unwrap_or_default();
            dns_map.insert(YamlValue::String("enable".to_string()), YamlValue::Bool(true));
            dns_map
                .entry(YamlValue::String("enhanced-mode".to_string()))
                .or_insert_with(|| YamlValue::String("fake-ip".to_string()));
            dns_map
                .entry(YamlValue::String("nameserver".to_string()))
                .or_insert_with(|| {
                    YamlValue::Sequence(vec![
                        YamlValue::String("223.5.5.5".to_string()),
                        YamlValue::String("1.1.1.1".to_string()),
                    ])
                });
            root.insert(dns_key, YamlValue::Mapping(dns_map));
        }

        yaml_serde::to_string(&doc)
            .map_err(|e| format!("Failed serializing Android runtime YAML: {e}"))
    }

    pub fn init_android_vpn_bridge() {
        mio_os::android_vpn::ensure_jni_linked();
    }
}

#[cfg(target_os = "android")]
pub use imp::{
    check_config, embedded_version, init_android_vpn_bridge, normalize_android_runtime_yaml,
};

#[cfg(not(target_os = "android"))]
pub fn init_android_vpn_bridge() {}
