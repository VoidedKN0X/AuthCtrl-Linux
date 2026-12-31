// SPDX-License-Identifier: GPL-3.0-only
//! The Vault tab (VaultScreen.kt, CheckBackup.kt): backups, export, import and groups.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use authcore::arrange;
use authcore::importers::{self, ImportResult, ImportStep};

use crate::data::prefs::{self, BackupWhen};
use crate::data::{backups, iconstore, vault};
use crate::i18n::{f, plural, t};
use crate::ui::add::format_name;
use crate::ui::widgets::*;
use crate::ui::window::{self, Changed, Window};

#[derive(Clone, Copy, PartialEq)]
enum ExportKind {
    Encrypted,
    Plain,
    Links,
}

impl ExportKind {
    fn file_name(self) -> &'static str {
        match self {
            ExportKind::Encrypted => "authctrl-export.json",
            ExportKind::Plain => "authctrl-export-plain.json",
            ExportKind::Links => "authctrl-export-links.txt",
        }
    }
}

pub fn view(w: &Window) -> gtk::Widget {
    let root = vbox(0);
    let (head, _) = crate::ui::home::tab_title(w, t("Vault"), &[]);
    root.append(&head);
    let (sw, col) = page_column(100);
    root.append(&sw);
    let body = vbox(0);
    col.append(&body);
    let render = {
        let (w, body) = (w.clone(), body.downgrade());
        move || {
            if let Some(b) = body.upgrade() {
                fill(&w, &b);
            }
        }
    };
    render();
    window::subscribe(&root, move |c| {
        if matches!(c, Changed::Vault | Changed::Prefs | Changed::IconPacks) {
            render();
        }
    });
    root.upcast()
}

