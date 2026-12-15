// SPDX-License-Identifier: GPL-3.0-only
//! FormatTest.kt and MoreImportersTest.kt: every importer against real export files (the Aegis
//! and Stratum projects' test data, in tests/importers), and the vault format.

use crate::aegis::{self, Params, Slot};
use crate::codec::{base32, hex};
use crate::importers::{self, ImportError, ImportFormat, ImportResult, ImportStep, csv, prefs_xml};
use crate::json::{self, J};
use crate::otp::{Algo, Entry, EntryIcon, Group, OtpInfo, OtpType, VaultContent, new_uuid};

/// The test accounts in the Aegis project's sample files (Aegis's VaultEntries).
#[derive(Clone, Debug)]
struct V {
    t: OtpType,
    secret: &'static str,
    algo: Algo,
    digits: i32,
    period_or_counter: i64,
    name: String,
    issuer: String,
}

fn all() -> Vec<V> {
    let v = |t, secret, algo, digits, p, name: &str, issuer: &str| V { t, secret, algo, digits, period_or_counter: p, name: name.into(), issuer: issuer.into() };
    vec![
        v(OtpType::Totp, "4SJHB4GSD43FZBAI7C2HLRJGPQ", Algo::Sha1, 6, 30, "Mason", "Deno"),
        v(OtpType::Totp, "5OM4WOOGPLQEF6UGN3CPEOOLWU", Algo::Sha256, 7, 20, "James", "SPDX"),
        v(OtpType::Totp, "7ELGJSGXNCCTV3O6LKJWYFV2RA", Algo::Sha512, 8, 50, "Elijah", "Airbnb"),
        v(OtpType::Hotp, "YOOMIXWS5GN6RTBPUFFWKTW5M4", Algo::Sha1, 6, 1, "James", "Issuu"),
        v(OtpType::Hotp, "KUVJJOM753IHTNDSZVCNKL7GII", Algo::Sha256, 7, 50, "Benjamin", "Air Canada"),
        v(OtpType::Hotp, "5VAML3X35THCEBVRLV24CGBKOY", Algo::Sha512, 8, 10300, "Mason", "WWE"),
        v(OtpType::Steam, "JRZCL47CMXVOQMNPZR2F7J4RGI", Algo::Sha1, 5, 30, "Sophia", "Boeing"),
        v(OtpType::Totp, "BMGRXPGFARQQF4GMT25JATL2VYLAHDBI", Algo::Sha1, 8, 30, "US-2211-2050-3346", "Battle.net"),
    ]
}

fn by_secret(secret: &[u8]) -> V {
    all().into_iter().find(|v| base32::decode(v.secret).unwrap() == secret).unwrap_or_else(|| panic!("No test account with secret {}", base32::encode(secret)))
}

fn check(entries: &[Entry], adjust: impl Fn(V) -> V) {
    assert!(!entries.is_empty(), "No entries");
    for e in entries {
        let v = adjust(by_secret(&e.info.secret));
        assert_eq!(v.t, e.info.otp_type, "{}", e.issuer);
        assert_eq!(v.algo, e.info.algo, "{}", e.issuer);
        assert_eq!(v.digits, e.info.digits, "{}", e.issuer);
        if v.t == OtpType::Hotp {
            assert_eq!(v.period_or_counter, e.info.counter, "{}", e.issuer);
        } else {
            assert_eq!(v.period_or_counter as i32, e.info.period, "{}", e.issuer);
        }
        assert_eq!(v.name, e.name);
        assert_eq!(v.issuer, e.issuer);
    }
}

fn same(v: V) -> V {
    v
}

fn resource(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/importers/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|_| panic!("Missing test file {name}"))
}

fn done(step: ImportStep) -> ImportResult {
    match step {
        ImportStep::Done(r) => {
            assert_eq!(Vec::<String>::new(), r.errors);
            r
        }
        _ => panic!("Expected a plain file"),
    }
}

fn plain(name: &str) -> ImportResult {
    match importers::read(&resource(name)).unwrap() {
        ImportStep::Done(r) => r,
        _ => panic!("Expected a plain file: {name}"),
    }
}

fn decrypt_step(step: ImportStep, password: &str) -> ImportResult {
    match step {
        ImportStep::NeedsPassword(_, d) => d(password).unwrap_or_else(|e| panic!("didn't open: {e:?}")),
        _ => panic!("Expected an encrypted file"),
    }
}

