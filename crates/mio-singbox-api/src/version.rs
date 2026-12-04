/// Enforces sing-box >= 1.14.0 for native gRPC `services: [{ type: "api" }]` API.
pub const MIN_SINGBOX_VERSION: (u32, u32, u32) = (1, 14, 0);

pub fn parse_singbox_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    let core = trimmed.split(['-', '+', ' ']).next().unwrap_or("");
    let mut parts = core.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn validate_singbox_version(version_str: &str) -> Result<(), String> {
    let Some(ver) = parse_singbox_semver(version_str) else {
        return Err(format!(
            "Unable to verify sing-box version '{version_str}'; MioBox requires sing-box >= 1.14.0"
        ));
    };
    if ver < MIN_SINGBOX_VERSION {
        return Err(format!(
            "sing-box {}.{}.{} is too old: MioBox requires sing-box 1.14.0+ native API",
            ver.0, ver.1, ver.2
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_singbox_1_14_minimum() {
        assert_eq!(parse_singbox_semver("1.14.6"), Some((1, 14, 6)));
        assert_eq!(parse_singbox_semver("v1.14.0-beta.1"), Some((1, 14, 0)));
        assert_eq!(parse_singbox_semver("1.13.9"), Some((1, 13, 9)));

        assert!(validate_singbox_version("1.14.0").is_ok());
        assert!(validate_singbox_version("1.14.6").is_ok());
        assert!(validate_singbox_version("1.15.0-alpha.2").is_ok());
        assert!(validate_singbox_version("1.13.9").is_err());
        assert!(validate_singbox_version("1.12.4").is_err());
        assert!(validate_singbox_version("unknown").is_err());
    }
}
