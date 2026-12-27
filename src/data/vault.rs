// SPDX-License-Identifier: GPL-3.0-only
//! The vault (VaultStore.kt): every entry, encrypted in ~/.local/share/authctrl/vault.json in the
//! Aegis vault format.
//!
//! - A random 256-bit master key encrypts the contents (AES-256-GCM). It is only in memory while
//!   the app is unlocked and is wiped when it locks, together with the decrypted entries.
//! - The master key is stored wrapped in slots: one from your password (scrypt N=2^15, r=8, p=1,
//!   then AES-256-GCM, exactly as Aegis), and optionally one sealed by a key in the keyring that
//!   is only used right after fprintd reports a fingerprint match.
//! - The password can't be recovered: without it (or the fingerprint) nobody can open the vault.
//! - Wrong passwords: after 5 tries a wait of 30 seconds, doubling up to 15 minutes; it survives
//!   restarts of the app and of the phone, and changing the clock.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gio;
use zeroize::Zeroizing;

use super::kept;
use authcore::aegis::{self, Slot, VaultFile};
use authcore::json::{self, J, JObj};
use authcore::otp::{VaultContent, new_uuid};

pub const PASSWORD_MIN: usize = 8;
const MAX_TRIES: i64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockResult {
    Ok,
    Wrong,
    LockedOut,
    Damaged,
    /// Not wanted any more: the window went, or the vault is open already.
    Left,
    /// The finger is right, but the phone's keyring didn't answer, so its key can't be used now.
    NoKeyring,
    /// The finger is right, but the keyring no longer has the key behind it.
    KeyGone,
}

/// What a password asked for inside the app was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    Right,
    Wrong,
    /// AuthCtrl was locked meanwhile: what it was asked for isn't done any more.
    Locked,
}

