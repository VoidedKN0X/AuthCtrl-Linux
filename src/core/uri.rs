// SPDX-License-Identifier: GPL-3.0-only
//! otpauth:// links (OtpUri.kt), the Key URI format every authenticator QR code uses, with Aegis's
//! extensions: `otpauth://steam/`, `otpauth://yaotp/` (Yandex, PIN in Base32) and `motp://`
//! (secret in hex); also `encoder=steam` (KeePassXC's way of marking Steam codes).

use crate::FormatError;
use crate::codec::{base32, hex};
use crate::otp::{Algo, Entry, OtpInfo, OtpType, yandex};

pub const SCHEME: &str = "otpauth";
pub const SCHEME_MOTP: &str = "motp";
pub const SCHEME_MIGRATION: &str = "otpauth-migration";

pub fn is_otp_uri(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    t.starts_with("otpauth://") || t.starts_with("motp://")
}

pub fn is_migration_uri(text: &str) -> bool {
    text.trim().to_lowercase().starts_with("otpauth-migration://")
}

/// Reads one link into a new entry (with a new UUID).
pub fn parse(text: &str) -> Result<Entry, FormatError> {
    let link = Link::parse(text.trim())?;
    let scheme = link.scheme.as_str();
    if scheme != SCHEME && scheme != SCHEME_MOTP {
        return Err(FormatError::new("Not an otpauth link"));
    }
    // "Name&secret=..." without its "?": the secret would end up in the account's name.
    // Looked for in the text as it is: a name that really has it is written "%26secret%3D".
    if text.split('?').next().unwrap_or("").to_lowercase().contains("&secret=") {
        return Err(FormatError::new("The link is damaged"));
    }
    let q = &link.query;
    let encoded = q.get("secret").ok_or_else(|| FormatError::new("The link has no secret"))?;
    let mut secret = if scheme == SCHEME_MOTP { hex::decode(encoded)? } else { base32::decode(encoded)? };
    if secret.is_empty() {
        return Err(FormatError::new("The link's secret is empty"));
    }
    let mut issuer = String::new();
    let host = link.host.as_str();
    let encoder_steam = q.get("encoder").is_some_and(|e| e.eq_ignore_ascii_case("steam"));
    let t = if scheme == SCHEME_MOTP {
        OtpType::Motp
    } else {
        match host {
            "totp" if encoder_steam => OtpType::Steam,
            "totp" => OtpType::Totp,
            "hotp" => OtpType::Hotp,
            "steam" => OtpType::Steam,
            "yaotp" => OtpType::Yandex,
            _ => return Err(FormatError::new("Unsupported code type")),
        }
    };
    let mut pin = None;
    if t == OtpType::Yandex {
        secret = yandex::parse_secret(&secret)?;
        pin = match q.get("pin") {
            Some(p) => Some(String::from_utf8_lossy(&base32::decode(p)?).to_string()),
            None => None,
        };
        issuer = "Yandex".into();
    }
    let counter = if t == OtpType::Hotp {
        q.get("counter").and_then(|c| c.trim().parse::<i64>().ok()).ok_or_else(|| FormatError::new("An HOTP link needs a counter"))?
    } else {
        0
    };
    // The label: "Issuer:Account" or just "Account" (issuer then from the parameter).
    let label = link.path.strip_prefix('/').unwrap_or(&link.path);
    let parts: Vec<&str> = label.split(':').collect();
    let name = if parts.len() == 2 {
        issuer = parts[0].trim().to_string();
        parts[1].trim().to_string()
    } else {
        label.to_string()
    };
    if issuer.is_empty() {
        issuer = q.get("issuer").map(|s| s.trim().to_string()).unwrap_or_default();
    }
    let algo = match q.get("algorithm") {
        Some(a) => Algo::parse(a)?,
        None => OtpInfo::default_algo(t),
    };
    let digits = match q.get("digits") {
        Some(d) => d.trim().parse::<i32>().map_err(|_| FormatError::new("Bad digits"))?,
        None => OtpInfo::default_digits(t),
    };
    let period = match q.get("period") {
        Some(p) => p.trim().parse::<i32>().map_err(|_| FormatError::new("Bad period"))?,
        None => OtpInfo::default_period(t),
    };
    let info = OtpInfo::full(t, secret, if t == OtpType::Motp { Algo::Md5 } else { algo }, digits, period, counter, pin);
    // A Yandex or mOTP link may come without its PIN; it's asked for before the entry is saved.
    if t != OtpType::Yandex && t != OtpType::Motp
        && let Some(p) = info.problem() {
            return Err(FormatError::new(p));
        }
    Ok(Entry::new(&name, &issuer, info))
}

