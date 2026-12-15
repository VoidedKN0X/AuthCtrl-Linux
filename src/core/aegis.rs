// SPDX-License-Identifier: GPL-3.0-only
//! The Aegis vault format (AegisFormat.kt; docs/vault.md in the Aegis repository), used for
//! AuthCtrl's own vault file, its backups and its exports, so a backup always opens in Aegis and an
//! Aegis export in AuthCtrl.
//!
//! File: `{"version": 1, "header": {"slots": [...], "params": {"nonce", "tag"}}, "db": ...}`.
//! Encrypted, `db` is Base64 of AES-256-GCM ciphertext under a random 256-bit master key; every slot
//! holds that master key wrapped with AES-256-GCM by its own credential (type 1: a key from the
//! password through scrypt; type 2: the fingerprint key). Plain, `slots` and `params` are null and
//! `db` is the object.

use zeroize::Zeroizing;

use crate::FormatError;
use crate::codec::{b64, base32, hex};
use crate::crypto;
use crate::json::{self, J, JObj};
use crate::otp::{Algo, Entry, EntryIcon, Group, OtpInfo, OtpType, VaultContent, new_uuid, yandex};

pub const FILE_VERSION: i64 = 1;
pub const DB_VERSION: i64 = 3;

pub const SLOT_RAW: i32 = 0;
pub const SLOT_PASSWORD: i32 = 1;
pub const SLOT_BIOMETRIC: i32 = 2;

/// scrypt parameters for new password slots: exactly Aegis's (N = 2^15, r = 8, p = 1, 32-byte salt).
pub const SCRYPT_N: u32 = 1 << 15;
pub const SCRYPT_R: u32 = 8;
pub const SCRYPT_P: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub nonce: Vec<u8>,
    pub tag: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScryptParams {
    pub n: u32,
    pub r: u32,
    pub p: u32,
    pub salt: Vec<u8>,
}

/// One credential's copy of the master key. [key] is the wrapped key without its tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub slot_type: i32,
    pub uuid: String,
    pub key: Vec<u8>,
    pub key_params: Params,
    pub scrypt: Option<ScryptParams>,
    pub repaired: bool,
    pub is_backup: bool,
}

/// A vault file as read or about to be written. [db] is an object when plain and Base64 text when
/// encrypted.
#[derive(Clone, Debug)]
pub struct VaultFile {
    pub slots: Option<Vec<Slot>>,
    pub params: Option<Params>,
    pub db: J,
}

impl VaultFile {
    pub fn encrypted(&self) -> bool {
        self.slots.is_some() && self.params.is_some() && matches!(self.db, J::Str(_))
    }

    pub fn to_json(&self) -> J {
        let header = JObj::new()
            .with("slots", self.slots.as_ref().map(|s| J::Arr(s.iter().map(slot_to_json).collect())))
            .with("params", self.params.as_ref().map(params_to_json));
        J::Obj(JObj::new().with("version", FILE_VERSION).with("header", header).with("db", self.db.clone()))
    }

    pub fn write(&self) -> String {
        json::write(&self.to_json(), 4)
    }

    /// The same file with only the password slots: what goes into backups and exports.
    pub fn for_export(&self) -> VaultFile {
        VaultFile { slots: self.slots.as_ref().map(|s| s.iter().filter(|x| x.slot_type == SLOT_PASSWORD).cloned().collect()), params: self.params.clone(), db: self.db.clone() }
    }
}

pub fn parse_file(text: &str) -> Result<VaultFile, FormatError> {
    let root = json::parse_object(text)?;
    let version = root.opt_long("version").ok_or_else(|| FormatError::new("Not an Aegis vault"))?;
    if version != FILE_VERSION {
        return Err(FormatError::new(format!("Unsupported Aegis vault version {version}")));
    }
    let header = root.opt_obj("header").ok_or_else(|| FormatError::new("Not an Aegis vault"))?;
    let db = root.get("db").ok_or_else(|| FormatError::new("Not an Aegis vault"))?;
    if let (Some(J::Arr(slots)), Some(J::Obj(params))) = (header.get("slots"), header.get("params")) {
        if !matches!(db, J::Str(_)) {
            return Err(FormatError::new("Damaged Aegis vault"));
        }
        let slots = slots.iter().map(|s| s.as_obj().ok_or_else(|| FormatError::new("Damaged slot")).and_then(slot_from_json)).collect::<Result<Vec<_>, _>>()?;
        return Ok(VaultFile { slots: Some(slots), params: Some(params_from_json(params)?), db: db.clone() });
    }
    if !matches!(db, J::Obj(_)) {
        return Err(FormatError::new("Damaged Aegis vault"));
    }
    Ok(VaultFile { slots: None, params: None, db: db.clone() })
}