#[derive(Default)]
struct State {
    master: Option<Zeroizing<Vec<u8>>>,
    slots: Vec<Slot>,
    content: Rc<VaultContent>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn file_path() -> std::path::PathBuf {
    super::data_dir().join("vault.json")
}

/// A vault has been made (the first-run set-up is done). One that can't be seen is there too: nothing new is made
/// in its place.
pub fn exists() -> bool {
    !kept::gone(&file_path())
}

/// The master key is in memory: the vault is open.
pub fn is_open() -> bool {
    STATE.with(|s| s.borrow().master.is_some())
}

/// The decrypted entries and groups; empty while locked.
pub fn content() -> Rc<VaultContent> {
    STATE.with(|s| s.borrow().content.clone())
}

fn read_file() -> Option<VaultFile> {
    let text = std::fs::read_to_string(file_path()).ok()?;
    aegis::parse_file(&text).ok()
}

fn write_file(content: &VaultContent, master: &[u8], slots: &[Slot]) -> std::io::Result<()> {
    let text = aegis::encrypt(content, master, slots.to_vec()).write();
    super::write_private(&file_path(), text.as_bytes())
}

// ---------------------------------------------------------------- state kept next to the vault

/// The vault's own state (vault_meta on Android): fingerprint unlock, the password reminder and
/// the wrong-password wait.
#[derive(Clone, Default)]
pub struct Meta {
    pub bio: bool,
    /// The fingers enrolled when fingerprint unlock was turned on.
    pub bio_fingers: String,
    pub password_used_at: i64,
    pub failed: i64,
    pub lockout_remaining: i64,
    pub lockout_base: i64,
    pub lockout_boot: String,
}

fn meta_path() -> std::path::PathBuf {
    super::data_dir().join("vault-state.json")
}

thread_local! {
    /// As last saved, or as it should have been saved: on a full phone wrong passwords still count.
    static META: RefCell<Option<Meta>> = const { RefCell::new(None) };
    /// The last change of it is only in memory.
    static UNSAVED: Cell<bool> = const { Cell::new(false) };
}

pub fn meta() -> Meta {
    if let Some(m) = META.with(|m| m.borrow().clone()) {
        return m;
    }
    let m = match kept::read(&meta_path()) {
        kept::Read::Good(o) => read_meta(&o),
        r => lost_meta(matches!(r, kept::Read::Missing) && !exists()),
    };
    META.with(|c| c.replace(Some(m.clone())));
    m
}

/// Every vault has had this file since it was made. Without it nobody knows how many wrong passwords there were:
/// the next one means a wait at once.
fn lost_meta(no_vault: bool) -> Meta {
    Meta { failed: if no_vault { 0 } else { MAX_TRIES - 1 }, ..Default::default() }
}

fn read_meta(o: &JObj) -> Meta {
    Meta {
        bio: o.opt_bool("biometric").unwrap_or(false),
        bio_fingers: o.opt_str("biometric_fingers").unwrap_or_default(),
        password_used_at: o.opt_long("password_used_at").unwrap_or(0),
        failed: o.opt_long("password_failed").unwrap_or(0),
        lockout_remaining: o.opt_long("lockout_remaining").unwrap_or(0),
        lockout_base: o.opt_long("lockout_base_elapsed").unwrap_or(0),
        lockout_boot: o.opt_str("lockout_boot").unwrap_or_default(),
    }
}

fn save_meta(m: &Meta) {
    META.with(|c| c.replace(Some(m.clone())));
    let o = JObj::new()
        .with("biometric", m.bio)
        .with("biometric_fingers", m.bio_fingers.as_str())
        .with("password_used_at", m.password_used_at)
        .with("password_failed", m.failed)
        .with("lockout_remaining", m.lockout_remaining)
        .with("lockout_base_elapsed", m.lockout_base)
        .with("lockout_boot", m.lockout_boot.as_str());
    let saved = kept::save(&meta_path(), json::write(&J::Obj(o), 2).as_bytes());
    UNSAVED.with(|u| u.set(!saved));
}

fn update_meta(f: impl FnOnce(&mut Meta)) -> Meta {
    let mut m = meta();
    f(&mut m);
    save_meta(&m);
    m
}

pub fn biometric_enabled() -> bool {
    meta().bio
}

fn mark_password_used() {
    update_meta(|m| m.password_used_at = super::now_ms());
}

/// Whether the reminder of [days] days is due, so the lock screen asks for the password.
pub fn password_due(days: i64) -> bool {
    if days <= 0 {
        return false;
    }
    let at = meta().password_used_at;
    let now = super::now_ms();
    at <= 0 || now < at || now - at > days * 24 * 60 * 60 * 1000
}

/// Milliseconds of wrong-password wait left (0 when none). Measured on the clock that counts from
/// the phone's start, so changing the date or time can't end it; continues after a restart.
pub fn lockout_remaining() -> i64 {
    let m = meta();
    if m.lockout_remaining <= 0 {
        return 0;
    }
    let now = super::boot_ms();
    let boot = super::boot_id();
    let rebooted = m.lockout_boot != boot || now < m.lockout_base;
    let left = if rebooted { m.lockout_remaining } else { (m.lockout_remaining - (now - m.lockout_base)).max(0) };
    update_meta(|m| {
        if left <= 0 {
            m.lockout_remaining = 0;
            m.lockout_base = 0;
            m.lockout_boot.clear();
        } else {
            m.lockout_remaining = left;
            m.lockout_base = now;
            m.lockout_boot = boot;
        }
    });
    left
}

fn start_lockout(ms: i64) {
    update_meta(|m| {
        m.lockout_remaining = ms;
        m.lockout_base = super::boot_ms();
        m.lockout_boot = super::boot_id();
    });
}

// ---------------------------------------------------------------- set-up and password

/// Makes a new, empty vault protected by [password] (slow: scrypt runs on a worker thread). Never over another one.
pub async fn create(password: Zeroizing<String>) -> Result<(), ()> {
    if exists() {
        return Err(());
    }
    close();
    gio::spawn_blocking(|| super::keys::delete(super::keys::BIOMETRIC)).await.map_err(|_| ())?;
    let made = gio::spawn_blocking(move || -> Option<(Zeroizing<Vec<u8>>, Slot)> {
        let key = aegis::new_master_key();
        let slot = aegis::password_slot(&key, &password, aegis::SCRYPT_N, aegis::SCRYPT_R, aegis::SCRYPT_P).ok()?;
        write_file(&VaultContent::default(), &key, std::slice::from_ref(&slot)).ok()?;
        Some((key, slot))
    })
    .await
    .map_err(|_| ())?;
    let (key, slot) = made.ok_or(())?;
    save_meta(&Meta::default());
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.master = Some(key);
        s.slots = vec![slot];
        s.content = Rc::new(VaultContent::default());
    });
    mark_password_used();
    crate::ui::window::changed(crate::ui::window::Changed::Vault);
    Ok(())
}

