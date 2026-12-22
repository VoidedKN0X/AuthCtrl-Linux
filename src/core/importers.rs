// SPDX-License-Identifier: GPL-3.0-only
//! Reads exports of other authenticator apps (Importers.kt, MoreImporters.kt).
//!
//! The formats read here follow the importers of Aegis Authenticator
//! (https://github.com/beemdevelopment/Aegis, Copyright (C) Beem Development, GPL-3.0), used as the
//! reference for each file layout, including the parser for FreeOTP 2's serialized HashMap (ported
//! from Aegis's FreeOtpImporter); 2FAS groups and andOTP tags follow those apps' own backup code;
//! Bitwarden folders and Stratum categories follow the Stratum project's backup format
//! (https://github.com/stratumauth/app, GPL-3.0). AuthCtrl is GPL-3.0 too.
//!
//! Every format is checked in the tests against sample files from the Aegis and Stratum test data.

use zeroize::Zeroizing;

use crate::FormatError;
use crate::aegis;
use crate::argon2;
use crate::codec::{b64, base32, hex};
use crate::crypto::{self, Prf};
use crate::json::{self, J, JObj};
use crate::migration;
use crate::otp::{Algo, Entry, Group, OtpInfo, OtpType, new_uuid, yandex};
use crate::uri::{self, Link};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFormat {
    Aegis,
    TwoFas,
    AndOtp,
    Google,
    UriList,
    FreeOtp,
    FreeOtpPlus,
    Bitwarden,
    Proton,
    Stratum,
    Ente,
}

/// What an import found: the entries, groups, and lines it couldn't read.
#[derive(Clone, Debug)]
pub struct ImportResult {
    pub format: ImportFormat,
    pub entries: Vec<Entry>,
    pub groups: Vec<Group>,
    pub errors: Vec<String>,
}

#[derive(Debug)]
pub enum ImportError {
    /// Wrong password, or the file is damaged.
    WrongPassword,
    Format(FormatError),
}

impl From<FormatError> for ImportError {
    fn from(e: FormatError) -> Self {
        ImportError::Format(e)
    }
}

pub type Decrypt = std::sync::Arc<dyn Fn(&str) -> Result<ImportResult, ImportError> + Send + Sync>;

/// The first step of an import: either done, or a file that needs its password.
pub enum ImportStep {
    Done(ImportResult),
    /// [decrypt] is slow on purpose for some formats: call it off the main thread.
    NeedsPassword(ImportFormat, Decrypt),
}

fn unsupported() -> FormatError {
    FormatError::new("This file's format isn't supported")
}

/// Works out the format of [bytes] and reads it, or asks for its password.
pub fn read(bytes: &[u8]) -> Result<ImportStep, FormatError> {
    let text = std::str::from_utf8(bytes).ok();
    let trimmed = text.map(|t| t.trim().trim_start_matches('\u{feff}').trim()).unwrap_or("");
    if trimmed.starts_with('{')
        && let Ok(obj) = json::parse_object(trimmed) {
            if obj.has("header") && obj.get("db").is_some() {
                return read_aegis(trimmed);
            }
            if obj.has("schemaVersion") || obj.get("services").is_some() || obj.has("servicesEncrypted") {
                return read_two_fas(&obj);
            }
            if matches!(obj.get("tokens"), Some(J::Arr(_))) {
                return Ok(ImportStep::Done(free_otp_plus(&obj)?));
            }
            if matches!(obj.get("items"), Some(J::Arr(_))) || obj.opt_bool("encrypted") == Some(true) {
                return Ok(ImportStep::Done(bitwarden_json(&obj)?));
            }
            if matches!(obj.get("Authenticators"), Some(J::Arr(_))) {
                return Ok(ImportStep::Done(stratum(&obj)?));
            }
            if matches!(obj.get("entries"), Some(J::Arr(_))) || (obj.has("salt") && obj.has("content")) {
                return proton(obj);
            }
            return Err(unsupported());
        }
    if trimmed.starts_with('[')
        && let Ok(J::Arr(arr)) = json::parse(trimmed) {
            return Ok(ImportStep::Done(and_otp_entries(&arr)?));
        }
    if is_stratum_encrypted(bytes) {
        return stratum_encrypted(bytes);
    }
    if serialized_map::is_serialized(bytes) {
        return free_otp2(bytes);
    }
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<map") {
        return Ok(ImportStep::Done(free_otp_xml(trimmed)?));
    }
    let first_line = trimmed.lines().next().unwrap_or("").to_lowercase();
    if first_line.contains("login_totp") && first_line.contains(',') {
        return Ok(ImportStep::Done(bitwarden_csv(trimmed)?));
    }
    if text.is_some() && trimmed.lines().any(|l| uri::is_otp_uri(l) || uri::is_migration_uri(l)) {
        return Ok(ImportStep::Done(read_uri_list(trimmed)));
    }
    // andOTP's encrypted backups have no marker at all: anything else big enough is tried as one.
    if bytes.len() > 4 + 12 + 12 + 16 {
        let data = bytes.to_vec();
        return Ok(ImportStep::NeedsPassword(ImportFormat::AndOtp, std::sync::Arc::new(move |pw| and_otp_decrypt(&data, pw))));
    }
    Err(unsupported())
}

// ------------------------------------------------------------------ Aegis

pub fn read_aegis(text: &str) -> Result<ImportStep, FormatError> {
    let file = aegis::parse_file(text)?;
    if !file.encrypted() {
        let J::Obj(db) = &file.db else { return Err(unsupported()) };
        return Ok(ImportStep::Done(aegis_result(db)?));
    }
    Ok(ImportStep::NeedsPassword(
        ImportFormat::Aegis,
        std::sync::Arc::new(move |pw| {
            let key = aegis::unlock_with_password(&file, pw).ok_or(ImportError::WrongPassword)?;
            let J::Str(db) = &file.db else { return Err(ImportError::WrongPassword) };
            let plain = Zeroizing::new(aegis::open(&key, &b64::decode(db)?, file.params.as_ref().expect("params")).ok_or(ImportError::WrongPassword)?);
            let text = std::str::from_utf8(&plain).map_err(|_| unsupported())?;
            Ok(aegis_result(&json::parse_object(text)?)?)
        }),
    ))
}

