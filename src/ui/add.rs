// SPDX-License-Identifier: GPL-3.0-only
//! Adding accounts (AddFlows.kt): the "add" sheet (scan, picture, type in, import a file), what a
//! scanned QR code or an opened link holds, reading QR codes from pictures, and importing the
//! export files of other apps (with their password when they're encrypted).

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use zeroize::Zeroizing;

use authcore::importers::{self, ImportError, ImportFormat, ImportResult, ImportStep};
use authcore::{migration, uri};

use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

pub fn format_name(format: ImportFormat) -> &'static str {
    match format {
        ImportFormat::Aegis => "Aegis",
        ImportFormat::TwoFas => "2FAS",
        ImportFormat::AndOtp => "andOTP",
        ImportFormat::Google => "Google Authenticator",
        ImportFormat::UriList => t("otpauth links"),
        ImportFormat::FreeOtp => "FreeOTP",
        ImportFormat::FreeOtpPlus => "FreeOTP+",
        ImportFormat::Bitwarden => "Bitwarden",
        ImportFormat::Proton => "Proton Authenticator",
        ImportFormat::Stratum => t("Stratum (Authenticator Pro)"),
        ImportFormat::Ente => "Ente Auth",
    }
}

/// What a scanned QR code or an opened link holds: one otpauth:// entry goes to the edit screen
/// to be checked and saved; a Google Authenticator transfer goes to the import preview.
pub fn open_found(w: &Window, text: &str) {
    if uri::is_migration_uri(text) {
        match migration::parse(text) {
            Ok(batch) => {
                w.set_pending_import(Some(ImportResult { format: ImportFormat::Google, entries: batch.entries, groups: vec![], errors: vec![] }));
                w.push(&crate::ui::import::page(w));
                if batch.size > 1 {
                    w.toast(&f("Part {part} of {count}. Scan the other Google Authenticator codes afterwards", &[("part", &(batch.index + 1)), ("count", &batch.size)]));
                }
            }
            Err(e) => w.toast(&f("This code can't be read: {error}", &[("error", &crate::i18n::reason(&e.0))])),
        }
    } else if uri::is_otp_uri(text) {
        match uri::parse(text) {
            Ok(e) => {
                w.set_draft(Some(e));
                w.push(&crate::ui::edit::page(w, None));
            }
            Err(e) => w.toast(&f("This code can't be read: {error}", &[("error", &crate::i18n::reason(&e.0))])),
        }
    } else {
        w.toast(t("This QR code isn't for an authenticator app"));
    }
}

/// The "add" sheet: scan, picture, type in, or import a file.
pub fn add_sheet(w: &Window) {
    let b = vbox(0);
    b.set_margin_start(12);
    b.set_margin_end(12);
    b.set_margin_bottom(16);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    b.append(&list);
    let d = sheet(&w.widget().clone(), t("Add account"), &b);
    let dw = d.downgrade();
    let close = move || {
        if let Some(d) = dw.upgrade() {
            d.close();
        }
    };
    {
        let (w, close) = (w.clone(), close.clone());
        sheet_row(&list, "camera-photo-symbolic", t("Scan a QR code"), Some(t("With the camera, also Google Authenticator transfer codes")), false, move || {
            close();
            crate::ui::scan::open(&w);
        });
    }
    {
        let (w, close) = (w.clone(), close.clone());
        sheet_row(&list, "image-x-generic-symbolic", t("From a picture"), Some(t("A screenshot or photo with a QR code")), false, move || {
            close();
            scan_picture(&w);
        });
    }
    {
        let (w, close) = (w.clone(), close.clone());
        sheet_row(&list, "document-edit-symbolic", t("Enter by hand"), Some(t("Type in the secret key a website shows")), false, move || {
            close();
            w.set_draft(None);
            w.push(&crate::ui::edit::page(&w, None));
        });
    }
    {
        let (w, close) = (w.clone(), close.clone());
        sheet_row(&list, "document-open-symbolic", t("Import from a file"), Some(t("Aegis, 2FAS, andOTP, FreeOTP, Bitwarden, Proton, Stratum, Ente or otpauth links")), false, move || {
            close();
            import_file(&w);
        });
    }
}

/// A file chosen in the system's file picker (the portal), or None.
pub async fn pick_file(w: &Window, title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    let d = gtk::FileDialog::builder().title(title).modal(true).build();
    if !filters.is_empty() {
        let store = gio::ListStore::new::<gtk::FileFilter>();
        for (name, mimes) in filters {
            let ff = gtk::FileFilter::new();
            ff.set_name(Some(name));
            for m in *mimes {
                ff.add_mime_type(m);
            }
            store.append(&ff);
        }
        d.set_filters(Some(&store));
    }
    crate::ui::lock::expect_return();
    let file = d.open_future(Some(w.widget())).await.ok()?;
    file.path()
}

