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

/// The keyring, unlocked. Err: it didn't answer or stayed locked, so nothing is known about what it
/// holds.
async fn keyring() -> Result<oo7::Keyring, ()> {
    let kr = oo7::Keyring::new().await.map_err(|_| ())?;
    kr.unlock().await.map_err(|_| ())?;
    if kr.is_locked().await.map_err(|_| ())? { Err(()) } else { Ok(kr) }
}

/// The item [kind] as it is stored. Ok(None): the keyring answered and has none.
async fn read(kr: &oo7::Keyring, kind: &str) -> Result<Option<Vec<u8>>, ()> {
    let items = kr.search_items(&attrs(kind)).await.map_err(|_| ())?;
    match items.first() {
        Some(i) => Ok(Some(i.secret().await.map_err(|_| ())?.to_vec())),
        None => Ok(None),
    }
}

/// Runs [fut] on a runtime of its own; a keyring that doesn't answer (a prompt nobody sees, a
/// stuck service) gives up after 15 s with Err.
fn block<T: Send + 'static>(fut: impl std::future::Future<Output = Result<T, ()>> + Send + 'static) -> Result<T, ()> {
    let run = move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
        rt.block_on(async move { tokio::time::timeout(std::time::Duration::from_secs(15), fut).await.map_err(|_| ())? })
    };
    std::thread::spawn(run).join().map_err(|_| ())?
}

fn as_key(b: &[u8]) -> Option<[u8; 32]> {
    authcore::codec::b64::decode(std::str::from_utf8(b).ok()?).ok()?.as_slice().try_into().ok()
}

static GETTING: Mutex<()> = Mutex::new(());

/// The key [kind], made (and stored) the first time when [create]. Ok(None): the keyring answered and
/// has none (or one that isn't a key). Err: it didn't answer; never taken for "none yet".
pub fn get(kind: &'static str, create: bool) -> Result<Option<[u8; 32]>, ()> {
    // One lookup at a time: two callers at once must not each make (and store) a key.
    let _one = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(kind).copied())) {
        return Ok(Some(k));
    }
    if let Some(dir) = test_keys_dir() {
        let path = dir.join(kind);
        let key = std::fs::read(&path).ok().and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).or_else(|| {
            create.then(|| {
                let k = authcore::crypto::random::<32>();
                let _ = crate::data::write_private(&path, &k);
                k
            })
        });
        if let Some(k) = key {
            remember(kind, k);
        }
        return Ok(key);
    }
    let key = block(async move {
        let kr = keyring().await?;
        if let Some(b) = read(&kr, kind).await? {
            return Ok(as_key(&b));
        }
        if !create {
            return Ok(None);
        }
        let k = authcore::crypto::random::<32>();
        let v = authcore::codec::b64::encode(&k);
        kr.create_item(&label(kind), &attrs(kind), v.into_bytes(), true).await.map_err(|_| ())?;
        // Only used once it's safely in the keyring.
        match read(&kr, kind).await?.as_deref().and_then(as_key) {
            Some(back) if back == k => Ok(Some(k)),
            _ => Err(()),
        }
    })?;
    if let Some(k) = key {
        remember(kind, k);
    }
    Ok(key)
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
    let _ = block(async move { keyring().await?.delete(&attrs(kind)).await.map_err(|_| ()) });
}

/// Locking: the key leaves memory too (it comes back from the keyring when needed).
pub fn forget(kind: &'static str) {
    if let Ok(mut c) = CACHE.lock()
        && let Some(m) = c.as_mut()
            && let Some(mut v) = m.remove(kind) {
                v.zeroize();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_answer_is_not_no_key() {
        assert_eq!(block(async { Err::<Option<[u8; 32]>, ()>(()) }), Err(()));
        assert_eq!(block(async { Ok(None::<[u8; 32]>) }), Ok(None));
        assert_eq!(as_key(authcore::codec::b64::encode(&[4; 32]).as_bytes()), Some([4; 32]));
        assert_eq!(as_key(b"odd"), None);
    }
}
