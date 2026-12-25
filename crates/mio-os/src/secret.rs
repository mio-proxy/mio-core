#[cfg(target_os = "windows")]
use base64::Engine;

const DPAPI_PREFIX: &str = "dpapi:";
const PLAIN_PREFIX: &str = "plain:";

pub fn protect_secret(plain: &str) -> Result<String, String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    if plain.starts_with(DPAPI_PREFIX) || plain.starts_with(PLAIN_PREFIX) {
        return Ok(plain.to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        };

        let mut bytes = plain.as_bytes().to_vec();
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(bytes.len()).map_err(|_| "Secret exceeds u32 length".to_string())?,
            pbData: bytes.as_mut_ptr(),
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: `data_in` points to valid UTF-8 bytes for the duration of `CryptProtectData`;
        // `data_out.pbData` is freed with `LocalFree` if non-null.
        let ok = unsafe {
            CryptProtectData(
                &data_in,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "CryptProtectData failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let protected = if data_out.pbData.is_null() || data_out.cbData == 0 {
            Vec::new()
        } else {
            let slice =
                unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) };
            let out = slice.to_vec();
            unsafe {
                LocalFree(data_out.pbData as _);
            }
            out
        };
        Ok(format!(
            "{DPAPI_PREFIX}{}",
            base64::engine::general_purpose::STANDARD.encode(protected)
        ))
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(format!("{PLAIN_PREFIX}{plain}"))
    }
}

pub fn unprotect_secret(protected: &str) -> Result<String, String> {
    if protected.is_empty() {
        return Ok(String::new());
    }
    if let Some(raw) = protected.strip_prefix(PLAIN_PREFIX) {
        return Ok(raw.to_string());
    }
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
    let Some(encoded) = protected.strip_prefix(DPAPI_PREFIX) else {
        return Ok(protected.to_string());
    };

    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
        };

        let mut cipher = base64::engine::general_purpose::STANDARD
            .decode(encoded.as_bytes())
            .map_err(|e| format!("Invalid DPAPI base64 payload: {e}"))?;
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(cipher.len())
                .map_err(|_| "Protected secret exceeds u32 length".to_string())?,
            pbData: cipher.as_mut_ptr(),
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // SAFETY: `data_in` points to valid decoded bytes for `CryptUnprotectData`;
        // `data_out.pbData` is released via `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &data_in,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "CryptUnprotectData failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let plain_bytes = if data_out.pbData.is_null() || data_out.cbData == 0 {
            Vec::new()
        } else {
            let slice =
                unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) };
            let out = slice.to_vec();
            unsafe {
                LocalFree(data_out.pbData as _);
            }
            out
        };
        String::from_utf8(plain_bytes)
            .map_err(|e| format!("Unprotected secret is not valid UTF-8: {e}"))
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err("DPAPI payloads can only be decrypted on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_secret_stays_empty() {
        assert_eq!(protect_secret("").unwrap(), "");
        assert_eq!(unprotect_secret("").unwrap(), "");
    }

    #[test]
    fn protect_and_unprotect_roundtrips() {
        let original = "mio-api-secret-!@#123";
        let protected = protect_secret(original).unwrap();
        #[cfg(target_os = "windows")]
        assert!(protected.starts_with(DPAPI_PREFIX));
        assert_eq!(protect_secret(&protected).unwrap(), protected);
        assert_eq!(unprotect_secret(&protected).unwrap(), original);
    }

    #[test]
    fn plain_passthrough_unprotects_cleanly() {
        assert_eq!(unprotect_secret("legacy-raw").unwrap(), "legacy-raw");
    }
}
