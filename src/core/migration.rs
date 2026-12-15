// SPDX-License-Identifier: GPL-3.0-only
//! Google Authenticator's "Transfer accounts" QR codes (Migration.kt):
//! `otpauth-migration://offline?data=...`, a Base64 protocol buffer (MigrationPayload), read and
//! written with a small hand-written protobuf reader and writer.
//!
//! MigrationPayload: 1 = OtpParameters (repeated), 2 = version, 3 = batch_size, 4 = batch_index,
//! 5 = batch_id. OtpParameters: 1 secret, 2 name, 3 issuer, 4 algorithm (1 SHA1, 2 SHA256,
//! 3 SHA512, 4 MD5), 5 digits (1 six, 2 eight), 6 type (1 HOTP, 2 TOTP), 7 counter.

use crate::FormatError;
use crate::codec::b64;
use crate::otp::{Algo, Entry, OtpInfo, OtpType};
use crate::uri::{self, Link};

pub struct Batch {
    pub entries: Vec<Entry>,
    pub index: i32,
    pub size: i32,
    pub id: i32,
}

/// Accounts per QR code when exporting, as Aegis does (keeps each code small enough to scan).
pub const PER_CODE: usize = 10;

/// Whether Google Authenticator can take [e]: TOTP with a 30-second period or HOTP, 6 digits,
/// SHA-1 (the same rule as Aegis's export).
pub fn exportable(e: &Entry) -> bool {
    let i = &e.info;
    (i.otp_type == OtpType::Hotp || (i.otp_type == OtpType::Totp && i.period == 30)) && i.digits == 6 && i.algo == Algo::Sha1
}

/// `otpauth-migration://` links for [entries] (the [exportable] ones), [PER_CODE] per link, one batch.
pub fn build(entries: &[Entry], batch_id: Option<i32>) -> Vec<String> {
    let id = batch_id.unwrap_or_else(|| (u32::from_le_bytes(crate::crypto::random::<4>()) & 0x7FFF_FFFF) as i32);
    let ok: Vec<&Entry> = entries.iter().filter(|e| exportable(e)).collect();
    let chunks: Vec<&[&Entry]> = ok.chunks(PER_CODE).collect();
    chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| {
            let mut w = ProtoWriter::default();
            for e in chunk.iter() {
                w.bytes(1, &params(e));
            }
            w.varint(2, 1);
            w.varint(3, chunks.len() as u64);
            w.varint(4, index as u64);
            w.varint(5, id as u64);
            let data = b64::encode(&w.out);
            format!("otpauth-migration://offline?data={}", form_encode(&data))
        })
        .collect()
}

/// java.net.URLEncoder.encode (spaces as '+').
fn form_encode(s: &str) -> String {
    uri::encode_query(s).replace("%20", "+")
}

fn params(e: &Entry) -> Vec<u8> {
    let mut w = ProtoWriter::default();
    w.bytes(1, &e.info.secret);
    w.bytes(2, e.name.as_bytes());
    w.bytes(3, e.issuer.as_bytes());
    w.varint(4, 1);
    w.varint(5, 1);
    if e.info.otp_type == OtpType::Hotp {
        w.varint(6, 1);
        w.varint(7, e.info.counter as u64);
    } else {
        w.varint(6, 2);
    }
    w.out
}

pub fn parse(link_text: &str) -> Result<Batch, FormatError> {
    let link = Link::parse(link_text.trim())?;
    if link.scheme != uri::SCHEME_MIGRATION {
        return Err(FormatError::new("Not a Google Authenticator transfer link"));
    }
    if link.host != "offline" {
        return Err(FormatError::new("Unsupported transfer link"));
    }
    // Base64; '+' arrives as a space when the link wasn't encoded.
    let raw = link.query.get("data").ok_or_else(|| FormatError::new("The transfer link has no data"))?;
    parse_payload(&b64::decode_lenient(raw)?)
}

pub fn parse_payload(bytes: &[u8]) -> Result<Batch, FormatError> {
    let mut r = ProtoReader { b: bytes, i: 0 };
    let mut entries = Vec::new();
    let (mut index, mut size, mut id) = (0, 1, 0);
    while r.has_more() {
        let (field, wire) = r.tag()?;
        match (field, wire) {
            (1, 2) => entries.push(parse_params(&r.bytes()?)?),
            (3, 0) => size = r.varint()? as i32,
            (4, 0) => index = r.varint()? as i32,
            (5, 0) => id = r.varint()? as i32,
            _ => r.skip(wire)?,
        }
    }
    Ok(Batch { entries, index, size, id })
}

