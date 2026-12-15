// SPDX-License-Identifier: GPL-3.0-only
//! Filtering, sorting and moving entries in the code list (Arrange.kt).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::otp::{Entry, Group, VaultContent, new_uuid};

/// Orders of the code list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOrder {
    Custom,
    IssuerAz,
    IssuerZa,
    AccountAz,
    AccountZa,
    Usage,
    LastUsed,
}

/// The group filter for entries that are in no group.
pub const NO_GROUP: &str = "\u{0}no-group";

/// Java's String.CASE_INSENSITIVE_ORDER, character by character.
pub fn cmp_ci(a: &str, b: &str) -> Ordering {
    let mut x = a.chars();
    let mut y = b.chars();
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c1), Some(c2)) => {
                if c1 == c2 {
                    continue;
                }
                let (u1, u2) = (upper(c1), upper(c2));
                if u1 == u2 {
                    continue;
                }
                let (l1, l2) = (lower(u1), lower(u2));
                if l1 != l2 {
                    return l1.cmp(&l2);
                }
            }
        }
    }
}

fn upper(c: char) -> char {
    let mut u = c.to_uppercase();
    if u.len() == 1 { u.next().unwrap_or(c) } else { c }
}

fn lower(c: char) -> char {
    let mut l = c.to_lowercase();
    if l.len() == 1 { l.next().unwrap_or(c) } else { c }
}

/// [haystack] contains [needle], ignoring case.
pub fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// The entries to show: in [group] (None: all; [NO_GROUP]: those in no group), matching [query]
/// in the service, account, note or the names of its groups, in [order], favourites on top
/// (keeping their order among themselves). [usage] and [last_used] are for the usage orders.
pub fn visible(entries: &[Entry], query: &str, group: Option<&str>, order: ListOrder, usage: &HashMap<String, i64>, last_used: &HashMap<String, i64>, groups: &[Group]) -> Vec<Entry> {
    let q = query.trim().to_lowercase();
    let names: HashMap<&str, String> = groups.iter().map(|g| (g.uuid.as_str(), g.name.to_lowercase())).collect();
    let mut filtered: Vec<&Entry> = entries
        .iter()
        .filter(|e| {
            let in_group = match group {
                None => true,
                Some(NO_GROUP) => e.groups.iter().all(|g| !names.contains_key(g.as_str())),
                Some(g) => e.groups.iter().any(|x| x == g),
            };
            in_group
                && (q.is_empty()
                    || e.issuer.to_lowercase().contains(&q)
                    || e.name.to_lowercase().contains(&q)
                    || e.note.to_lowercase().contains(&q)
                    || e.groups.iter().any(|g| names.get(g.as_str()).is_some_and(|n| n.contains(&q))))
        })
        .collect();
    let by_issuer = |a: &&Entry, b: &&Entry| cmp_ci(&a.issuer, &b.issuer).then_with(|| cmp_ci(&a.name, &b.name));
    let by_account = |a: &&Entry, b: &&Entry| cmp_ci(&a.name, &b.name).then_with(|| cmp_ci(&a.issuer, &b.issuer));
    // sort_by is stable: ties keep the custom order.
    match order {
        ListOrder::Custom => {}
        ListOrder::IssuerAz => filtered.sort_by(by_issuer),
        ListOrder::IssuerZa => filtered.sort_by(|a, b| by_issuer(b, a)),
        ListOrder::AccountAz => filtered.sort_by(by_account),
        ListOrder::AccountZa => filtered.sort_by(|a, b| by_account(b, a)),
        ListOrder::Usage => filtered.sort_by(|a, b| usage.get(&b.uuid).copied().unwrap_or(0).cmp(&usage.get(&a.uuid).copied().unwrap_or(0))),
        ListOrder::LastUsed => filtered.sort_by(|a, b| last_used.get(&b.uuid).copied().unwrap_or(0).cmp(&last_used.get(&a.uuid).copied().unwrap_or(0))),
    }
    filtered.iter().filter(|e| e.favorite).chain(filtered.iter().filter(|e| !e.favorite)).map(|e| (*e).clone()).collect()
}

/// Moves [uuid] to where [target] is in the full list (custom order).
pub fn move_to(entries: &[Entry], uuid: &str, target: &str) -> Vec<Entry> {
    let from = entries.iter().position(|e| e.uuid == uuid);
    let to = entries.iter().position(|e| e.uuid == target);
    let (Some(from), Some(to)) = (from, to) else { return entries.to_vec() };
    if from == to {
        return entries.to_vec();
    }
    let mut list = entries.to_vec();
    let item = list.remove(from);
    list.insert(to, item);
    list
}