/// The link for [entry], the way Aegis writes it (so Aegis and other apps read it back).
pub fn build(entry: &Entry) -> String {
    let info = &entry.info;
    let mut params: Vec<(&str, String)> = Vec::new();
    let mut s = String::new();
    if info.otp_type == OtpType::Motp {
        s.push_str("motp://");
        params.push(("secret", hex::encode(&info.secret)));
    } else {
        s.push_str("otpauth://");
        s.push_str(match info.otp_type {
            OtpType::Steam => "steam",
            OtpType::Yandex => "yaotp",
            OtpType::Hotp => "hotp",
            _ => "totp",
        });
        if info.otp_type == OtpType::Hotp {
            params.push(("counter", info.counter.to_string()));
        } else {
            params.push(("period", info.period.to_string()));
        }
        params.push(("digits", info.digits.to_string()));
        params.push(("algorithm", info.algo.id().to_string()));
        params.push(("secret", base32::encode(&info.secret)));
        if info.otp_type == OtpType::Yandex
            && let Some(pin) = &info.pin {
                params.push(("pin", base32::encode(pin.as_bytes())));
            }
    }
    s.push('/');
    if !entry.issuer.is_empty() {
        s.push_str(&encode_path(&entry.issuer));
        s.push(':');
        s.push_str(&encode_path(&entry.name));
        params.push(("issuer", entry.issuer.clone()));
    } else {
        s.push_str(&encode_path(&entry.name));
    }
    s.push('?');
    s.push_str(&params.iter().map(|(k, v)| format!("{k}={}", encode_query(v))).collect::<Vec<_>>().join("&"));
    s
}

/// Java's URLEncoder (UTF-8), with "%20" for spaces.
pub fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn encode_path(s: &str) -> String {
    encode_query(s).replace("%40", "@")
}

/// The parts of a link: scheme, host, path and query parameters (decoded).
pub struct Link {
    pub scheme: String,
    pub host: String,
    pub path: String,
    pub query: Query,
}

/// Query parameters in order; names in lower case; the first of a repeated name wins.
#[derive(Default)]
pub struct Query(pub Vec<(String, String)>);