fn parse_params(bytes: &[u8]) -> Result<Entry, FormatError> {
    let mut r = ProtoReader { b: bytes, i: 0 };
    let (mut secret, mut name, mut issuer) = (Vec::new(), String::new(), String::new());
    let (mut algo, mut digits, mut t, mut counter) = (0u64, 0u64, 0u64, 0u64);
    while r.has_more() {
        let (field, wire) = r.tag()?;
        match (field, wire) {
            (1, 2) => secret = r.bytes()?,
            (2, 2) => name = String::from_utf8_lossy(&r.bytes()?).to_string(),
            (3, 2) => issuer = String::from_utf8_lossy(&r.bytes()?).to_string(),
            (4, 0) => algo = r.varint()?,
            (5, 0) => digits = r.varint()?,
            (6, 0) => t = r.varint()?,
            (7, 0) => counter = r.varint()?,
            _ => r.skip(wire)?,
        }
    }
    if secret.is_empty() {
        return Err(FormatError::new("An account in the transfer has no secret"));
    }
    let a = match algo {
        0 | 1 => Algo::Sha1,
        2 => Algo::Sha256,
        3 => Algo::Sha512,
        _ => return Err(FormatError::new(format!("Unsupported hash in the transfer: {algo}"))),
    };
    let d = match digits {
        0 | 1 => 6,
        2 => 8,
        _ => return Err(FormatError::new(format!("Unsupported digits in the transfer: {digits}"))),
    };
    let ty = match t {
        0 | 2 => OtpType::Totp,
        1 => OtpType::Hotp,
        _ => return Err(FormatError::new(format!("Unsupported code type in the transfer: {t}"))),
    };
    // Like Aegis: an "Issuer:Account" name without a separate issuer is split.
    if issuer.is_empty() {
        if let Some(c) = name.find(':') {
            issuer = name[..c].to_string();
            name = name[c + 1..].to_string();
        }
    }
    Ok(Entry::new(&name, &issuer, OtpInfo::full(ty, secret, a, d, 30, if ty == OtpType::Hotp { counter as i64 } else { 0 }, None)))
}

struct ProtoReader<'a> {
    b: &'a [u8],
    i: usize,
}

impl ProtoReader<'_> {
    fn has_more(&self) -> bool {
        self.i < self.b.len()
    }

    fn tag(&mut self) -> Result<(u64, u64), FormatError> {
        let t = self.varint()?;
        Ok((t >> 3, t & 7))
    }

    fn varint(&mut self) -> Result<u64, FormatError> {
        let mut shift = 0;
        let mut result: u64 = 0;
        loop {
            let v = *self.b.get(self.i).ok_or_else(damaged)?;
            self.i += 1;
            result |= ((v & 0x7F) as u64) << shift;
            if v & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift > 63 {
                return Err(damaged());
            }
        }
    }

    fn bytes(&mut self) -> Result<Vec<u8>, FormatError> {
        let len = self.varint()? as usize;
        let end = self.i.checked_add(len).filter(|&e| e <= self.b.len()).ok_or_else(damaged)?;
        let out = self.b[self.i..end].to_vec();
        self.i = end;
        Ok(out)
    }

    fn skip(&mut self, wire: u64) -> Result<(), FormatError> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => self.i += 8,
            2 => {
                self.bytes()?;
            }
            5 => self.i += 4,
            _ => return Err(damaged()),
        }
        if self.i > self.b.len() {
            return Err(damaged());
        }
        Ok(())
    }
}

fn damaged() -> FormatError {
    FormatError::new("Damaged transfer data")
}

#[derive(Default)]
struct ProtoWriter {
    out: Vec<u8>,
}

impl ProtoWriter {
    fn raw(&mut self, v: u64) {
        let mut x = v;
        loop {
            if x & !0x7F == 0 {
                self.out.push(x as u8);
                return;
            }
            self.out.push(((x & 0x7F) | 0x80) as u8);
            x >>= 7;
        }
    }