/// Moves the entry at [from] to [to] in [visible] (the custom order, unfiltered), as a drag does.
pub fn move_index(entries: &[Entry], visible: &[Entry], from: usize, to: usize) -> Vec<Entry> {
    if from >= visible.len() || to >= visible.len() || from == to {
        return entries.to_vec();
    }
    move_to(entries, &visible[from].uuid, &visible[to].uuid)
}

/// True when an entry with the same type and secret is already in [entries] (for imports).
pub fn is_duplicate(entries: &[Entry], candidate: &Entry) -> bool {
    entries.iter().any(|e| e.info.otp_type == candidate.info.otp_type && e.info.secret == candidate.info.secret)
}

/// Adds imported [entries] and [groups] to [content]. Groups with a name that already exists are
/// merged into it; an entry whose UUID is taken gets a new one.
pub fn merge(content: &VaultContent, entries: &[Entry], groups: &[Group]) -> VaultContent {
    let mut all_groups = content.groups.clone();
    let mut map: HashMap<String, String> = HashMap::new();
    for g in groups {
        let lname = g.name.to_lowercase();
        if let Some(same) = all_groups.iter().find(|x| x.name.to_lowercase() == lname) {
            map.insert(g.uuid.clone(), same.uuid.clone());
        } else {
            let uuid = if all_groups.iter().any(|x| x.uuid == g.uuid) { new_uuid() } else { g.uuid.clone() };
            all_groups.push(Group { uuid: uuid.clone(), name: g.name.clone() });
            map.insert(g.uuid.clone(), uuid);
        }
    }
    let mut taken: HashSet<String> = content.entries.iter().map(|e| e.uuid.clone()).collect();
    let mut out = content.entries.clone();
    for e in entries {
        let uuid = if taken.contains(&e.uuid) { new_uuid() } else { e.uuid.clone() };
        taken.insert(uuid.clone());
        let mut gs: Vec<String> = Vec::new();
        for g in &e.groups {
            if let Some(m) = map.get(g) {
                if !gs.contains(m) {
                    gs.push(m.clone());
                }
            }
        }
        out.push(Entry { uuid, groups: gs, ..e.clone() });
    }
    VaultContent { entries: out, groups: all_groups }
}

/// Splits a numeric code in two halves for reading ("123 456", "1234 5678"); other codes stay.
pub fn grouped(code: &str) -> String {
    if code.len() < 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return code.to_string();
    }
    let half = code.len() / 2;
    format!("{} {}", &code[..half], &code[half..])
}

#[cfg(test)]
mod tests {
    //! ArrangeTest.kt
    use super::*;
    use crate::codec::base32;
    use crate::otp::{OtpInfo, OtpType};

    fn e(issuer: &str, name: &str, fav: bool, groups: &[&str], note: &str, secret: &str) -> Entry {
        let mut x = Entry::new(name, issuer, OtpInfo::new(OtpType::Totp, base32::decode(secret).unwrap()));
        x.favorite = fav;
        x.groups = groups.iter().map(|s| s.to_string()).collect();
        x.note = note.into();
        x
    }

    fn list() -> Vec<Entry> {
        let s = "JBSWY3DPEHPK3PXP";
        vec![e("github", "me", false, &[], "", s), e("Amazon", "zed", false, &["g1"], "", s), e("bank", "anna", true, &[], "savings", s), e("Amazon", "abe", false, &[], "", s)]
    }

    fn v(list: &[Entry], q: &str, g: Option<&str>, o: ListOrder) -> Vec<Entry> {
        visible(list, q, g, o, &HashMap::new(), &HashMap::new(), &[])
    }

    #[test]
    fn custom_keeps_order_with_favourites_first() {
        assert_eq!(vec!["bank", "github", "Amazon", "Amazon"], v(&list(), "", None, ListOrder::Custom).iter().map(|e| e.issuer.as_str()).collect::<Vec<_>>());
    }

    #[test]
    fn sorts_ignoring_case() {
        let names = |o| v(&list(), "", None, o).iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(vec!["anna", "abe", "zed", "me"], names(ListOrder::IssuerAz));
        assert_eq!(vec!["anna", "me", "zed", "abe"], names(ListOrder::IssuerZa));
        assert_eq!(vec!["anna", "abe", "me", "zed"], names(ListOrder::AccountAz));
        assert_eq!(vec!["anna", "zed", "me", "abe"], names(ListOrder::AccountZa));
    }

    #[test]
    fn filters() {
        let names = |q, g| v(&list(), q, g, ListOrder::Custom).iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(vec!["zed"], names("", Some("g1")));
        assert_eq!(vec!["zed", "abe"], names("amaz", None));
        assert_eq!(vec!["anna"], names("SAVINGS", None));
    }