fn fill(w: &Window, body: &gtk::Box) {
    clear(body);
    let p = prefs::get();
    let content = vault::content();
    let summary = format!("{} · {}", plural(content.entries.len() as i64, "{n} account", "{n} accounts", &[]), t("encrypted on this phone"));
    let s = label(&summary, &["dim-label"]);
    s.set_margin_start(16);
    body.append(&s);

    // ---- Backups
    let g = group(Some(t("Backups")), Some(t("Each backup is a complete vault in the Aegis format, encrypted with your vault password, so AuthCtrl and Aegis can both open it. Put the folder somewhere that is itself backed up, for example a synced folder or an SD card.")));
    let folder_sub = if p.backup_folder.is_empty() { t("None yet. Pick a folder to turn on backups").to_string() } else { backups::folder_label(&p.backup_folder) };
    {
        let w = w.clone();
        g.add(&nav_row(t("Backup folder"), Some(&folder_sub), Some("folder-symbolic"), move || pick_folder(&w)));
    }
    if !p.backup_folder.is_empty() {
        g.add(&switch_row(t("Automatic backups"), Some(t("Encrypted with your password")), Some("authctrl-backup-symbolic"), p.auto_backup, |on| {
            prefs::update(|p| p.auto_backup = on);
        }));
        if p.auto_backup {
            let opts = vec![(BackupWhen::EveryChange, t("After every change").to_string()), (BackupWhen::Daily, t("Once a day, when you open AuthCtrl").to_string())];
            g.add(&choice_row(t("When"), Some("alarm-symbolic"), opts, p.backup_when, |v| {
                prefs::update(|p| p.backup_when = v);
            }));
        }
        let keep: Vec<(i64, String)> = [3i64, 5, 10, 20, 50].iter().map(|n| (*n, plural(*n, "The last backup", "The last {n} backups", &[]))).collect();
        g.add(&choice_row(t("Keep"), Some("authctrl-history-symbolic"), keep, p.backups_kept, |n| {
            prefs::update(|p| p.backups_kept = n);
        }));
        let last = if p.last_backup_failed {
            t("The last backup failed. Is the folder still there?").to_string()
        } else if p.last_backup_at > 0 {
            f("Last backup {when}", &[("when", &crate::i18n::ago(p.last_backup_at, crate::data::now_ms()))])
        } else {
            t("No backup yet").to_string()
        };
        let w2 = w.clone();
        let r = action_row(t("Back up now"), Some(&last), Some("document-save-symbolic"), move || {
            let w = w2.clone();
            glib::spawn_future_local(async move {
                let ok = backups::backup_now().await;
                w.toast(if ok { t("Backup saved") } else { t("Couldn't write the backup to the folder") });
            });
        });
        if p.last_backup_failed {
            r.add_css_class("error-title");
        }
        g.add(&r);
    }
    body.append(&g);

    // ---- Export
    let g = group(Some(t("Export")), Some(t("AuthCtrl's files use the Aegis vault format, so you can always open them in Aegis and in AuthCtrl.")));
    {
        let w2 = w.clone();
        g.add(&nav_row(t("Encrypted file"), Some(t("Aegis format, with your vault password")), Some("system-lock-screen-symbolic"), move || export(&w2, ExportKind::Encrypted)));
        let w2 = w.clone();
        g.add(&nav_row(t("Plain file"), Some(t("Aegis format, not encrypted")), Some("authctrl-lock-open-symbolic"), move || warn_plain(&w2, ExportKind::Plain)));
        let w2 = w.clone();
        g.add(&nav_row(t("otpauth links"), Some(t("A text file, one link per account, not encrypted")), Some("insert-link-symbolic"), move || warn_plain(&w2, ExportKind::Links)));
        let w2 = w.clone();
        g.add(&nav_row(t("Show all as QR codes"), Some(t("Scan them with another phone, one by one")), Some("authctrl-qr-symbolic"), move || w2.push(&crate::ui::transfer::page(&w2, vec![], false))));
        let w2 = w.clone();
        g.add(&nav_row(t("Export to Google Authenticator"), Some(t("Transfer QR codes that Google Authenticator scans, 10 accounts per code")), Some("authctrl-qr-symbolic"), move || w2.push(&crate::ui::transfer::page(&w2, vec![], true))));
    }
    body.append(&g);

    // ---- Import
    let g = group(Some(t("Import")), Some(t("Encrypted files (Aegis, 2FAS, andOTP, FreeOTP backups, Proton Authenticator, Stratum) ask for their password. Groups, tags, folders and categories become AuthCtrl groups. Accounts that are already in AuthCtrl start unticked.")));
    {
        let w2 = w.clone();
        g.add(&nav_row(t("Import from a file"), Some(t("Aegis, 2FAS, andOTP, FreeOTP, FreeOTP+, Bitwarden, Proton Authenticator, Stratum, Ente Auth or otpauth links")), Some("document-open-symbolic"), move || crate::ui::add::import_file(&w2)));
        let w2 = w.clone();
        g.add(&nav_row(t("Scan a Google Authenticator export"), Some(t("In Google Authenticator: Transfer accounts, Export accounts")), Some("camera-photo-symbolic"), move || crate::ui::scan::open(&w2)));
        let w2 = w.clone();
        g.add(&nav_row(t("Check a backup"), Some(t("See whether a backup or export opens and what's in it; nothing is imported")), Some("object-select-symbolic"), move || check_backup(&w2)));
    }
    body.append(&g);

    // ---- Groups and icon packs
    let g = group(Some(t("Groups")), None);
    {
        let w2 = w.clone();
        g.add(&nav_row(t("Groups"), Some(&plural(content.groups.len() as i64, "{n} group", "{n} groups", &[])), Some("authctrl-label-symbolic"), move || w2.push(&crate::ui::groups::page(&w2))));
        let packs = iconstore::packs();
        let sub = if packs.is_empty() { t("No icon packs").to_string() } else { packs.iter().map(|p| p.pack.name.clone()).collect::<Vec<_>>().join(", ") };
        let w2 = w.clone();
        g.add(&nav_row(t("Icon packs"), Some(&sub), Some("image-x-generic-symbolic"), move || w2.push(&crate::ui::iconpacks::page(&w2))));
    }
    body.append(&g);
}

fn pick_folder(w: &Window) {
    let w = w.clone();
    glib::spawn_future_local(async move {
        let d = gtk::FileDialog::builder().title(t("Backup folder")).modal(true).build();
        crate::ui::lock::expect_return();
        let at = w.lock_count();
        let Ok(folder) = d.select_folder_future(Some(w.widget())).await else { return };
        if w.locked_since(at) {
            return;
        }
        let Some(path) = folder.path() else {
            w.toast(t("Couldn't write the backup to the folder"));
            return;
        };
        let path = path.to_string_lossy().to_string();
        prefs::update(|p| {
            p.backup_folder = path;
            p.auto_backup = true;
            p.last_backup_failed = false;
        });
        let ok = backups::backup_now().await;
        w.toast(if ok { t("Backup saved") } else { t("Couldn't write the backup to the folder") });
    });
}

