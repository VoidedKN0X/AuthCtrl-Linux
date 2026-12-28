// SPDX-License-Identifier: GPL-3.0-only
//! What AuthCtrl keeps on the phone: the settings, the encrypted vault, usage counts, icon packs,
//! the fingerprint key in the keyring, and the automatic backups.

pub mod away;
pub mod backups;
pub mod fprint;
pub mod guard;
pub mod iconstore;
pub mod kept;
pub mod keys;
pub mod prefs;
pub mod usage;
pub mod vault;

use std::io::Write;
use std::path::{Path, PathBuf};

fn app_dir_name() -> &'static str {
    if crate::test_mode() { "authctrl-test" } else { "authctrl" }
}

/// ~/.config/authctrl (authctrl-test for test instances).
pub fn config_dir() -> PathBuf {
    gtk::glib::user_config_dir().join(app_dir_name())
}

/// ~/.local/share/authctrl: the vault, its state, usage counts and icon packs.
pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join(app_dir_name())
}

/// Writes [data] to [path] readable only by you (0600, folder 0700): to a temporary file first,
/// synced, then renamed over the old one in one step, so a crash can't leave half a file.
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
        let _ = std::fs::set_permissions(d, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    }
    write_atomic(path, data)
}

/// Writes [data] to [path] (0600) through a synced temporary file, leaving the folder as it is
/// (a backup folder you picked).
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    let r = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(data).and_then(|_| f.sync_all()));
    match r {
        Ok(()) => std::fs::rename(&tmp, path),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Wall-clock milliseconds since 1970.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Milliseconds since the phone started, counting time asleep (Android's elapsedRealtime):
/// changing the clock doesn't move it.
pub fn boot_ms() -> i64 {
    std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).map(|s| (s * 1000.0) as i64).unwrap_or_else(|| gtk::glib::monotonic_time() / 1000)
}

/// This boot's id: a wait that started before a restart can't be skipped by restarting.
pub fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_string()).unwrap_or_default()
}
