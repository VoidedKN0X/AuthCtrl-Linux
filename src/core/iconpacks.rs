// SPDX-License-Identifier: GPL-3.0-only
//! Icon packs in Aegis's format (IconPacks.kt): a ZIP file with `pack.json` in its root and SVG,
//! PNG or JPEG icons; and the pictures stored with entries the way Aegis stores them (`icon`,
//! `icon_mime`, `icon_hash`), so a vault with pictures still opens in Aegis.
//!
//! The pack format, the suggestion rule (IconPack.getSuggestedIcons) and the icon hash
//! (VaultEntryIcon) follow Aegis Authenticator's code (https://github.com/beemdevelopment/Aegis,
//! Copyright (C) Beem Development, GPL-3.0). AuthCtrl is GPL-3.0 too.
//!
//! Packs come from files people download, so everything is checked: limits on sizes and counts,
//! no paths outside the pack's folder, only the files `pack.json` lists, and SVG files without
//! scripts or external links.

use std::path::{Path, PathBuf};

use sha2::Digest;

use crate::FormatError;
use crate::codec::{b64, hex};
use crate::json::{self, J, JObj};
use crate::otp::{EntryIcon, new_uuid};
use crate::zip::Zip;

pub const MIME_SVG: &str = "image/svg+xml";
pub const MIME_PNG: &str = "image/png";
pub const MIME_JPEG: &str = "image/jpeg";

pub const MAX_ZIP_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ZIP_ENTRIES: usize = 20_000;
pub const MAX_ICONS: usize = 10_000;
pub const MAX_ICON_BYTES: usize = 512 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_DEFINITION_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct PackIcon {
    pub filename: String,
    pub name: String,
    pub category: Option<String>,
    pub issuers: Vec<String>,
    /// The issuers in lower case (for matching).
    lower: Vec<String>,
}

impl PackIcon {
    pub fn new(filename: &str, name: &str, category: Option<String>, issuers: Vec<String>) -> PackIcon {
        let lower = issuers.iter().map(|s| s.to_lowercase()).collect();
        PackIcon { filename: filename.into(), name: name.into(), category, issuers, lower }
    }

    pub fn mime(&self) -> Option<&'static str> {
        mime_of(&self.filename)
    }
}

#[derive(Clone, Debug)]
pub struct Pack {
    pub uuid: String,
    pub name: String,
    pub version: i32,
    pub icons: Vec<PackIcon>,
}

fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36 && b.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() })
}

pub fn mime_of(filename: &str) -> Option<&'static str> {
    let ext = filename.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "svg" => Some(MIME_SVG),
        "png" => Some(MIME_PNG),
        "jpg" | "jpeg" => Some(MIME_JPEG),
        _ => None,
    }
}

/// A relative path inside the pack: no "..", no absolute path, no backslashes or odd characters.
pub fn safe_path(path: &str) -> bool {
    if path.is_empty() || path.chars().count() > 300 {
        return false;
    }
    if path.starts_with('/') || path.contains('\\') || path.contains(':') || path.contains('\0') {
        return false;
    }
    !path.split('/').any(|p| p.is_empty() || p == "." || p == "..") && !path.chars().any(|c| c < ' ')
}

/// Reads `pack.json`. Icons with an unsafe path or an unsupported type are left out.
pub fn parse_definition(text: &str) -> Result<Pack, FormatError> {
    let o = json::parse_object(text)?;
    let uuid = o.str("uuid")?.trim().to_string();
    if !is_uuid(&uuid) {
        return Err(FormatError::new("The icon pack has no valid UUID"));
    }
    let name: String = o.str("name")?.trim().chars().take(80).collect();
    let version = o.int("version")?;
    if version < 0 {
        return Err(FormatError::new("The icon pack's version is negative"));
    }
    let items = o.arr("icons")?;
    if items.len() > MAX_ICONS {
        return Err(FormatError::new("The icon pack has too many icons"));
    }
    let mut icons = Vec::new();
    for item in items {
        let Some(i) = item.as_obj() else { continue };
        let Some(file) = i.opt_str("filename") else { continue };
        if !safe_path(&file) || mime_of(&file).is_none() {
            continue;
        }
        let base = file.rsplit('/').next().unwrap_or(&file);
        let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
        let icon_name = i.opt_str("name").filter(|n| !n.trim().is_empty()).unwrap_or_else(|| stem.to_string());
        let issuers: Vec<String> = i.opt_arr("issuer").map(|a| a.iter().filter_map(|x| x.as_str()).filter(|s| !s.trim().is_empty()).map(str::to_string).collect()).unwrap_or_default();
        icons.push(PackIcon::new(&file, &icon_name.chars().take(80).collect::<String>(), i.opt_str("category"), issuers));
    }
    Ok(Pack { uuid: uuid.to_lowercase(), name, version, icons })
}