fn params_to_json(p: &Params) -> J {
    J::Obj(JObj::new().with("nonce", hex::encode(&p.nonce)).with("tag", hex::encode(&p.tag)))
}

fn params_from_json(o: &JObj) -> Result<Params, FormatError> {
    Ok(Params { nonce: hex::decode(&o.str("nonce")?)?, tag: hex::decode(&o.str("tag")?)? })
}

fn slot_to_json(s: &Slot) -> J {
    let mut o = JObj::new().with("type", s.slot_type).with("uuid", s.uuid.as_str()).with("key", hex::encode(&s.key)).with("key_params", params_to_json(&s.key_params));
    if s.slot_type == SLOT_PASSWORD {
        if let Some(sc) = &s.scrypt {
            o = o.with("n", sc.n).with("r", sc.r).with("p", sc.p).with("salt", hex::encode(&sc.salt)).with("repaired", s.repaired).with("is_backup", s.is_backup);
        }
    }
    J::Obj(o)
}

fn slot_from_json(o: &JObj) -> Result<Slot, FormatError> {
    let t = o.int("type")?;
    let scrypt = if t == SLOT_PASSWORD {
        let n = o.long("n")?;
        let r = o.long("r")?;
        let p = o.long("p")?;
        if !(0..=u32::MAX as i64).contains(&n) || !(0..=u32::MAX as i64).contains(&r) || !(0..=u32::MAX as i64).contains(&p) {
            return Err(FormatError::new("Damaged slot"));
        }
        Some(ScryptParams { n: n as u32, r: r as u32, p: p as u32, salt: hex::decode(&o.str("salt")?)? })
    } else {
        None
    };
    Ok(Slot {
        slot_type: t,
        uuid: o.opt_str("uuid").unwrap_or_else(new_uuid),
        key: hex::decode(&o.str("key")?)?,
        key_params: params_from_json(o.obj("key_params")?)?,
        scrypt,
        repaired: o.opt_bool("repaired").unwrap_or(false),
        is_backup: o.opt_bool("is_backup").unwrap_or(false),
    })
}

/// AES-256-GCM with a fresh random nonce.
pub fn seal(key: &[u8], plain: &[u8]) -> (Vec<u8>, Params) {
    let (ct, nonce, tag) = crypto::gcm_seal(key, plain);
    (ct, Params { nonce: nonce.to_vec(), tag: tag.to_vec() })
}

/// Opens what [seal] made; None when the key is wrong or the data was changed.
pub fn open(key: &[u8], data: &[u8], params: &Params) -> Option<Vec<u8>> {
    crypto::gcm_open_parts(key, data, &params.nonce, &params.tag)
}

pub fn new_master_key() -> Zeroizing<Vec<u8>> {
    Zeroizing::new(crypto::random_vec(32))
}

/// A new password slot holding [master_key]. Slow on purpose (scrypt): call it off the main thread.
pub fn password_slot(master_key: &[u8], password: &str, n: u32, r: u32, p: u32) -> Result<Slot, FormatError> {
    let salt = crypto::random_vec(32);
    let kek = Zeroizing::new(crypto::scrypt(password.as_bytes(), &salt, n, r, p, 32)?);
    let (wrapped, params) = seal(&kek, master_key);
    Ok(Slot { slot_type: SLOT_PASSWORD, uuid: new_uuid(), key: wrapped, key_params: params, scrypt: Some(ScryptParams { n, r, p, salt }), repaired: true, is_backup: false })
}

/// The bytes very old Aegis versions used by mistake (the UTF-8 encoder's whole buffer, padding
/// included; Aegis issue #95): Java's encoder sizes its buffer at 1.1 bytes per character and a
/// little more, zero-filled after the text. Only tried for slots not marked "repaired".
fn old_password_bytes(password: &str) -> Vec<u8> {
    let chars = password.encode_utf16().count();
    // CharsetEncoder.encode(CharBuffer): starts at (int)(n * averageBytesPerChar) = (int)(n * 1.1),
    // and grows to 2 * n + 1 whenever it runs out, until everything fits.
    let mut cap = (chars as f64 * 1.1) as usize;
    let need = password.len();
    if cap == 0 && need == 0 {
        return Vec::new();
    }
    while cap < need {
        cap = 2 * cap + 1;
    }
    let mut out = password.as_bytes().to_vec();
    out.resize(cap, 0);
    out
}

