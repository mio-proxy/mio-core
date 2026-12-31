//! Pure-Rust QR code decoder backed by `rqrr` (used by Android Camera2/Gallery scanner via JNI).

/// Decodes the first valid UTF-8 QR code from an 8-bit grayscale luma buffer.
pub fn decode_qr_luma(luma: &[u8], width: usize, height: usize) -> Option<String> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = width.checked_mul(height)?;
    if luma.len() < expected {
        return None;
    }
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| luma[y * width + x]);
    for grid in prepared.detect_grids() {
        if let Ok((_meta, content)) = grid.decode() {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_undersized_buffers() {
        assert_eq!(decode_qr_luma(&[], 0, 0), None);
        assert_eq!(decode_qr_luma(&[], 10, 10), None);
        assert_eq!(decode_qr_luma(&[255u8; 50], 10, 10), None);
    }

    #[test]
    fn blank_image_returns_none() {
        let white = vec![255u8; 64 * 64];
        assert_eq!(decode_qr_luma(&white, 64, 64), None);
    }
}