fn aegis_result(db: &JObj) -> Result<ImportResult, FormatError> {
    let (content, errors) = aegis::read_db_reporting(db)?;
    Ok(ImportResult { format: ImportFormat::Aegis, entries: content.entries, groups: content.groups, errors })
}

// ------------------------------------------------------------------ 2FAS

fn read_two_fas(obj: &JObj) -> Result<ImportStep, FormatError> {
    let version = obj.opt_int("schemaVersion").unwrap_or(1);
    if version > 4 {
        return Err(FormatError::new(format!("This 2FAS file is from a newer version (schema {version})")));
    }
    // Groups are outside the encrypted part: `groups: [{id, name}]`, each service has a `groupId`.
    let mut groups: Vec<(String, Group)> = Vec::new();
    for g in obj.opt_arr("groups").into_iter().flatten() {
        let Some(o) = g.as_obj() else { continue };
        let Some(id) = o.opt_str("id") else { continue };
        let name: String = o.opt_str("name").unwrap_or_default().chars().take(40).collect();
        groups.retain(|(i, _)| *i != id);
        groups.push((id, Group { uuid: new_uuid(), name }));
    }
    let Some(encrypted) = obj.opt_str("servicesEncrypted") else {
        return Ok(ImportStep::Done(two_fas_entries(obj.arr("services")?, &groups)));
    };
    let parts: Vec<&str> = encrypted.split(':').collect();
    if parts.len() < 3 {
        return Err(FormatError::new("Damaged 2FAS file"));
    }
    let data = b64::decode(parts[0])?;
    let salt = b64::decode(parts[1])?;
    let iv = b64::decode(parts[2])?;
    Ok(ImportStep::NeedsPassword(
        ImportFormat::TwoFas,
        std::sync::Arc::new(move |pw| {
            if pw.is_empty() {
                return Err(ImportError::WrongPassword);
            }
            let key = Zeroizing::new(crypto::pbkdf2(Prf::Sha256, pw.as_bytes(), &salt, 10_000, 32));
            let plain = Zeroizing::new(crypto::gcm_open(&key, &iv, &data, &[]).ok_or(ImportError::WrongPassword)?);
            let text = std::str::from_utf8(&plain).map_err(|_| FormatError::new("Damaged 2FAS file"))?;
            let J::Arr(services) = json::parse(text)? else { return Err(FormatError::new("Damaged 2FAS file").into()) };
            Ok(two_fas_entries(&services, &groups))
        }),
    ))
}

fn two_fas_entries(services: &[J], groups: &[(String, Group)]) -> ImportResult {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for item in services {
        let Some(o) = item.as_obj() else { continue };
        let r = (|| -> Result<Entry, FormatError> {
            let secret = base32::decode(&o.str("secret")?)?;
            let otp = o.obj("otp")?;
            let mut issuer = o.opt_str("name").unwrap_or_default();
            if issuer.is_empty() {
                issuer = otp.opt_str("issuer").unwrap_or_default();
            }
            let name = otp.opt_str("account").unwrap_or_default();
            let digits = otp.opt_int("digits").unwrap_or(6);
            let algo = Algo::parse(&otp.opt_str("algorithm").unwrap_or_else(|| "SHA1".into()))?;
            let info = match otp.opt_str("tokenType").as_deref() {
                None | Some("TOTP") => OtpInfo::full(OtpType::Totp, secret, algo, digits, otp.opt_int("period").unwrap_or(30), 0, None),
                Some("HOTP") => OtpInfo::full(OtpType::Hotp, secret, algo, digits, 30, otp.opt_long("counter").unwrap_or(0), None),
                Some("STEAM") => OtpInfo::full(OtpType::Steam, secret, algo, digits, otp.opt_int("period").unwrap_or(30), 0, None),
                Some(_) => return Err(FormatError::new("Unsupported code type")),
            };
            if let Some(p) = info.problem() {
                return Err(FormatError::new(p));
            }
            let mut e = Entry::new(&name, &issuer, info);
            if let Some(g) = o.opt_str("groupId").and_then(|id| groups.iter().find(|(i, _)| *i == id)) {
                e.groups = vec![g.1.uuid.clone()];
            }
            Ok(e)
        })();
        match r {
            Ok(e) => entries.push(e),
            Err(e) => errors.push(format!("{}: {}", crate::list_name(o.opt_str("name").as_deref()), e.0)),
        }
    }
    let used: Vec<&String> = entries.iter().flat_map(|e| e.groups.iter()).collect();
    let groups = groups.iter().map(|(_, g)| g.clone()).filter(|g| used.contains(&&g.uuid)).collect();
    ImportResult { format: ImportFormat::TwoFas, entries, groups, errors }
}

// ------------------------------------------------------------------ andOTP

/// Groups by name for formats that only have names (tags, folders, categories).
#[derive(Default)]
pub struct GroupsByName {
    pub groups: Vec<Group>,
}

impl GroupsByName {
    pub fn uuid(&mut self, name: Option<&str>) -> Option<String> {
        let n = name.unwrap_or("").trim();
        if n.is_empty() {
            return None;
        }
        if let Some(g) = self.groups.iter().find(|g| g.name.to_lowercase() == n.to_lowercase()) {
            return Some(g.uuid.clone());
        }
        let g = Group { uuid: new_uuid(), name: n.chars().take(40).collect() };
        let id = g.uuid.clone();
        self.groups.push(g);
        Some(id)
    }
}

