//! Cross-platform session-local process icon extractor returning PNG data URIs.
//!
//! Uses only native OS APIs already linked by `mio-os` (`windows-sys` on Windows,
//! `objc2-app-kit` on macOS, `.desktop`/PNG scan on Linux) plus `flate2` for
//! minimal RGBA PNG encoding — avoiding `image`, `resvg`, or C/ObjC toolchains.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use base64::{Engine as _, engine::general_purpose::STANDARD};

const CACHE_CAPACITY: usize = 128;
const MAX_BATCH: usize = 16;
#[cfg(any(windows, target_os = "macos"))]
const ICON_PIXELS: usize = 32;

struct CacheEntry {
    data_uri: Option<String>,
    last_used: u64,
}

#[derive(Default)]
struct IconCache {
    entries: HashMap<String, CacheEntry>,
    tick: u64,
}

impl IconCache {
    fn get(&mut self, key: &str) -> Option<&Option<String>> {
        if self.entries.contains_key(key) {
            self.tick += 1;
            let tick = self.tick;
            if let Some(entry) = self.entries.get_mut(key) {
                entry.last_used = tick;
                return Some(&entry.data_uri);
            }
        }
        None
    }

    fn insert(&mut self, key: String, data_uri: Option<String>) {
        if self.entries.len() >= CACHE_CAPACITY && !self.entries.contains_key(&key) {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest_key);
            }
        }
        self.tick += 1;
        let last_used = self.tick;
        self.entries.insert(
            key,
            CacheEntry {
                data_uri,
                last_used,
            },
        );
    }
}

fn global_cache() -> &'static Mutex<IconCache> {
    static CACHE: OnceLock<Mutex<IconCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(IconCache::default()))
}