fn encrypted(name: &str, password: &str) -> ImportResult {
    decrypt_step(importers::read(&resource(name)).unwrap(), password)
}

fn wrong_password(name: &str) {
    match importers::read(&resource(name)).unwrap() {
        ImportStep::NeedsPassword(_, d) => assert!(matches!(d("wrong password"), Err(ImportError::WrongPassword)), "A wrong password opened {name}"),
        _ => panic!("Expected an encrypted file"),
    }
}

fn group_names(r: &ImportResult, e: &Entry) -> Vec<String> {
    e.groups.iter().map(|id| r.groups.iter().find(|g| &g.uuid == id).unwrap().name.clone()).collect()
}

// ---------------------------------------------------------------- ImportersTest

#[test]
fn aegis_plain() {
    let r = done(importers::read(&resource("aegis_plain.json")).unwrap());
    assert_eq!(ImportFormat::Aegis, r.format);
    assert_eq!(7, r.entries.len());
    check(&r.entries, same);
}

#[test]
fn aegis_encrypted() {
    let step = importers::read(&resource("aegis_encrypted.json")).unwrap();
    let ImportStep::NeedsPassword(_, d) = step else { panic!("Expected an encrypted file") };
    assert!(d("nope").is_err());
    let r = d("test").unwrap();
    assert!(r.errors.is_empty());
    assert_eq!(7, r.entries.len());
    check(&r.entries, same);
}

/// Version 2 contents: a group name per entry becomes a group.
#[test]
fn aegis_old_groups() {
    let r = done(importers::read(&resource("aegis_plain_grouped_v2.json")).unwrap());
    assert!(!r.groups.is_empty());
    for e in &r.entries {
        for g in &e.groups {
            assert!(r.groups.iter().any(|x| &x.uuid == g));
        }
    }
    assert!(r.entries.iter().any(|e| !e.groups.is_empty()));
}

/// 2FAS schema 1 only had default TOTP settings.
#[test]
fn two_fas_schema1() {
    let r = done(importers::read(&resource("2fas_authenticator.json")).unwrap());
    assert_eq!(ImportFormat::TwoFas, r.format);
    check(&r.entries, |v| V { t: OtpType::Totp, algo: Algo::Sha1, digits: 6, period_or_counter: 30, ..v });
}

/// 2FAS schema 2 had TOTP only (period 30 for the HOTP and Steam test accounts).
#[test]
fn two_fas_schema2() {
    let adjust = |v: V| V { t: OtpType::Totp, period_or_counter: if v.t == OtpType::Totp { v.period_or_counter } else { 30 }, ..v };
    check(&done(importers::read(&resource("2fas_authenticator_plain.2fas")).unwrap()).entries, adjust);
    check(&encrypted("2fas_authenticator_encrypted.2fas", "test").entries, adjust);
}

#[test]
fn two_fas_schema3_and4() {
    check(&done(importers::read(&resource("2fas_authenticator_plain_v3.2fas")).unwrap()).entries, same);
    check(&encrypted("2fas_authenticator_encrypted_v3.2fas", "test").entries, same);
    check(&done(importers::read(&resource("2fas_authenticator_plain_v4.2fas")).unwrap()).entries, same);
    wrong_password("2fas_authenticator_encrypted_v4.2fas");
    check(&encrypted("2fas_authenticator_encrypted_v4.2fas", "test").entries, same);
}

#[test]
fn and_otp_plain() {
    let r = done(importers::read(&resource("andotp_plain.json")).unwrap());
    assert_eq!(ImportFormat::AndOtp, r.format);
    assert_eq!(7, r.entries.len());
    check(&r.entries, same);
}

#[test]
fn and_otp_encrypted() {
    wrong_password("andotp_encrypted.bin");
    check(&encrypted("andotp_encrypted.bin", "test").entries, same);
}

/// andOTP's first format; it wrote "Issuer:Account" as the label (as Aegis's test notes).
#[test]
fn and_otp_encrypted_old() {
    check(&encrypted("andotp_encrypted_old.bin", "test").entries, |v| V { name: format!("{}:{}", v.issuer, v.name), ..v });
}