/// Picks a picture (a screenshot of a QR code) and reads the QR code in it.
pub fn scan_picture(w: &Window) {
    let w = w.clone();
    glib::spawn_future_local(async move {
        let Some(path) = pick_file(&w, t("From a picture"), &[(t("Pictures"), &["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp", "image/tiff"])]).await else { return };
        let text = gio::spawn_blocking(move || crate::ui::images::qr_from_file(path)).await.ok().flatten();
        match text {
            Some(t) => open_found(&w, &t),
            None => w.toast(t("No QR code found in that picture")),
        }
    });
}

/// Picks an export file of another app (or of AuthCtrl) and reads it; encrypted files ask for
/// their password. What it finds goes to the import preview.
pub fn import_file(w: &Window) {
    let w = w.clone();
    glib::spawn_future_local(async move {
        let Some(path) = pick_file(&w, t("Import from a file"), &[]).await else { return };
        let step = gio::spawn_blocking(move || -> Result<ImportStep, ()> {
            let meta = std::fs::metadata(&path).map_err(|_| ())?;
            if meta.len() > 16 * 1024 * 1024 {
                return Err(());
            }
            let bytes = std::fs::read(&path).map_err(|_| ())?;
            importers::read(&bytes).map_err(|_| ())
        })
        .await
        .ok()
        .and_then(Result::ok);
        match step {
            Some(ImportStep::Done(r)) => found(&w, r),
            Some(ImportStep::NeedsPassword(format, decrypt)) => {
                let w2 = w.clone();
                ask_file_password(&w, format, decrypt, Rc::new(move |r| found(&w2, r)), Rc::new(|| {}));
            }
            None => w.toast(t("This file can't be imported. AuthCtrl reads exports of Aegis, 2FAS, andOTP, FreeOTP, FreeOTP+, Bitwarden (unencrypted), Proton Authenticator, Stratum (Authenticator Pro), Ente Auth (plain) and lists of otpauth links.")),
        }
    });
}

fn found(w: &Window, r: ImportResult) {
    if r.entries.is_empty() && r.errors.is_empty() {
        w.toast(t("No accounts found in that file"));
        return;
    }
    w.set_pending_import(Some(r));
    w.push(&crate::ui::import::page(w));
}

/// "This … file is encrypted": asks for the file's password and opens it on a worker thread.
pub fn ask_file_password(w: &Window, format: ImportFormat, decrypt: importers::Decrypt, done: Rc<dyn Fn(ImportResult)>, failed: Rc<dyn Fn()>) {
    let d = adw::AlertDialog::new(Some(t("Encrypted file")), Some(&f("This {format} file is encrypted. Enter the password it was made with.", &[("format", &format_name(format))])));
    let b = vbox(10);
    let pw = password_entry(t("The file's password"));
    b.append(&pw);
    let wrong = label(t("Wrong password, or the file is damaged"), &["error-text", "caption"]);
    wrong.set_visible(false);
    b.append(&wrong);
    let working = spinner();
    working.set_visible(false);
    b.append(&working);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Open"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.set_response_enabled("ok", false);
    {
        let (d2, wrong) = (d.downgrade(), wrong.downgrade());
        pw.connect_changed(move |e| {
            if let Some(d) = d2.upgrade() {
                d.set_response_enabled("ok", !e.text().is_empty());
            }
            if let Some(w) = wrong.upgrade() {
                w.set_visible(false);
            }
        });
    }
    {
        let d2 = d.downgrade();
        pw.connect_activate(move |_| {
            if let Some(d) = d2.upgrade() {
                d.emit_by_name::<()>("response", &[&"ok"]);
            }
        });
    }
    let busy = Rc::new(std::cell::Cell::new(false));
    let w2 = w.clone();
    d.connect_response(None, move |d, r| {
        if r != "ok" {
            return;
        }
        d.set_can_close(false);
        if busy.get() || pw.text().is_empty() {
            let d = d.clone();
            glib::idle_add_local_once(move || d.set_can_close(true));
            return;
        }
        busy.set(true);
        working.set_visible(true);
        pw.set_sensitive(false);
        d.set_response_enabled("ok", false);
        d.set_response_enabled("cancel", false);
        let p = Zeroizing::new(pw.text().to_string());
        let dec = decrypt.clone();
        let (d, pw, wrong, working, busy, done, failed, w2) = (d.clone(), pw.clone(), wrong.clone(), working.clone(), busy.clone(), done.clone(), failed.clone(), w2.clone());
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || dec(&p)).await;
            busy.set(false);
            working.set_visible(false);
            pw.set_sensitive(true);
            d.set_response_enabled("ok", true);
            d.set_response_enabled("cancel", true);
            d.set_can_close(true);
            match r {
                Ok(Ok(res)) => {
                    d.force_close();
                    done(res);
                }
                Ok(Err(ImportError::WrongPassword)) => {
                    wrong.set_visible(true);
                    pw.grab_focus();
                }
                _ => {
                    d.force_close();
                    failed();
                    w2.toast(t("This file can't be imported. AuthCtrl reads exports of Aegis, 2FAS, andOTP, FreeOTP, FreeOTP+, Bitwarden (unencrypted), Proton Authenticator, Stratum (Authenticator Pro), Ente Auth (plain) and lists of otpauth links."));
                }
            }
        });
    });
    d.present(Some(w.widget()));
}
