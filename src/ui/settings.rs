// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreen.kt), opened from the You page: appearance, the codes, reminders,
//! privacy and security; then the series' settings backup and the phone's link handling.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::prefs::{self, ClipboardClear, CopyBehavior, LockTimeout, PasswordReminder, RevealTime};
use crate::data::{fprint, vault};
use crate::i18n::t;
use crate::ui::widgets::*;
use crate::ui::window::{self, Changed, Window};

const OTPAUTH: &str = "x-scheme-handler/otpauth";

fn theme_label(k: &str) -> String {
    match k {
        "light" => t("Light"),
        "dark" => t("Dark"),
        "black" => t("Black"),
        _ => t("System"),
    }
    .to_string()
}

pub fn page(w: &Window) -> adw::NavigationPage {
    let (sw, col) = page_column(24);
    let body = vbox(0);
    col.append(&body);
    let render: Rc<dyn Fn()> = {
        let (w, body) = (w.clone(), body.downgrade());
        Rc::new(move || {
            if let Some(b) = body.upgrade() {
                fill(&w, &b);
            }
        })
    };
    render();
    {
        let (render, sw) = (render.clone(), sw.downgrade());
        // Only what changes rows' shape (a switch that shows another row, fingerprint on or off).
        let last = std::cell::RefCell::new(shape());
        window::subscribe(&body, move |c| {
            if c == Changed::Prefs {
                let now = shape();
                if *last.borrow() != now {
                    last.replace(now);
                    // (The new rows stand where the old ones stood, not at the top of the page.)
                    let at = sw.upgrade().map(|s| s.vadjustment());
                    let y = at.as_ref().map_or(0.0, |a| a.value());
                    render();
                    if let Some(a) = at {
                        glib::idle_add_local_once(move || a.set_value(y));
                    }
                }
            }
        });
    }
    let _ = crate::ui::release::tie(&body, render);
    // For checking screens on a device: AUTHCTRL_PAGE=settings-end scrolls to the end.
    if crate::hook!("AUTHCTRL_PAGE").is_ok_and(|p| p.ends_with("settings-end")) {
        let sw2 = sw.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
            if let Some(s) = sw2.upgrade() {
                let a = s.vadjustment();
                a.set_value(a.upper());
            }
        });
    }
    sub_page(t("Settings"), &sw, &[])
}

/// What decides which rows there are.
fn shape() -> (bool, bool) {
    (prefs::get().tap_to_reveal, vault::biometric_enabled())
}