/// The master key from the first password slot that [password] opens, or None when it opens none.
/// Slow on purpose (scrypt): call it off the main thread.
pub fn unlock_with_password(file: &VaultFile, password: &str) -> Option<Zeroizing<Vec<u8>>> {
    for slot in file.slots.iter().flatten() {
        let Some(s) = &slot.scrypt else { continue };
        if slot.slot_type != SLOT_PASSWORD {
            continue;
        }
        let mut attempts = vec![Zeroizing::new(password.as_bytes().to_vec())];
        if !slot.repaired {
            attempts.push(Zeroizing::new(old_password_bytes(password)));
        }
        for pw in attempts {
            let Ok(kek) = crypto::scrypt(&pw, &s.salt, s.n, s.r, s.p, 32) else { continue };
            let kek = Zeroizing::new(kek);
            if let Some(key) = open(&kek, &slot.key, &slot.key_params) {
                if key.len() == 32 {
                    return Some(Zeroizing::new(key));
                }
            }
        }
    }
    None
}

/// Decrypts the vault contents with [master_key]; an error when the key is wrong or the file damaged.
pub fn decrypt(file: &VaultFile, master_key: &[u8]) -> Result<VaultContent, FormatError> {
    match (&file.db, file.encrypted()) {
        (J::Obj(o), false) => read_db(o),
        (J::Str(s), true) => {
            let data = b64::decode(s)?;
            let plain = Zeroizing::new(open(master_key, &data, file.params.as_ref().expect("encrypted file has params")).ok_or_else(|| FormatError::new("The vault can't be decrypted"))?);
            let text = std::str::from_utf8(&plain).map_err(|_| FormatError::new("Damaged vault contents"))?;
            read_db(&json::parse_object(text)?)
        }
        _ => Err(FormatError::new("Damaged Aegis vault")),
    }
}

/// An encrypted vault file of [content] under [master_key], keeping [slots].
pub fn encrypt(content: &VaultContent, master_key: &[u8], slots: Vec<Slot>) -> VaultFile {
    let plain = Zeroizing::new(json::write(&J::Obj(write_db(content)), 0).into_bytes());
    let (ct, params) = seal(master_key, &plain);
    VaultFile { slots: Some(slots), params: Some(params), db: J::Str(b64::encode(&ct)) }
}

/// A plain (unencrypted) vault file of [content].
pub fn plain(content: &VaultContent) -> VaultFile {
    VaultFile { slots: None, params: None, db: J::Obj(write_db(content)) }
}

pub fn write_db(content: &VaultContent) -> JObj {
    JObj::new()
        .with("version", DB_VERSION)
        .with("entries", J::Arr(content.entries.iter().map(|e| J::Obj(entry_to_json(e))).collect()))
        .with("groups", J::Arr(content.groups.iter().map(|g| J::Obj(JObj::new().with("uuid", g.uuid.as_str()).with("name", g.name.as_str()))).collect()))
}

/// Reads vault contents of versions 1 to 3 (older ones have a single group name per entry).
pub fn read_db(db: &JObj) -> Result<VaultContent, FormatError> {
    Ok(read_db_reporting(db)?.0)
}

/// As [read_db], and the entries that couldn't be read (for imports).
pub fn read_db_reporting(db: &JObj) -> Result<(VaultContent, Vec<String>), FormatError> {
    let version = db.opt_long("version").ok_or_else(|| FormatError::new("Damaged vault contents"))?;
    if version > DB_VERSION {
        return Err(FormatError::new(format!("This vault comes from a newer Aegis version ({version})")));
    }
    let mut groups: Vec<Group> = Vec::new();
    for g in db.opt_arr("groups").into_iter().flatten() {
        let Some(o) = g.as_obj() else { continue };
        let Some(uuid) = o.opt_str("uuid") else { continue };
        if !groups.iter().any(|x| x.uuid == uuid) {
            groups.push(Group { uuid, name: o.opt_str("name").unwrap_or_default() });
        }
    }
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for item in db.arr("entries")? {
        let Some(o) = item.as_obj() else { continue };
        match entry_from_json(o) {
            Ok(mut e) => {
                if o.has("groups") {
                    e.groups.retain(|id| groups.iter().any(|g| &g.uuid == id));
                } else if let Some(old) = o.opt_str("group").filter(|s| !s.trim().is_empty()) {
                    let uuid = match groups.iter().find(|g| g.name == old) {
                        Some(g) => g.uuid.clone(),
                        None => {
                            let g = Group { uuid: new_uuid(), name: old };
                            let id = g.uuid.clone();
                            groups.push(g);
                            id
                        }
                    };
                    e.groups = vec![uuid];
                }
                entries.push(e);
            }
            Err(ex) => {
                let who: Vec<String> = [o.opt_str("issuer"), o.opt_str("name")].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect();
                let who = if who.is_empty() { "?".to_string() } else { who.join(" / ") };
                errors.push(format!("{who}: {}", ex.0));
            }
        }
    }
    Ok((VaultContent { entries, groups }, errors))
}

