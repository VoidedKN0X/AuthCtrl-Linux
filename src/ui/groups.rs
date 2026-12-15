// SPDX-License-Identifier: GPL-3.0-only
//! Making, renaming and deleting groups (GroupsScreen.kt). Deleting a group keeps its accounts.

use adw::prelude::*;

use authcore::otp::{Group, VaultContent, new_uuid};

use crate::data::vault;
use crate::i18n::{f, plural, t};
use crate::ui::widgets::*;
use crate::ui::window::{self, Changed, Window};

fn save(w: &Window, f: impl FnOnce(&VaultContent) -> VaultContent) {
    if vault::update(f).is_err() {
        w.toast(t("Couldn't save. Is the phone's storage full?"));
    }
}

fn add_group(w: &Window, anchor: &impl IsA<gtk::Widget>) {
    let w = w.clone();
    ask_text(anchor, t("New group"), "", t("Create"), 40, move |n| {
        save(&w, |v| {
            let mut v = v.clone();
            v.groups.push(Group { uuid: new_uuid(), name: n });
            v
        });
    });
}

pub fn page(w: &Window) -> adw::NavigationPage {
    let add = square("list-add-symbolic", t("New group"));
    let holder = vbox(0);
    holder.set_vexpand(true);
    let render = {
        let (w, holder) = (w.clone(), holder.downgrade());
        move || {
            let Some(h) = holder.upgrade() else { return };
            clear(&h);
            let content = vault::content();
            if content.groups.is_empty() {
                let w2 = w.clone();
                let h2 = h.downgrade();
                h.append(&message_view("authctrl-label-symbolic", t("No groups yet"), Some(t("Groups sort your accounts, for example into work and personal. The code list can show one group at a time.")), Some((t("New group"), Box::new(move || {
                    if let Some(h) = h2.upgrade() {
                        add_group(&w2, &h);
                    }
                })))));
                return;
            }
            let (sw, col) = page_column(24);
            let g = group(None, Some(t("Tap a group to rename it. An account can be in several groups; pick them when you edit the account.")));
            for gr in &content.groups {
                let count = content.entries.iter().filter(|e| e.groups.contains(&gr.uuid)).count() as i64;
                let (w2, gr2) = (w.clone(), gr.clone());
                let r = action_row(if gr.name.trim().is_empty() { "…" } else { &gr.name }, Some(&plural(count, "{n} account", "{n} accounts", &[])), Some("authctrl-label-symbolic"), move || {
                    let (w3, id) = (w2.clone(), gr2.uuid.clone());
                    if let Some(win) = Window::current() {
                        ask_text(win.widget(), t("Rename group"), &gr2.name, t("Save"), 40, move |n| {
                            let id = id.clone();
                            save(&w3, move |v| {
                                let mut v = v.clone();
                                for g in v.groups.iter_mut().filter(|g| g.uuid == id) {
                                    g.name = n.clone();
                                }
                                v
                            });
                        });
                    }
                });
                let del = square("user-trash-symbolic", t("Delete"));
                del.add_css_class("small-square");
                del.add_css_class("destructive-icon");
                let (w2, gr2) = (w.clone(), gr.clone());
                del.connect_clicked(move |b| {
                    let (w3, id) = (w2.clone(), gr2.uuid.clone());
                    confirm(b, &f("Delete the group {name}?", &[("name", &gr2.name)]), t("Its accounts stay in AuthCtrl, just without this group."), t("Delete"), true, move || {
                        let id = id.clone();
                        save(&w3, move |v| VaultContent {
                            groups: v.groups.iter().filter(|g| g.uuid != id).cloned().collect(),
                            entries: v.entries.iter().map(|e| {
                                let mut e = e.clone();
                                e.groups.retain(|g| *g != id);
                                e
                            }).collect(),
                        });
                    });
                });
                r.add_suffix(&del);
                g.add(&r);
            }
            col.append(&g);
            h.append(&sw);
        }
    };
    render();
    window::subscribe(&holder, move |c| {
        if c == Changed::Vault {
            render();
        }
    });
    let w2 = w.clone();
    add.connect_clicked(move |b| add_group(&w2, b));
    sub_page(t("Groups"), &holder, &[add.upcast_ref()])
}