#[test]
fn uri_list() {
    let r = done(importers::read(&resource("plain.txt")).unwrap());
    assert_eq!(ImportFormat::UriList, r.format);
    assert_eq!(7, r.entries.len());
    check(&r.entries, same);
}

#[test]
fn uri_list_reports_bad_lines() {
    let ImportStep::Done(r) = importers::read(b"otpauth://totp/A:b?secret=JBSWY3DPEHPK3PXP\n\notpauth://totp/x?secret=1\nhello\n").unwrap() else { panic!() };
    assert_eq!(1, r.entries.len());
    assert_eq!(2, r.errors.len());
}

#[test]
fn unknown_format() {
    assert!(importers::read(b"{\"hello\": 1}").is_err());
    assert!(importers::read(b"tiny").is_err());
}

// ---------------------------------------------------------------- VaultFormatTest

fn sample() -> VaultContent {
    let g = Group { uuid: new_uuid(), name: "Work".into() };
    let mut mason = Entry::new("Mason", "Deno", OtpInfo::full(OtpType::Totp, base32::decode("4SJHB4GSD43FZBAI7C2HLRJGPQ").unwrap(), Algo::Sha1, 6, 30, 0, None));
    mason.note = "a \"note\"\nline 2".into();
    mason.favorite = true;
    mason.groups = vec![g.uuid.clone()];
    mason.icon = Some(EntryIcon { data: "iVBORw0KGgo=".into(), mime: Some("image/png".into()), hash: Some("ab".into()) });
    VaultContent {
        entries: vec![
            mason,
            Entry::new("WWE", "", OtpInfo::full(OtpType::Hotp, base32::decode("5VAML3X35THCEBVRLV24CGBKOY").unwrap(), Algo::Sha512, 8, 30, 10300, None)),
            Entry::new("s", "Steam", OtpInfo::full(OtpType::Steam, base32::decode("JRZCL47CMXVOQMNPZR2F7J4RGI").unwrap(), Algo::Sha1, 5, 30, 0, None)),
            Entry::new("y", "Yandex", OtpInfo::full(OtpType::Yandex, base32::decode("LA2V6KMCGYMWWVEW64RNP3JA3I").unwrap(), Algo::Sha256, 8, 30, 0, Some("7586".into()))),
            Entry::new("m", "Ünïcødé ✓", OtpInfo::full(OtpType::Motp, hex::decode("e3152afee62599c8").unwrap(), Algo::Md5, 6, 10, 0, Some("1234".into()))),
        ],
        groups: vec![g],
    }
}

#[test]
fn plain_round_trip() {
    let content = sample();
    let text = aegis::plain(&content).write();
    let file = aegis::parse_file(&text).unwrap();
    assert!(!file.encrypted());
    assert_eq!(content, aegis::decrypt(&file, &[0u8; 32]).unwrap());
}

#[test]
fn encrypted_round_trip() {
    let content = sample();
    let master = aegis::new_master_key();
    let slot = aegis::password_slot(&master, "hunter22", 1024, 8, 1).unwrap();
    let bio = Slot { slot_type: aegis::SLOT_BIOMETRIC, uuid: new_uuid(), key: vec![0; 32], key_params: Params { nonce: vec![0; 12], tag: vec![0; 16] }, scrypt: None, repaired: true, is_backup: false };
    let text = aegis::encrypt(&content, &master, vec![slot.clone(), bio]).write();
    let file = aegis::parse_file(&text).unwrap();
    assert!(file.encrypted());
    assert_eq!(2, file.slots.as_ref().unwrap().len());
    assert_eq!(1, file.for_export().slots.unwrap().len());
    let key = aegis::unlock_with_password(&file, "hunter22").unwrap();
    assert_eq!(content, aegis::decrypt(&file, &key).unwrap());
    assert!(aegis::unlock_with_password(&file, "hunter2").is_none());
    // And it reads back through the importer, as another app's Aegis export would.
    let imported = decrypt_step(importers::read(aegis::encrypt(&content, &master, vec![slot]).write().as_bytes()).unwrap(), "hunter22");
    assert_eq!(content.entries, imported.entries);
}

