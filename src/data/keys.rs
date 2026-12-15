// SPDX-License-Identifier: GPL-3.0-only
//! The key kept in the keyring (gnome-keyring through org.freedesktop.secrets), the Linux stand-in
//! for the Android Keystore key behind fingerprint unlock: 32 random bytes that seal the vault's
//! master key in the fingerprint slot, used only right after fprintd reports a match. Test
//! instances (AUTHCTRL_TEST=1) use their own items (application = com.vknxworks.AuthCtrl.Test).
//!
//! Every call here blocks (for at most 15 s): call it off the main thread.

use std::collections::HashMap;
use std::sync::Mutex;

use zeroize::Zeroize;

static CACHE: Mutex<Option<HashMap<&'static str, [u8; 32]>>> = Mutex::new(None);

pub const BIOMETRIC: &str = "vault-biometric";

fn attrs(kind: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", crate::app_id()), ("kind", kind)])
}

fn label(kind: &str) -> String {
    format!("AuthCtrl {kind}")
}

async fn keyring() -> Option<oo7::Keyring> {
    let kr = oo7::Keyring::new().await.ok()?;
    let _ = kr.unlock().await;
    Some(kr)
}

/// Runs [fut] on a runtime of its own; a keyring that doesn't answer (a prompt nobody sees, a
/// stuck service) gives up after 15 s, the same as no keyring.
fn block<T: Send + Default + 'static>(fut: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let run = move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return T::default() };
        rt.block_on(async move { tokio::time::timeout(std::time::Duration::from_secs(15), fut).await.unwrap_or_default() })
    };
    std::thread::spawn(run).join().unwrap_or_default()
}

static GETTING: Mutex<()> = Mutex::new(());

/// The key [kind], made (and stored) the first time when [create]. None when the keyring can't
/// be used.
pub fn get(kind: &'static str, create: bool) -> Option<[u8; 32]> {
    // One lookup at a time: two callers at once must not each make (and store) a key.
    let _one = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(kind).copied())) {
        return Some(k);
    }
    if let Some(dir) = test_keys_dir() {
        let path = dir.join(kind);
        let key = std::fs::read(&path).ok().and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).or_else(|| {
            create.then(|| {
                let k = authcore::crypto::random::<32>();
                let _ = crate::data::write_private(&path, &k);
                k
            })
        })?;
        remember(kind, key);
        return Some(key);
    }
    let key = block(async move {
        let kr = keyring().await?;
        if let Ok(items) = kr.search_items(&attrs(kind)).await {
            if let Some(item) = items.first() {
                if let Ok(s) = item.secret().await {
                    let b = authcore::codec::b64::decode(std::str::from_utf8(s.as_bytes()).ok()?).ok()?;
                    if b.len() == 32 {
                        let mut k = [0u8; 32];
                        k.copy_from_slice(&b);
                        return Some(k);
                    }
                }
            }
        }
        if !create {
            return None;
        }
        let k = authcore::crypto::random::<32>();
        let v = authcore::codec::b64::encode(&k);
        kr.create_item(&label(kind), &attrs(kind), v.into_bytes(), true).await.ok()?;
        Some(k)
    })?;
    remember(kind, key);
    Some(key)
}

fn remember(kind: &'static str, key: [u8; 32]) {
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new).insert(kind, key);
    }
}

/// Deletes the key [kind] (fingerprint unlock turned off, or the vault reset).
pub fn delete(kind: &'static str) {
    forget(kind);
    if let Some(dir) = test_keys_dir() {
        let _ = std::fs::remove_file(dir.join(kind));
        return;
    }
    block(async move {
        if let Some(kr) = keyring().await {
            let _ = kr.delete(&attrs(kind)).await;
        }
    });
}

/// Locking: the key leaves memory too (it comes back from the keyring when needed).
pub fn forget(kind: &'static str) {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(m) = c.as_mut() {
            if let Some(mut v) = m.remove(kind) {
                v.zeroize();
            }
        }
    }
}

/// Test instances on a machine without a usable keyring (headless checks): AUTHCTRL_TEST_KEYS_DIR
/// keeps the keys as files there instead. Never in normal use (test builds only).
fn test_keys_dir() -> Option<std::path::PathBuf> {
    if !crate::test_mode() {
        return None;
    }
    crate::hook!("AUTHCTRL_TEST_KEYS_DIR").ok().map(std::path::PathBuf::from)
}