/// Opens the vault with [password]. Every try is counted before it's checked, so closing the app
/// mid-check doesn't give a free try. The right one opens nothing once `still` says no.
pub async fn unlock_with_password(password: Zeroizing<String>, still: impl Fn() -> bool) -> UnlockResult {
    if lockout_remaining() > 0 {
        return UnlockResult::LockedOut;
    }
    let fails = update_meta(|m| m.failed += 1).failed;
    let Some(file) = read_file() else { return UnlockResult::Damaged };
    let f2 = file.clone();
    let r = gio::spawn_blocking(move || {
        let key = aegis::unlock_with_password(&f2, &password)?;
        let content = aegis::decrypt(&f2, &key).ok();
        Some((key, content))
    })
    .await
    .ok()
    .flatten();
    let Some((key, content)) = r else {
        wrong_password(fails);
        return UnlockResult::Wrong;
    };
    let Some(content) = content else { return UnlockResult::Damaged };
    if still() && !is_open() {
        open(&file, key, content);
    }
    update_meta(|m| {
        m.failed = 0;
        m.password_used_at = super::now_ms();
    });
    if is_open() { UnlockResult::Ok } else { UnlockResult::Left }
}

/// After a wrong password (the [fails]th in a row): from the fifth on, a wait of 30 seconds,
/// doubling every five tries up to 15 minutes. A try that couldn't be written down (a full phone) means a wait at
/// once: closing the app would forget it.
fn wrong_password(fails: i64) {
    if fails >= MAX_TRIES || UNSAVED.with(|u| u.get()) {
        let shift = ((fails - MAX_TRIES).max(0) / MAX_TRIES).min(5);
        start_lockout((30_000i64 << shift).min(900_000));
    }
}

/// Checks [password] without changing anything (for showing secrets and plain exports). Counted
/// and limited like unlocking: otherwise anyone holding the unlocked phone could guess the
/// password here without ever waiting. `still`: not locked since it was asked.
pub async fn check_password(password: Zeroizing<String>, still: impl Fn() -> bool) -> Checked {
    if lockout_remaining() > 0 {
        return Checked::Wrong;
    }
    let fails = update_meta(|m| m.failed += 1).failed;
    let Some(file) = read_file() else { return Checked::Wrong };
    let key = gio::spawn_blocking(move || aegis::unlock_with_password(&file, &password)).await.ok().flatten();
    let here = still() && is_open();
    // (Behind the lock there is no key to compare it with: it opened the vault's file, so it's no wrong try.)
    let right = key.is_some_and(|key| !here || STATE.with(|s| s.borrow().master.as_ref().is_some_and(|m| m.as_slice() == key.as_slice())));
    if right {
        update_meta(|m| {
            m.failed = 0;
            m.password_used_at = super::now_ms();
        });
    } else {
        wrong_password(fails);
    }
    match (right, here) {
        (_, false) => Checked::Locked,
        (true, _) => Checked::Right,
        _ => Checked::Wrong,
    }
}

/// Replaces the password. The master key stays, so nothing else changes. Not once `still` says no.
pub async fn change_password(new_password: Zeroizing<String>, still: impl Fn() -> bool) -> bool {
    let Some(key) = STATE.with(|s| s.borrow().master.clone()) else { return false };
    let slot = gio::spawn_blocking(move || aegis::password_slot(&key, &new_password, aegis::SCRYPT_N, aegis::SCRYPT_R, aegis::SCRYPT_P).ok()).await.ok().flatten();
    let Some(slot) = slot.filter(|_| still()) else { return false };
    let mut slots = vec![slot];
    slots.extend(STATE.with(|s| s.borrow().slots.iter().filter(|x| x.slot_type != aegis::SLOT_PASSWORD).cloned().collect::<Vec<_>>()));
    if save_with_slots(&slots).is_err() {
        return false;
    }
    mark_password_used();
    true
}