/// Icons suggested for [issuer], Aegis's way: an icon whose issuer list has an entry containing
/// the entry's issuer comes first; one whose issuer is contained in it ("inverse") comes last.
pub fn suggest<'a>(icons: &'a [PackIcon], issuer: &str) -> Vec<&'a PackIcon> {
    let q = issuer.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut normal: Vec<&PackIcon> = Vec::new();
    let mut inverse = Vec::new();
    for icon in icons {
        let mut inv = false;
        let mut hit = false;
        for l in &icon.lower {
            if l.contains(&q) {
                hit = true;
                break;
            }
            if q.contains(l.as_str()) {
                inv = true;
            }
        }
        if hit {
            normal.insert(0, icon);
        } else if inv {
            inverse.push(icon);
        }
    }
    normal.extend(inverse);
    normal
}

/// Unpacks the pack in [zip_bytes] into a new folder under [base_dir] (`<uuid>/<version>`),
/// replacing an installed copy of the same pack. Only the files `pack.json` lists are written,
/// each checked. Returns the pack and its folder.
pub fn install(zip_bytes: &[u8], base_dir: &Path) -> Result<(Pack, PathBuf), FormatError> {
    if zip_bytes.len() as u64 > MAX_ZIP_BYTES {
        return Err(FormatError::new("The icon pack is too big"));
    }
    let io = |e: std::io::Error| FormatError::new(format!("Couldn't install the icon pack: {e}"));
    std::fs::create_dir_all(base_dir).map_err(io)?;
    let z = Zip::open(zip_bytes, MAX_ZIP_ENTRIES)?;
    let def = z.find("pack.json").ok_or_else(|| FormatError::new("This isn't an icon pack (no pack.json)"))?;
    let def_bytes = z.read(def, MAX_DEFINITION_BYTES)?;
    let pack = parse_definition(&String::from_utf8_lossy(&def_bytes))?;
    if pack.icons.is_empty() {
        return Err(FormatError::new("The icon pack has no icons"));
    }
    let tmp = base_dir.join(format!(".install-{}", new_uuid()));
    std::fs::create_dir_all(&tmp).map_err(io)?;
    let result = (|| {
        let mut total: u64 = 0;
        let mut kept = Vec::new();
        for icon in &pack.icons {
            let Some(entry) = z.find(&icon.filename) else { continue };
            if entry.is_dir {
                continue;
            }
            let Ok(bytes) = z.read(entry, MAX_ICON_BYTES) else { continue };
            total += bytes.len() as u64;
            if total > MAX_TOTAL_BYTES {
                return Err(FormatError::new("The icon pack is too big"));
            }
            if !looks_like(icon.mime().unwrap_or(""), &bytes) {
                continue;
            }
            // safe_path() already ruled out anything that could leave the folder.
            let dest = tmp.join(&icon.filename);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::write(&dest, &bytes).map_err(io)?;
            kept.push(icon.clone());
        }
        if kept.is_empty() {
            return Err(FormatError::new("None of the icon pack's icons could be read"));
        }
        let fin = Pack { icons: kept, ..pack.clone() };
        std::fs::write(tmp.join("pack.json"), write_definition(&fin)).map_err(io)?;
        let pack_dir = base_dir.join(&fin.uuid);
        let target = pack_dir.join(fin.version.to_string());
        let _ = std::fs::remove_dir_all(&pack_dir);
        std::fs::create_dir_all(&pack_dir).map_err(io)?;
        std::fs::rename(&tmp, &target).map_err(io)?;
        Ok((fin, target))
    })();
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

/// The installed packs under [base_dir] (the newest version of each), by name. Damaged folders
/// are skipped.
pub fn installed(base_dir: &Path) -> Vec<(Pack, PathBuf)> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(base_dir) else { return out };
    for d in dirs.flatten() {
        let name = d.file_name().to_string_lossy().to_string();
        if !d.path().is_dir() || !is_uuid(&name) {
            continue;
        }
        let Ok(versions) = std::fs::read_dir(d.path()) else { continue };
        let newest = versions.flatten().filter(|v| v.path().is_dir()).filter_map(|v| v.file_name().to_string_lossy().parse::<i32>().ok().map(|n| (n, v.path()))).max_by_key(|(n, _)| *n);
        let Some((n, vdir)) = newest else { continue };
        let Ok(text) = std::fs::read_to_string(vdir.join("pack.json")) else { continue };
        let Ok(pack) = parse_definition(&text) else { continue };
        if pack.uuid != name.to_lowercase() || pack.version != n {
            continue;
        }
        out.push((pack, vdir));
    }
    out.sort_by_key(|(p, _)| p.name.to_lowercase());
    out
}