pub fn entry_to_json(e: &Entry) -> JObj {
    let i = &e.info;
    let mut info = JObj::new().with("secret", base32::encode(&i.secret)).with("algo", i.algo.id()).with("digits", i.digits);
    if i.otp_type == OtpType::Hotp {
        info = info.with("counter", i.counter);
    } else {
        info = info.with("period", i.period);
    }
    if i.otp_type == OtpType::Yandex || i.otp_type == OtpType::Motp {
        info = info.with("pin", i.pin.clone());
    }
    JObj::new()
        .with("type", i.otp_type.id())
        .with("uuid", e.uuid.as_str())
        .with("name", e.name.as_str())
        .with("issuer", e.issuer.as_str())
        .with("note", e.note.as_str())
        .with("favorite", e.favorite)
        .with("icon", e.icon.as_ref().map(|x| x.data.clone()))
        .with("icon_mime", e.icon.as_ref().and_then(|x| x.mime.clone()))
        .with("icon_hash", e.icon.as_ref().and_then(|x| x.hash.clone()))
        .with("info", info)
        .with("groups", J::Arr(e.groups.iter().map(|g| J::Str(g.clone())).collect()))
}

const YANDEX_DIGITS: i32 = 8;

pub fn entry_from_json(o: &JObj) -> Result<Entry, FormatError> {
    let t = OtpType::of(&o.str("type")?)?;
    let i = o.obj("info")?;
    let mut secret = base32::decode(&i.str("secret")?)?;
    let mut algo = Algo::parse(&i.opt_str("algo").unwrap_or_else(|| "SHA1".into()))?;
    // Aegis's own fix-up: only mOTP may use MD5.
    if t != OtpType::Motp && algo == Algo::Md5 {
        algo = Algo::Sha1;
    }
    if t == OtpType::Motp {
        algo = Algo::Md5;
    }
    let digits = i.opt_int("digits").unwrap_or_else(|| OtpInfo::default_digits(t));
    if t == OtpType::Yandex {
        secret = yandex::parse_secret(&secret)?;
    }
    let info = match t {
        OtpType::Hotp => OtpInfo::full(t, secret, algo, digits, 30, i.long("counter")?, None),
        OtpType::Totp | OtpType::Steam => OtpInfo::full(t, secret, algo, digits, i.int("period")?, 0, None),
        OtpType::Yandex => OtpInfo::full(t, secret, Algo::Sha256, YANDEX_DIGITS, i.opt_int("period").unwrap_or(30), 0, Some(i.str("pin")?)),
        OtpType::Motp => OtpInfo::full(t, secret, Algo::Md5, i.opt_int("digits").unwrap_or(6), i.opt_int("period").unwrap_or(10), 0, Some(i.str("pin")?)),
    };
    if let Some(p) = info.problem() {
        return Err(FormatError::new(p));
    }
    let icon = o.opt_str("icon").filter(|s| !s.is_empty()).map(|data| EntryIcon { data, mime: o.opt_str("icon_mime"), hash: o.opt_str("icon_hash") });
    let groups = o.opt_arr("groups").map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(Entry {
        uuid: o.opt_str("uuid").unwrap_or_else(new_uuid),
        name: o.opt_str("name").unwrap_or_default(),
        issuer: o.opt_str("issuer").unwrap_or_default(),
        note: o.opt_str("note").unwrap_or_default(),
        favorite: o.opt_bool("favorite").unwrap_or(false),
        icon,
        groups,
        info,
    })
}