/// The fields docs/vault.md lists, with the documented names and types.
#[test]
fn documented_layout() {
    let master = aegis::new_master_key();
    let slot = aegis::password_slot(&master, "pw", 1024, 8, 1).unwrap();
    let root = json::parse_object(&aegis::encrypt(&sample(), &master, vec![slot]).write()).unwrap();
    assert_eq!(1, root.int("version").unwrap());
    let header = root.obj("header").unwrap();
    let s = header.arr("slots").unwrap()[0].as_obj().unwrap();
    assert_eq!(1, s.int("type").unwrap());
    assert_eq!(64, s.str("key").unwrap().len());
    assert_eq!(24, s.obj("key_params").unwrap().str("nonce").unwrap().len());
    assert_eq!(32, s.obj("key_params").unwrap().str("tag").unwrap().len());
    assert_eq!(1024, s.int("n").unwrap());
    assert_eq!(8, s.int("r").unwrap());
    assert_eq!(1, s.int("p").unwrap());
    assert_eq!(64, s.str("salt").unwrap().len());
    assert_eq!(24, header.obj("params").unwrap().str("nonce").unwrap().len());
    assert!(matches!(root.get("db"), Some(J::Str(_))));

    let db = aegis::write_db(&sample());
    assert_eq!(3, db.int("version").unwrap());
    let e = db.arr("entries").unwrap()[0].as_obj().unwrap();
    for k in ["type", "uuid", "name", "issuer", "note", "favorite", "icon", "icon_mime", "icon_hash", "info", "groups"] {
        assert!(e.get(k).is_some(), "{k}");
    }
    assert_eq!("totp", e.str("type").unwrap());
    assert_eq!("SHA1", e.obj("info").unwrap().str("algo").unwrap());
    assert_eq!(30, e.obj("info").unwrap().int("period").unwrap());
    let hotp = db.arr("entries").unwrap()[1].as_obj().unwrap();
    assert_eq!(10300, hotp.obj("info").unwrap().long("counter").unwrap());
    let group = db.arr("groups").unwrap()[0].as_obj().unwrap();
    assert_eq!("Work", group.str("name").unwrap());
}

#[test]
fn default_scrypt_parameters_are_aegis() {
    assert_eq!(32768, aegis::SCRYPT_N);
    assert_eq!(8, aegis::SCRYPT_R);
    assert_eq!(1, aegis::SCRYPT_P);
}

#[test]
fn newer_versions_are_refused() {
    assert!(aegis::parse_file("{\"version\": 2, \"header\": {}, \"db\": {}}").is_err());
    assert!(aegis::read_db(&json::parse_object("{\"version\": 4, \"entries\": []}").unwrap()).is_err());
}

#[test]
fn uri_list_export() {
    let text = importers::uri_list_export(&sample());
    let back = importers::read_uri_list(&text);
    assert_eq!(5, back.entries.len());
    assert!(back.errors.is_empty());
}

#[test]
fn json_codec() {
    let o = json::parse_object("{\"a\": [1, 2.5, -3e2, true, false, null], \"b\": \"x\\u00e9\\n\\/\", \"c\": {}}").unwrap();
    assert_eq!("xé\n/", o.str("b").unwrap());
    assert_eq!(6, o.arr("a").unwrap().len());
    assert_eq!(o, json::parse_object(&json::write(&J::Obj(o.clone()), 4)).unwrap());
    assert!(json::parse("{\"a\": }").is_err());
    assert!(json::parse("[1, 2").is_err());
    // Emoji written as a surrogate pair.
    assert_eq!("😀", json::parse_object("{\"e\": \"\\ud83d\\ude00\"}").unwrap().str("e").unwrap());
}

// ---------------------------------------------------------------- MoreImportersTest

/// FreeOTP stores the counter one lower than the other apps (as Aegis's test notes).
fn free_otp_counter(v: V) -> V {
    if v.t == OtpType::Hotp { V { period_or_counter: v.period_or_counter - 1, ..v } } else { v }
}

#[test]
fn free_otp_xml() {
    let r = plain("freeotp.xml");
    assert_eq!(ImportFormat::FreeOtp, r.format);
    assert!(r.errors.is_empty());
    check(&r.entries, free_otp_counter);
}

#[test]
fn free_otp_plus() {
    let r = plain("freeotp_plus.json");
    assert_eq!(ImportFormat::FreeOtpPlus, r.format);
    assert!(r.errors.is_empty());
    check(&r.entries, free_otp_counter);
    let s = plain("stratum/freeotpplus.json");
    assert!(s.errors.is_empty());
    assert!(!s.entries.is_empty());
}