/// Returns the filename segment after the last `/` or `\`.
pub fn extract_process_basename(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// Validates and normalizes a Windows executable path.
/// Rejects UNC paths, relative paths, and non-`.exe` files.
pub fn normalize_windows_exe_path(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_matches('"');
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped;
    }
    let bytes = s.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    if !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    if bytes[2] != b'\\' && bytes[2] != b'/' {
        return None;
    }
    if !s.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    Some(s.replace('/', r"\"))
}

/// Walks an absolute macOS path upward to locate its enclosing `.app` bundle root.
pub fn extract_macos_app_bundle_root(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let mut current = std::path::Path::new(trimmed);
    loop {
        if let Some(ext) = current.extension().and_then(|e| e.to_str())
            && ext.eq_ignore_ascii_case("app")
        {
            return Some(current.to_string_lossy().into_owned());
        }
        current = current.parent()?;
    }
}

/// Standard IEEE 802.3 CRC32 for PNG chunk checksums.
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = if (crc & 1) != 0 { 0xEDB8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    let len = data.len() as u32;
    out.extend_from_slice(&len.to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encodes tightly-packed 8-bit RGBA pixels into a valid PNG byte buffer.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write as _;

    let row_bytes = (width as usize).checked_mul(4)?;
    let expected_len = row_bytes.checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return None;
    }

    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..height as usize {
        raw_scanlines.push(0u8); // filter type: None
        let start = y * row_bytes;
        raw_scanlines.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw_scanlines).ok()?;
    let compressed = encoder.finish().ok()?;

    let mut out = Vec::with_capacity(compressed.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &compressed);
    write_png_chunk(&mut out, b"IEND", &[]);
    Some(out)
}

#[cfg(windows)]
fn extract_icon_data_uri(key: &str) -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, SelectObject,
    };
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON};

    const DRIVE_REMOTE: u32 = 4;

    fn wide_nul(s: &str) -> Vec<u16> {
        OsString::from(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn find_running_exe_path(exe_name: &str) -> Option<String> {
        let target = exe_name.to_ascii_lowercase();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap == -1isize as _ {
                return None;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found = None;
            let mut ok = Process32FirstW(snap, &mut entry);
            while ok != 0 {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = OsString::from_wide(&entry.szExeFile[..end])
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if name == target {
                    let proc_handle =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                    if !proc_handle.is_null() {
                        let mut buf = vec![0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &mut len)
                            != 0
                            && len > 0
                        {
                            found = Some(
                                OsString::from_wide(&buf[..len as usize])
                                    .to_string_lossy()
                                    .into_owned(),
                            );
                        }
                        CloseHandle(proc_handle);
                        if found.is_some() {
                            break;
                        }
                    }
                }
                ok = Process32NextW(snap, &mut entry);
            }
            CloseHandle(snap);
            found
        }
    }

    let trimmed = key.trim().trim_matches('"');
    let candidate = if trimmed.contains(['\\', '/']) {
        trimmed.to_string()
    } else {
        find_running_exe_path(trimmed)?
    };
    let normalized = normalize_windows_exe_path(&candidate)?;
    let drive_root = format!(r"{}:\", &normalized[..1]);
    let drive_w = wide_nul(&drive_root);
    if unsafe { GetDriveTypeW(drive_w.as_ptr()) } == DRIVE_REMOTE {
        return None;
    }

    let path_w = wide_nul(&normalized);
    let mut large: HICON = std::ptr::null_mut();
    let mut small: HICON = std::ptr::null_mut();
    let extracted = unsafe { ExtractIconExW(path_w.as_ptr(), 0, &mut large, &mut small, 1) };
    if extracted == 0 || extracted == u32::MAX || (large.is_null() && small.is_null()) {
        return None;
    }
    let icon = if !large.is_null() {
        if !small.is_null() {
            unsafe { DestroyIcon(small) };
        }
        large
    } else {
        small
    };

    let size = ICON_PIXELS as i32;
    let pixel_bytes = ICON_PIXELS * ICON_PIXELS * 4;
    let mut rgba = vec![0u8; pixel_bytes];

    let rendered = unsafe {
        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        if hdc.is_null() {
            DestroyIcon(icon);
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed(); 1],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(
            hdc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if dib.is_null() || bits.is_null() {
            if !dib.is_null() {
                DeleteObject(dib);
            }
            DeleteDC(hdc);
            DestroyIcon(icon);
            return None;
        }
        let old_obj = SelectObject(hdc, dib);
        std::ptr::write_bytes(bits as *mut u8, 0, pixel_bytes);
        let draw_ok = DrawIconEx(
            hdc,
            0,
            0,
            icon,
            size,
            size,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        );
        if draw_ok != 0 {
            let src = std::slice::from_raw_parts(bits as *const u8, pixel_bytes);
            let mut any_alpha = false;
            for i in (0..pixel_bytes).step_by(4) {
                let b = src[i];
                let g = src[i + 1];
                let r = src[i + 2];
                let a = src[i + 3];
                if a != 0 {
                    any_alpha = true;
                }
                rgba[i] = r;
                rgba[i + 1] = g;
                rgba[i + 2] = b;
                rgba[i + 3] = a;
            }
            if !any_alpha {
                for i in (0..pixel_bytes).step_by(4) {
                    if (rgba[i] | rgba[i + 1] | rgba[i + 2]) != 0 {
                        rgba[i + 3] = 255;
                    }
                }
            }
        }
        SelectObject(hdc, old_obj);
        DeleteObject(dib);
        DeleteDC(hdc);
        DestroyIcon(icon);
        draw_ok != 0
    };

    if !rendered {
        return None;
    }
    let png = encode_rgba_png(ICON_PIXELS as u32, ICON_PIXELS as u32, &rgba)?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

#[cfg(target_os = "macos")]
fn extract_icon_data_uri(key: &str) -> Option<String> {
    use objc2::AnyThread;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSCalibratedRGBColorSpace, NSCompositingOperation,
        NSGraphicsContext, NSWorkspace,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    static EXTRACT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Serialize AppKit icon rendering across Tokio blocking worker threads.
    let _guard = EXTRACT_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let resolved = if trimmed.starts_with('/') {
            extract_macos_app_bundle_root(trimmed)
                .filter(|p| std::path::Path::new(p).exists())
                .or_else(|| {
                    std::path::Path::new(trimmed)
                        .exists()
                        .then(|| trimmed.to_string())
                })?
        } else {
            let apps = workspace.runningApplications();
            let count = apps.count();
            let mut found = None;
            for i in 0..count {
                let app = apps.objectAtIndex(i);
                let matches = app
                    .executableURL()
                    .and_then(|u| u.path())
                    .map(|p| {
                        let s = p.to_string();
                        extract_process_basename(&s).eq_ignore_ascii_case(trimmed)
                    })
                    .unwrap_or(false);
                if matches {
                    if let Some(bundle_path) = app.bundleURL().and_then(|u| u.path()) {
                        found = Some(bundle_path.to_string());
                        break;
                    }
                }
            }
            found?
        };

        let image = workspace.iconForFile(&NSString::from_str(&resolved));
        let px = ICON_PIXELS as isize;
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                px,
                px,
                8,
                4,
                true,
                false,
                NSCalibratedRGBColorSpace,
                0,
                0,
            )
        }?;

        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        let dst = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(ICON_PIXELS as f64, ICON_PIXELS as f64),
        );
        let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        image.drawInRect_fromRect_operation_fraction(
            dst,
            zero,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        let props = NSDictionary::new();
        let png_data =
            unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }?;
        let bytes = png_data.to_vec();
        if bytes.is_empty() {
            return None;
        }
        Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    })
}

