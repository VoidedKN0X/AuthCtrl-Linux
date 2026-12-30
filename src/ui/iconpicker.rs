// SPDX-License-Identifier: GPL-3.0-only
//! Picking an account's picture (IconPicker.kt): icons from the installed icon packs (suggested
//! by the service name first, or searched), a picture from your files, or none (the letter tile).

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use authcore::otp::EntryIcon;

use crate::data::iconstore;
use crate::i18n::t;
use crate::ui::widgets::*;
use crate::ui::window::Window;

pub fn open(w: &Window, issuer: &str, has_icon: bool, on_pick: Rc<dyn Fn(Option<EntryIcon>)>) {
    let b = vbox(8);
    b.set_margin_start(12);
    b.set_margin_end(12);
    b.set_margin_bottom(16);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    b.append(&list);
    let d = sheet(&w.widget().clone(), t("Account picture"), &b);
    let close = {
        let d = d.downgrade();
        move || {
            if let Some(d) = d.upgrade() {
                d.close();
            }
        }
    };
    {
        let (w, on_pick, close) = (w.clone(), on_pick.clone(), close.clone());
        sheet_row(&list, "image-x-generic-symbolic", t("Pick a picture"), Some(t("A PNG or JPEG file from your phone (made at most 512 by 512 pixels)")), false, move || {
            close();
            let (w, on_pick) = (w.clone(), on_pick.clone());
            glib::spawn_future_local(async move {
                let Some(path) = crate::ui::add::pick_file(&w, t("Pick a picture"), &[(t("Pictures"), &["image/png", "image/jpeg", "image/webp"])]).await else { return };
                let of = path.clone();
                match gio::spawn_blocking(move || crate::ui::images::entry_icon_from_file(path)).await.ok().flatten() {
                    Some(icon) => on_pick(Some(icon)),
                    None if crate::picsize::file_jpeg_xl(&of) => w.toast(t("JPEG XL pictures can't be shown")),
                    None => w.toast(t("This picture can't be used.")),
                }
            });
        });
    }
    if has_icon {
        let (on_pick, close) = (on_pick.clone(), close.clone());
        sheet_row(&list, "user-trash-symbolic", t("No picture (letter tile)"), None, true, move || {
            close();
            on_pick(None);
        });
    }
    if iconstore::packs().is_empty() {
        b.append(&label(t("No icon packs yet. Add one on the Vault tab under Icon packs, for example the aegis-icons pack."), &["field-note"]));
        return;
    }
    let search = gtk::SearchEntry::builder().text(issuer.trim()).placeholder_text(t("Search icons")).css_classes(["card"]).build();
    crate::ui::hint::fits(&search);
    search.update_property(&[gtk::accessible::Property::Label(t("Search icons"))]);
    b.append(&search);
    let none = label(t("No icon matches this name."), &["field-note"]);
    b.append(&none);
    let grid = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(4).max_children_per_line(8).column_spacing(8).row_spacing(8).build();
    b.append(&grid);
    let fill = {
        let (grid, none, w, on_pick, close) = (grid.downgrade(), none.downgrade(), w.clone(), on_pick.clone(), close.clone());
        move |q: &str| {
            let (Some(grid), Some(none)) = (grid.upgrade(), none.upgrade()) else { return };
            while let Some(c) = grid.first_child() {
                grid.remove(&c);
                crate::ui::release::removed(&c);
            }
            let mut results = iconstore::suggestions(q);
            results.extend(iconstore::search(q, 90));
            let mut seen = std::collections::HashSet::new();
            results.retain(|(p, i)| seen.insert(format!("{}/{}", p.pack.uuid, i.filename)));
            results.truncate(120);
            none.set_visible(results.is_empty());
            for (p, icon) in results {
                let cell = vbox(2);
                cell.add_css_class("icon-cell");
                let holder = gtk::Box::builder().width_request(48).height_request(48).halign(gtk::Align::Center).build();
                holder.append(&crate::ui::codes::letter_tile(&icon.name, 48));
                cell.append(&holder);
                let name = gtk::Label::builder().label(icon.name.to_uppercase()).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(8).css_classes(["ctrl-label"]).build();
                cell.append(&name);
                if let (Some(file), Some(mime)) = (authcore::iconpacks::icon_file(&p.dir, &icon), icon.mime()) {
                    let h = holder.downgrade();
                    crate::ui::images::file_paintable(file, mime, move |pt| {
                        let (Some(h), Some(pt)) = (h.upgrade(), pt) else { return };
                        while let Some(c) = h.first_child() {
                            h.remove(&c);
                        }
                        h.append(&crate::ui::images::tile(&pt, 48));
                    });
                }
                let btn = gtk::Button::builder().child(&cell).css_classes(["flat", "icon-button"]).tooltip_text(&icon.name).build();
                btn.update_property(&[gtk::accessible::Property::Label(&icon.name)]);
                let (w, on_pick, close, dir) = (w.clone(), on_pick.clone(), close.clone(), p.dir.clone());
                btn.connect_clicked(move |_| {
                    match iconstore::entry_icon(&dir, &icon) {
                        Some(e) => {
                            close();
                            on_pick(Some(e));
                        }
                        None => w.toast(t("This picture can't be used.")),
                    }
                });
                grid.append(&btn);
            }
        }
    };
    fill(issuer.trim());
    search.connect_search_changed(move |s| {
        let q: String = s.text().chars().take(60).collect();
        fill(&q);
    });
}
