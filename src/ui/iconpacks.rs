// SPDX-License-Identifier: GPL-3.0-only
//! Icon packs (IconPacksScreen.kt): add one from a ZIP file (Aegis's icon pack format, for example
//! the aegis-icons pack), see and remove the installed ones, and give every account without a
//! picture the best match.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::{iconstore, prefs, vault};
use crate::i18n::{f, plural, t};
use crate::ui::widgets::*;
use crate::ui::window::{self, Changed, Window};

pub fn page(w: &Window) -> adw::NavigationPage {
    let (sw, col) = page_column(24);
    let body = vbox(0);
    col.append(&body);
    let busy = Rc::new(Cell::new(false));
    let assigning = Rc::new(Cell::new(false));
    let render: Rc<dyn Fn()> = {
        let (w, body, busy, assigning) = (w.clone(), body.downgrade(), busy.clone(), assigning.clone());
        Rc::new(move || {
            let Some(b) = body.upgrade() else { return };
            clear(&b);
            let packs = iconstore::packs();
            let g = group(Some(t("Installed")), Some(t("Icon packs are ZIP files in Aegis's format, such as aegis-icons. Download one in your browser and add it here; AuthCtrl itself never goes online. A picture you pick is copied into the account, so it stays when you remove the pack, and it goes along in backups (Aegis can show it too).")));
            if packs.is_empty() {
                g.add(&row(Some("image-x-generic-symbolic"), t("No icon packs"), Some(t("Accounts show their first letter until you add one"))));
            }
            for p in &packs {
                let r = row(Some("image-x-generic-symbolic"), if p.pack.name.trim().is_empty() { "?" } else { &p.pack.name }, Some(&plural(p.pack.icons.len() as i64, "{n} icon · version {version}", "{n} icons · version {version}", &[("version", &p.pack.version)])));
                let del = square("user-trash-symbolic", t("Remove"));
                del.add_css_class("small-square");
                del.add_css_class("destructive-icon");
                let (uuid, name) = (p.pack.uuid.clone(), p.pack.name.clone());
                del.connect_clicked(move |b| {
                    let uuid = uuid.clone();
                    confirm(b, &f("Remove {name}?", &[("name", &name)]), t("Accounts keep the pictures they already got from it."), t("Remove"), true, move || {
                        glib::spawn_future_local(iconstore::remove(uuid.clone()));
                    });
                });
                r.add_suffix(&del);
                g.add(&r);
            }
            let sub = if busy.get() { t("Adding…") } else { t("A ZIP file in Aegis's icon pack format") };
            let (w2, busy2) = (w.clone(), busy.clone());
            let add = nav_row(t("Add an icon pack"), Some(sub), Some("list-add-symbolic"), move || add_pack(&w2, &busy2));
            add.set_sensitive(!busy.get());
            g.add(&add);
            b.append(&g);

            let g = group(Some(t("Using icons")), None);
            g.add(&switch_row(t("Suggest pictures"), Some(t("New and imported accounts get the best match from your icon packs, by service name")), Some("starred-symbolic"), prefs::get().suggest_icons, |on| {
                prefs::update(|p| p.suggest_icons = on);
            }));
            if !packs.is_empty() {
                let (w2, a2) = (w.clone(), assigning.clone());
                let r = action_row(t("Give pictures to all accounts"), Some(t("Accounts without a picture get the best match; others are left as they are")), Some("image-x-generic-symbolic"), move || assign_all(&w2, &a2));
                r.set_sensitive(!assigning.get());
                g.add(&r);
            }
            b.append(&g);
        })
    };
    render();
    {
        let render = render.clone();
        window::subscribe(&body, move |c| {
            if matches!(c, Changed::IconPacks | Changed::Prefs) {
                render();
            }
        });
    }
    let _ = crate::ui::release::tie(&body, render);
    sub_page(t("Icon packs"), &sw, &[])
}

fn add_pack(w: &Window, busy: &Rc<Cell<bool>>) {
    if busy.get() {
        return;
    }
    let (w, busy) = (w.clone(), busy.clone());
    glib::spawn_future_local(async move {
        let Some(path) = crate::ui::add::pick_file(&w, t("Add an icon pack"), &[(t("ZIP files"), &["application/zip", "application/x-zip-compressed", "application/octet-stream"])]).await else { return };
        busy.set(true);
        window::changed(Changed::IconPacks);
        let r = iconstore::install(path).await;
        busy.set(false);
        match r {
            Ok(p) => w.toast(&plural(p.icons.len() as i64, "{name} added: {n} icon", "{name} added: {n} icons", &[("name", &p.name)])),
            Err(e) => {
                window::changed(Changed::IconPacks);
                w.toast(&f("This icon pack can't be added: {error}", &[("error", &reason(&e))]));
            }
        }
    });
}

/// Pictures are looked up first (file reads), then saved in one change.
fn assign_all(w: &Window, assigning: &Rc<Cell<bool>>) {
    if assigning.replace(true) {
        return;
    }
    let (w, assigning) = (w.clone(), assigning.clone());
    glib::spawn_future_local(async move {
        let snapshot: Vec<(String, String)> = vault::content().entries.iter().filter(|e| e.icon.is_none()).map(|e| (e.uuid.clone(), if e.issuer.trim().is_empty() { e.name.clone() } else { e.issuer.clone() })).collect();
        let icons = iconstore::first_suggestions(snapshot.iter().map(|(_, n)| n.clone()).collect()).await;
        let found: Vec<(String, authcore::otp::EntryIcon)> = snapshot.into_iter().zip(icons).filter_map(|((id, _), i)| i.map(|i| (id, i))).collect();
        let n = found.len() as i64;
        let ok = found.is_empty()
            || vault::update(move |v| {
                let mut v = v.clone();
                for e in v.entries.iter_mut().filter(|e| e.icon.is_none()) {
                    if let Some((_, i)) = found.iter().find(|(id, _)| *id == e.uuid) {
                        e.icon = Some(i.clone());
                    }
                }
                v
            })
            .is_ok();
        assigning.set(false);
        w.toast(&if ok { plural(n, "{n} account got a picture", "{n} accounts got a picture", &[]) } else { t("Couldn't save. Is the phone's storage full?").to_string() });
    });
}

/// Why a pack can't be used: the reasons [crate::core::iconpacks] gives, or a file error in plain words.
fn reason(e: &str) -> String {
    crate::i18n::lookup(e).map(str::to_string).unwrap_or_else(|| crate::plain::cause(e))
}
