// SPDX-License-Identifier: GPL-3.0-only
//! Accounts as QR codes, one per page, to move them to another phone or app; or Google
//! Authenticator's transfer codes, 10 accounts per code (TransferScreen.kt). Asks for the password
//! (or fingerprint) first.

use adw::prelude::*;
use gtk::glib;

use authcore::{migration, uri};

use crate::data::vault;
use crate::i18n::{f, plural, t};
use crate::ui::ring::Qr;
use crate::ui::widgets::*;
use crate::ui::window::Window;

/// [uuids]: the accounts to show (empty: all of them); [google]: Google Authenticator's codes.
pub fn page(w: &Window, uuids: Vec<String>, google: bool) -> adw::NavigationPage {
    let title = if google { t("To Google Authenticator") } else { t("Move to another phone") };
    let holder = vbox(0);
    holder.set_vexpand(true);
    let p = sub_page(title, &holder, &[]);
    // Nothing is shown until the password is confirmed.
    let (w2, h) = (w.clone(), holder.downgrade());
    let shown = p.clone();
    glib::idle_add_local_once(move || {
        let w3 = w2.clone();
        let h2 = h.clone();
        let parent = w2.widget().clone();
        crate::ui::lock::reauth(
            &parent,
            title,
            move || {
                if let Some(h) = h2.upgrade() {
                    // (Large text or a phone on its side: the code stood below the screen.)
                    let c = content(&w3, &uuids, google);
                    let sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).focusable(true).child(&c).build();
                    h.append(&sw);
                    // The focus went with the question: without it here, Escape reached nothing.
                    // (Once the question has gone: while it closes it takes the focus along.)
                    glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                        if sw.is_mapped() {
                            sw.grab_focus();
                        }
                    });
                }
            },
            move || {
                if shown.is_mapped() {
                    w2.pop();
                }
            },
        );
    });
    p
}

fn content(_w: &Window, uuids: &[String], google: bool) -> gtk::Widget {
    let all = vault::content();
    let entries: Vec<authcore::otp::Entry> = if uuids.is_empty() { all.entries.clone() } else { all.entries.iter().filter(|e| uuids.contains(&e.uuid)).cloned().collect() };
    let b = vbox(8);
    b.set_vexpand(true);
    let pages: Vec<(String, String, Option<(String, String)>)> = if google {
        let links = migration::build(&entries, None);
        let n = links.len();
        links.into_iter().enumerate().map(|(i, l)| (l, f("Transfer QR code {n} of {count}", &[("n", &(i + 1)), ("count", &n)]), None)).collect()
    } else {
        entries.iter().map(|e| {
            let sub = (!e.issuer.trim().is_empty() && !e.name.trim().is_empty()).then(|| e.name.clone());
            (uri::build(e), f("QR code for {name}", &[("name", &e.title())]), Some((e.title().to_string(), sub.unwrap_or_default())))
        }).collect()
    };
    if pages.is_empty() {
        let msg = if google { t("None of your accounts can go to Google Authenticator: it only takes TOTP (30 seconds) and HOTP codes with 6 digits and SHA-1.") } else { t("No accounts to show") };
        b.append(&message_view("authctrl-qr-symbolic", msg, None, None));
        return b.upcast();
    }
    let warn = warning_card(t("Anyone who sees or photographs these QR codes can make your codes. Show them only to the phone you're moving to."), "dialog-warning-symbolic");
    warn.set_margin_start(20);
    warn.set_margin_end(20);
    warn.set_margin_top(8);
    b.append(&warn);
    if google {
        let skipped = entries.iter().filter(|e| !migration::exportable(e)).count() as i64;
        let mut text = t("In Google Authenticator: Transfer accounts > Import accounts, then scan every code.").to_string();
        if skipped > 0 {
            text.push('\n');
            text.push_str(&plural(skipped, "{n} account can't go to Google Authenticator (not TOTP 30 s or HOTP with 6 digits and SHA-1) and is left out.", "{n} accounts can't go to Google Authenticator (not TOTP 30 s or HOTP with 6 digits and SHA-1) and are left out.", &[]));
        }
        let l = gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).margin_start(20).margin_end(20).build();
        b.append(&l);
    }
    let carousel = adw::Carousel::builder().vexpand(true).allow_scroll_wheel(true).spacing(20).build();
    for (text, description, names) in &pages {
        let pg = vbox(16);
        pg.set_valign(gtk::Align::Center);
        pg.set_hexpand(true);
        pg.set_margin_start(20);
        pg.set_margin_end(20);
        let qr = Qr::new(text, description);
        let clamp = adw::Clamp::builder().maximum_size(360).child(&qr).build();
        pg.append(&clamp);
        if let Some((title, sub)) = names {
            pg.append(&gtk::Label::builder().label(title).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["title-2"]).build());
            if !sub.is_empty() {
                pg.append(&gtk::Label::builder().label(sub).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build());
            }
        }
        carousel.append(&pg);
    }
    b.append(&carousel);
    let c = carousel.downgrade();
    crate::ui::pinch::edge(&b, move |on| {
        if let Some(c) = c.upgrade() {
            c.set_interactive(on);
        }
    });
    let nav = hbox(16);
    nav.set_halign(gtk::Align::Center);
    nav.set_margin_top(16);
    nav.set_margin_bottom(24);
    let prev = square("go-previous-symbolic", t("Previous account"));
    let next = square("go-next-symbolic", t("Next account"));
    let count = gtk::Label::builder().css_classes(["ctrl-label"]).build();
    nav.append(&prev);
    nav.append(&count);
    nav.append(&next);
    b.append(&nav);
    let n = pages.len() as u32;
    let update = {
        let (prev, next, count) = (prev.downgrade(), next.downgrade(), count.downgrade());
        move |c: &adw::Carousel| {
            let i = c.position().round() as u32;
            if let (Some(p), Some(nx), Some(l)) = (prev.upgrade(), next.upgrade(), count.upgrade()) {
                p.set_sensitive(i > 0);
                nx.set_sensitive(i + 1 < n);
                l.set_label(&f("{n} of {count}", &[("n", &(i + 1)), ("count", &n)]).to_uppercase());
            }
        }
    };
    update(&carousel);
    carousel.connect_position_notify(update);
    let c = carousel.downgrade();
    prev.connect_clicked(move |_| {
        if let Some(c) = c.upgrade() {
            let i = c.position().round() as u32;
            if i > 0 {
                c.scroll_to(&c.nth_page(i - 1), true);
            }
        }
    });
    let c = carousel.downgrade();
    next.connect_clicked(move |_| {
        if let Some(c) = c.upgrade() {
            let i = c.position().round() as u32;
            if i + 1 < c.n_pages() {
                c.scroll_to(&c.nth_page(i + 1), true);
            }
        }
    });
    b.upcast()
}