#[cfg(target_os = "linux")]
fn build_linux_desktop_icon_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/applications"),
        std::path::PathBuf::from("/usr/local/share/applications"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.insert(
            0,
            std::path::PathBuf::from(home).join(".local/share/applications"),
        );
    }

    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.len() == 0 || meta.len() > 64 * 1024 {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut in_entry = false;
            let mut exec_bin: Option<String> = None;
            let mut icon_val: Option<String> = None;
            for line in content.lines() {
                let t = line.trim();
                if t.starts_with('[') && t.ends_with(']') {
                    in_entry = t == "[Desktop Entry]";
                    continue;
                }
                if !in_entry {
                    continue;
                }
                if let Some(val) = t.strip_prefix("Exec=") {
                    let first = val.trim().split_whitespace().next().unwrap_or("");
                    let bin = extract_process_basename(first).to_ascii_lowercase();
                    if !bin.is_empty() {
                        exec_bin = Some(bin);
                    }
                } else if let Some(val) = t.strip_prefix("Icon=") {
                    let ic = val.trim();
                    if !ic.is_empty() {
                        icon_val = Some(ic.to_string());
                    }
                }
            }
            if let (Some(bin), Some(ic)) = (exec_bin, icon_val) {
                map.entry(bin).or_insert(ic);
            }
        }
    }
    map
}

