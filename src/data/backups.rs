// SPDX-License-Identifier: GPL-3.0-only
//! Encrypted backups into a folder you pick (Backups.kt).
//!
//! Each backup is a complete encrypted Aegis vault file, protected by your vault password (the
//! fingerprint slot is left out: it only works on this phone). Names are
//! `authctrl-backup-YYYYMMDD-HHMMSS.json`; after each backup only the newest of them are kept (10,
//! or the number chosen). Files in the folder with other names are never touched. Every backup is
//! read back and checked after it's written; one that doesn't check out is deleted again.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use gtk::{gio, glib};

use super::prefs::{self, BackupWhen};
use super::vault;

const PREFIX: &str = "authctrl-backup-";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

thread_local! {
    static PENDING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// After a change: a backup a few seconds later (changes in a row make one backup), if that's the
/// setting; otherwise the change is noted for the backup reminder.
pub fn on_vault_saved() {
    let p = prefs::get();
    if !p.unbacked_changes {
        prefs::update(|p| p.unbacked_changes = true);
    }
    if !p.auto_backup || p.backup_folder.is_empty() {
        return;
    }
    if p.backup_when == BackupWhen::Daily && !daily_due() {
        return;
    }
    let id = glib::timeout_add_local_once(std::time::Duration::from_secs(3), || {
        PENDING.with(|p| p.borrow_mut().take());
        glib::spawn_future_local(run_auto());
    });
    if let Some(old) = PENDING.with(|p| p.replace(Some(id))) {
        old.remove();
    }
}

/// After unlocking: the daily backup, if one is due.
pub fn on_unlocked() {
    let p = prefs::get();
    if !p.auto_backup || p.backup_folder.is_empty() || !daily_due() {
        return;
    }
    glib::spawn_future_local(run_auto());
}

/// Locking: a backup still waiting for its few seconds goes now is too late (the key is gone).
pub fn on_locked() {
    if let Some(id) = PENDING.with(|p| p.borrow_mut().take()) {
        id.remove();
    }
}

fn daily_due() -> bool {
    let last = prefs::get().last_backup_at;
    let now = super::now_ms();
    last <= 0 || now < last || now - last > DAY_MS
}

async fn run_auto() {
    let ok = backup_now().await;
    prefs::update(|p| p.last_backup_failed = !ok);
}

fn stamp() -> String {
    glib::DateTime::now_local().ok().and_then(|d| d.format("%Y%m%d-%H%M%S").ok()).map(|s| s.to_string()).unwrap_or_else(|| "00000000-000000".into())
}

/// Whether [name] is one of AuthCtrl's backups (`authctrl-backup-YYYYMMDD-HHMMSS[ (n)].json`).
pub fn is_backup_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(PREFIX).and_then(|r| r.strip_suffix(".json")) else { return false };
    let b = rest.as_bytes();
    if b.len() < 15 || !b[..8].iter().all(u8::is_ascii_digit) || b[8] != b'-' || !b[9..15].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let tail = &rest[15..];
    tail.is_empty() || (tail.starts_with(" (") && tail.ends_with(')') && tail.len() > 3 && tail[2..tail.len() - 1].bytes().all(|c| c.is_ascii_digit()))
}

/// A name that isn't taken yet in [dir] (a second backup in the same second gets " (1)").
fn free_name(dir: &Path, stamp: &str) -> PathBuf {
    let first = dir.join(format!("{PREFIX}{stamp}.json"));
    if !first.exists() {
        return first;
    }
    (1..1000).map(|n| dir.join(format!("{PREFIX}{stamp} ({n}).json"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Writes one backup now. False when there's no folder, it can't be written, or the vault is locked.
pub async fn backup_now() -> bool {
    if RUNNING.with(|r| r.replace(true)) {
        return false;
    }
    let ok = backup_inner().await;
    RUNNING.with(|r| r.set(false));
    if ok {
        prefs::update(|p| {
            p.last_backup_at = super::now_ms();
            p.last_backup_failed = false;
            p.unbacked_changes = false;
        });
    }
    ok
}

async fn backup_inner() -> bool {
    let p = prefs::get();
    if p.backup_folder.is_empty() {
        return false;
    }
    let Some(text) = vault::export_encrypted() else { return false };
    let dir = PathBuf::from(&p.backup_folder);
    let keep = p.backups_kept.max(1) as usize;
    let t2 = text.clone();
    let d2 = dir.clone();
    let stamp = stamp();
    let written = gio::spawn_blocking(move || -> Option<(PathBuf, String)> {
        if !d2.is_dir() {
            return None;
        }
        let path = free_name(&d2, &stamp);
        super::write_atomic(&path, t2.as_bytes()).ok()?;
        let back = std::fs::read_to_string(&path).unwrap_or_default();
        Some((path, back))
    })
    .await
    .ok()
    .flatten();
    let Some((path, back)) = written else { return false };
    // Read back: it must be exactly what was written and open with the vault's key.
    if back != text || !vault::verify_backup(&back) {
        let _ = std::fs::remove_file(&path);
        return false;
    }
    let _ = gio::spawn_blocking(move || prune(&dir, keep)).await;
    true
}

/// Deletes the oldest backups so only [keep] are left. Only files named like AuthCtrl's backups.
fn prune(dir: &Path, keep: usize) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut found: Vec<(String, PathBuf)> = list.flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        (is_backup_name(&n) && e.path().is_file()).then(|| (n, e.path()))
    }).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in found.into_iter().skip(keep.max(1)) {
        let _ = std::fs::remove_file(p);
    }
}

/// A short name for the folder, for the settings row ("~/Documents/Backups").
pub fn folder_label(path: &str) -> String {
    let home = glib::home_dir();
    let home = home.to_string_lossy();
    match path.strip_prefix(home.as_ref()) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_names() {
        assert!(is_backup_name("authctrl-backup-20261215-093000.json"));
        assert!(is_backup_name("authctrl-backup-20261215-093000 (2).json"));
        assert!(!is_backup_name("authctrl-backup-20261215.json"));
        assert!(!is_backup_name("notes.json"));
        assert!(!is_backup_name("authctrl-backup-20261215-093000 (x).json"));
    }

    #[test]
    fn prune_keeps_newest_and_others() {
        let d = std::env::temp_dir().join(format!("authctrl-prune-{}", authcore::otp::new_uuid()));
        std::fs::create_dir_all(&d).unwrap();
        for n in ["authctrl-backup-20260101-000000.json", "authctrl-backup-20260102-000000.json", "authctrl-backup-20260103-000000.json", "other.json"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        prune(&d, 2);
        let mut left: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(vec!["authctrl-backup-20260102-000000.json", "authctrl-backup-20260103-000000.json", "other.json"], left);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