fn and_otp_entries(arr: &[J]) -> Result<ImportResult, FormatError> {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let mut tags = GroupsByName::default();
    for item in arr {
        let o = item.as_obj().ok_or_else(unsupported)?;
        let r = (|| -> Result<Entry, FormatError> {
            let t = o.str("type")?.to_lowercase();
            let algo = Algo::parse(&o.str("algorithm")?)?;
            let digits = o.int("digits")?;
            let secret = base32::decode(&o.str("secret")?)?;
            let info = match t.as_str() {
                "hotp" => OtpInfo::full(OtpType::Hotp, secret, algo, digits, 30, o.long("counter")?, None),
                "totp" => OtpInfo::full(OtpType::Totp, secret, algo, digits, o.int("period")?, 0, None),
                "steam" => OtpInfo::full(OtpType::Steam, secret, algo, digits, o.opt_int("period").unwrap_or(30), 0, None),
                _ => return Err(FormatError::new("Unsupported code type")),
            };
            if let Some(p) = info.problem() {
                return Err(FormatError::new(p));
            }
            let (name, issuer) = if o.has("issuer") {
                (o.str("label")?, o.str("issuer")?)
            } else {
                let label = o.str("label")?;
                let parts: Vec<&str> = label.split(" - ").collect();
                if parts.len() > 1 { (parts[1].to_string(), parts[0].to_string()) } else { (parts[0].to_string(), String::new()) }
            };
            Ok(Entry::new(&name, &issuer, info))
        })();
        match r {
            Ok(mut e) => {
                // andOTP's tags become groups (one group per tag name).
                let mut g: Vec<String> = Vec::new();
                for tag in o.opt_arr("tags").into_iter().flatten().filter_map(J::as_str) {
                    if let Some(id) = tags.uuid(Some(tag))
                        && !g.contains(&id) {
                            g.push(id);
                        }
                }
                e.groups = g;
                entries.push(e);
            }
            Err(e) => errors.push(format!("{}: {}", crate::list_name(o.opt_str("label").as_deref()), e.0)),
        }
    }
    let groups = tags.groups.into_iter().filter(|g| entries.iter().any(|e| e.groups.contains(&g.uuid))).collect();
    Ok(ImportResult { format: ImportFormat::AndOtp, entries, groups, errors })
}

/// andOTP's current encrypted format first, then the old one.
pub fn and_otp_decrypt(data: &[u8], password: &str) -> Result<ImportResult, ImportError> {
    if let Some(r) = and_otp_new(data, password) {
        return Ok(r);
    }
    if let Some(r) = and_otp_old(data, password) {
        return Ok(r);
    }
    Err(ImportError::WrongPassword)
}

/// [iterations: 4][salt: 12][nonce: 12][ciphertext][tag: 16]; key PBKDF2-HMAC-SHA1.
fn and_otp_new(data: &[u8], password: &str) -> Option<ImportResult> {
    if data.len() < 4 + 12 + 12 + 16 || password.is_empty() {
        return None;
    }
    let iterations = i32::from_be_bytes(data[0..4].try_into().ok()?);
    if !(1..=10_000_000).contains(&iterations) {
        return None;
    }
    let key = Zeroizing::new(crypto::pbkdf2(Prf::Sha1, password.as_bytes(), &data[4..16], iterations as u32, 32));
    and_otp_content(&key, data, 16)
}

/// [nonce: 12][ciphertext][tag: 16]; key SHA-256 of the password (andOTP's first format).
fn and_otp_old(data: &[u8], password: &str) -> Option<ImportResult> {
    let key = Zeroizing::new(crypto::sha256(password.as_bytes()).to_vec());
    and_otp_content(&key, data, 0)
}


fn and_otp_content(key: &[u8], data: &[u8], offset: usize) -> Option<ImportResult> {
    if data.len() < offset + 12 + 16 {
        return None;
    }
    let plain = Zeroizing::new(crypto::gcm_open(key, &data[offset..offset + 12], &data[offset + 12..], &[])?);
    let text = std::str::from_utf8(&plain).ok()?;
    let J::Arr(arr) = json::parse(text).ok()? else { return None };
    and_otp_entries(&arr).ok()
}

// ------------------------------------------------------------------ links

/// One otpauth:// or otpauth-migration:// link per line; empty lines and lines starting with # are skipped.
pub fn read_uri_list(text: &str) -> ImportResult {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let (mut google, mut ente) = (false, false);
    let mut tags = GroupsByName::default();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Only the line's number: its text would show the secret.
        let short = format!("Line {}", number + 1);
        if uri::is_migration_uri(line) {
            match migration::parse(line) {
                Ok(b) => {
                    entries.extend(b.entries);
                    google = true;
                }
                Err(e) => errors.push(format!("{short}: {}", e.0)),
            }
        } else if uri::is_otp_uri(line) {
            match uri::parse(line) {
                Ok(mut e) => {
                    // Ente Auth's plain export: its own `codeDisplay` JSON with tags (which become groups).
                    if let Some(display) = Link::parse(line).ok().and_then(|l| l.query.get("codedisplay").map(str::to_string)) {
                        ente = true;
                        let o = json::parse_object(&display).ok();
                        let mut g: Vec<String> = Vec::new();
                        for tag in o.as_ref().and_then(|o| o.opt_arr("tags")).into_iter().flatten().filter_map(J::as_str) {
                            if let Some(id) = tags.uuid(Some(tag))
                                && !g.contains(&id) {
                                    g.push(id);
                                }
                        }
                        e.groups = g;
                        e.favorite = o.as_ref().and_then(|o| o.opt_bool("pinned")).unwrap_or(false);
                        e.note = o.as_ref().and_then(|o| o.opt_str("note")).unwrap_or_default();
                    }
                    entries.push(e);
                }
                Err(e) => errors.push(format!("{short}: {}", e.0)),
            }
        } else {
            errors.push(format!("{short}: not an otpauth link"));
        }
    }
    let format = if google && !entries.is_empty() {
        ImportFormat::Google
    } else if ente {
        ImportFormat::Ente
    } else {
        ImportFormat::UriList
    };
    ImportResult { format, entries, groups: tags.groups, errors }
}

/// A text file with one otpauth:// link per entry (the links export).
pub fn uri_list_export(content: &crate::otp::VaultContent) -> String {
    let mut s = content.entries.iter().map(uri::build).collect::<Vec<_>>().join("\n");
    s.push('\n');
    s
}

// ------------------------------------------------------------------ FreeOTP and FreeOTP+