#[cfg(target_os = "linux")]
fn resolve_linux_png_path(icon: &str) -> Option<std::path::PathBuf> {
    let as_path = std::path::Path::new(icon);
    if as_path.is_absolute() {
        let is_png = as_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            .unwrap_or(false);
        return (is_png && as_path.is_file()).then(|| as_path.to_path_buf());
    }

    let mut candidates = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        for sz in ["48x48", "32x32", "64x64"] {
            candidates.push(format!(
                "{home}/.local/share/icons/hicolor/{sz}/apps/{icon}.png"
            ));
        }
    }
    for sz in ["48x48", "32x32", "64x64", "128x128"] {
        candidates.push(format!("/usr/share/icons/hicolor/{sz}/apps/{icon}.png"));
    }
    candidates.push(format!("/usr/share/pixmaps/{icon}.png"));

    candidates
        .into_iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn extract_icon_data_uri(key: &str) -> Option<String> {
    static DESKTOP_MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    let base = extract_process_basename(key).to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    let map = DESKTOP_MAP.get_or_init(build_linux_desktop_icon_map);
    let icon_name = map.get(&base).map(String::as_str).unwrap_or(&base);
    let png_path = resolve_linux_png_path(icon_name)?;
    let meta = std::fs::metadata(&png_path).ok()?;
    if meta.len() == 0 || meta.len() > 256 * 1024 {
        return None;
    }
    let bytes = std::fs::read(&png_path).ok()?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn extract_icon_data_uri(_key: &str) -> Option<String> {
    None
}

/// Resolves PNG data URIs for up to `MAX_BATCH` process paths per call using an LRU cache.
pub fn resolve_process_icons(keys: &[String]) -> HashMap<String, String> {
    let mut result = HashMap::new();
    let mut misses = Vec::new();
    {
        let mut cache = match global_cache().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        for raw in keys {
            let key = raw.trim();
            if key.is_empty() || result.contains_key(key) {
                continue;
            }
            if let Some(cached) = cache.get(key) {
                if let Some(uri) = cached {
                    result.insert(key.to_string(), uri.clone());
                }
            } else if misses.len() < MAX_BATCH && !misses.iter().any(|m: &String| m == key) {
                misses.push(key.to_string());
            }
        }
    }

    if misses.is_empty() {
        return result;
    }

    let extracted: Vec<(String, Option<String>)> = misses
        .into_iter()
        .map(|k| {
            let uri = extract_icon_data_uri(&k);
            (k, uri)
        })
        .collect();

    let mut cache = match global_cache().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    for (k, uri) in extracted {
        if let Some(ref val) = uri {
            result.insert(k.clone(), val.clone());
        }
        cache.insert(k, uri);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rgba_png_produces_valid_png_structure() {
        let rgba = vec![255u8; 4 * 4 * 4];
        let png = encode_rgba_png(4, 4, &rgba).expect("png bytes");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert!(encode_rgba_png(0, 4, &[]).is_none());
        assert!(encode_rgba_png(2, 2, &[0u8; 4]).is_none());
    }

    #[test]
    fn normalize_windows_exe_path_rejects_unc_and_non_exe() {
        assert_eq!(
            normalize_windows_exe_path(r"\\?\C:/Windows/explorer.exe"),
            Some(r"C:\Windows\explorer.exe".to_string())
        );
        assert_eq!(
            normalize_windows_exe_path(r#" "D:\Apps\Chrome\chrome.EXE" "#),
            Some(r"D:\Apps\Chrome\chrome.EXE".to_string())
        );
        assert!(normalize_windows_exe_path(r"\\server\share\foo.exe").is_none());
        assert!(normalize_windows_exe_path("chrome.exe").is_none());
        assert!(normalize_windows_exe_path(r"C:\Windows\notepad.txt").is_none());
    }

    #[test]
    fn extract_macos_app_bundle_root_walks_to_app_dir() {
        assert_eq!(
            extract_macos_app_bundle_root(
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
            ),
            Some("/Applications/Google Chrome.app".to_string())
        );
        assert_eq!(
            extract_macos_app_bundle_root("/System/Applications/Safari.app"),
            Some("/System/Applications/Safari.app".to_string())
        );
        assert!(extract_macos_app_bundle_root("/usr/bin/curl").is_none());
        assert!(extract_macos_app_bundle_root("Chrome").is_none());
    }

    #[test]
    fn extract_process_basename_handles_mixed_separators() {
        assert_eq!(
            extract_process_basename(r"C:\Windows\explorer.exe"),
            "explorer.exe"
        );
        assert_eq!(extract_process_basename("/usr/bin/curl"), "curl");
        assert_eq!(extract_process_basename("chrome.exe"), "chrome.exe");
    }

    #[cfg(windows)]
    #[test]
    fn resolve_process_icons_extracts_explorer_icon() {
        let key = r"C:\Windows\explorer.exe".to_string();
        if !std::path::Path::new(&key).exists() {
            return;
        }
        let resolved = resolve_process_icons(&[key.clone()]);
        let uri = resolved.get(&key).expect("explorer icon data URI");
        assert!(uri.starts_with("data:image/png;base64,"));
        let b64 = uri.strip_prefix("data:image/png;base64,").unwrap();
        let bytes = STANDARD.decode(b64).expect("valid base64");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
