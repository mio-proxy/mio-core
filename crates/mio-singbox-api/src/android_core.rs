//! Android `:vpn` process facade for embedded sing-box (`libmio_singbox.so`).
//!
//! The UI process NEVER loads `libmio_singbox.so`; all execution happens inside `:vpn`
//! via `libmio_vpn.so`.

#[cfg(target_os = "android")]
mod imp {
    use serde_json::{Value, json};

    pub fn embedded_version() -> Option<String> {
        mio_os::android_vpn::core_version()
            .ok()
            .filter(|v| !v.trim().is_empty())
    }

    pub fn check_config(config_json: &str, data_dir: &str) -> Result<(), String> {
        mio_os::android_vpn::check_config(config_json, data_dir)
    }

    pub fn normalize_android_runtime_json(raw_json: &str) -> Result<String, String> {
        let mut doc: Value = serde_json::from_str(raw_json)
            .map_err(|e| format!("Invalid sing-box runtime JSON: {e}"))?;
        let Some(root) = doc.as_object_mut() else {
            return Err("sing-box config root must be a JSON object".to_string());
        };

        let inbounds = root
            .entry("inbounds".to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if !inbounds.is_array() {
            *inbounds = Value::Array(Vec::new());
        }
        if let Some(arr) = inbounds.as_array_mut() {
            let mut found_tun = false;
            for item in arr.iter_mut() {
                let is_tun = item
                    .get("type")
                    .and_then(|v| v.as_str())
                    .is_some_and(|t| t.eq_ignore_ascii_case("tun"));
                if is_tun && let Some(obj) = item.as_object_mut() {
                    found_tun = true;
                    obj.insert("type".to_string(), json!("tun"));
                    obj.entry("tag".to_string()).or_insert_with(|| json!("tun-in"));
                    obj.insert(
                        "address".to_string(),
                        json!(["172.19.0.1/30", "fdfe:dcba:9876::1/126"]),
                    );
                    obj.insert("mtu".to_string(), json!(1500));
                    obj.insert("stack".to_string(), json!("gvisor"));
                    obj.insert("auto_route".to_string(), json!(false));
                    obj.insert("strict_route".to_string(), json!(false));
                    obj.remove("interface_name");
                    obj.remove("platform");
                }
            }
            if !found_tun {
                arr.push(json!({
                    "type": "tun",
                    "tag": "tun-in",
                    "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
                    "mtu": 1500,
                    "stack": "gvisor",
                    "auto_route": false,
                    "strict_route": false
                }));
            }
        }

        // Ensure minimal desktop configs always hijack DNS over Android VPN (172.19.0.2:53).
        let route = root
            .entry("route".to_string())
            .or_insert_with(|| json!({}));
        if let Some(route_obj) = route.as_object_mut() {
            let rules = route_obj
                .entry("rules".to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(arr) = rules.as_array_mut() {
                let has_hijack = arr.iter().any(|r| {
                    r.get("action")
                        .and_then(|v| v.as_str())
                        .is_some_and(|a| a.eq_ignore_ascii_case("hijack-dns"))
                });
                if !has_hijack {
                    let insert_idx = arr
                        .first()
                        .and_then(|r| r.get("action"))
                        .and_then(|v| v.as_str())
                        .is_some_and(|a| a.eq_ignore_ascii_case("sniff"))
                        as usize;
                    arr.insert(
                        insert_idx,
                        json!({
                            "protocol": "dns",
                            "action": "hijack-dns"
                        }),
                    );
                }
            }
        }

        // Ensure cache.db uses a safe relative filename inside dataDir
        if let Some(exp) = root.get_mut("experimental").and_then(|v| v.as_object_mut())
            && let Some(cf) = exp.get_mut("cache_file").and_then(|v| v.as_object_mut())
            && let Some(path) = cf.get("path").and_then(|v| v.as_str())
            && (path.contains('\\') || path.contains(':') || path.starts_with('/'))
        {
            cf.insert("path".to_string(), json!("cache.db"));
        }

        serde_json::to_string(&doc).map_err(|e| format!("Failed serializing Android runtime JSON: {e}"))
    }

    pub fn init_android_vpn_bridge() {
        mio_os::android_vpn::ensure_jni_linked();
    }
}

#[cfg(target_os = "android")]
pub use imp::{
    check_config, embedded_version, init_android_vpn_bridge, normalize_android_runtime_json,
};

#[cfg(not(target_os = "android"))]
pub fn init_android_vpn_bridge() {}

#[cfg(not(target_os = "android"))]
pub fn embedded_version() -> Option<String> {
    None
}
