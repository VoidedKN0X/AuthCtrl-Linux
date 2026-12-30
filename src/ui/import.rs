// SPDX-License-Identifier: GPL-3.0-only
//! What a scan, link or file brought in (ImportPreviewScreen.kt): pick the entries to add.
//! Accounts already in AuthCtrl start unticked.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use authcore::arrange;

use crate::data::{iconstore, prefs, vault};
use crate::i18n::{f, plural, t};
use crate::ui::codes::{avatar, type_label};
use crate::ui::widgets::*;
use crate::ui::window::Window;

pub fn page(w: &Window) -> adw::NavigationPage {
    let content = vbox(0);
    let Some(result) = w.pending_import() else {
        content.append(&message_view("mail-send-receive-symbolic", t("Nothing to add"), None, None));
        return sub_page(t("Add accounts"), &content, &[]);
    };
    let (sw, col) = page_column(16);
    sw.set_vexpand(true);
    content.append(&sw);
    col.append(&label(&f("From {format}. Pick the accounts to add.", &[("format", &crate::ui::add::format_name(result.format))]), &["dim-label"]));
    if !result.errors.is_empty() {
        let mut text = plural(result.errors.len() as i64, "{n} account couldn't be read:", "{n} accounts couldn't be read:", &[]);
        for e in result.errors.iter().take(5) {
            text.push('\n');
            text.push_str(&crate::i18n::reason(e));
        }
        let card = warning_card(&text, "dialog-error-symbolic");
        card.set_margin_top(8);
        col.append(&card);
    }
    let current = vault::content();
    let duplicates: Vec<bool> = result.entries.iter().map(|e| arrange::is_duplicate(&current.entries, e)).collect();
    let picked: Rc<RefCell<BTreeSet<usize>>> = Rc::new(RefCell::new((0..result.entries.len()).filter(|i| !duplicates[*i]).collect()));
    let button = primary("");
    let update_button = {
        let (picked, button) = (picked.clone(), button.downgrade());
        move || {
            let n = picked.borrow().len() as i64;
            if let Some(b) = button.upgrade() {
                if let Some(l) = b.child().and_downcast::<gtk::Label>() {
                    l.set_label(&plural(n, "Add {n} account", "Add {n} accounts", &[]));
                }
                b.set_sensitive(n > 0);
            }
        }
    };
    let list = vbox(0);
    list.set_margin_top(4);
    for (i, e) in result.entries.iter().enumerate() {
        let card = hbox(14);
        card.add_css_class("import-card");
        card.append(&avatar(e, 44, true));
        let mid = vbox(2);
        mid.set_hexpand(true);
        mid.append(&gtk::Label::builder().label(if e.title().trim().is_empty() { "?" } else { e.title() }).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["code-title"]).build());
        if !e.issuer.trim().is_empty() && !e.name.trim().is_empty() {
            let account = gtk::Label::builder().label(&e.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["code-account"]).build();
            crate::ui::widgets::no_hyphens(&account);
            mid.append(&account);
        }
        let tags = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(8).row_spacing(2).homogeneous(false).max_children_per_line(4).build();
        tags.append(&section_label(type_label(e.info.otp_type)));
        if duplicates[i] {
            let l = section_label(t("Already in AuthCtrl"));
            l.add_css_class("warning");
            tags.append(&l);
        }
        let names: Vec<String> = e.groups.iter().filter_map(|id| result.groups.iter().find(|g| &g.uuid == id).map(|g| g.name.clone())).collect();
        if !names.is_empty() {
            let l = section_label(&names.join(", "));
            l.add_css_class("accent-text");
            tags.append(&l);
        }
        mid.append(&tags);
        card.append(&mid);
        let check = gtk::CheckButton::builder().active(!duplicates[i]).valign(gtk::Align::Center).build();
        check.update_property(&[gtk::accessible::Property::Label(e.title())]);
        card.append(&check);
        {
            let (picked, ub) = (picked.clone(), update_button.clone());
            check.connect_toggled(move |c| {
                if c.is_active() {
                    picked.borrow_mut().insert(i);
                } else {
                    picked.borrow_mut().remove(&i);
                }
                ub();
            });
        }
        let g = gtk::GestureClick::new();
        let cw = check.downgrade();
        g.connect_released(move |g, _, x, y| {
            let Some(c) = cw.upgrade() else { return };
            // A tap on the box itself toggles it already.
            let on_check = g.widget().and_then(|card| card.pick(x, y, gtk::PickFlags::DEFAULT)).is_some_and(|p| p == c.clone().upcast::<gtk::Widget>() || p.is_ancestor(&c));
            if !on_check {
                c.set_active(!c.is_active());
            }
        });
        card.add_controller(g);
        list.append(&card);
    }
    col.append(&list);
    // The bottom: pictures from icon packs (when there are packs and accounts without one), then Add.
    let bottom = vbox(8);
    bottom.add_css_class("import-bottom");
    let with_icons = Rc::new(Cell::new(prefs::get().suggest_icons));
    if !iconstore::packs().is_empty() && result.entries.iter().any(|e| e.icon.is_none()) {
        let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let wi = with_icons.clone();
        lb.append(&switch_row(t("Pictures from icon packs"), Some(t("Accounts without a picture get the best match")), None, with_icons.get(), move |on| wi.set(on)));
        bottom.append(&lb);
    }
    bottom.append(&button);
    let clamp = adw::Clamp::builder().maximum_size(640).child(&bottom).build();
    content.append(&clamp);
    update_button();
    let saving = Rc::new(Cell::new(false));
    {
        let w = w.clone();
        let result = result.clone();
        button.connect_clicked(move |b| {
            if saving.get() {
                return;
            }
            saving.set(true);
            b.set_sensitive(false);
            let mut picks: Vec<authcore::otp::Entry> = result.entries.iter().enumerate().filter(|(i, _)| picked.borrow().contains(i)).map(|(_, e)| e.clone()).collect();
            let assign = with_icons.get() && !iconstore::packs().is_empty();
            let (w, result, saving, b) = (w.clone(), result.clone(), saving.clone(), b.downgrade());
            glib::spawn_future_local(async move {
                // Accounts without a picture get the best match from the icon packs (Aegis's rule).
                if assign {
                    let need: Vec<usize> = picks.iter().enumerate().filter(|(_, e)| e.icon.is_none()).map(|(i, _)| i).collect();
                    let names: Vec<String> = need.iter().map(|&i| if picks[i].issuer.trim().is_empty() { picks[i].name.clone() } else { picks[i].issuer.clone() }).collect();
                    let icons = iconstore::first_suggestions(names).await;
                    for (k, icon) in need.into_iter().zip(icons) {
                        picks[k].icon = icon;
                    }
                }
                let n = picks.len() as i64;
                let groups = result.groups.clone();
                let ok = vault::update(move |v| arrange::merge(v, &picks, &groups)).is_ok();
                saving.set(false);
                if ok {
                    w.set_pending_import(None);
                    w.toast(&plural(n, "{n} account added", "{n} accounts added", &[]));
                    w.select_tab("codes");
                } else {
                    if let Some(b) = b.upgrade() {
                        b.set_sensitive(true);
                    }
                    w.toast(t("Couldn't save. Is the phone's storage full?"));
                }
            });
        });
    }
    sub_page(t("Add accounts"), &content, &[])
}
