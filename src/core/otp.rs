// SPDX-License-Identifier: GPL-3.0-only
//! The accounts (Model.kt) and their codes (Otp.kt): RFC 4226 (HOTP), RFC 6238 (TOTP), Steam
//! Guard, Yandex Key and mOTP.

use hmac::{KeyInit, Mac};
use sha2::Digest;

use crate::FormatError;
use crate::codec::hex;

/// The kinds of one-time code. [OtpType::id] is the name in the Aegis vault format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OtpType {
    Totp,
    Hotp,
    Steam,
    Yandex,
    Motp,
}

impl OtpType {
    pub const ALL: [OtpType; 5] = [OtpType::Totp, OtpType::Hotp, OtpType::Steam, OtpType::Yandex, OtpType::Motp];

    pub fn id(self) -> &'static str {
        match self {
            OtpType::Totp => "totp",
            OtpType::Hotp => "hotp",
            OtpType::Steam => "steam",
            OtpType::Yandex => "yandex",
            OtpType::Motp => "motp",
        }
    }

    /// Codes that change with the clock (all but HOTP).
    pub fn time_based(self) -> bool {
        self != OtpType::Hotp
    }

    pub fn of(id: &str) -> Result<OtpType, FormatError> {
        let l = id.to_lowercase();
        OtpType::ALL.into_iter().find(|t| t.id() == l).ok_or_else(|| FormatError::new(format!("Unknown code type \"{id}\"")))
    }
}

/// Hash functions; MD5 is for mOTP only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Algo {
    Sha1,
    Sha256,
    Sha512,
    Md5,
}

impl Algo {
    pub fn id(self) -> &'static str {
        match self {
            Algo::Sha1 => "SHA1",
            Algo::Sha256 => "SHA256",
            Algo::Sha512 => "SHA512",
            Algo::Md5 => "MD5",
        }
    }

    /// Reads "SHA1", "sha-1", "HmacSHA1" and the like.
    pub fn parse(text: &str) -> Result<Algo, FormatError> {
        let up = text.trim().to_uppercase();
        let t = up.strip_prefix("HMAC").unwrap_or(&up).replace(['-', '_'], "");
        [Algo::Sha1, Algo::Sha256, Algo::Sha512, Algo::Md5].into_iter().find(|a| a.id() == t).ok_or_else(|| FormatError::new(format!("Unknown hash \"{text}\"")))
    }
}

/// Everything needed to make the codes of one account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtpInfo {
    pub otp_type: OtpType,
    pub secret: Vec<u8>,
    pub algo: Algo,
    pub digits: i32,
    /// Seconds per code for the time-based types.
    pub period: i32,
    /// HOTP only: the counter of the next code.
    pub counter: i64,
    /// Yandex and mOTP only.
    pub pin: Option<String>,
}

impl OtpInfo {
    /// The type's usual settings for [secret].
    pub fn new(otp_type: OtpType, secret: Vec<u8>) -> OtpInfo {
        OtpInfo { otp_type, secret, algo: Self::default_algo(otp_type), digits: Self::default_digits(otp_type), period: Self::default_period(otp_type), counter: 0, pin: None }
    }

    pub fn full(otp_type: OtpType, secret: Vec<u8>, algo: Algo, digits: i32, period: i32, counter: i64, pin: Option<String>) -> OtpInfo {
        OtpInfo { otp_type, secret, algo, digits, period, counter, pin }
    }

    pub fn default_algo(t: OtpType) -> Algo {
        match t {
            OtpType::Yandex => Algo::Sha256,
            OtpType::Motp => Algo::Md5,
            _ => Algo::Sha1,
        }
    }

    pub fn default_digits(t: OtpType) -> i32 {
        match t {
            OtpType::Steam => 5,
            OtpType::Yandex => 8,
            _ => 6,
        }
    }

    pub fn default_period(t: OtpType) -> i32 {
        if t == OtpType::Motp { 10 } else { 30 }
    }

    /// Why these settings can't make a code, or None when they can.
    pub fn problem(&self) -> Option<String> {
        let t = self.otp_type;
        if self.secret.is_empty() {
            return Some("The secret is empty".into());
        }
        if !(1..=10).contains(&self.digits) {
            return Some(format!("Unsupported number of digits: {}", self.digits));
        }
        if t.time_based() && self.period <= 0 {
            return Some("The period must be at least one second".into());
        }
        if self.counter < 0 {
            return Some("The counter can't be negative".into());
        }
        if t == OtpType::Yandex && self.secret.len() != yandex::SECRET_LENGTH {
            return Some("A Yandex secret has 16 bytes".into());
        }
        if (t == OtpType::Yandex || t == OtpType::Motp) && self.pin.as_deref().is_none_or(str::is_empty) {
            return Some("This type needs a PIN".into());
        }
        if t == OtpType::Motp && self.algo != Algo::Md5 {
            return Some("mOTP uses MD5".into());
        }
        if t != OtpType::Motp && self.algo == Algo::Md5 {
            return Some("MD5 is only for mOTP".into());
        }
        None
    }
}