/// FreeOTP+'s JSON export: `{"tokenOrder": [...], "tokens": [...]}`.
pub fn free_otp_plus(obj: &JObj) -> Result<ImportResult, FormatError> {
    let tokens: Vec<JObj> = obj.arr("tokens")?.iter().filter_map(|t| t.as_obj().cloned()).collect();
    Ok(free_otp_tokens(ImportFormat::FreeOtpPlus, &tokens, &[]))
}

/// FreeOTP 1's `tokens.xml` (Android shared preferences): one JSON token per `<string>`.
pub fn free_otp_xml(text: &str) -> Result<ImportResult, FormatError> {
    let mut tokens = Vec::new();
    for (name, value) in prefs_xml::strings(text)? {
        if name == "tokenOrder" {
            continue;
        }
        if let Ok(o) = json::parse_object(&value) {
            tokens.push(o);
        }
    }
    if tokens.is_empty() {
        return Err(unsupported());
    }
    Ok(free_otp_tokens(ImportFormat::FreeOtp, &tokens, &[]))
}

fn int_bytes(arr: &[J]) -> Result<Vec<u8>, FormatError> {
    arr.iter().map(|v| v.as_i64().map(|i| i as u8).ok_or_else(|| FormatError::new("Damaged secret"))).collect()
}

fn free_otp_tokens(format: ImportFormat, tokens: &[JObj], secrets: &[Option<Vec<u8>>]) -> ImportResult {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for (i, o) in tokens.iter().enumerate() {
        let r = (|| -> Result<Entry, FormatError> {
            let secret = match secrets.get(i).cloned().flatten() {
                Some(s) => s,
                None => int_bytes(o.arr("secret")?)?,
            };
            free_otp_entry(o, secret)
        })();
        match r {
            Ok(e) => entries.push(e),
            Err(e) => errors.push(format!("{}: {}", crate::list_name(o.opt_str("issuerExt").or_else(|| o.opt_str("label")).as_deref()), e.0)),
        }
    }
    ImportResult { format, entries, groups: Vec::new(), errors }
}

fn free_otp_entry(o: &JObj, secret: Vec<u8>) -> Result<Entry, FormatError> {
    let t = o.str("type")?.to_lowercase();
    // FreeOTP writes "null" for the algorithm of some tokens: the default then.
    let algo = match o.opt_str("algo").filter(|a| !a.trim().is_empty() && a != "null") {
        Some(a) => Algo::parse(&a)?,
        None => Algo::Sha1,
    };
    let digits = o.opt_int("digits").unwrap_or(6);
    let issuer = o.opt_str("issuerExt").unwrap_or_default();
    let name = o.opt_str("label").unwrap_or_default();
    let info = match t.as_str() {
        "totp" => OtpInfo::full(if issuer == "Steam" { OtpType::Steam } else { OtpType::Totp }, secret, algo, digits, o.opt_int("period").unwrap_or(30), 0, None),
        "hotp" => OtpInfo::full(OtpType::Hotp, secret, algo, digits, 30, o.long("counter")?, None),
        _ => return Err(FormatError::new("Unsupported code type")),
    };
    if let Some(p) = info.problem() {
        return Err(FormatError::new(p));
    }
    Ok(Entry::new(&name, &issuer, info))
}

/// FreeOTP 2's backup: a Java-serialized HashMap of strings, the secrets encrypted with a key from
/// the password.
pub fn free_otp2(bytes: &[u8]) -> Result<ImportStep, FormatError> {
    let map = serialized_map::parse(bytes)?;
    let get = |k: &str| map.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let mk = json::parse_object(&get("masterKey").ok_or_else(|| FormatError::new("Damaged FreeOTP backup"))?)?;
    let kdf = mk.str("mAlgorithm")?;
    let prf = match kdf.to_lowercase().as_str() {
        "pbkdf2withhmacsha1" => Prf::Sha1,
        "pbkdf2withhmacsha512" => Prf::Sha512,
        _ => return Err(FormatError::new(format!("Unsupported FreeOTP key derivation {kdf}"))),
    };
    let iterations = mk.int("mIterations")?;
    if !(1..=10_000_000).contains(&iterations) {
        return Err(FormatError::new("Damaged FreeOTP backup"));
    }
    let salt = int_bytes(mk.arr("mSalt")?)?;
    let enc_key = mk.obj("mEncryptedKey")?.clone();
    Ok(ImportStep::NeedsPassword(
        ImportFormat::FreeOtp,
        std::sync::Arc::new(move |pw| {
            if pw.is_empty() {
                return Err(ImportError::WrongPassword);
            }
            let pw_key = Zeroizing::new(crypto::pbkdf2(prf, pw.as_bytes(), &salt, iterations as u32, 32));
            let master = Zeroizing::new(gcm_with_aad(&pw_key, &enc_key).map_err(|_| ImportError::WrongPassword)?);
            let mut tokens = Vec::new();
            let mut secrets = Vec::new();
            let mut errors = Vec::new();
            for (k, v) in &map {
                if k == "masterKey" || k.ends_with("-token") {
                    continue;
                }
                let Some(token_text) = map.iter().find(|(n, _)| *n == format!("{k}-token")).map(|(_, t)| t) else { continue };
                let Ok(token) = json::parse_object(token_text) else { continue };
                let r = (|| -> Result<Vec<u8>, FormatError> {
                    let key_obj = json::parse_object(&json::parse_object(v)?.str("key")?)?;
                    gcm_with_aad(&master, &key_obj)
                })();
                match r {
                    Ok(s) => {
                        tokens.push(token);
                        secrets.push(Some(s));
                    }
                    Err(e) => errors.push(format!("{}: {}", crate::list_name(token.opt_str("issuerExt").as_deref()), e.0)),
                }
            }
            let mut r = free_otp_tokens(ImportFormat::FreeOtp, &tokens, &secrets);
            errors.append(&mut r.errors);
            r.errors = errors;
            Ok(r)
        }),
    ))
}