/// "Export without encryption?": a clear warning, then the password, then the file.
fn warn_plain(w: &Window, kind: ExportKind) {
    let w2 = w.clone();
    confirm(&w.widget().clone(), t("Export without encryption?"), t("Anyone who gets this file can make all your codes, and many apps (cloud storage, gallery, chat) can read files you save. Delete it as soon as you've used it. An encrypted file is almost always the better choice."), t("I understand"), true, move || {
        let w3 = w2.clone();
        crate::ui::lock::reauth(w2.widget(), t("Export without encryption"), move || export(&w3, kind), || {});
    });
}

fn export(w: &Window, kind: ExportKind) {
    // (Asked for before a lock: not written after it.)
    let (w, at) = (w.clone(), w.lock_count());
    glib::spawn_future_local(async move {
        let d = gtk::FileDialog::builder().title(t("Export")).initial_name(kind.file_name()).modal(true).build();
        crate::ui::lock::expect_return();
        let Ok(file) = d.save_future(Some(w.widget())).await else { return };
        if w.locked_since(at) {
            return;
        }
        let Some(path) = file.path() else {
            w.toast(t("Couldn't write the file"));
            return;
        };
        let text = match kind {
            ExportKind::Encrypted => vault::export_encrypted(),
            ExportKind::Plain => vault::export_plain(),
            ExportKind::Links => vault::export_uris(),
        };
        let Some(text) = text else {
            w.toast(t("Couldn't write the file"));
            return;
        };
        let ok = gio::spawn_blocking(move || crate::data::write_atomic(&path, text.as_bytes()).is_ok()).await.unwrap_or(false);
        if ok && kind != ExportKind::Links {
            prefs::update(|p| p.unbacked_changes = false);
        }
        w.toast(if ok { t("Exported") } else { t("Couldn't write the file") });
    });
}

/// "Check a backup": whether a backup or export file opens (with its password when encrypted) and
/// what's in it; nothing is imported or changed.
fn check_backup(w: &Window) {
    let w = w.clone();
    glib::spawn_future_local(async move {
        let Some(path) = crate::ui::add::pick_file(&w, t("Check a backup"), &[]).await else { return };
        let bytes = gio::spawn_blocking(move || {
            let m = std::fs::metadata(&path).ok()?;
            if m.len() > 16 * 1024 * 1024 {
                return None;
            }
            std::fs::read(&path).ok()
        })
        .await
        .ok()
        .flatten();
        let Some(bytes) = bytes else {
            w.toast(t("This file can't be read."));
            return;
        };
        match importers::read(&bytes) {
            Ok(ImportStep::Done(r)) => show_check(&w, Some(r)),
            Ok(ImportStep::NeedsPassword(format, decrypt)) => {
                let (w2, w3) = (w.clone(), w.clone());
                let _ = format;
                crate::ui::add::ask_file_password(&w, format, decrypt, Rc::new(move |r| show_check(&w2, Some(r))), Rc::new(move || show_check(&w3, None)));
            }
            Err(_) => show_check(&w, None),
        }
    });
}

fn show_check(w: &Window, r: Option<ImportResult>) {
    let title = t("Check a backup");
    let Some(r) = r else {
        info(&w.widget().clone(), title, t("This file doesn't open as a backup or export AuthCtrl knows."));
        return;
    };
    let vault_entries = vault::content().entries.clone();
    let in_vault = r.entries.iter().filter(|e| arrange::is_duplicate(&vault_entries, e)).count();
    let not_in_backup = vault_entries.iter().filter(|e| !arrange::is_duplicate(&r.entries, e)).count() as i64;
    let mut text = format!(
        "{}\n{}\n{}\n{}",
        f("It opens: a {format} file.", &[("format", &format_name(r.format))]),
        plural(r.entries.len() as i64, "{n} account", "{n} accounts", &[]),
        plural(r.groups.len() as i64, "{n} group", "{n} groups", &[]),
        f("{n} of {count} are in your vault now.", &[("n", &in_vault), ("count", &r.entries.len())]),
    );
    if not_in_backup > 0 {
        text.push('\n');
        text.push_str(&plural(not_in_backup, "{n} account in your vault isn't in this file.", "{n} accounts in your vault aren't in this file.", &[]));
    }
    if !r.errors.is_empty() {
        text.push('\n');
        text.push_str(&plural(r.errors.len() as i64, "{n} account couldn't be read:", "{n} accounts couldn't be read:", &[]));
    }
    info(&w.widget().clone(), title, &text);
}
