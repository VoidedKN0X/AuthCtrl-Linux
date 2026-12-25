// SPDX-License-Identifier: GPL-3.0-only
//! AuthCtrl's own files that can't be read: they are kept as "<name>.unreadable-<time>" instead of being
//! written over, and the window says so once. (The vault itself is never touched: vault.rs.)

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use authcore::json::{self, JObj};

const MARK: &str = ".unreadable-";
/// Says that you haven't been told yet.
const NOTE: &str = "unreadable.note";

/// There, but neither to be read nor to be moved: never written over.
static LEFT: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

pub enum Read {
    Missing,
    Good(JObj),
    /// It couldn't be read, and isn't there any more: a copy is kept.
    Damaged,
    /// It couldn't be read and is still there: [save] leaves it alone.
    Untouchable,
}

/// Nothing is at [path]. (Not to be seen is not gone.)
pub fn gone(path: &Path) -> bool {
    path.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

/// Deletes [path]. False: it is still there.
pub fn remove(path: &Path) -> bool {
    std::fs::remove_file(path).is_ok() || gone(path)
}

pub fn read(path: &Path) -> Read {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => return Read::Missing,
        Err(_) => return leave(path),
    };
    if let Some(o) = std::str::from_utf8(&bytes).ok().and_then(|t| json::parse_object(t).ok()) {
        return Read::Good(o);
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return leave(path) };
    let mut n = super::now_ms();
    let aside = loop {
        let a = dir.join(format!("{}{MARK}{n}", name.to_string_lossy()));
        if gone(&a) {
            break a;
        }
        if a.symlink_metadata().is_err() {
            return leave(path);
        }
        n += 1;
    };
    if std::fs::rename(path, aside).is_err() || !gone(path) {
        return leave(path);
    }
    let _ = super::write_atomic(&dir.join(NOTE), b"");
    Read::Damaged
}

fn leave(path: &Path) -> Read {
    if let Ok(mut l) = LEFT.lock() && !l.iter().any(|p| p == path) {
        l.push(path.to_path_buf());
    }
    Read::Untouchable
}

/// Saves [data] at [path], unless what is there couldn't be read and couldn't be kept either. False: not saved.
pub fn save(path: &Path, data: &[u8]) -> bool {
    LEFT.lock().is_ok_and(|l| !l.iter().any(|p| p == path)) && super::write_private(path, data).is_ok()
}

/// True once after something in [dir] couldn't be read.
pub fn take_notice(dir: &Path) -> bool {
    let note = dir.join(NOTE);
    !gone(&note) && remove(&note)
}

/// Whether a copy of [file] in [dir] is kept.
pub fn has_copy(dir: &Path, file: &str) -> bool {
    copies(dir, file).is_ok_and(|v| !v.is_empty())
}

/// Whether a copy of [file] is kept in [dir], or can't be ruled out.
pub fn may_have_copy(dir: &Path, file: &str) -> bool {
    copies(dir, file).map_or(true, |v| !v.is_empty())
}

fn copies(dir: &Path, file: &str) -> std::io::Result<Vec<PathBuf>> {
    let list = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        l => l?,
    };
    let start = format!("{file}{MARK}");
    let mut v = vec![];
    for e in list {
        let e = e?;
        if e.file_name().to_string_lossy().starts_with(&start) {
            v.push(e.path());
        }
    }
    Ok(v)
}

/// Deletes [file] in [dir] and every copy of it. False: something is still there.
pub fn forget(dir: &Path, file: &str) -> bool {
    let path = dir.join(file);
    let all = copies(dir, file).is_ok_and(|v| v.iter().fold(true, |ok, p| remove(p) & ok)) & remove(&path) & remove(&dir.join(NOTE));
    if all && let Ok(mut l) = LEFT.lock() {
        l.retain(|p| *p != path);
    }
    all
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub fn dir(name: &str) -> PathBuf {
        unsafe extern "C" {
            fn setfsuid(uid: u32) -> i32;
        }
        // (Refused as for an ordinary user, also when the tests run as root.)
        unsafe { setfsuid(65534) };
        let d = std::env::temp_dir().join(format!("authctrl-kept-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    pub fn mode(d: &Path, m: u32) {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(m)).unwrap();
    }

    #[test]
    fn what_cant_be_read_is_kept() {
        let d = dir("damaged");
        let p = d.join("settings.json");
        assert!(matches!(read(&p), Read::Missing) && !take_notice(&d));
        for (n, text) in ["", "{\"a\":", "[1]"].into_iter().enumerate() {
            std::fs::write(&p, text).unwrap();
            assert!(matches!(read(&p), Read::Damaged) && matches!(read(&p), Read::Missing));
            assert_eq!(copies(&d, "settings.json").unwrap().len(), n + 1);
            assert!(take_notice(&d) && !take_notice(&d));
        }
        assert!(has_copy(&d, "settings.json") && !has_copy(&d, "usage.json"));
        assert!(save(&p, b"{\"a\":1}") && matches!(read(&p), Read::Good(_)));
        assert!(forget(&d, "settings.json") && !has_copy(&d, "settings.json"));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_cant_be_kept_isnt_written_over() {
        let d = dir("stuck");
        let p = d.join("settings.json");
        std::fs::write(&p, "{\"a\":").unwrap();
        mode(&d, 0o500);
        assert!(matches!(read(&p), Read::Untouchable));
        assert!(!forget(&d, "settings.json"));
        mode(&d, 0o700);
        assert!(!save(&p, b"{}"));
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"a\":");
        // Gone on purpose: then it may be made anew.
        assert!(forget(&d, "settings.json") && save(&p, b"{}"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