fn fill(w: &Window, body: &gtk::Box) {
    clear(body);
    let p = prefs::get();

    let g = group(Some(t("Appearance")), None);
    let themes: Vec<(String, String)> = crate::theme::CHOICES.iter().map(|(k, _)| (k.to_string(), theme_label(k))).collect();
    g.add(&choice_row(t("Theme"), Some("weather-clear-night-symbolic"), themes, p.theme.clone(), |v: String| {
        prefs::update(|p| p.theme = v.clone());
        crate::theme::apply(&v);
    }));
    g.add(&switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("weather-clear-symbolic"), p.system_accent, |on| {
        let p = prefs::update(|p| p.system_accent = on);
        crate::theme::set_options(p.system_accent, p.reduce_transparency);
    }));
    g.add(&switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("view-conceal-symbolic"), p.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.system_accent, p.reduce_transparency);
    }));
    body.append(&g);

    let g = group(Some(t("Codes")), None);
    let copy = vec![(CopyBehavior::Tap, t("Tap to copy").to_string()), (CopyBehavior::DoubleTap, t("Double-tap to copy").to_string()), (CopyBehavior::Never, t("Only from the menu").to_string())];
    g.add(&choice_row(t("Copying"), Some("edit-copy-symbolic"), copy, p.copy_behavior, |v| {
        prefs::update(|p| p.copy_behavior = v);
    }));
    g.add(&switch_row(t("Leave after copying"), Some(t("Go back to the previous app as soon as a code is copied")), Some("window-minimize-symbolic"), p.minimize_on_copy, |on| {
        prefs::update(|p| p.minimize_on_copy = on);
    }));
    g.add(&switch_row(t("Tap to reveal"), Some(t("Codes show as dots until you tap them; a second tap copies")), Some("view-reveal-symbolic"), p.tap_to_reveal, |on| {
        prefs::update(|p| p.tap_to_reveal = on);
    }));
    if p.tap_to_reveal {
        let opts = vec![(RevealTime::Seconds10, t("10 seconds").to_string()), (RevealTime::Seconds30, t("30 seconds").to_string()), (RevealTime::Minute1, t("1 minute").to_string()), (RevealTime::Minutes2, t("2 minutes").to_string())];
        g.add(&choice_row(t("Show revealed codes for"), Some("authctrl-timer-symbolic"), opts, p.reveal_time, |v| {
            prefs::update(|p| p.reveal_time = v);
        }));
    }
    g.add(&switch_row(t("Highlight tapped account"), Some(t("The others are dimmed until you tap it again")), Some("starred-symbolic"), p.highlight_on_tap, |on| {
        prefs::update(|p| p.highlight_on_tap = on);
    }));
    g.add(&switch_row(t("Pause tapped code"), Some(t("A tapped account keeps showing the code it had, until you tap it again")), Some("media-playback-pause-symbolic"), p.pause_focused, |on| {
        prefs::update(|p| p.pause_focused = on);
    }));
    g.add(&switch_row(t("Show the next code"), Some(t("Under the current one, for when it's about to run out")), Some("view-refresh-symbolic"), p.show_next_code, |on| {
        prefs::update(|p| p.show_next_code = on);
    }));
    g.add(&switch_row(t("Split codes in two"), Some(t("123 456 instead of 123456")), Some("view-continuous-symbolic"), p.group_digits, |on| {
        prefs::update(|p| p.group_digits = on);
    }));
    let clear_opts = vec![(ClipboardClear::Never, t("Never").to_string()), (ClipboardClear::Seconds15, t("After 15 seconds").to_string()), (ClipboardClear::Seconds30, t("After 30 seconds").to_string()), (ClipboardClear::Minute1, t("After 1 minute").to_string()), (ClipboardClear::Minutes2, t("After 2 minutes").to_string())];
    g.add(&choice_row(t("Clear copied codes"), Some("edit-paste-symbolic"), clear_opts, p.clipboard_clear, |v| {
        prefs::update(|p| p.clipboard_clear = v);
    }));
    g.add(&switch_row(t("Show pictures"), Some(t("Off: every account shows its letter tile")), Some("image-x-generic-symbolic"), p.show_icons, |on| {
        prefs::update(|p| p.show_icons = on);
    }));
    g.add(&switch_row(t("Vibrate"), Some(t("A short buzz when a code is copied or an account is held")), Some("authctrl-vibration-symbolic"), p.haptics, |on| {
        prefs::update(|p| p.haptics = on);
    }));
    g.add(&switch_row(t("Search on open"), Some(t("The search field is open when AuthCtrl starts")), Some("system-search-symbolic"), p.search_on_open, |on| {
        prefs::update(|p| p.search_on_open = on);
    }));
    body.append(&g);

    let g = group(Some(t("Reminders")), None);
    g.add(&switch_row(t("Warn about the clock"), Some(t("When the phone doesn't set its time automatically")), Some("alarm-symbolic"), p.warn_time_sync, |on| {
        prefs::update(|p| p.warn_time_sync = on);
    }));
    g.add(&switch_row(t("Backup reminder"), Some(t("When automatic backups are off and changes aren't in a backup or export yet")), Some("authctrl-backup-symbolic"), p.backup_reminder, |on| {
        prefs::update(|p| p.backup_reminder = on);
    }));
    body.append(&g);

    body.append(&security_group(w, &p));
    body.append(&backup_group(w, body));
    body.append(&phosh_group());
}

/// Privacy and security: password, fingerprint, when to lock, the password reminder.
fn security_group(w: &Window, p: &prefs::Prefs) -> adw::PreferencesGroup {
    let g = group(Some(t("Privacy and security")), Some(t("The vault is always encrypted: AES-256-GCM, with a key from your password (scrypt) and optionally your fingerprint. AuthCtrl has no internet access at all.")));
    let w2 = w.clone();
    g.add(&nav_row(t("Change password"), Some(t("For the vault, new backups and exports")), Some("authctrl-password-symbolic"), move || crate::ui::lock::change_password(w2.widget())));
    let bio_on = vault::biometric_enabled();
    let bio = switch_row(t("Unlock with fingerprint"), Some(if bio_on { t("Adding or removing a fingerprint on the phone turns it off") } else { t("This phone has no fingerprint set up") }), Some("auth-fingerprint-symbolic"), bio_on, |_| {});
    bio.set_sensitive(bio_on);
    {
        // Only when fprintd has a reader with a finger set up.
        let b = bio.downgrade();
        glib::spawn_future_local(async move {
            if fprint::available().await
                && let Some(b) = b.upgrade() {
                    b.set_sensitive(true);
                    b.set_subtitle(&esc(t("Adding or removing a fingerprint on the phone turns it off")));
                }
        });
    }
    {
        let w = w.clone();
        bio.connect_active_notify(move |r| {
            if r.widget_name() == "quiet" {
                return;
            }
            if r.is_active() {
                // Only who knows the password decides that a finger opens AuthCtrl.
                let rw = r.downgrade();
                let done: Rc<dyn Fn(bool)> = Rc::new(move |ok| {
                    if let Some(r) = rw.upgrade() {
                        set_quietly(&r, ok);
                    }
                });
                let (w2, no, at, stays) = (w.clone(), done.clone(), w.lock_count(), crate::ui::lock::page_stays(&w));
                crate::ui::lock::reauth(w.widget(), t("Unlock with fingerprint"), move || crate::ui::lock::enable_biometric(&w2, at, stays.clone(), done.clone()), move || no(false));
            } else {
                glib::spawn_future_local(vault::disable_biometric());
            }
        });
    }
    g.add(&bio);
    let lock_opts = vec![
        (LockTimeout::Immediately, t("As soon as you leave the app").to_string()),
        (LockTimeout::Minute1, t("After 1 minute away").to_string()),
        (LockTimeout::Minutes5, t("After 5 minutes away").to_string()),
        (LockTimeout::Minutes15, t("After 15 minutes away").to_string()),
        (LockTimeout::Hour1, t("After 1 hour away").to_string()),
        (LockTimeout::Restart, t("Only when the app restarts").to_string()),
    ];
    g.add(&choice_row(t("Lock again"), Some("authctrl-timer-symbolic"), lock_opts, p.lock_timeout, |v| {
        prefs::update(|p| p.lock_timeout = v);
    }));
    g.add(&switch_row(t("Lock when the screen turns off"), Some(t("Whatever the time set above")), Some("system-lock-screen-symbolic"), p.lock_on_screen_off, |on| {
        prefs::update(|p| p.lock_on_screen_off = on);
    }));
    let rem = vec![(PasswordReminder::Off, t("Never").to_string()), (PasswordReminder::Weekly, t("Every week").to_string()), (PasswordReminder::TwoWeeks, t("Every two weeks").to_string()), (PasswordReminder::Monthly, t("Every month").to_string())];
    g.add(&choice_row(t("Ask for the password"), Some("dialog-password-symbolic"), rem, p.password_reminder, |v| {
        prefs::update(|p| p.password_reminder = v);
    }));
    g
}