impl Query {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

impl Link {
    pub fn parse(text: &str) -> Result<Link, FormatError> {
        let sep = text.find("://").filter(|&i| i > 0).ok_or_else(|| FormatError::new("Not a link"))?;
        let scheme = text[..sep].to_lowercase();
        let mut rest = &text[sep + 3..];
        if let Some(h) = rest.find('#') {
            rest = &rest[..h];
        }
        let (before, query_text) = match rest.find('?') {
            Some(q) => (&rest[..q], &rest[q + 1..]),
            None => (rest, ""),
        };
        let (host, path) = match before.find('/') {
            Some(s) => (before[..s].to_lowercase(), percent_decode(&before[s..], false)),
            None => (before.to_lowercase(), String::new()),
        };
        let mut query = Query::default();
        for part in query_text.split('&') {
            if part.is_empty() {
                continue;
            }
            let (k, v) = match part.find('=') {
                Some(e) => (&part[..e], &part[e + 1..]),
                None => (part, ""),
            };
            let k = percent_decode(k, true).to_lowercase();
            let v = percent_decode(v, true);
            if query.get(&k).is_none() {
                query.0.push((k, v));
            }
        }
        Ok(Link { scheme, host, path, query })
    }
}

pub fn percent_decode(s: &str, plus_is_space: bool) -> String {
    if !s.contains('%') && !(plus_is_space && s.contains('+')) {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%' && i + 2 < b.len() {
            match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(v) => {
                    out.push(v);
                    i += 3;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            }
        } else if c == b'+' && plus_is_space {
            out.push(b' ');
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    //! UriTest in FormatTest.kt
    use super::*;

    #[test]
    fn parse_totp() {
        let e = parse("otpauth://totp/ACME%20Co:john.doe@email.com?secret=HXDMVJECJJWSRB3HWIZR4IFUGFTMXBOZ&issuer=ACME%20Co&algorithm=SHA1&digits=6&period=30").unwrap();
        assert_eq!("ACME Co", e.issuer);
        assert_eq!("john.doe@email.com", e.name);
        assert_eq!(OtpType::Totp, e.info.otp_type);
        assert_eq!(30, e.info.period);
    }

    #[test]
    fn issuer_from_parameter_when_label_has_none() {
        let e = parse("otpauth://totp/alice?secret=JBSWY3DPEHPK3PXP&issuer=Example+Inc").unwrap();
        assert_eq!("Example Inc", e.issuer);
        assert_eq!("alice", e.name);
        assert_eq!(6, e.info.digits);
        assert_eq!(Algo::Sha1, e.info.algo);
    }

    #[test]
    fn hotp_needs_counter() {
        assert!(parse("otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP").is_err());
        assert_eq!(5, parse("otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP&counter=5").unwrap().info.counter);
    }

    #[test]
    fn rejects() {
        assert!(parse("https://example.com/?secret=JBSWY3DPEHPK3PXP").is_err());
        assert!(parse("otpauth://totp/a?secret=").is_err());
        assert!(parse("otpauth://totp/a").is_err());
        assert!(parse("otpauth://xotp/a?secret=JBSWY3DPEHPK3PXP").is_err());
        assert!(parse("otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&digits=11").is_err());
    }

    #[test]
    fn steam_encoder() {
        let e = parse("otpauth://totp/Steam:me?secret=JRZCL47CMXVOQMNPZR2F7J4RGI&encoder=steam").unwrap();
        assert_eq!(OtpType::Steam, e.info.otp_type);
        assert_eq!(5, e.info.digits);
    }

    #[test]
    fn round_trip_every_type() {
        let entries = vec![
            Entry::new("me@x.org", "Big & Co", OtpInfo::full(OtpType::Totp, base32::decode("JBSWY3DPEHPK3PXP").unwrap(), Algo::Sha512, 8, 60, 0, None)),
            Entry::new("n", "", OtpInfo::full(OtpType::Hotp, base32::decode("JBSWY3DPEHPK3PXP").unwrap(), Algo::Sha256, 7, 30, 42, None)),
            Entry::new("s", "Steam", OtpInfo::full(OtpType::Steam, base32::decode("JRZCL47CMXVOQMNPZR2F7J4RGI").unwrap(), Algo::Sha1, 5, 30, 0, None)),
            Entry::new("y", "Yandex", OtpInfo::full(OtpType::Yandex, base32::decode("LA2V6KMCGYMWWVEW64RNP3JA3I").unwrap(), Algo::Sha256, 8, 30, 0, Some("7586".into()))),
            Entry::new("m", "Corp", OtpInfo::full(OtpType::Motp, hex::decode("e3152afee62599c8").unwrap(), Algo::Md5, 6, 10, 0, Some("1234".into()))),
        ];
        for e in entries {
            let back = parse(&build(&e)).unwrap();
            assert_eq!(e.name, back.name);
            assert_eq!(e.issuer, back.issuer);
            assert_eq!(e.info.otp_type, back.info.otp_type);
            assert_eq!(e.info.secret, back.info.secret);
            assert_eq!(e.info.algo, back.info.algo);
            assert_eq!(e.info.digits, back.info.digits);
            if e.info.otp_type == OtpType::Hotp {
                assert_eq!(e.info.counter, back.info.counter);
            } else {
                assert_eq!(e.info.period, back.info.period);
            }
            if e.info.otp_type == OtpType::Yandex {
                assert_eq!(e.info.pin, back.info.pin);
            }
        }
    }

    /// Aegis writes links like this one (GoogleAuthInfo.getUri).
    #[test]
    fn build_matches_aegis_layout() {
        let e = Entry::new("Mason", "Deno", OtpInfo::full(OtpType::Totp, base32::decode("4SJHB4GSD43FZBAI7C2HLRJGPQ").unwrap(), Algo::Sha1, 6, 30, 0, None));
        assert_eq!("otpauth://totp/Deno:Mason?period=30&digits=6&algorithm=SHA1&secret=4SJHB4GSD43FZBAI7C2HLRJGPQ&issuer=Deno", build(&e));
    }

    #[test]
    fn a_name_with_secret_in_it_survives_an_export() {
        let e = Entry::new("a&secret=b", "Example", OtpInfo::full(OtpType::Totp, vec![1, 2, 3, 4, 5], Algo::Sha1, 6, 30, 0, None));
        assert_eq!(parse(&build(&e)).unwrap().name, "a&secret=b");
        assert_eq!(parse("otpauth://totp/Name&secret=ABCDEFGH?secret=ABCDEFGH").err().unwrap().0, "The link is damaged");
    }
}