/// An account's own picture, as Aegis stores it: the image in Base64, its MIME type and its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryIcon {
    pub data: String,
    pub mime: Option<String>,
    pub hash: Option<String>,
}

/// A group of entries (a random UUID and a name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub uuid: String,
    pub name: String,
}

/// One account: its codes and what you see in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub uuid: String,
    /// The account name (Aegis: "name").
    pub name: String,
    /// The service (Aegis: "issuer").
    pub issuer: String,
    pub note: String,
    pub favorite: bool,
    pub icon: Option<EntryIcon>,
    /// UUIDs of the groups the entry is in.
    pub groups: Vec<String>,
    pub info: OtpInfo,
}

impl Entry {
    pub fn new(name: &str, issuer: &str, info: OtpInfo) -> Entry {
        Entry { uuid: new_uuid(), name: name.to_string(), issuer: issuer.to_string(), note: String::new(), favorite: false, icon: None, groups: Vec::new(), info }
    }

    /// The title shown in the list: the service, or the account when there is no service.
    pub fn title(&self) -> &str {
        if self.issuer.trim().is_empty() { &self.name } else { &self.issuer }
    }
}

/// Everything in the vault. The order of [entries] is the custom order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct VaultContent {
    pub entries: Vec<Entry>,
    pub groups: Vec<Group>,
}