#[test]
fn free_otp2_backups() {
    for f in ["freeotp_v2_api23.xml", "freeotp_v2_api25.xml", "freeotp_v2_api27.xml", "freeotp_v2_api34.xml", "freeotp_v2_null_algo.xml"] {
        let r = encrypted(f, "test");
        assert!(r.errors.is_empty(), "{f}: {:?}", r.errors);
        assert_eq!(ImportFormat::FreeOtp, r.format);
        check(&r.entries, same);
    }
    wrong_password("freeotp_v2_api34.xml");
    let s = encrypted("stratum/freeotp.bin", "test");
    assert!(s.errors.is_empty());
    assert!(!s.entries.is_empty());
}

#[test]
fn der_nonce() {
    let nonce: Vec<u8> = (0..12).collect();
    let mut a = vec![0x30, 17, 0x04, 12];
    a.extend(&nonce);
    a.extend([0x02, 1, 16]);
    assert_eq!(nonce, importers::der_nonce(&a).unwrap());
    let mut b = vec![0x04, 12];
    b.extend(&nonce);
    assert_eq!(nonce, importers::der_nonce(&b).unwrap());
}

#[test]
fn bitwarden() {
    for f in ["bitwarden.json", "bitwarden.csv"] {
        let r = plain(f);
        assert_eq!(ImportFormat::Bitwarden, r.format);
        assert!(r.errors.is_empty(), "{f}");
        // As in Aegis's test: Steam entries only need the right secret.
        for e in &r.entries {
            if e.info.otp_type == OtpType::Steam {
                by_secret(&e.info.secret);
            } else {
                check(std::slice::from_ref(e), same);
            }
        }
    }
    // Stratum's export: 8 logins with a TOTP field (one a bare secret, one steam://), 3 in "My Folder".
    let s = plain("stratum/bitwarden.unencrypted.json");
    assert!(s.errors.is_empty());
    assert_eq!(8, s.entries.len());
    assert_eq!(vec!["My Folder".to_string()], s.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>());
    assert_eq!(3, s.entries.iter().filter(|e| !e.groups.is_empty()).count());
    let bare = s.entries.iter().find(|e| base32::encode(&e.info.secret) == "JOR2VZXMNHACFNLRAOACFFRDRYAOFMLB").unwrap();
    assert_eq!(OtpType::Totp, bare.info.otp_type);
    assert_eq!("Secret", bare.issuer);
    assert!(s.entries.iter().find(|e| e.issuer == "Long").unwrap().favorite);
    assert_eq!(OtpType::Steam, s.entries.iter().find(|e| e.issuer == "Steam").unwrap().info.otp_type);
}

#[test]
fn ente() {
    let r = plain("ente_auth.txt");
    assert_eq!(ImportFormat::Ente, r.format);
    assert!(r.errors.is_empty());
    check(&r.entries, same);
    assert!(r.groups.is_empty());
    assert!(plain("stratum/ente.unencrypted.txt").errors.is_empty());
}

#[test]
fn proton() {
    let r = plain("proton_authenticator.json");
    assert_eq!(ImportFormat::Proton, r.format);
    assert!(r.errors.is_empty());
    check(&r.entries, same);
    let e = encrypted("proton_authenticator_encrypted.json", "test");
    assert!(e.errors.is_empty());
    // Proton Authenticator forgets the name and issuer of Steam entries.
    check(&e.entries, |v| if v.t == OtpType::Steam { V { name: String::new(), issuer: "Steam".into(), ..v } } else { v });
    wrong_password("proton_authenticator_encrypted.json");
    let s = plain("stratum/protonauthenticator.json");
    assert!(s.errors.is_empty());
    assert_eq!(7, s.entries.len());
}

#[test]
fn stratum() {
    let r = plain("stratum_plain.json");
    assert_eq!(ImportFormat::Stratum, r.format);
    assert!(r.errors.is_empty());
    check(&r.entries, same);
    check(&encrypted("stratum_encrypted.bin", "test").entries, same);
    check(&encrypted("stratum_encrypted_legacy.bin", "test").entries, same);
    wrong_password("stratum_encrypted.bin");
    wrong_password("stratum_encrypted_legacy.bin");
}