/// FreeOTP's encrypted values: `{mCipher, mCipherText, mParameters (DER), mToken (additional data)}`.
fn gcm_with_aad(key: &[u8], o: &JObj) -> Result<Vec<u8>, FormatError> {
    if o.str("mCipher")? != "AES/GCM/NoPadding" {
        return Err(FormatError::new("Unsupported FreeOTP cipher"));
    }
    let nonce = der_nonce(&int_bytes(o.arr("mParameters")?)?)?;
    let token = o.str("mToken")?;
    let ct = int_bytes(o.arr("mCipherText")?)?;
    if nonce.len() != 12 {
        return Err(FormatError::new("Unsupported FreeOTP parameters"));
    }
    crypto::gcm_open(key, &nonce, &ct, token.as_bytes()).ok_or_else(|| FormatError::new("Can't decrypt"))
}

/// The nonce in DER-encoded GCM parameters: the first OCTET STRING, alone or inside a SEQUENCE.
pub fn der_nonce(der: &[u8]) -> Result<Vec<u8>, FormatError> {
    let bad = || FormatError::new("Damaged FreeOTP parameters");
    let mut i = 0usize;
    let len = |i: &mut usize| -> Result<usize, FormatError> {
        let first = *der.get(*i).ok_or_else(bad)? as usize;
        *i += 1;
        if first < 0x80 {
            return Ok(first);
        }
        let mut n = 0usize;
        for _ in 0..(first & 0x7F).min(4) {
            n = (n << 8) | *der.get(*i).ok_or_else(bad)? as usize;
            *i += 1;
        }
        Ok(n)
    };
    if der.is_empty() {
        return Err(bad());
    }
    if der[0] == 0x30 {
        i = 1;
        len(&mut i)?;
    }
    if der.get(i) != Some(&0x04) {
        return Err(bad());
    }
    i += 1;
    let n = len(&mut i)?;
    if n == 0 || i + n > der.len() {
        return Err(bad());
    }
    Ok(der[i..i + n].to_vec())
}

// ------------------------------------------------------------------ Bitwarden

struct BitwardenRow {
    name: String,
    username: String,
    totp: String,
    favorite: bool,
    folder: Option<String>,
}

/// Bitwarden's unencrypted JSON export: every login with a TOTP field; folders become groups.
pub fn bitwarden_json(obj: &JObj) -> Result<ImportResult, FormatError> {
    if obj.opt_bool("encrypted") == Some(true) {
        return Err(FormatError::new("Password-protected Bitwarden exports aren't supported"));
    }
    let mut folders: Vec<(String, String)> = Vec::new();
    for f in obj.opt_arr("folders").into_iter().flatten() {
        let Some(o) = f.as_obj() else { continue };
        let Some(id) = o.opt_str("id") else { continue };
        folders.push((id, o.opt_str("name").unwrap_or_default()));
    }
    let mut rows = Vec::new();
    for item in obj.arr("items")?.iter().filter_map(J::as_obj) {
        let Some(login) = item.opt_obj("login") else { continue };
        let totp = login.opt_str("totp").unwrap_or_default().trim().to_string();
        if totp.is_empty() {
            continue;
        }
        let folder = item.opt_str("folderId").and_then(|id| folders.iter().find(|(f, _)| *f == id).map(|(_, n)| n.clone()));
        rows.push(BitwardenRow { name: item.opt_str("name").unwrap_or_default(), username: login.opt_str("username").unwrap_or_default(), totp, favorite: item.opt_bool("favorite").unwrap_or(false), folder });
    }
    Ok(bitwarden_rows(rows))
}

/// Bitwarden's CSV export (columns `folder`, `favorite`, `name`, `login_username`, `login_totp`).
pub fn bitwarden_csv(text: &str) -> Result<ImportResult, FormatError> {
    let rows = csv::parse(text);
    if rows.is_empty() {
        return Err(FormatError::new("Empty file"));
    }
    let head: Vec<String> = rows[0].iter().map(|h| h.trim().to_lowercase()).collect();
    let i_totp = head.iter().position(|h| h == "login_totp").ok_or_else(unsupported)?;
    let col = |r: &Vec<String>, name: &str| head.iter().position(|h| h == name).and_then(|i| r.get(i).cloned()).unwrap_or_default();
    let list = rows
        .iter()
        .skip(1)
        .filter_map(|r| {
            let totp = r.get(i_totp).map(|s| s.trim().to_string()).unwrap_or_default();
            if totp.is_empty() {
                return None;
            }
            Some(BitwardenRow { name: col(r, "name"), username: col(r, "login_username"), totp, favorite: col(r, "favorite") == "1", folder: Some(col(r, "folder")) })
        })
        .collect();
    Ok(bitwarden_rows(list))
}

fn bitwarden_rows(rows: Vec<BitwardenRow>) -> ImportResult {
    let mut groups = GroupsByName::default();
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for r in rows {
        let res = (|| -> Result<Entry, FormatError> {
            let mut e = if r.totp.to_lowercase().starts_with("steam://") {
                let secret = base32::decode(r.totp.get(8..).unwrap_or(""))?;
                Entry::new(&r.username, "Steam", OtpInfo::full(OtpType::Steam, secret, Algo::Sha1, 5, 30, 0, None))
            } else if uri::is_otp_uri(&r.totp) {
                uri::parse(&r.totp)?
            } else {
                // Bitwarden also takes a bare Base32 secret: a standard TOTP.
                Entry::new(&r.username, &r.name, OtpInfo::new(OtpType::Totp, base32::decode(&r.totp)?))
            };
            if let Some(p) = e.info.problem() {
                return Err(FormatError::new(p));
            }
            if e.issuer.trim().is_empty() {
                e.issuer = r.name.clone();
            }
            if e.name.trim().is_empty() {
                e.name = r.username.clone();
            }
            Ok(e)
        })();
        match res {
            Ok(mut e) => {
                e.favorite = r.favorite;
                e.groups = groups.uuid(r.folder.as_deref()).into_iter().collect();
                entries.push(e);
            }
            Err(ex) => errors.push(format!("{}: {}", crate::list_name(Some(&r.name)), ex.0)),
        }
    }
    ImportResult { format: ImportFormat::Bitwarden, entries, groups: groups.groups, errors }
}

// ------------------------------------------------------------------ Proton Authenticator