    fn varint(&mut self, field: u64, v: u64) {
        self.raw(field << 3);
        self.raw(v);
    }

    fn bytes(&mut self, field: u64, b: &[u8]) {
        self.raw((field << 3) | 2);
        self.raw(b.len() as u64);
        self.out.extend_from_slice(b);
    }
}

#[cfg(test)]
mod tests {
    //! MigrationTest (FormatTest.kt) and GoogleExportTest (MoreImportersTest.kt). Samples from the
    //! extract_otp_secrets project (example_export.txt, GPL-3.0).
    use super::*;
    use crate::codec::base32;

    #[test]
    fn totp_with_issuer() {
        let b = parse("otpauth-migration://offline?data=CjUKEPqlBekzoNEukL7qlsjBCDYSDnBpQHJhc3BiZXJyeXBpGgtyYXNwYmVycnlwaSABKAEwAhABGAEgACjr4JKK%2B%2F%2F%2F%2F%2F8B").unwrap();
        assert_eq!(1, b.entries.len());
        let e = &b.entries[0];
        assert_eq!("pi@raspberrypi", e.name);
        assert_eq!("raspberrypi", e.issuer);
        assert_eq!("7KSQL2JTUDIS5EF65KLMRQIIGY", base32::encode(&e.info.secret));
        assert_eq!(OtpType::Totp, e.info.otp_type);
        assert_eq!(6, e.info.digits);
    }

    #[test]
    fn totp_without_issuer() {
        let b = parse("otpauth-migration://offline?data=CigKEPqlBekzoNEukL7qlsjBCDYSDnBpQHJhc3BiZXJyeXBpIAEoATACEAEYASAAKLzjp5n4%2F%2F%2F%2F%2FwE%3D").unwrap();
        assert_eq!(1, b.entries.len());
        let e = &b.entries[0];
        assert_eq!("pi@raspberrypi", e.name);
        assert_eq!("", e.issuer);
        assert_eq!("7KSQL2JTUDIS5EF65KLMRQIIGY", base32::encode(&e.info.secret));
    }

    #[test]
    fn rejects_other_links() {
        assert!(parse("otpauth-migration://online?data=AAAA").is_err());
        assert!(parse("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP").is_err());
        assert!(parse("otpauth-migration://offline?data=CjUK").is_err());
    }

    #[test]
    fn google_export_round_trip() {
        let accounts: Vec<Entry> = (0..23)
            .map(|i: i64| {
                let t = if i % 5 == 0 { OtpType::Hotp } else { OtpType::Totp };
                let secret: Vec<u8> = (0..20).map(|k: i64| (k * 7 + i) as u8).collect();
                let mut info = OtpInfo::new(t, secret);
                info.counter = if i % 5 == 0 { i } else { 0 };
                Entry::new(&format!("user{i}@example.com"), &format!("Site {i}"), info)
            })
            .collect();
        let mut eight = OtpInfo::new(OtpType::Totp, vec![2; 20]);
        eight.digits = 8;
        let mut period = OtpInfo::new(OtpType::Totp, vec![3; 20]);
        period.period = 60;
        let mut sha = OtpInfo::new(OtpType::Totp, vec![4; 20]);
        sha.algo = Algo::Sha256;
        let skipped = vec![
            Entry::new("s", "Steam", OtpInfo::new(OtpType::Steam, vec![1; 20])),
            Entry::new("e", "Eight", eight),
            Entry::new("p", "Period", period),
            Entry::new("a", "Sha256", sha),
        ];
        let all: Vec<Entry> = accounts.iter().cloned().chain(skipped).collect();
        let links = build(&all, Some(1234));
        assert_eq!(3, links.len());
        let mut back = Vec::new();
        for (i, l) in links.iter().enumerate() {
            let b = parse(l).unwrap();
            assert_eq!(i as i32, b.index);
            assert_eq!(3, b.size);
            assert_eq!(1234, b.id);
            back.extend(b.entries);
        }
        assert_eq!(accounts.len(), back.len());
        for (a, b) in accounts.iter().zip(back.iter()) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.issuer, b.issuer);
            assert_eq!(a.info, b.info);
        }
        assert_eq!(accounts.len(), crate::importers::read_uri_list(&links.join("\n")).entries.len());
    }
}
