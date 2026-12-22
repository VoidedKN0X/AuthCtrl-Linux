// SPDX-License-Identifier: GPL-3.0-only
//! Base32 (the encoding of OTP secrets), hex and Base64 (Codec.kt).

use crate::FormatError;

/// Base32 (RFC 4648).
pub mod base32 {
    use super::FormatError;

    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

    /// Decodes [text], forgiving the ways people and apps write secrets: lower case, spaces,
    /// dashes and `=` padding are all fine. Any other character is an error.
    pub fn decode(text: &str) -> Result<Vec<u8>, FormatError> {
        let mut out = Vec::with_capacity(text.len() * 5 / 8);
        let mut buffer: u32 = 0;
        let mut bits = 0;
        for ch in text.chars() {
            if matches!(ch, ' ' | '-' | '\t' | '\n' | '\r' | '=') {
                continue;
            }
            let up = ch.to_ascii_uppercase();
            let Some(v) = ALPHABET.iter().position(|&a| a as char == up) else {
                return Err(FormatError::new("The secret has a character that isn't Base32"));
            };
            buffer = (buffer << 5) | v as u32;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                out.push(((buffer >> bits) & 0xFF) as u8);
            }
        }
        Ok(out)
    }

    /// Encodes without padding, the way Aegis and most authenticator apps write secrets.
    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity((data.len() * 8).div_ceil(5));
        let mut buffer: u32 = 0;
        let mut bits = 0;
        for &b in data {
            buffer = (buffer << 8) | b as u32;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
        }
        out
    }
}

/// Lower-case hexadecimal (the Aegis vault header, mOTP secrets).
pub mod hex {
    use super::FormatError;

    pub fn encode(data: &[u8]) -> String {
        const D: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(data.len() * 2);
        for &b in data {
            s.push(D[(b >> 4) as usize] as char);
            s.push(D[(b & 15) as usize] as char);
        }
        s
    }

    pub fn decode(text: &str) -> Result<Vec<u8>, FormatError> {
        let s = text.trim().as_bytes();
        if !s.len().is_multiple_of(2) {
            return Err(FormatError::new("Odd number of hex digits"));
        }
        let digit = |c: u8| -> Result<u8, FormatError> {
            match c {
                b'0'..=b'9' => Ok(c - b'0'),
                b'a'..=b'f' => Ok(c - b'a' + 10),
                b'A'..=b'F' => Ok(c - b'A' + 10),
                _ => Err(FormatError::new("Not a hex digit")),
            }
        };
        s.chunks(2).map(|p| Ok((digit(p[0])? << 4) | digit(p[1])?)).collect()
    }
}

/// Standard Base64 with padding (the Aegis vault, 2FAS files).
pub mod b64 {
    use super::FormatError;

    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for c in data.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            out.push(A[(n >> 18 & 63) as usize] as char);
            out.push(A[(n >> 12 & 63) as usize] as char);
            out.push(if c.len() > 1 { A[(n >> 6 & 63) as usize] as char } else { '=' });
            out.push(if c.len() > 2 { A[(n & 63) as usize] as char } else { '=' });
        }
        out
    }

    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }

    /// Decodes standard Base64; line breaks and other whitespace are skipped (Java's MIME decoder).
    pub fn decode(text: &str) -> Result<Vec<u8>, FormatError> {
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let mut buf: u32 = 0;
        let mut bits = 0;
        let mut padding = false;
        for &c in text.trim().as_bytes() {
            if c == b'=' {
                padding = true;
                continue;
            }
            let Some(v) = value(c) else {
                if c.is_ascii_whitespace() {
                    continue;
                }
                return Err(FormatError::new("Not Base64"));
            };
            if padding {
                return Err(FormatError::new("Not Base64"));
            }
            buf = (buf << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buf >> bits & 0xFF) as u8);
            }
        }
        if bits >= 6 {
            return Err(FormatError::new("Not Base64"));
        }
        Ok(out)
    }

    /// Base64 as found in links: standard or URL-safe alphabet, padding optional.
    pub fn decode_lenient(text: &str) -> Result<Vec<u8>, FormatError> {
        let s: String = text.trim().chars().map(|c| match c {
            '-' => '+',
            '_' => '/',
            ' ' => '+',
            c => c,
        }).collect();
        decode(&s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(b64::decode(&b64::encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(b64::encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64::encode(b"fo"), "Zm8=");
        assert_eq!(b64::decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert_eq!(b64::decode_lenient("Zm8").unwrap(), b"fo");
        assert!(b64::decode("Zm9v!").is_err());
    }
}