pub fn proton(obj: JObj) -> Result<ImportStep, FormatError> {
    if obj.has("salt") && obj.has("content") {
        let version = obj.opt_int("version");
        if version != Some(1) {
            return Err(FormatError::new(format!("Unsupported Proton Authenticator export version {}", version.map(|v| v.to_string()).unwrap_or_else(|| "null".into()))));
        }
        let salt = b64::decode(&obj.str("salt")?)?;
        let content = b64::decode(&obj.str("content")?)?;
        if content.len() < 12 + 16 {
            return Err(FormatError::new("Damaged Proton Authenticator export"));
        }
        return Ok(ImportStep::NeedsPassword(
            ImportFormat::Proton,
            std::sync::Arc::new(move |pw| {
                if pw.is_empty() {
                    return Err(ImportError::WrongPassword);
                }
                let key = Zeroizing::new(argon2::argon2id(pw.as_bytes(), &salt, 2, 19 * 1024, 1, 32, &[], &[])?);
                let plain = Zeroizing::new(crypto::gcm_open(&key, &content[..12], &content[12..], b"proton.authenticator.export.v1").ok_or(ImportError::WrongPassword)?);
                let text = std::str::from_utf8(&plain).map_err(|_| unsupported())?;
                Ok(proton_entries(&json::parse_object(text)?)?)
            }),
        ));
    }
    Ok(ImportStep::Done(proton_entries(&obj)?))
}

fn proton_entries(obj: &JObj) -> Result<ImportResult, FormatError> {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for item in obj.arr("entries")? {
        let Some(o) = item.as_obj() else { continue };
        let r = (|| -> Result<Entry, FormatError> {
            let content = o.obj("content")?;
            let name = content.opt_str("name").unwrap_or_default();
            let link = content.str("uri")?.trim().to_string();
            let mut e = if link.to_lowercase().starts_with("steam://") {
                Entry::new(&name, "Steam", OtpInfo::full(OtpType::Steam, base32::decode(link.get(8..).unwrap_or(""))?, Algo::Sha1, 5, 30, 0, None))
            } else {
                let mut e = uri::parse(&link)?;
                e.name = name;
                e
            };
            if let Some(p) = e.info.problem() {
                return Err(FormatError::new(p));
            }
            e.note = o.opt_str("note").unwrap_or_default();
            Ok(e)
        })();
        match r {
            Ok(e) => entries.push(e),
            Err(ex) => errors.push(format!("{}: {}", crate::list_name(o.opt_obj("content").and_then(|c| c.opt_str("name")).as_deref()), ex.0)),
        }
    }
    Ok(ImportResult { format: ImportFormat::Proton, entries, groups: Vec::new(), errors })
}

// ------------------------------------------------------------------ Stratum / Authenticator Pro

const STRATUM_HEADER: &[u8] = b"AUTHENTICATORPRO";
const STRATUM_HEADER_LEGACY: &[u8] = b"AuthenticatorPro";

pub fn is_stratum_encrypted(bytes: &[u8]) -> bool {
    bytes.len() >= 16 && (&bytes[..16] == STRATUM_HEADER || &bytes[..16] == STRATUM_HEADER_LEGACY)
}

/// Stratum's encrypted `.authpro`: Argon2id + AES-GCM, or the legacy PBKDF2-SHA1 + AES-CBC.
pub fn stratum_encrypted(bytes: &[u8]) -> Result<ImportStep, FormatError> {
    if &bytes[..16] == STRATUM_HEADER {
        if bytes.len() < 16 + 16 + 12 + 16 {
            return Err(FormatError::new("Damaged Stratum backup"));
        }
        let salt = bytes[16..32].to_vec();
        let iv = bytes[32..44].to_vec();
        let data = bytes[44..].to_vec();
        Ok(ImportStep::NeedsPassword(
            ImportFormat::Stratum,
            std::sync::Arc::new(move |pw| {
                if pw.is_empty() {
                    return Err(ImportError::WrongPassword);
                }
                let key = Zeroizing::new(argon2::argon2id(pw.as_bytes(), &salt, 3, 1 << 16, 4, 32, &[], &[])?);
                let plain = Zeroizing::new(crypto::gcm_open(&key, &iv, &data, &[]).ok_or(ImportError::WrongPassword)?);
                let text = std::str::from_utf8(&plain).map_err(|_| unsupported())?;
                Ok(stratum(&json::parse_object(text)?)?)
            }),
        ))
    } else {
        if bytes.len() < 16 + 20 + 16 + 16 {
            return Err(FormatError::new("Damaged Stratum backup"));
        }
        let salt = bytes[16..36].to_vec();
        let iv = bytes[36..52].to_vec();
        let data = bytes[52..].to_vec();
        Ok(ImportStep::NeedsPassword(
            ImportFormat::Stratum,
            std::sync::Arc::new(move |pw| {
                if pw.is_empty() {
                    return Err(ImportError::WrongPassword);
                }
                let key = Zeroizing::new(crypto::pbkdf2(Prf::Sha1, pw.as_bytes(), &salt, 64_000, 32));
                let plain = Zeroizing::new(crypto::cbc_open(&key, &iv, &data).ok_or(ImportError::WrongPassword)?);
                // CBC has no tag: a wrong password usually fails the padding, otherwise the JSON.
                let obj = std::str::from_utf8(&plain).ok().and_then(|t| json::parse_object(t).ok()).ok_or(ImportError::WrongPassword)?;
                Ok(stratum(&obj)?)
            }),
        ))
    }
}