/// The file of [icon] in an installed pack's folder, or None when it's missing or unsafe.
pub fn icon_file(pack_dir: &Path, icon: &PackIcon) -> Option<PathBuf> {
    if !safe_path(&icon.filename) {
        return None;
    }
    let f = pack_dir.join(&icon.filename);
    let (canon, root) = (f.canonicalize().ok()?, pack_dir.canonicalize().ok()?);
    if !canon.starts_with(&root) || canon == root || !canon.is_file() {
        return None;
    }
    Some(f)
}

fn write_definition(p: &Pack) -> String {
    let icons: Vec<J> = p
        .icons
        .iter()
        .map(|i| J::Obj(JObj::new().with("name", i.name.as_str()).with("filename", i.filename.as_str()).with("category", i.category.clone()).with("issuer", J::Arr(i.issuers.iter().map(|s| J::Str(s.clone())).collect()))))
        .collect();
    json::write(&J::Obj(JObj::new().with("uuid", p.uuid.as_str()).with("name", p.name.as_str()).with("version", p.version).with("icons", J::Arr(icons))), 4)
}

/// Whether [bytes] are what [mime] says: PNG/JPEG magic numbers, or an SVG that passes [svg_safe].
pub fn looks_like(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        MIME_PNG => bytes.len() > 8 && bytes[0] == 0x89 && &bytes[1..4] == b"PNG",
        MIME_JPEG => bytes.len() > 3 && bytes[0] == 0xFF && bytes[1] == 0xD8,
        MIME_SVG => svg_safe(bytes),
        _ => false,
    }
}

/// A strict check of SVG icons before they're drawn (SvgSafety): DOCTYPE or ENTITY declarations,
/// script, foreignObject, event handler attributes, links (`href`) that aren't to a part of the same
/// file (`#id`), `url(...)` that isn't `#id`, CSS `@import`, and anything over [MAX_ICON_BYTES]
/// are refused.
pub fn svg_safe(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_ICON_BYTES {
        return false;
    }
    let text = String::from_utf8_lossy(bytes);
    let lower = text.to_lowercase();
    if !lower.contains("<svg") {
        return false;
    }
    let banned = ["<!doctype", "<!entity", "<script", "<foreignobject", "javascript:", "@import", "<?xml-stylesheet", "<iframe", "<embed", "<object"];
    if banned.iter().any(|b| lower.contains(b)) {
        return false;
    }
    // Work on the lower-case text only (its byte offsets are its own).
    let s = lower.as_bytes();
    // Event handlers: whitespace, "on", letters, optional spaces, "=".
    for i in 0..s.len() {
        if s[i].is_ascii_whitespace() && s[i + 1..].starts_with(b"on") {
            let mut j = i + 3;
            if !s.get(j).is_some_and(u8::is_ascii_lowercase) {
                continue;
            }
            while s.get(j).is_some_and(u8::is_ascii_lowercase) {
                j += 1;
            }
            while s.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            if s.get(j) == Some(&b'=') {
                return false;
            }
        }
    }
    let skip_ws = |mut j: usize| {
        while s.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        j
    };
    // href="..." / xlink:href='...': only "#id"; an unquoted value is refused.
    let mut from = 0;
    while let Some(p) = lower[from..].find("href") {
        let mut j = skip_ws(from + p + 4);
        from = from + p + 4;
        if s.get(j) != Some(&b'=') {
            continue;
        }
        j = skip_ws(j + 1);
        match s.get(j) {
            Some(&q) if q == b'"' || q == b'\'' => {
                let end = lower[j + 1..].find(q as char).map(|e| e + j + 1).unwrap_or(s.len());
                if !lower[j + 1..end].trim().starts_with('#') {
                    return false;
                }
            }
            Some(_) => return false,
            None => {}
        }
    }
    // url(...) only to "#id".
    let mut from = 0;
    while let Some(p) = lower[from..].find("url(") {
        let mut j = skip_ws(from + p + 4);
        from = from + p + 4;
        let quote = s.get(j).copied().filter(|&c| c == b'"' || c == b'\'');
        if quote.is_some() {
            j += 1;
        }
        let rest = &lower[j..];
        let end = match quote {
            Some(q) => rest.find(q as char),
            None => rest.find(')'),
        }
        .unwrap_or(rest.len());
        if !rest[..end].trim().starts_with('#') {
            return false;
        }
    }
    true
}