fn open(file: &VaultFile, key: Zeroizing<Vec<u8>>, opened: VaultContent) {
    let slots = file.slots.clone().unwrap_or_default();
    let has_bio = slots.iter().any(|s| s.slot_type == aegis::SLOT_BIOMETRIC);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.master = Some(key);
        s.slots = slots;
        s.content = Rc::new(opened);
    });
    // A fingerprint slot that's gone can never open the vault again.
    if meta().bio && !has_bio {
        update_meta(|m| {
            m.bio = false;
            m.bio_fingers.clear();
        });
    }
    let ids: Vec<String> = content().entries.iter().map(|e| e.uuid.clone()).collect();
    super::usage::keep_only(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    crate::ui::window::changed(crate::ui::window::Changed::Vault);
}

fn save_with_slots(slots: &[Slot]) -> std::io::Result<()> {
    let (master, content) = STATE.with(|s| {
        let s = s.borrow();
        (s.master.clone(), s.content.clone())
    });
    let master = master.ok_or_else(|| std::io::Error::other("locked"))?;
    write_file(&content, &master, slots)?;
    STATE.with(|s| s.borrow_mut().slots = slots.to_vec());
    Ok(())
}

// ---------------------------------------------------------------- fingerprint

/// Turns fingerprint unlock on (after a match): a new keyring key seals the master key in a
/// fingerprint slot. Not once `still` says no (locked meanwhile).
pub async fn enable_biometric(fingers: String, still: impl Fn() -> bool) -> bool {
    let Some(master) = STATE.with(|s| s.borrow().master.clone()) else { return false };
    let slot = gio::spawn_blocking(move || -> Option<Slot> {
        super::keys::delete(super::keys::BIOMETRIC);
        let k = Zeroizing::new(super::keys::get(super::keys::BIOMETRIC, true).ok()??);
        let (wrapped, params) = aegis::seal(k.as_slice(), &master);
        Some(Slot { slot_type: aegis::SLOT_BIOMETRIC, uuid: new_uuid(), key: wrapped, key_params: params, scrypt: None, repaired: true, is_backup: false })
    })
    .await
    .ok()
    .flatten();
    let Some(slot) = slot.filter(|_| still()) else { return false };
    let mut slots: Vec<Slot> = STATE.with(|s| s.borrow().slots.iter().filter(|x| x.slot_type != aegis::SLOT_BIOMETRIC).cloned().collect());
    slots.push(slot);
    if save_with_slots(&slots).is_err() {
        return false;
    }
    update_meta(|m| {
        m.bio = true;
        m.bio_fingers = fingers;
    });
    crate::ui::window::changed(crate::ui::window::Changed::Prefs);
    true
}

pub async fn disable_biometric() {
    let _ = gio::spawn_blocking(|| super::keys::delete(super::keys::BIOMETRIC)).await;
    if is_open() {
        let slots: Vec<Slot> = STATE.with(|s| s.borrow().slots.iter().filter(|x| x.slot_type != aegis::SLOT_BIOMETRIC).cloned().collect());
        let _ = save_with_slots(&slots);
    }
    update_meta(|m| {
        m.bio = false;
        m.bio_fingers.clear();
    });
    crate::ui::window::changed(crate::ui::window::Changed::Prefs);
}

/// The fingers fingerprint unlock was turned on with: with others on the phone it is turned off (as Android does when
/// a fingerprint is added).
pub fn biometric_fingers() -> String {
    meta().bio_fingers
}

fn open_bio_slot(file: &VaultFile, key: &[u8; 32]) -> Option<Zeroizing<Vec<u8>>> {
    let slot = file.slots.as_ref()?.iter().find(|s| s.slot_type == aegis::SLOT_BIOMETRIC)?;
    let master = Zeroizing::new(aegis::open(key, &slot.key, &slot.key_params)?);
    (master.len() == 32).then_some(master)
}

/// Opens the vault right after a fingerprint match (fprint.rs), with the key in the keyring. Nothing opens once
/// `still` says no.
pub async fn unlock_with_biometric(still: impl Fn() -> bool) -> UnlockResult {
    let Some(file) = read_file() else { return UnlockResult::Damaged };
    let f2 = file.clone();
    let r = gio::spawn_blocking(move || {
        let k = Zeroizing::new(super::keys::get(super::keys::BIOMETRIC, false).map_err(|_| UnlockResult::NoKeyring)?.ok_or(UnlockResult::KeyGone)?);
        let master = open_bio_slot(&f2, &k).ok_or(UnlockResult::KeyGone)?;
        let content = aegis::decrypt(&f2, &master).ok();
        Ok((master, content))
    })
    .await
    .unwrap_or(Err(UnlockResult::NoKeyring));
    if !still() || is_open() {
        return UnlockResult::Left;
    }
    let (master, content) = match r {
        Ok(r) => r,
        Err(e) => return e,
    };
    let Some(content) = content else { return UnlockResult::Damaged };
    open(&file, master, content);
    update_meta(|m| m.failed = 0);
    UnlockResult::Ok
}