/// Stratum's plain JSON backup; categories become groups.
pub fn stratum(obj: &JObj) -> Result<ImportResult, FormatError> {
    let mut categories: Vec<(String, String)> = Vec::new();
    for c in obj.opt_arr("Categories").into_iter().flatten() {
        let Some(o) = c.as_obj() else { continue };
        let Some(id) = o.opt_str("Id") else { continue };
        categories.push((id, o.opt_str("Name").unwrap_or_default()));
    }
    let mut by_secret: Vec<(String, Vec<String>)> = Vec::new();
    for b in obj.opt_arr("AuthenticatorCategories").into_iter().flatten() {
        let Some(o) = b.as_obj() else { continue };
        let Some(secret) = o.opt_str("AuthenticatorSecret") else { continue };
        let Some(name) = o.opt_str("CategoryId").and_then(|id| categories.iter().find(|(c, _)| *c == id).map(|(_, n)| n.clone())) else { continue };
        match by_secret.iter_mut().find(|(s, _)| *s == secret) {
            Some((_, l)) => l.push(name),
            None => by_secret.push((secret, vec![name])),
        }
    }
    let mut groups = GroupsByName::default();
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for item in obj.arr("Authenticators")? {
        let Some(o) = item.as_obj() else { continue };
        let r = (|| -> Result<(Entry, String), FormatError> {
            let t = o.int("Type")?;
            let secret_text = o.str("Secret")?;
            let algo = match o.opt_int("Algorithm").unwrap_or(0) {
                0 => Algo::Sha1,
                1 => Algo::Sha256,
                2 => Algo::Sha512,
                _ => return Err(FormatError::new("Unsupported hash")),
            };
            let digits = o.opt_int("Digits").unwrap_or(6);
            let period = o.opt_int("Period").unwrap_or(30);
            let pin = o.opt_str("Pin");
            let info = match t {
                1 => OtpInfo::full(OtpType::Hotp, base32::decode(&secret_text)?, algo, digits, 30, o.opt_long("Counter").unwrap_or(0), None),
                2 => OtpInfo::full(OtpType::Totp, base32::decode(&secret_text)?, algo, digits, period, 0, None),
                3 => OtpInfo::full(OtpType::Motp, hex::decode(&secret_text)?, Algo::Md5, digits, period, 0, pin),
                4 => OtpInfo::full(OtpType::Steam, base32::decode(&secret_text)?, Algo::Sha1, digits, period, 0, None),
                5 => OtpInfo::full(OtpType::Yandex, yandex::parse_secret(&base32::decode(&secret_text)?)?, Algo::Sha256, 8, period, 0, pin),
                _ => return Err(FormatError::new("Unsupported code type")),
            };
            if let Some(p) = info.problem() {
                return Err(FormatError::new(p));
            }
            Ok((Entry::new(&o.opt_str("Username").unwrap_or_default(), &o.opt_str("Issuer").unwrap_or_default(), info), secret_text))
        })();
        match r {
            Ok((mut e, secret_text)) => {
                let mut g = Vec::new();
                for name in by_secret.iter().find(|(s, _)| *s == secret_text).map(|(_, l)| l.clone()).unwrap_or_default() {
                    if let Some(id) = groups.uuid(Some(&name))
                        && !g.contains(&id) {
                            g.push(id);
                        }
                }
                e.groups = g;
                entries.push(e);
            }
            Err(ex) => errors.push(format!("{}: {}", crate::list_name(o.opt_str("Issuer").as_deref()), ex.0)),
        }
    }
    Ok(ImportResult { format: ImportFormat::Stratum, entries, groups: groups.groups, errors })
}

// ------------------------------------------------------------------ helpers

/// Reads the `<string name="...">value</string>` items of an Android shared-preferences XML file.
pub mod prefs_xml {
    use crate::FormatError;

    pub fn strings(text: &str) -> Result<Vec<(String, String)>, FormatError> {
        let lower = text.to_lowercase();
        if lower.contains("<!doctype") || lower.contains("<!entity") {
            return Err(FormatError::new("This file's format isn't supported"));
        }
        let mut out = Vec::new();
        let mut rest = text;
        // <string\s+name="([^"]*)"\s*>(.*?)</string>
        while let Some(start) = rest.find("<string") {
            let after = &rest[start + 7..];
            let Some(ws_end) = after.find(|c: char| !c.is_whitespace()) else { break };
            if ws_end == 0 || !after[ws_end..].starts_with("name=\"") {
                rest = &rest[start + 7..];
                continue;
            }
            let name_start = ws_end + 6;
            let Some(name_len) = after[name_start..].find('"') else { break };
            let name = &after[name_start..name_start + name_len];
            let mut tail = &after[name_start + name_len + 1..];
            tail = tail.trim_start();
            if !tail.starts_with('>') {
                rest = &rest[start + 7..];
                continue;
            }
            tail = &tail[1..];
            let Some(end) = tail.find("</string>") else { break };
            out.push((unescape(name), unescape(&tail[..end])));
            rest = &tail[end + 9..];
        }
        Ok(out)
    }

    pub fn unescape(s: &str) -> String {
        if !s.contains('&') {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let c = s[i..].chars().next().expect("char");
            if c == '&'
                && let Some(end) = s[i..].find(';').map(|e| e + i) {
                    let name = &s[i + 1..end];
                    let rep = match name {
                        "quot" => Some("\"".to_string()),
                        "amp" => Some("&".to_string()),
                        "lt" => Some("<".to_string()),
                        "gt" => Some(">".to_string()),
                        "apos" => Some("'".to_string()),
                        n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32).map(String::from),
                        n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32).map(String::from),
                        _ => None,
                    };
                    if let Some(r) = rep {
                        out.push_str(&r);
                        i = end + 1;
                        continue;
                    }
                }
            out.push(c);
            i += c.len_utf8();
        }
        out
    }
}

/// A small CSV reader (RFC 4180: commas, double quotes, "" inside quotes, line breaks inside quotes).
pub mod csv {
    pub fn parse(text: &str) -> Vec<Vec<String>> {
        let mut rows = Vec::new();
        let mut row: Vec<String> = Vec::new();
        let mut cell = String::new();
        let mut quoted = false;
        let s = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            if quoted {
                if c == '"' {
                    if it.peek() == Some(&'"') {
                        cell.push('"');
                        it.next();
                    } else {
                        quoted = false;
                    }
                } else {
                    cell.push(c);
                }
            } else {
                match c {
                    '"' => quoted = true,
                    ',' => row.push(std::mem::take(&mut cell)),
                    '\r' => {}
                    '\n' => {
                        row.push(std::mem::take(&mut cell));
                        if row.len() > 1 || !row[0].is_empty() {
                            rows.push(std::mem::take(&mut row));
                        } else {
                            row.clear();
                        }
                    }
                    _ => cell.push(c),
                }
            }
        }
        row.push(cell);
        if row.len() > 1 || !row[0].is_empty() {
            rows.push(row);
        }
        rows
    }
}