/// A random (version 4) UUID.
pub fn new_uuid() -> String {
    let mut b = crate::crypto::random::<16>();
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let h = hex::encode(&b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

const STEAM_ALPHABET: &[u8; 26] = b"23456789BCDFGHJKMNPQRTVWXY";

/// The code for [info] at [unix_seconds] (time-based types) or at its counter (HOTP).
pub fn code(info: &OtpInfo, unix_seconds: i64) -> Result<String, FormatError> {
    if let Some(p) = info.problem() {
        return Err(FormatError::new(p));
    }
    Ok(match info.otp_type {
        OtpType::Hotp => decimal(truncate(&hmac(info.algo, &info.secret, info.counter)), info.digits),
        OtpType::Totp => decimal(truncate(&hmac(info.algo, &info.secret, step(unix_seconds, info.period))), info.digits),
        OtpType::Steam => steam(truncate(&hmac(info.algo, &info.secret, step(unix_seconds, info.period))), info.digits),
        OtpType::Yandex => yandex::code(&info.secret, info.pin.as_deref().unwrap_or(""), info.digits, info.period, unix_seconds),
        OtpType::Motp => motp(&info.secret, info.pin.as_deref().unwrap_or(""), info.digits, info.period, unix_seconds),
    })
}

/// Seconds until the current code of a time-based [info] changes, and its share of the period
/// left (1 = fresh).
pub fn remaining(info: &OtpInfo, unix_millis: i64) -> (i64, f32) {
    let period_ms = info.period.max(1) as i64 * 1000;
    let left = period_ms - unix_millis.rem_euclid(period_ms);
    ((left + 999) / 1000, left as f32 / period_ms as f32)
}

pub fn step(unix_seconds: i64, period: i32) -> i64 {
    unix_seconds.div_euclid(period.max(1) as i64)
}

pub fn hmac(algo: Algo, key: &[u8], counter: i64) -> Vec<u8> {
    let msg = counter.to_be_bytes();
    macro_rules! mac {
        ($d:ty) => {{
            let mut m = <hmac::SimpleHmac<$d> as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
            m.update(&msg);
            m.finalize().into_bytes().to_vec()
        }};
    }
    match algo {
        Algo::Sha1 => mac!(sha1::Sha1),
        Algo::Sha256 => mac!(sha2::Sha256),
        Algo::Sha512 => mac!(sha2::Sha512),
        Algo::Md5 => mac!(md5::Md5),
    }
}

/// RFC 4226 dynamic truncation: 31 bits from the offset in the last nibble.
pub fn truncate(hash: &[u8]) -> i32 {
    let o = (hash[hash.len() - 1] & 0xF) as usize;
    (((hash[o] & 0x7F) as i32) << 24) | ((hash[o + 1] as i32) << 16) | ((hash[o + 2] as i32) << 8) | hash[o + 3] as i32
}

fn decimal(code: i32, digits: i32) -> String {
    let mut m: i64 = 1;
    for _ in 0..digits {
        m *= 10;
    }
    format!("{:0width$}", code as i64 % m, width = digits as usize)
}

fn steam(code: i32, digits: i32) -> String {
    let mut c = code as u32;
    let mut s = String::with_capacity(digits as usize);
    for _ in 0..digits {
        s.push(STEAM_ALPHABET[(c % 26) as usize] as char);
        c /= 26;
    }
    s
}

/// Mobile-OTP: MD5 of the time step, the secret in hex and the PIN; the first [digits] hex characters.
fn motp(secret: &[u8], pin: &str, digits: i32, period: i32, unix_seconds: i64) -> String {
    let text = format!("{}{}{}", step(unix_seconds, period), hex::encode(secret), pin);
    let digest = md5::Md5::digest(text.as_bytes());
    let h = hex::encode(&digest);
    h[..(digits.clamp(0, 32) as usize)].to_string()
}

/// Yandex Key codes (8 lower-case letters from SHA-256 over the PIN and secret).
pub mod yandex {
    use super::*;

    pub const SECRET_LENGTH: usize = 16;
    pub const SECRET_FULL_LENGTH: usize = 26;

    /// Yandex secrets are 16 bytes; the 26-byte form typed in by hand carries a checksum, which is
    /// checked and then dropped. Anything else is an error.
    pub fn parse_secret(secret: &[u8]) -> Result<Vec<u8>, FormatError> {
        if secret.len() == SECRET_LENGTH {
            return Ok(secret.to_vec());
        }
        if secret.len() != SECRET_FULL_LENGTH {
            return Err(FormatError::new(format!("A Yandex secret has 16 or 26 bytes, not {}", secret.len())));
        }
        if !checksum_valid(secret) {
            return Err(FormatError::new("The Yandex secret's checksum is wrong"));
        }
        Ok(secret[..SECRET_LENGTH].to_vec())
    }

    /// The 12-bit checksum at the end of a 26-byte secret (a CRC-like reduction with 0x18F3).
    pub fn checksum_valid(secret: &[u8]) -> bool {
        let n = secret.len();
        if n < 2 {
            return false;
        }
        let original = (((secret[n - 2] & 0x0F) as i32) << 8) | secret[n - 1] as i32;
        let mut accum: i32 = 0;
        let mut accum_bits: i32 = 0;
        let mut total_bits = n as i32 * 8 - 12;
        let mut index = 0usize;
        let mut bits_left: i32 = 8;
        while total_bits > 0 {
            let mut need = 13 - accum_bits;
            if total_bits < need {
                need = total_bits;
            }
            while need > 0 {
                let mut cur = (secret[index] as i32) & ((1 << bits_left) - 1) & 0xFF;
                let take = need.min(bits_left);
                cur >>= bits_left - take;
                accum = ((accum << take) | cur) & 0xFFFF;
                total_bits -= take;
                need -= take;
                bits_left -= take;
                accum_bits += take;
                if bits_left == 0 {
                    index += 1;
                    bits_left = 8;
                }
            }
            if accum_bits == 13 {
                accum ^= 0x18F3;
            }
            accum_bits = 16 - leading_zeros16(accum);
        }
        accum == original
    }

    fn leading_zeros16(v: i32) -> i32 {
        if v == 0 { 16 } else { ((v & 0xFFFF) as u32).leading_zeros() as i32 - 16 }
    }

    pub fn code(secret: &[u8], pin: &str, digits: i32, period: i32, unix_seconds: i64) -> String {
        let mut h = sha2::Sha256::new();
        h.update(pin.as_bytes());
        h.update(secret);
        let mut key = h.finalize().to_vec();
        if key[0] == 0 {
            key.remove(0);
        }
        let mut hash = hmac(Algo::Sha256, &key, step(unix_seconds, period));
        let o = (hash[hash.len() - 1] & 0xF) as usize;
        hash[o] &= 0x7F;
        let mut code = i64::from_be_bytes(hash[o..o + 8].try_into().expect("8 bytes"));
        let mut m: i64 = 1;
        for _ in 0..digits {
            m = m.saturating_mul(26);
        }
        code %= m;
        let mut chars = vec![b'a'; digits as usize];
        for i in (0..digits as usize).rev() {
            chars[i] = b'a' + (code % 26) as u8;
            code /= 26;
        }
        String::from_utf8(chars).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    //! OtpTest.kt
    use super::*;
    use crate::codec::{base32, hex};

    const SEED20: &[u8] = b"12345678901234567890";
    const SEED32: &[u8] = b"12345678901234567890123456789012";
    const SEED64: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";

    fn info(t: OtpType, s: &[u8], a: Algo, d: i32, p: i32, c: i64, pin: Option<&str>) -> OtpInfo {
        OtpInfo::full(t, s.to_vec(), a, d, p, c, pin.map(str::to_string))
    }

    /// RFC 4226 appendix D.
    #[test]
    fn hotp_rfc4226() {
        let expected = ["755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583", "399871", "520489"];
        for (counter, c) in expected.iter().enumerate() {
            assert_eq!(*c, code(&info(OtpType::Hotp, SEED20, Algo::Sha1, 6, 30, counter as i64, None), 0).unwrap());
        }
    }

    #[test]
    fn hotp_truncation() {
        let expected = [1284755224, 1094287082, 137359152, 1726969429, 1640338314, 868254676, 1918287922, 82162583, 673399871, 645520489];
        for (counter, v) in expected.iter().enumerate() {
            assert_eq!(*v, truncate(&hmac(Algo::Sha1, SEED20, counter as i64)));
        }
    }

    /// RFC 6238 appendix B (8 digits, 30 s).
    #[test]
    fn totp_rfc6238() {
        let vectors = [
            (59i64, Algo::Sha1, "94287082"), (59, Algo::Sha256, "46119246"), (59, Algo::Sha512, "90693936"),
            (1111111109, Algo::Sha1, "07081804"), (1111111109, Algo::Sha256, "68084774"), (1111111109, Algo::Sha512, "25091201"),
            (1111111111, Algo::Sha1, "14050471"), (1111111111, Algo::Sha256, "67062674"), (1111111111, Algo::Sha512, "99943326"),
            (1234567890, Algo::Sha1, "89005924"), (1234567890, Algo::Sha256, "91819424"), (1234567890, Algo::Sha512, "93441116"),
            (2000000000, Algo::Sha1, "69279037"), (2000000000, Algo::Sha256, "90698825"), (2000000000, Algo::Sha512, "38618901"),
            (20000000000, Algo::Sha1, "65353130"), (20000000000, Algo::Sha256, "77737706"), (20000000000, Algo::Sha512, "47863826"),
        ];
        for (t, a, c) in vectors {
            let seed = match a {
                Algo::Sha256 => SEED32,
                Algo::Sha512 => SEED64,
                _ => SEED20,
            };
            assert_eq!(c, code(&info(OtpType::Totp, seed, a, 8, 30, 0, None), t).unwrap(), "{a:?} at {t}");
        }
    }

    #[test]
    fn totp_six_digits_and_other_periods() {
        assert_eq!("287082", code(&info(OtpType::Totp, SEED20, Algo::Sha1, 6, 30, 0, None), 59).unwrap());
        assert_eq!(code(&info(OtpType::Hotp, SEED20, Algo::Sha1, 7, 30, 18518518, None), 0).unwrap(), code(&info(OtpType::Totp, SEED20, Algo::Sha1, 7, 60, 0, None), 1111111111).unwrap());
    }

    /// mOTP vectors from Aegis's MOTPTest.
    #[test]
    fn motp_vectors() {
        let vectors = [
            (165892298i64, "e7d8b6", "1234", "e3152afee62599c8"),
            (123456789, "4ebfb2", "1234", "e3152afee62599c8"),
            (1659540020, "ced7b1", "9999", "bbb1912bb5c515be"),
            (1659540022, "ced7b1", "9999", "bbb1912bb5c515be"),
            (1659539870, "1a14f8", "9999", "bbb1912bb5c515be"),
            (1659539878, "1a14f8", "9999", "bbb1912bb5c515be"),
        ];
        for (t, c, pin, secret) in vectors {
            let i = info(OtpType::Motp, &hex::decode(secret).unwrap(), Algo::Md5, 6, 10, 0, Some(pin));
            assert_eq!(c, code(&i, t).unwrap());
        }
    }

    /// Yandex vectors from Aegis's YAOTPTest.
    #[test]
    fn yandex_vectors() {
        let vectors = [
            ("5239", "6SB2IKNM6OBZPAVBVTOHDKS4FAAAAAAADFUTQMBTRY", 1641559648i64, "umozdicq"),
            ("7586", "LA2V6KMCGYMWWVEW64RNP3JA3IAAAAAAHTSG4HRZPI", 1581064020, "oactmacq"),
            ("7586", "LA2V6KMCGYMWWVEW64RNP3JA3IAAAAAAHTSG4HRZPI", 1581090810, "wemdwrix"),
            ("5210481216086702", "JBGSAU4G7IEZG6OY4UAXX62JU4AAAAAAHTSG4HXU3M", 1581091469, "dfrpywob"),
            ("5210481216086702", "JBGSAU4G7IEZG6OY4UAXX62JU4AAAAAAHTSG4HXU3M", 1581093059, "vunyprpd"),
        ];
        for (pin, s, t, c) in vectors {
            let secret = yandex::parse_secret(&base32::decode(s).unwrap()).unwrap();
            assert_eq!(c, code(&info(OtpType::Yandex, &secret, Algo::Sha256, 8, 30, 0, Some(pin)), t).unwrap());
        }
    }

    #[test]
    fn yandex_checksum() {
        assert!(yandex::parse_secret(&base32::decode("LA2V6KMCGYMWWVEW64RNP3JA3IAAAAAAHTSG4HRZPI").unwrap()).is_ok());
        assert_eq!(16, yandex::parse_secret(&base32::decode("LA2V6KMCGYMWWVEW64RNP3JA3I").unwrap()).unwrap().len());
        assert!(!yandex::checksum_valid(&base32::decode("AA2V6KMCGYMWWVEW64RNP3JA3IAAAAAAHTSG4HRZPI").unwrap()));
        assert!(yandex::parse_secret(&base32::decode("AA2V6KMCGYMWWVEW64RNP3JA3IAAAAAAHTSG4HRZPI").unwrap()).is_err());
        assert!(yandex::parse_secret(&base32::decode("AA2V6KMCGJA3IAAAAAAHTSG4HRZPI").unwrap()).is_err());
    }

    /// Steam Guard: TOTP (SHA-1, 30 s) with Steam's 26-letter alphabet, 5 characters.
    #[test]
    fn steam_codes() {
        let secret = base32::decode("JRZCL47CMXVOQMNPZR2F7J4RGI").unwrap();
        for (t, c) in [(0i64, "C2F47"), (59, "9WW3X"), (1111111109, "T73T6"), (1234567890, "WR5P6"), (2000000000, "G7879")] {
            assert_eq!(c, code(&info(OtpType::Steam, &secret, Algo::Sha1, 5, 30, 0, None), t).unwrap());
        }
    }

    #[test]
    fn remaining_time() {
        let i = info(OtpType::Totp, SEED20, Algo::Sha1, 6, 30, 0, None);
        assert_eq!((30, 1.0), remaining(&i, 60_000));
        let (s, f) = remaining(&i, 75_500);
        assert_eq!(15, s);
        assert!(f > 0.48 && f < 0.49);
    }

    #[test]
    fn invalid_settings_are_refused() {
        assert!(code(&OtpInfo::new(OtpType::Totp, vec![]), 0).is_err());
        assert!(code(&info(OtpType::Totp, SEED20, Algo::Sha1, 6, 0, 0, None), 0).is_err());
        assert!(code(&info(OtpType::Motp, SEED20, Algo::Md5, 6, 10, 0, None), 0).is_err());
        assert!(code(&info(OtpType::Totp, SEED20, Algo::Md5, 6, 30, 0, None), 0).is_err());
    }

    /// RFC 4648 section 10.
    #[test]
    fn base32_rfc4648() {
        for (plain, enc) in [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foob", "MZXW6YQ"), ("fooba", "MZXW6YTB"), ("foobar", "MZXW6YTBOI")] {
            assert_eq!(enc, base32::encode(plain.as_bytes()));
            assert_eq!(plain.as_bytes(), base32::decode(enc).unwrap());
        }
        assert_eq!(b"foobar".to_vec(), base32::decode("MZXW6YTBOI======").unwrap());
        assert_eq!(b"foobar".to_vec(), base32::decode("mzxw 6ytb-oi").unwrap());
        assert!(base32::decode("MZXW1").is_err());
    }

    #[test]
    fn hex_codec() {
        assert_eq!("00ff10ab", hex::encode(&[0, 255, 16, 171]));
        assert_eq!(vec![0u8, 255, 16, 171], hex::decode("00FF10ab").unwrap());
        assert!(hex::decode("abc").is_err());
    }
}