    #[test]
    fn moves() {
        let l = list();
        let ids: Vec<String> = l.iter().map(|e| e.uuid.clone()).collect();
        let m = |a: &str, b: &str| move_to(&l, a, b).iter().map(|e| e.uuid.clone()).collect::<Vec<_>>();
        assert_eq!(vec![ids[1].clone(), ids[0].clone(), ids[2].clone(), ids[3].clone()], m(&ids[1], &ids[0]));
        assert_eq!(vec![ids[1].clone(), ids[2].clone(), ids[3].clone(), ids[0].clone()], m(&ids[0], &ids[3]));
        assert_eq!(ids, m(&ids[0], "nope"));
    }

    #[test]
    fn merges_groups_and_uuids() {
        let l = list();
        let content = VaultContent { entries: l.clone(), groups: vec![Group { uuid: "g1".into(), name: "Work".into() }] };
        let mut first = l[0].clone();
        first.groups = vec!["x".into()];
        let incoming = vec![first, e("new", "n", false, &["y"], "", "JBSWY3DPEHPK3PXP")];
        let merged = merge(&content, &incoming, &[Group { uuid: "x".into(), name: "work".into() }, Group { uuid: "y".into(), name: "Home".into() }]);
        assert_eq!(6, merged.entries.len());
        assert_eq!(2, merged.groups.len());
        assert_eq!(vec!["g1".to_string()], merged.entries[4].groups);
        assert_ne!(l[0].uuid, merged.entries[4].uuid);
        let home = merged.groups.iter().find(|g| g.name == "Home").unwrap().uuid.clone();
        assert_eq!(vec![home], merged.entries[5].groups);
        assert_eq!(6, merged.entries.iter().map(|e| e.uuid.clone()).collect::<HashSet<_>>().len());
    }

    #[test]
    fn duplicates() {
        assert!(is_duplicate(&list(), &e("x", "y", false, &[], "", "JBSWY3DPEHPK3PXP")));
        assert!(!is_duplicate(&list(), &e("x", "y", false, &[], "", "MZXW6YTBOI")));
    }

    #[test]
    fn grouping() {
        assert_eq!("123 456", grouped("123456"));
        assert_eq!("1234 5678", grouped("12345678"));
        assert_eq!("123 4567", grouped("1234567"));
        assert_eq!("C2F47", grouped("C2F47"));
        assert_eq!("umozdicq", grouped("umozdicq"));
    }

    fn e2(issuer: &str, groups: &[&str], fav: bool) -> Entry {
        let mut x = Entry::new("n", issuer, OtpInfo::new(OtpType::Totp, vec![1; 10]));
        x.uuid = issuer.into();
        x.groups = groups.iter().map(|s| s.to_string()).collect();
        x.favorite = fav;
        x
    }

    fn list2() -> Vec<Entry> {
        vec![e2("A", &[], false), e2("B", &["g1"], false), e2("C", &[], false), e2("D", &["g1"], true)]
    }

    #[test]
    fn usage_orders() {
        let usage: HashMap<String, i64> = [("C".into(), 5), ("A".into(), 2)].into_iter().collect();
        let ids = |l: Vec<Entry>| l.iter().map(|e| e.uuid.clone()).collect::<Vec<_>>();
        assert_eq!(vec!["D", "C", "A", "B"], ids(visible(&list2(), "", None, ListOrder::Usage, &usage, &HashMap::new(), &[])));
        let last: HashMap<String, i64> = [("B".into(), 300), ("A".into(), 100)].into_iter().collect();
        assert_eq!(vec!["D", "B", "A", "C"], ids(visible(&list2(), "", None, ListOrder::LastUsed, &HashMap::new(), &last, &[])));
    }

    #[test]
    fn group_filter_and_search() {
        let groups = vec![Group { uuid: "g1".into(), name: "Work".into() }];
        let ids = |l: Vec<Entry>| l.iter().map(|e| e.uuid.clone()).collect::<Vec<_>>();
        assert_eq!(vec!["A", "C"], ids(visible(&list2(), "", Some(NO_GROUP), ListOrder::Custom, &HashMap::new(), &HashMap::new(), &groups)));
        assert_eq!(vec!["D", "B"], ids(visible(&list2(), "work", None, ListOrder::Custom, &HashMap::new(), &HashMap::new(), &groups)));
    }

    #[test]
    fn drag_move() {
        let l = list2();
        let vis = visible(&l, "", None, ListOrder::Custom, &HashMap::new(), &HashMap::new(), &[]);
        assert_eq!(vec!["D", "A", "B", "C"], vis.iter().map(|e| e.uuid.clone()).collect::<Vec<_>>());
        // Drag "A" (index 1) down to where "C" is (index 3).
        assert_eq!(vec!["B", "C", "A", "D"], move_index(&l, &vis, 1, 3).iter().map(|e| e.uuid.clone()).collect::<Vec<_>>());
    }
}