/// Right after a fingerprint match, before secrets are shown: the fingerprint slot must open the same master key.
pub async fn check_biometric() -> bool {
    let Some(file) = read_file() else { return false };
    let master = gio::spawn_blocking(move || {
        let k = Zeroizing::new(super::keys::get(super::keys::BIOMETRIC, false).ok()??);
        open_bio_slot(&file, &k)
    })
    .await
    .ok()
    .flatten();
    master.is_some_and(|m| STATE.with(|s| s.borrow().master.as_ref().is_some_and(|x| x.as_slice() == m.as_slice())))
}

// ---------------------------------------------------------------- contents

/// Changes the entries and saves them encrypted; an error when locked or the file can't be written.
pub fn update(transform: impl FnOnce(&VaultContent) -> VaultContent) -> Result<(), String> {
    let (master, slots, cur) = STATE.with(|s| {
        let s = s.borrow();
        (s.master.clone(), s.slots.clone(), s.content.clone())
    });
    let master = master.ok_or_else(|| "locked".to_string())?;
    let next = transform(&cur);
    write_file(&next, &master, &slots).map_err(|e| crate::plain::cause(&e.to_string()))?;
    STATE.with(|s| s.borrow_mut().content = Rc::new(next));
    crate::ui::window::changed(crate::ui::window::Changed::Vault);
    super::backups::on_vault_saved();
    Ok(())
}

/// The vault as an encrypted Aegis file (password slots only), for backups and exports.
pub fn export_encrypted() -> Option<String> {
    STATE.with(|s| {
        let s = s.borrow();
        let master = s.master.as_ref()?;
        let slots: Vec<Slot> = s.slots.iter().filter(|x| x.slot_type == aegis::SLOT_PASSWORD).cloned().collect();
        if slots.is_empty() {
            return None;
        }
        Some(aegis::encrypt(&s.content, master, slots).write())
    })
}

/// Whether [text] (a backup just written, read back) is an encrypted Aegis file with a password
/// slot whose contents open with the current master key.
pub fn verify_backup(text: &str) -> bool {
    let Some(master) = STATE.with(|s| s.borrow().master.clone()) else { return false };
    let Ok(f) = aegis::parse_file(text) else { return false };
    if !f.encrypted() || !f.slots.as_ref().is_some_and(|s| s.iter().any(|x| x.slot_type == aegis::SLOT_PASSWORD)) {
        return false;
    }
    aegis::decrypt(&f, &master).is_ok()
}

/// The vault as a plain (unencrypted) Aegis file.
pub fn export_plain() -> Option<String> {
    is_open().then(|| aegis::plain(&content()).write())
}

/// One otpauth:// link per line.
pub fn export_uris() -> Option<String> {
    is_open().then(|| authcore::importers::uri_list_export(&content()))
}

/// Wipes the master key and the decrypted entries from memory: the app is locked.
pub fn close() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.master = None;
        s.content = Rc::new(VaultContent::default());
    });
    super::keys::forget(super::keys::BIOMETRIC);
    crate::ui::window::changed(crate::ui::window::Changed::Vault);
}

/// "Forgot password": deletes the vault, its key and everything about it. There is no way back. False: something is
/// still there. As long as the vault is, everything else stays too, and the password still opens it.
pub async fn wipe() -> bool {
    close();
    if !(kept::remove(&file_path().with_extension("tmp")) && kept::remove(&file_path())) {
        return false;
    }
    STATE.with(|s| s.borrow_mut().slots.clear());
    let _ = gio::spawn_blocking(|| super::keys::delete(super::keys::BIOMETRIC)).await;
    META.with(|m| m.replace(None));
    kept::forget(&super::data_dir(), "vault-state.json")
}