/// The series' settings backup: AuthCtrl's settings only, never the vault.
fn backup_group(w: &Window, body: &gtk::Box) -> adw::PreferencesGroup {
    let g = group(Some(t("Settings backup")), Some(t("Only AuthCtrl's settings, never your accounts or your password.")));
    let w2 = w.clone();
    g.add(&action_row(t("Back up settings"), Some(t("Save AuthCtrl's settings to a file")), Some("document-save-symbolic"), move || {
        let w = w2.clone();
        glib::spawn_future_local(async move {
            let d = gtk::FileDialog::builder().title(t("Back up settings")).initial_name("authctrl-settings.json").modal(true).build();
            crate::ui::lock::expect_return();
            let Ok(file) = d.save_future(Some(w.widget())).await else { return };
            let Some(path) = file.path() else { return };
            let text = prefs::export();
            let ok = gio::spawn_blocking(move || crate::data::write_atomic(&path, text.as_bytes()).is_ok()).await.unwrap_or(false);
            // (Only settings: also written when the vault locked meanwhile.)
            w.tell(if ok { t("Settings saved") } else { t("Couldn't write the file") });
        });
    }));
    let (w2, body) = (w.clone(), body.downgrade());
    g.add(&action_row(t("Restore settings"), Some(t("From an AuthCtrl settings backup")), Some("document-open-symbolic"), move || {
        let (w, body) = (w2.clone(), body.clone());
        glib::spawn_future_local(async move {
            let Some(path) = crate::ui::add::pick_file(&w, t("Restore settings"), &[]).await else { return };
            let text = gio::spawn_blocking(move || std::fs::read(&path).ok().filter(|b| b.len() < 1024 * 1024).and_then(|b| String::from_utf8(b).ok())).await.ok().flatten();
            match text.map(|t| prefs::import(&t)) {
                Some(Ok(p)) => {
                    crate::theme::apply(&p.theme);
                    crate::theme::set_options(p.system_accent, p.reduce_transparency);
                    // (The page showed the old choices until it was opened again.)
                    if let Some(b) = body.upgrade() {
                        let at = b.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>().map(|s| s.vadjustment());
                        let y = at.as_ref().map_or(0.0, |a| a.value());
                        fill(&w, &b);
                        if let Some(a) = at {
                            glib::idle_add_local_once(move || a.set_value(y));
                        }
                    }
                    w.toast(t("Settings restored"));
                }
                Some(Err(e)) => w.toast(&e),
                None => w.toast(t("This file can't be read.")),
            }
        });
    }));
    g
}

fn is_default_handler() -> bool {
    gio::AppInfo::default_for_type(OTPAUTH, false).and_then(|a| a.id()).is_some_and(|id| id.as_str() == format!("{}.desktop", crate::app_id()))
}

/// Opening otpauth:// links: AuthCtrl can be the app for them, as on Android.
fn phosh_group() -> adw::PreferencesGroup {
    let g = group(Some(t("Phone")), Some(t("Links to add an account (otpauth://) on websites and in other apps open in AuthCtrl.")));
    let r = switch_row(t("Open otpauth links with AuthCtrl"), None, Some("insert-link-symbolic"), is_default_handler(), |on| {
        let id = format!("{}.desktop", crate::app_id());
        if on {
            if let Some(app) = gio::AppInfo::all().into_iter().find(|a| a.id().as_deref() == Some(id.as_str())) {
                for mime in [OTPAUTH, "x-scheme-handler/otpauth-migration", "x-scheme-handler/motp"] {
                    let _ = app.set_as_default_for_type(mime);
                }
            }
        } else {
            gio::AppInfo::reset_type_associations(OTPAUTH);
        }
    });
    g.add(&r);
    g
}