/// Reads a Java-serialized `HashMap<String, String>` (what FreeOTP 2 writes as its backup) without
/// Java deserialization: only the exact layout of a HashMap of plain strings is accepted. Ported
/// from Aegis's FreeOtpImporter.SerializedHashMapParser (Copyright (C) Beem Development, GPL-3.0).
pub mod serialized_map {
    use crate::FormatError;

    const MAGIC: u16 = 0xACED;
    const VERSION: u16 = 5;
    const SERIAL_VERSION_UID: i64 = 362498820763181265;

    pub fn is_serialized(bytes: &[u8]) -> bool {
        bytes.len() >= 4 && u16::from_be_bytes([bytes[0], bytes[1]]) == MAGIC
    }

    struct Input<'a> {
        b: &'a [u8],
        i: usize,
    }

    impl Input<'_> {
        fn take(&mut self, n: usize) -> Result<&[u8], FormatError> {
            let end = self.i.checked_add(n).filter(|&e| e <= self.b.len()).ok_or_else(|| FormatError::new("Damaged FreeOTP backup"))?;
            let s = &self.b[self.i..end];
            self.i = end;
            Ok(s)
        }
        fn u8(&mut self) -> Result<u8, FormatError> {
            Ok(self.take(1)?[0])
        }
        fn u16(&mut self) -> Result<u16, FormatError> {
            let b = self.take(2)?;
            Ok(u16::from_be_bytes([b[0], b[1]]))
        }
        fn i32(&mut self) -> Result<i32, FormatError> {
            Ok(i32::from_be_bytes(self.take(4)?.try_into().expect("4")))
        }
        fn i64(&mut self) -> Result<i64, FormatError> {
            Ok(i64::from_be_bytes(self.take(8)?.try_into().expect("8")))
        }
        fn utf(&mut self) -> Result<String, FormatError> {
            let n = self.u16()? as usize;
            Ok(String::from_utf8_lossy(self.take(n)?).to_string())
        }
        fn str(&mut self) -> Result<String, FormatError> {
            if self.u8()? != 0x74 {
                return Err(FormatError::new("Damaged FreeOTP backup"));
            }
            self.utf()
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Vec<(String, String)>, FormatError> {
        let not = || FormatError::new("Not a FreeOTP backup");
        let mut input = Input { b: bytes, i: 0 };
        if input.u16()? != MAGIC || input.u16()? != VERSION {
            return Err(not());
        }
        if input.u8()? != 0x73 || input.u8()? != 0x72 {
            return Err(not());
        }
        if input.utf()? != "java.util.HashMap" {
            return Err(not());
        }
        if input.i64()? != SERIAL_VERSION_UID {
            return Err(not());
        }
        let flags = input.u8()?;
        if flags != 0x70 {
            let count = input.u16()?;
            let mut skip = 0;
            for _ in 0..count {
                match input.u8()? {
                    b'F' | b'I' => skip += 4,
                    _ => return Err(not()),
                }
                input.utf()?;
            }
            input.take(skip)?;
            input.take(4)?;
        }
        input.i32()?;
        let size = input.i32()?;
        if !(0..=100_000).contains(&size) {
            return Err(FormatError::new("Damaged FreeOTP backup"));
        }
        let mut map: Vec<(String, String)> = Vec::new();
        for _ in 0..size {
            let k = input.str()?;
            let v = input.str()?;
            map.retain(|(n, _)| *n != k);
            map.push((k, v));
        }
        Ok(map)
    }
}

#[cfg(test)]
mod unread_line_tests {
    use super::*;

    /// A line that can't be read must not put its secret on the screen, nor in an account's name.
    #[test]
    fn a_failed_line_never_shows_its_secret() {
        let text = "otpauth://totp/Good:alice?secret=ABCDEFGH\n\n# note\notpauth://totp/Example%20Mail:alice?secret=SECRET1\notpauth://totp/?secret=SECRET1\nSECRET1 alone\notpauth-migration://offline?data=SECRET1\nhttps://example.org/?secret=SECRET1\notpauth://totp?secret=SECRET1/x\notpauth://SECRET1SECRET1/a?secret=ABCDEFGH\notpauth://totp/Name&secret=SECRET1\notpauth://totp/Name&secret=SECRET1?secret=ABCDEFGH\notpauth://totp/a?secret=ABCDEFGH&algorithm=SECRET1SECRET1\n";
        let Ok(ImportStep::Done(r)) = read(text.as_bytes()) else { panic!("not read as links") };
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].name, "alice");
        let lines: Vec<&str> = r.errors.iter().map(|e| e.split(':').next().unwrap_or("")).collect();
        assert_eq!(lines, (4..=13).map(|n| format!("Line {n}")).collect::<Vec<_>>());
        for e in &r.errors {
            assert!(!e.to_lowercase().contains("secret1"), "{e}");
        }
    }

    #[test]
    fn a_link_pasted_as_a_name_is_not_listed() {
        for n in [None, Some(""), Some("otpauth://totp/a?secret=SECRET1"), Some("a&secret%3DSECRET1"), Some("offline?data=SECRET1")] {
            assert_eq!(crate::list_name(n), "?");
        }
        assert_eq!(crate::list_name(Some(" Example Mail ")), "Example Mail");
        // Bitwarden's plain export, with the link in the name and a secret where the type belongs.
        let file = r#"{"encrypted":false,"folders":[],"items":[{"name":"otpauth://totp/x?secret=SECRET1","login":{"totp":"otpauth://SECRET1/x?secret=ABCDEFGH&algorithm=SECRET1"}}]}"#;
        let Ok(ImportStep::Done(r)) = read(file.as_bytes()) else { panic!("not read") };
        assert_eq!((r.entries.len(), r.errors.len()), (0, 1));
        assert!(!r.errors[0].to_lowercase().contains("secret1"), "{}", r.errors[0]);
    }
}