/// Stratum's own backups. The plain one: 15 accounts in 2 used categories ("Work", "Banking"); its
/// made-up mOTP secret isn't hex, so that one is an error. The encrypted ones: 7 accounts.
#[test]
fn stratum_categories() {
    let r = plain("stratum/backup.unencrypted.authpro");
    assert_eq!(14, r.entries.len());
    assert_eq!(1, r.errors.len());
    let mut names: Vec<String> = r.groups.iter().map(|g| g.name.clone()).collect();
    names.sort();
    assert_eq!(vec!["Banking".to_string(), "Work".to_string()], names);
    let hotp = r.entries.iter().find(|e| e.issuer == "HOTP example").unwrap();
    assert_eq!(OtpType::Hotp, hotp.info.otp_type);
    assert_eq!(4, hotp.info.counter);
    assert_eq!(vec!["Banking".to_string()], group_names(&r, hotp));
    assert_eq!(4, r.entries.iter().filter(|e| group_names(&r, e) == vec!["Work".to_string()]).count());
    for f in ["stratum/backup.strong.authpro", "stratum/backup.legacy.authpro"] {
        let e = encrypted(f, "test");
        assert!(e.errors.is_empty());
        assert_eq!(7, e.entries.len());
    }
}

/// 2FAS groups (a real export with one group "Group" holding 2 of 6 services).
#[test]
fn two_fas_groups() {
    for r in [plain("stratum/twofas.unencrypted.2fas"), encrypted("stratum/twofas.encrypted.2fas", "test")] {
        assert!(r.errors.is_empty());
        assert_eq!(6, r.entries.len());
        assert_eq!(vec!["Group".to_string()], r.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>());
        assert_eq!(2, r.entries.iter().filter(|e| e.groups == vec![r.groups[0].uuid.clone()]).count());
        assert_eq!(4, r.entries.iter().filter(|e| e.groups.is_empty()).count());
    }
}

/// andOTP tags (a real export: 9 entries, the mOTP one can't be read, the tag "Tag" on 2 entries).
#[test]
fn and_otp_tags() {
    for r in [plain("stratum/andotp.unencrypted.json"), encrypted("stratum/andotp.encrypted.bin", "testtest")] {
        assert_eq!(8, r.entries.len());
        assert_eq!(1, r.errors.len());
        assert_eq!(vec!["Tag".to_string()], r.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>());
        assert_eq!(2, r.entries.iter().filter(|e| !e.groups.is_empty()).count());
    }
}

#[test]
fn csv_parser() {
    let rows = csv::parse("a,b,c\n\"x, y\",\"say \"\"hi\"\"\",\r\nlast,\"multi\nline\",z");
    assert_eq!(vec!["a", "b", "c"], rows[0]);
    assert_eq!(vec!["x, y", "say \"hi\"", ""], rows[1]);
    assert_eq!(vec!["last", "multi\nline", "z"], rows[2]);
}

#[test]
fn shared_prefs_xml_refuses_entities() {
    assert!(prefs_xml::strings("<!DOCTYPE x [<!ENTITY a \"b\">]><map><string name=\"k\">&a;</string></map>").is_err());
    assert_eq!(vec![("k".to_string(), "{\"a\":1}".to_string())], prefs_xml::strings("<map><string name=\"k\">{&quot;a&quot;:1}</string></map>").unwrap());
}

/// Hostile input never panics: truncated and random bytes of every sample.
#[test]
fn damaged_files_dont_panic() {
    let files = ["aegis_encrypted.json", "2fas_authenticator_encrypted_v4.2fas", "andotp_encrypted.bin", "freeotp_v2_api34.xml", "stratum_encrypted.bin", "stratum_encrypted_legacy.bin", "proton_authenticator_encrypted.json", "bitwarden.csv", "ente_auth.txt"];
    for f in files {
        let b = resource(f);
        for cut in [1, 3, 16, 17, 40, b.len() / 2, b.len().saturating_sub(1)] {
            let part = &b[..cut.min(b.len())];
            if let Ok(ImportStep::NeedsPassword(_, d)) = importers::read(part) {
                let _ = d("test");
            }
        }
    }
    let mut seed = 7u32;
    for n in 0..200usize {
        let bytes: Vec<u8> = (0..n * 3).map(|_| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) as u8
        }).collect();
        let _ = importers::read(&bytes);
        let _ = crate::migration::parse_payload(&bytes);
        let _ = crate::zip::Zip::open(&bytes, 100);
    }
}
