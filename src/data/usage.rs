// SPDX-License-Identifier: GPL-3.0-only
//! How often each account's code was copied, and when last, for the "Most used" and "Recently
//! used" orders (UsageStore.kt). Kept in AuthCtrl's own folder like Aegis keeps them (not in the
//! vault, so not in backups): account IDs and numbers only, no names, no secrets.

use std::cell::RefCell;
use std::collections::HashMap;

use authcore::json::{self, J, JObj};

#[derive(Default, Clone)]
pub struct Usage {
    pub counts: HashMap<String, i64>,
    pub last_used: HashMap<String, i64>,
}

thread_local! {
    static CURRENT: RefCell<Option<Usage>> = const { RefCell::new(None) };
}

fn path() -> std::path::PathBuf {
    super::data_dir().join("usage.json")
}

fn read_map(o: Option<&JObj>) -> HashMap<String, i64> {
    o.map(|o| o.fields.iter().filter_map(|(k, v)| v.as_i64().map(|n| (k.clone(), n))).collect()).unwrap_or_default()
}

pub fn get() -> Usage {
    if let Some(u) = CURRENT.with(|c| c.borrow().clone()) {
        return u;
    }
    let u = std::fs::read_to_string(path()).ok().and_then(|t| json::parse_object(&t).ok()).map(|o| Usage { counts: read_map(o.opt_obj("counts")), last_used: read_map(o.opt_obj("last_used")) }).unwrap_or_default();
    CURRENT.with(|c| c.replace(Some(u.clone())));
    u
}

fn save(u: Usage) {
    let map = |m: &HashMap<String, i64>| {
        let mut keys: Vec<&String> = m.keys().collect();
        keys.sort();
        J::Obj(JObj { fields: keys.into_iter().map(|k| (k.clone(), J::from(m[k]))).collect() })
    };
    let o = JObj::new().with("counts", map(&u.counts)).with("last_used", map(&u.last_used));
    let _ = super::write_private(&path(), json::write(&J::Obj(o), 0).as_bytes());
    CURRENT.with(|c| c.replace(Some(u)));
    crate::ui::window::changed(crate::ui::window::Changed::Usage);
}

/// One more copy of [uuid], now.
pub fn used(uuid: &str) {
    let mut u = get();
    *u.counts.entry(uuid.to_string()).or_insert(0) += 1;
    u.last_used.insert(uuid.to_string(), super::now_ms());
    save(u);
}

pub fn reset(uuid: &str) {
    let mut u = get();
    u.counts.remove(uuid);
    u.last_used.remove(uuid);
    save(u);
}

/// Drops what's kept for accounts that no longer exist.
pub fn keep_only(uuids: &[&str]) {
    let mut u = get();
    let before = u.counts.len() + u.last_used.len();
    u.counts.retain(|k, _| uuids.contains(&k.as_str()));
    u.last_used.retain(|k, _| uuids.contains(&k.as_str()));
    if u.counts.len() + u.last_used.len() != before {
        save(u);
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(path());
    CURRENT.with(|c| c.replace(Some(Usage::default())));
}
