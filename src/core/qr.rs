// SPDX-License-Identifier: GPL-3.0-only
//! Reading QR codes from grey pixels, with the pure-Rust rqrr decoder (the Android app uses
//! zxing-cpp): from camera frames and from pictures. Like zxing's tryInvert, a picture with a light
//! code on a dark background is tried inverted too.

/// The text of the first QR code in [luma] ([w] × [h], one byte per pixel), or None.
pub fn decode_luma(luma: &[u8], w: usize, h: usize) -> Option<String> {
    if w < 21 || h < 21 || luma.len() < w * h {
        return None;
    }
    for invert in [false, true] {
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
            let v = luma[y * w + x];
            if invert { 255 - v } else { v }
        });
        for g in img.detect_grids() {
            if let Ok((_, text)) = g.decode() {
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

/// A QR code for [text] as grey pixels: [scale] pixels per module, a quiet zone of 4 modules.
/// For tests and for checking the scanner with made-up codes.
pub fn render(text: &str, scale: usize) -> (Vec<u8>, usize) {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).expect("text fits a QR code");
    let n = code.size() as usize;
    let side = (n + 8) * scale;
    let mut px = vec![255u8; side * side];
    for y in 0..n {
        for x in 0..n {
            if code.get_module(x as i32, y as i32) {
                for dy in 0..scale {
                    for dx in 0..scale {
                        px[((y + 4) * scale + dy) * side + (x + 4) * scale + dx] = 0;
                    }
                }
            }
        }
    }
    (px, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "otpauth://totp/Example:alex@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

    #[test]
    fn reads_generated_codes() {
        let (px, side) = render(LINK, 6);
        assert_eq!(Some(LINK.to_string()), decode_luma(&px, side, side));
    }

    /// On a bigger, noisy, off-centre canvas, and light on dark.
    #[test]
    fn reads_codes_in_a_picture() {
        let (code, side) = render(LINK, 5);
        let (w, h) = (side * 2 + 37, side + 120);
        let mut seed = 11u32;
        let mut px: Vec<u8> = (0..w * h).map(|_| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            200 + ((seed >> 16) % 40) as u8
        }).collect();
        for y in 0..side {
            for x in 0..side {
                px[(y + 60) * w + x + 90] = code[y * side + x];
            }
        }
        assert_eq!(Some(LINK.to_string()), decode_luma(&px, w, h));
        let inverted: Vec<u8> = px.iter().map(|v| 255 - v).collect();
        assert_eq!(Some(LINK.to_string()), decode_luma(&inverted, w, h));
        // A Google Authenticator transfer link (bigger code).
        let links = crate::migration::build(&[crate::otp::Entry::new("alex@example.com", "Example", crate::otp::OtpInfo::new(crate::otp::OtpType::Totp, vec![7; 20]))], Some(1));
        let (g, gs) = render(&links[0], 4);
        assert_eq!(Some(links[0].clone()), decode_luma(&g, gs, gs));
    }

    #[test]
    fn nothing_in_noise() {
        let mut seed = 3u32;
        let px: Vec<u8> = (0..300 * 200).map(|_| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) as u8
        }).collect();
        assert_eq!(None, decode_luma(&px, 300, 200));
        assert_eq!(None, decode_luma(&[], 0, 0));
    }
}