/// Aegis's icon hash: SHA-256 of the MIME type (UTF-8) followed by the picture's bytes, in hex.
pub fn icon_hash(bytes: &[u8], mime: &str) -> String {
    let mut h = sha2::Sha256::new();
    h.update(mime.as_bytes());
    h.update(bytes);
    hex::encode(&h.finalize())
}

/// An account picture from [bytes] of [mime] (SVG, PNG or JPEG), as Aegis stores it.
pub fn entry_icon(bytes: &[u8], mime: &str) -> EntryIcon {
    EntryIcon { data: b64::encode(bytes), mime: Some(mime.to_string()), hash: Some(icon_hash(bytes, mime)) }
}

#[cfg(test)]
mod tests {
    //! IconPackTest.kt
    use super::*;
    use crate::zip::write_zip;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><defs><linearGradient id="g"/></defs><circle cx="5" cy="5" r="5" style="fill:url(#g)"/><use xlink:href="#g"/></svg>"##;
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0];

    const DEFINITION: &str = r#"{
        "uuid": "c1018b93-4e8c-490a-b575-30dde62a833e",
        "name": "aegis-icons",
        "version": 3,
        "icons": [
            { "name": "(ISC)2", "filename": "icons/1_Primary/(ISC)2.svg", "category": null, "issuer": ["(ISC)2"] },
            { "name": "1040.com", "filename": "icons/1_Primary/1040.com.svg", "category": null, "issuer": ["1040.com"] },
            { "name": "GitHub", "filename": "icons/1_Primary/GitHub.svg", "category": null, "issuer": ["GitHub", "GitHub Enterprise"] },
            { "name": "Git", "filename": "icons/2_Variations/Git.png", "category": "dev", "issuer": ["Git"] },
            { "name": "Evil", "filename": "../evil.svg", "category": null, "issuer": ["Evil"] },
            { "name": "Abs", "filename": "/data/abs.svg", "category": null, "issuer": ["Abs"] },
            { "name": "Script", "filename": "icons/script.svg", "category": null, "issuer": ["Script"] },
            { "name": "Text", "filename": "icons/readme.txt", "category": null, "issuer": ["Text"] },
            { "name": "Missing", "filename": "icons/missing.svg", "category": null, "issuer": ["Missing"] }
        ]
    }"#;

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("authctrl-iconpack-test-{}", new_uuid()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_and_drops_unsafe_paths() {
        let p = parse_definition(DEFINITION).unwrap();
        assert_eq!("aegis-icons", p.name);
        assert_eq!(3, p.version);
        let files: Vec<&str> = p.icons.iter().map(|i| i.filename.as_str()).collect();
        assert!(!files.contains(&"../evil.svg"));
        assert!(!files.contains(&"/data/abs.svg"));
        assert!(!files.contains(&"icons/readme.txt"));
        assert!(files.contains(&"icons/1_Primary/(ISC)2.svg"));
        assert_eq!(Some(MIME_PNG), p.icons.iter().find(|i| i.name == "Git").unwrap().mime());
    }

    #[test]
    fn suggestions_follow_aegis() {
        let icons = parse_definition(DEFINITION).unwrap().icons;
        let names = |q: &str| suggest(&icons, q).iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        let mut git = names("git");
        git.sort();
        assert_eq!(vec!["Git", "GitHub"], git);
        assert_eq!(vec!["GitHub", "Git"], names("GitHub Inc."));
        let r = names("GitHub");
        assert_eq!("GitHub", r[0]);
        assert_eq!(vec!["GitHub", "Git"], r);
        assert!(names("  ").is_empty());
        assert!(names("Nothing like it").is_empty());
    }

    #[test]
    fn installs_only_safe_listed_files() {
        let dir = temp_dir();
        let base = dir.join("icons");
        let bad = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
        let z = write_zip(
            &[
                ("pack.json", DEFINITION.as_bytes()),
                ("icons/1_Primary/(ISC)2.svg", SVG.as_bytes()),
                ("icons/1_Primary/1040.com.svg", SVG.as_bytes()),
                ("icons/1_Primary/GitHub.svg", b"not an svg"),
                ("icons/2_Variations/Git.png", PNG),
                ("../evil.svg", SVG.as_bytes()),
                ("icons/script.svg", bad),
                ("icons/readme.txt", b"hi"),
            ],
            true,
        );
        let (pack, pack_dir) = install(&z, &base).unwrap();
        assert_eq!(vec!["(ISC)2", "1040.com", "Git"], pack.icons.iter().map(|i| i.name.as_str()).collect::<Vec<_>>());
        assert!(!dir.join("evil.svg").exists());
        assert!(!base.join("evil.svg").exists());
        assert_eq!(base.join("c1018b93-4e8c-490a-b575-30dde62a833e/3").canonicalize().unwrap(), pack_dir.canonicalize().unwrap());
        let inst = installed(&base);
        assert_eq!(1, inst.len());
        assert_eq!(3, inst[0].0.icons.len());
        assert!(icon_file(&pack_dir, &inst[0].0.icons[0]).unwrap().is_file());
        assert!(icon_file(&pack_dir, &PackIcon::new("../pack.zip", "x", None, vec![])).is_none());
        // Installing it again replaces it (no second copy, no temporary folders left).
        install(&z, &base).unwrap();
        let names: Vec<String> = std::fs::read_dir(&base).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(vec!["c1018b93-4e8c-490a-b575-30dde62a833e".to_string()], names);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_bad_packs() {
        let dir = temp_dir();
        let base = dir.join("icons");
        assert!(install(&write_zip(&[("icons/a.svg", SVG.as_bytes())], true), &base).is_err());
        assert!(install(&write_zip(&[("pack.json", br#"{"uuid":"../../x","name":"x","version":1,"icons":[]}"#)], true), &base).is_err());
        let big = vec![b'a'; MAX_ICON_BYTES + 1];
        // Every icon unreadable (too big or missing): refused, like Android's FormatException.
        assert!(install(&write_zip(&[("pack.json", DEFINITION.as_bytes()), ("icons/1_Primary/GitHub.svg", &big)], true), &base).is_err());
        let leftovers = std::fs::read_dir(&base).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".install")).count()).unwrap_or(0);
        assert_eq!(0, leftovers);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn svg_safety() {
        assert!(svg_safe(SVG.as_bytes()));
        let bad = [
            r#"<!DOCTYPE svg [<!ENTITY x "y">]><svg>&x;</svg>"#,
            "<svg><script>x</script></svg>",
            r#"<svg onload="x()"></svg>"#,
            r#"<svg><image href="https://example.com/a.png"/></svg>"#,
            r#"<svg><image xlink:href="file:///data/x.png"/></svg>"#,
            "<svg><image href=data:x/></svg>",
            r#"<svg><rect style="fill:url(https://example.com/x)"/></svg>"#,
            r#"<svg><style>@import "https://example.com/x.css";</style></svg>"#,
            "<svg><foreignObject/></svg>",
            "<html>not an svg</html>",
        ];
        for b in bad {
            assert!(!svg_safe(b.as_bytes()), "{b}");
        }
    }

    #[test]
    fn aegis_icon_hash() {
        let icon = entry_icon(b"<svg/>", MIME_SVG);
        assert_eq!(Some("bb85a6f8605a00f2f438c657afc6f09b1c33488024cc6c975d7de9e58e069e61".to_string()), icon.hash);
        assert_eq!(Some(MIME_SVG.to_string()), icon.mime);
        let mut e = crate::otp::Entry::new("a", "b", crate::otp::OtpInfo::new(crate::otp::OtpType::Totp, vec![1; 10]));
        e.icon = Some(icon.clone());
        let back = crate::aegis::entry_from_json(&crate::aegis::entry_to_json(&e)).unwrap();
        assert_eq!(Some(icon), back.icon);
    }
}
