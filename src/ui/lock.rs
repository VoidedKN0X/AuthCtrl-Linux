// SPDX-License-Identifier: GPL-3.0-only
//! Locking and unlocking (AppLock.kt, LockScreens.kt): the first-run set-up of the vault
//! password, the lock screen with password and fingerprint, "Forgot password?", asking for the
//! password again before secrets are shown, and when the app locks again: after the time away
//! chosen in Settings, and when the phone's screen locks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use zeroize::Zeroizing;

use crate::data::{backups, fprint, prefs, vault};
use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

thread_local! {
    static AWAY_SINCE: Cell<i64> = const { Cell::new(0) };
    static EXPECT_AT: Cell<i64> = const { Cell::new(0) };
    static EXEMPT: Cell<bool> = const { Cell::new(false) };
    static TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    /// Goes up every time you come back to the app, so the lock screen offers the fingerprint again.
    static RETURNS: Cell<u32> = const { Cell::new(0) };
}

/// A trip away of at most this long that the app started itself (file picker, browser) doesn't lock.
const EXEMPT_TRIP_MAX: i64 = 5 * 60_000;

/// The app itself opens something else (file picker, browser, the keyring's prompt): that trip
/// doesn't count as leaving, unless you stay away long.
pub fn expect_return() {
    EXPECT_AT.with(|e| e.set(crate::data::boot_ms()));
}

fn cancel_timer() {
    if let Some(id) = TIMER.with(|t| t.borrow_mut().take()) {
        id.remove();
    }
}

fn lock_now() {
    if let Some(w) = Window::current() {
        w.lock();
    }
}

/// The window gained or lost focus: you left AuthCtrl or came back (onBackground/onForeground).
pub fn activity_changed(active: bool) {
    let now = crate::data::boot_ms();
    let timeout = prefs::get().lock_timeout.millis();
    if !active {
        if AWAY_SINCE.with(|a| a.get()) > 0 {
            return;
        }
        AWAY_SINCE.with(|a| a.set(now));
        // Only right after the app opened something itself; leaving later still counts.
        let expect = EXPECT_AT.with(|e| e.replace(0));
        let exempt = expect > 0 && now - expect < 5_000;
        EXEMPT.with(|e| e.set(exempt));
        if !vault::is_open() || timeout < 0 {
            return;
        }
        if timeout == 0 && !exempt {
            // "As soon as you leave": the key is gone while the app is in the background.
            lock_now();
            return;
        }
        let limit = if exempt { timeout.max(EXEMPT_TRIP_MAX) } else { timeout };
        cancel_timer();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(limit as u64), || {
            TIMER.with(|t| t.borrow_mut().take());
            if Window::current().is_some_and(|w| !w.widget().is_active()) {
                lock_now();
            }
        });
        TIMER.with(|t| t.replace(Some(id)));
    } else {
        cancel_timer();
        let since = AWAY_SINCE.with(|a| a.replace(0));
        let exempt = EXEMPT.with(|e| e.replace(false));
        EXPECT_AT.with(|e| e.set(0));
        if since > 0 {
            RETURNS.with(|r| r.set(r.get() + 1));
        }
        // Timers don't run while the phone sleeps: check the time away on the way back too.
        if vault::is_open() && since > 0 && timeout >= 0 {
            let limit = if exempt { timeout.max(EXEMPT_TRIP_MAX) } else { timeout };
            if now - since >= limit {
                lock_now();
                return;
            }
        }
        if !vault::is_open()
            && let Some(w) = Window::current() {
                offer_fingerprint(&w);
            }
    }
}

/// Phosh's lock screen (org.gnome.ScreenSaver ActiveChanged): "Lock when the screen turns off".
pub fn watch_phone_lock() {
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, |c| {
        let Ok(conn) = c else { return };
        #[allow(deprecated)]
        conn.signal_subscribe(None, Some("org.gnome.ScreenSaver"), Some("ActiveChanged"), Some("/org/gnome/ScreenSaver"), None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, params| {
            if params.get::<(bool,)>().is_some_and(|(on,)| on) && prefs::get().lock_on_screen_off && vault::is_open() {
                lock_now();
            }
        });
    });
}

// ---------------------------------------------------------------------------------------- the frame

/// The frame of the lock and set-up screens: the 72 accent badge with the lock, "VKNXWORKS · CTRL",
/// the title and message, then [body].
fn frame(title: &str) -> (gtk::ScrolledWindow, gtk::Label, gtk::Box) {
    let col = vbox(0);
    col.set_margin_start(28);
    col.set_margin_end(28);
    col.set_margin_top(64);
    col.set_margin_bottom(24);
    col.set_halign(gtk::Align::Fill);
    let badge = gtk::Box::builder().css_classes(["lock-badge"]).halign(gtk::Align::Center).build();
    let i = icon("system-lock-screen-symbolic", 30, &[]);
    i.set_hexpand(true);
    badge.append(&i);
    col.append(&badge);
    let brand = gtk::Label::builder().label("VKNXWORKS · CTRL").css_classes(["ctrl-label"]).margin_top(28).build();
    col.append(&brand);
    col.append(&gtk::Label::builder().label(title).wrap(true).justify(gtk::Justification::Center).css_classes(["lock-title"]).margin_top(8).build());
    let msg = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).max_width_chars(40).css_classes(["dim-label"]).margin_top(10).build();
    col.append(&msg);
    let body = vbox(12);
    body.set_margin_top(28);
    col.append(&body);
    let clamp = adw::Clamp::builder().maximum_size(420).child(&col).build();
    let sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    (sw, msg, body)
}

fn set_message(l: &gtk::Label, text: &str, error: bool) {
    l.set_label(text);
    if error {
        l.remove_css_class("dim-label");
        l.add_css_class("error-text");
    } else {
        l.remove_css_class("error-text");
        l.add_css_class("dim-label");
    }
}

fn page(child: &impl IsA<gtk::Widget>, tag: &str) -> adw::NavigationPage {
    let p = adw::NavigationPage::builder().title("AuthCtrl").tag(tag).can_pop(false).child(child).build();
    p.add_css_class("lock-page");
    p
}

// ---------------------------------------------------------------------------------------- set-up

/// First start: choose the vault password (twice), optionally turn on fingerprint unlock.
pub fn setup_page(w: &Window) -> adw::NavigationPage {
    let (sw, msg, body) = frame(t("Protect your codes"));
    let intro = f("Choose a password of at least {n} characters. It encrypts every account in AuthCtrl, its backups and its exports.", &[("n", &vault::PASSWORD_MIN)]);
    set_message(&msg, &intro, false);
    let pw = password_entry(t("New password"));
    let repeat = password_entry(t("Repeat the password"));
    body.append(&pw);
    body.append(&repeat);
    let warning = gtk::Label::builder().label(t("Nobody can recover this password, not even the developer. If you forget it, your codes are gone: keep it somewhere safe.")).wrap(true).justify(gtk::Justification::Center).css_classes(["warning", "caption"]).build();
    body.append(&warning);
    // "Also unlock with fingerprint": only when a fingerprint is set up on the phone.
    let bio_row = hbox(12);
    bio_row.add_css_class("bio-choice");
    bio_row.set_visible(false);
    bio_row.append(&icon("auth-fingerprint-symbolic", 22, &[]));
    let bio_label = gtk::Label::builder().label(t("Also unlock with fingerprint")).xalign(0.0).hexpand(true).wrap(true).build();
    bio_row.append(&bio_label);
    let bio_switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    bio_switch.update_property(&[gtk::accessible::Property::Label(t("Also unlock with fingerprint"))]);
    bio_row.append(&bio_switch);
    body.append(&bio_row);
    let fingers: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    {
        let (row, sw2, fingers) = (bio_row.downgrade(), bio_switch.downgrade(), fingers.clone());
        glib::spawn_future_local(async move {
            if let Some(f) = fprint::fingers().await.filter(|f| !f.is_empty()) {
                fingers.replace(f);
                if let (Some(r), Some(s)) = (row.upgrade(), sw2.upgrade()) {
                    r.set_visible(true);
                    s.set_active(true);
                }
            }
        });
    }
    let create = primary(t("Create the vault"));
    create.set_sensitive(false);
    body.append(&create);
    let working = vbox(8);
    working.set_visible(false);
    working.append(&spinner());
    working.append(&gtk::Label::builder().label(t("Securing the password…")).css_classes(["dim-label", "caption"]).build());
    body.append(&working);

    let update = {
        let (pw, repeat, create) = (pw.downgrade(), repeat.downgrade(), create.downgrade());
        move || {
            if let (Some(p), Some(r), Some(c)) = (pw.upgrade(), repeat.upgrade(), create.upgrade()) {
                c.set_sensitive(!p.text().is_empty() && !r.text().is_empty());
            }
        }
    };
    let busy = Rc::new(Cell::new(false));
    let go: Rc<dyn Fn()> = {
        let (w, pw, repeat, msg, create, working, bio_switch, busy) = (w.clone(), pw.clone(), repeat.clone(), msg.clone(), create.clone(), working.clone(), bio_switch.clone(), busy.clone());
        let intro = intro.clone();
        Rc::new(move || {
            if busy.get() {
                return;
            }
            let p = Zeroizing::new(pw.text().to_string());
            if p.chars().count() < vault::PASSWORD_MIN {
                set_message(&msg, &f("The password needs at least {n} characters", &[("n", &vault::PASSWORD_MIN)]), true);
                return;
            }
            if p.as_str() != repeat.text().as_str() {
                set_message(&msg, t("The two passwords aren't the same"), true);
                return;
            }
            busy.set(true);
            set_message(&msg, &intro, false);
            create.set_visible(false);
            working.set_visible(true);
            pw.set_sensitive(false);
            repeat.set_sensitive(false);
            let use_bio = bio_switch.is_active() && bio_switch.parent().is_some_and(|p| p.is_visible());
            let (w, msg, create, working, busy, pw, repeat) = (w.clone(), msg.clone(), create.clone(), working.clone(), busy.clone(), pw.clone(), repeat.clone());
            glib::spawn_future_local(async move {
                if vault::create(p).await.is_err() {
                    busy.set(false);
                    create.set_visible(true);
                    working.set_visible(false);
                    pw.set_sensitive(true);
                    repeat.set_sensitive(true);
                    set_message(&msg, t("Couldn't create the vault. Is the phone's storage full?"), true);
                    return;
                }
                pw.set_text("");
                repeat.set_text("");
                unlocked(&w);
                if use_bio {
                    enable_biometric(&w, Rc::new(|_| {}));
                }
            });
        })
    };
    {
        let u = update.clone();
        pw.connect_changed(move |_| u());
        let u = update.clone();
        repeat.connect_changed(move |_| u());
    }
    let r2 = repeat.downgrade();
    pw.connect_activate(move |_| {
        if let Some(r) = r2.upgrade() {
            r.grab_focus();
        }
    });
    let g = go.clone();
    repeat.connect_activate(move |_| g());
    let g = go.clone();
    create.connect_clicked(move |_| g());
    page(&sw, "setup")
}

/// After unlocking (or making the vault): the tabs, and the daily backup if one is due.
fn unlocked(w: &Window) {
    AWAY_SINCE.with(|a| a.set(0));
    w.show_home();
    backups::on_unlocked();
}

// ---------------------------------------------------------------------------------------- fingerprint

/// Turns on fingerprint unlock: a fingerprint, then a fingerprint slot in the vault.
pub fn enable_biometric(w: &Window, done: Rc<dyn Fn(bool)>) {
    let w = w.clone();
    glib::spawn_future_local(async move {
        let Some(fingers) = fprint::fingers().await.filter(|f| !f.is_empty()) else {
            w.toast(t("Couldn't turn on fingerprint unlock"));
            done(false);
            return;
        };
        w.toast(t("Touch the sensor to confirm"));
        if !fprint::verify().await {
            w.toast(t("Couldn't turn on fingerprint unlock"));
            done(false);
            return;
        }
        // The keyring may ask to be unlocked in a window of its own.
        expect_return();
        let ok = vault::enable_biometric(fingers).await;
        if !ok {
            w.toast(t("Couldn't turn on fingerprint unlock"));
        }
        done(ok);
    });
}

thread_local! {
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static OFFERED: Cell<(u32, u32)> = const { Cell::new((u32::MAX, u32::MAX)) };
}

/// The fingerprint, offered once per lock and once every time you come back to the lock screen.
fn offer_fingerprint(w: &Window) {
    let key = (w.lock_count(), RETURNS.with(|r| r.get()));
    if OFFERED.with(|o| o.replace(key)) == key {
        return;
    }
    if let Some(f) = LOCK_FINGER.with(|l| l.borrow().clone()) {
        f();
    }
}

thread_local! {
    /// The lock screen's "Use fingerprint" (to offer it automatically).
    static LOCK_FINGER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

// ---------------------------------------------------------------------------------------- the lock screen

/// The lock screen: password, fingerprint and "Forgot password?".
pub fn lock_page(w: &Window) -> adw::NavigationPage {
    let (sw, msg, body) = frame(t("AuthCtrl is locked"));
    let pw = password_entry(t("Password"));
    body.append(&pw);
    let unlock = primary(t("Unlock"));
    unlock.set_sensitive(false);
    body.append(&unlock);
    let finger = gtk::Button::builder().css_classes(["outline-button"]).visible(false).build();
    let fc = hbox(10);
    fc.set_halign(gtk::Align::Center);
    fc.append(&icon("auth-fingerprint-symbolic", 20, &[]));
    fc.append(&gtk::Label::builder().label(t("Use fingerprint")).wrap(true).build());
    finger.set_child(Some(&fc));
    body.append(&finger);
    let checking = spinner();
    checking.set_visible(false);
    body.append(&checking);
    let forgot = gtk::Button::builder().label(t("Forgot password?")).css_classes(["flat", "dim-label"]).halign(gtk::Align::Center).build();
    body.append(&forgot);

    let reminder_due = vault::password_due(prefs::get().password_reminder.days());
    let busy = Rc::new(Cell::new(false));
    let lockout_msg = |ms: i64| f("Too many tries. Try again in {n} s", &[("n", &((ms + 999) / 1000))]);
    let default_msg = move || if reminder_due && vault::biometric_enabled() { t("Time to type your password, so you don't forget it. The fingerprint works again after this.") } else { t("Enter your password to see your codes") };
    let show_state: Rc<dyn Fn()> = {
        let (msg, pw, unlock) = (msg.downgrade(), pw.downgrade(), unlock.downgrade());
        Rc::new(move || {
            let (Some(msg), Some(pw), Some(unlock)) = (msg.upgrade(), pw.upgrade(), unlock.upgrade()) else { return };
            let left = vault::lockout_remaining();
            if left > 0 {
                set_message(&msg, &lockout_msg(left), true);
                pw.set_sensitive(false);
                unlock.set_sensitive(false);
            } else {
                pw.set_sensitive(true);
                unlock.set_sensitive(!pw.text().is_empty());
            }
        })
    };
    // The wait after too many tries counts down, then the field opens again.
    let watch_lockout: Rc<dyn Fn()> = {
        let (show_state, msg) = (show_state.clone(), msg.downgrade());
        Rc::new(move || {
            if vault::lockout_remaining() <= 0 {
                return;
            }
            show_state();
            let (show_state, msg) = (show_state.clone(), msg.clone());
            glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
                let Some(m) = msg.upgrade() else { return glib::ControlFlow::Break };
                show_state();
                if vault::lockout_remaining() <= 0 {
                    set_message(&m, default_msg(), false);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        })
    };
    set_message(&msg, default_msg(), false);
    show_state();
    watch_lockout();

    let opened = {
        let (w, msg) = (w.clone(), msg.clone());
        move |r: vault::UnlockResult| match r {
            vault::UnlockResult::Ok => unlocked(&w),
            vault::UnlockResult::Wrong => set_message(&msg, t("Wrong password"), true),
            // (The last two are only for the fingerprint.)
            vault::UnlockResult::LockedOut | vault::UnlockResult::NoKeyring | vault::UnlockResult::KeyGone => {}
            vault::UnlockResult::Damaged => set_message(&msg, t("The vault file can't be read. It may be damaged."), true),
            vault::UnlockResult::FingersChanged => set_message(&msg, t("A fingerprint was added to the phone, so fingerprint unlock was turned off. Use your password, then turn it on again in Settings."), true),
        }
    };
    let submit: Rc<dyn Fn()> = {
        let (pw, unlock, checking, busy, show_state, watch_lockout, msg, opened) = (pw.clone(), unlock.clone(), checking.clone(), busy.clone(), show_state.clone(), watch_lockout.clone(), msg.clone(), opened.clone());
        Rc::new(move || {
            if busy.get() || pw.text().is_empty() || vault::lockout_remaining() > 0 {
                return;
            }
            busy.set(true);
            let p = Zeroizing::new(pw.text().to_string());
            unlock.set_visible(false);
            checking.set_visible(true);
            pw.set_sensitive(false);
            set_message(&msg, default_msg(), false);
            let (pw, unlock, checking, busy, show_state, watch_lockout, opened) = (pw.clone(), unlock.clone(), checking.clone(), busy.clone(), show_state.clone(), watch_lockout.clone(), opened.clone());
            glib::spawn_future_local(async move {
                // scrypt is slow on purpose (it makes guessing slow too): on a worker thread.
                let r = vault::unlock_with_password(p).await;
                busy.set(false);
                checking.set_visible(false);
                unlock.set_visible(true);
                if r == vault::UnlockResult::Ok {
                    pw.set_text("");
                } else {
                    pw.set_sensitive(true);
                    pw.grab_focus();
                    show_state();
                    watch_lockout();
                }
                opened(r);
            });
        })
    };
    {
        let s = show_state.clone();
        pw.connect_changed(move |_| s());
        let s = submit.clone();
        pw.connect_activate(move |_| s());
        let s = submit.clone();
        unlock.connect_clicked(move |_| s());
    }
    // Fingerprint: shown when it's on, the phone has one, and the password reminder isn't due.
    let ask: Rc<dyn Fn()> = {
        let (busy, checking, msg, opened, finger) = (busy.clone(), checking.clone(), msg.downgrade(), opened.clone(), finger.downgrade());
        Rc::new(move || {
            if busy.get() || ASKING.with(|a| a.get()) || vault::lockout_remaining() > 0 {
                return;
            }
            if !finger.upgrade().is_some_and(|f| f.is_visible()) {
                return;
            }
            ASKING.with(|a| a.set(true));
            if let Some(m) = msg.upgrade() {
                set_message(&m, t("Touch the fingerprint sensor"), false);
            }
            let (busy, checking, msg, opened) = (busy.clone(), checking.clone(), msg.clone(), opened.clone());
            glib::spawn_future_local(async move {
                expect_return();
                let r = vault::unlock_with_biometric().await;
                ASKING.with(|a| a.set(false));
                if busy.get() {
                    return;
                }
                checking.set_visible(false);
                let Some(m) = msg.upgrade() else { return };
                match r {
                    vault::UnlockResult::NoKeyring => set_message(&m, t("Your finger is right, but this phone's keyring isn't answering. Try again, or use your password."), true),
                    vault::UnlockResult::KeyGone => set_message(&m, t("Your finger is right, but the key behind it is gone from this phone's keyring. Use your password, then turn fingerprint unlock off and on in Settings."), true),
                    vault::UnlockResult::Wrong => set_message(&m, t("Couldn't unlock with your fingerprint. Use your password."), true),
                    other => opened(other),
                }
            });
        })
    };
    {
        let a = ask.clone();
        finger.connect_clicked(move |_| a());
    }
    LOCK_FINGER.with(|l| l.replace(Some(ask.clone())));
    if vault::biometric_enabled() && !reminder_due {
        let (finger, w2) = (finger.downgrade(), w.clone());
        glib::spawn_future_local(async move {
            if fprint::available().await
                && let Some(b) = finger.upgrade() {
                    b.set_visible(true);
                    if w2.widget().is_active() {
                        offer_fingerprint(&w2);
                    }
                }
        });
    }
    {
        let (w, msg) = (w.clone(), msg.clone());
        forgot.connect_clicked(move |b| forget_everything(&w, b, &msg));
    }
    let p = page(&sw, "lock");
    p.connect_unrealize(|_| {
        LOCK_FINGER.with(|l| l.replace(None));
    });
    p
}

/// "Forgot password?": the password can't be recovered, so the only way on is a new, empty vault,
/// after a confirmation and the phone's own password (polkit, as ClockCtrl does).
fn forget_everything(w: &Window, anchor: &gtk::Button, _msg: &gtk::Label) {
    let w = w.clone();
    confirm(anchor, t("Start over with an empty vault?"), t("Your password can't be recovered: without it nobody, including you, can open the vault. The only way on is to delete the vault with every account in it and start again. Backups in your backup folder stay, but they need the old password too. If your phone has a screen lock, you'll confirm with it first."), t("Delete everything"), true, move || {
        let w = w.clone();
        glib::spawn_future_local(async move {
            // The phone's own password first (its polkit prompt), so that someone who merely holds
            // the unlocked phone can't delete the vault.
            if !phone_password().await {
                w.toast(t("Couldn't show the screen lock prompt"));
                return;
            }
            vault::wipe().await;
            prefs::reset();
            crate::data::usage::clear();
            w.set_pending_import(None);
            w.set_draft(None);
            w.show_setup();
        });
    });
}

/// Asks for the phone's own password with the system's prompt (polkit, `pkexec /bin/true`). True
/// only when it was given.
async fn phone_password() -> bool {
    // Test builds: CTRL_TEST_PHONE_PASSWORD=ok|no answers instead of the prompt.
    if let Ok(v) = crate::hook!("CTRL_TEST_PHONE_PASSWORD") {
        return v == "ok";
    }
    match gtk::gio::Subprocess::newv(&[std::ffi::OsStr::new("pkexec"), std::ffi::OsStr::new("/bin/true")], gtk::gio::SubprocessFlags::STDOUT_SILENCE | gtk::gio::SubprocessFlags::STDERR_SILENCE) {
        Ok(p) => p.wait_check_future().await.is_ok(),
        Err(_) => false,
    }
}

// ---------------------------------------------------------------------------------------- asking again

/// Asks for the vault password (or a fingerprint) again before secrets are shown or written out in
/// plain text; [on_confirmed] runs once it's confirmed, [on_cancel] when it's not.
pub fn reauth(parent: &impl IsA<gtk::Widget>, title: &str, on_confirmed: impl Fn() + 'static, on_cancel: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), Some(t("Enter your password to confirm it's you.")));
    let b = vbox(10);
    let pw = password_entry(t("Password"));
    b.append(&pw);
    let wrong = label(t("Wrong password"), &["error-text", "caption"]);
    wrong.set_visible(false);
    b.append(&wrong);
    let finger = gtk::Button::builder().css_classes(["flat", "accent-text"]).halign(gtk::Align::Start).visible(false).build();
    let fc = hbox(8);
    fc.append(&icon("auth-fingerprint-symbolic", 18, &[]));
    fc.append(&gtk::Label::new(Some(t("Use fingerprint"))));
    finger.set_child(Some(&fc));
    b.append(&finger);
    let working = spinner();
    working.set_visible(false);
    b.append(&working);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Confirm"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.set_response_enabled("ok", false);
    // The dialog checks the password itself and only closes once it's right.
    d.set_prefer_wide_layout(false);
    let on_confirmed: Rc<dyn Fn()> = Rc::new(on_confirmed);
    let on_cancel: Rc<dyn Fn()> = Rc::new(on_cancel);
    let busy = Rc::new(Cell::new(false));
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
    let check: Rc<dyn Fn()> = {
        let (d2, pw, wrong, working, busy, ok) = (d.downgrade(), pw.clone(), wrong.clone(), working.clone(), busy.clone(), on_confirmed.clone());
        Rc::new(move || {
            if busy.get() || pw.text().is_empty() {
                return;
            }
            busy.set(true);
            working.set_visible(true);
            pw.set_sensitive(false);
            let p = Zeroizing::new(pw.text().to_string());
            let (d2, pw, wrong, working, busy, ok) = (d2.clone(), pw.clone(), wrong.clone(), working.clone(), busy.clone(), ok.clone());
            glib::spawn_future_local(async move {
                let good = vault::check_password(p).await;
                busy.set(false);
                working.set_visible(false);
                pw.set_sensitive(true);
                if good {
                    if let Some(d) = d2.upgrade() {
                        d.set_close_response("done");
                        d.force_close();
                    }
                    ok();
                } else {
                    // Wrong passwords here count towards the wait too: say so when it started.
                    let left = vault::lockout_remaining();
                    wrong.set_label(&if left > 0 { f("Too many tries. Try again in {n} s", &[("n", &((left + 999) / 1000))]) } else { t("Wrong password").to_string() });
                    wrong.set_visible(true);
                    pw.grab_focus();
                }
            });
        })
    };
    {
        let c = check.clone();
        pw.connect_activate(move |_| c());
    }
    {
        let (cancel, check) = (on_cancel.clone(), check.clone());
        d.connect_response(None, move |d, r| match r {
            "ok" => {
                // Stay open until the password is checked.
                d.set_can_close(false);
                check();
                let d = d.clone();
                glib::idle_add_local_once(move || d.set_can_close(true));
            }
            "cancel" => cancel(),
            _ => {}
        });
    }
    d.set_follows_content_size(true);
    if vault::biometric_enabled() {
        let (finger, d2, ok, wrong) = (finger.downgrade(), d.downgrade(), on_confirmed.clone(), wrong.downgrade());
        glib::spawn_future_local(async move {
            if !fprint::available().await {
                return;
            }
            let Some(fb) = finger.upgrade() else { return };
            fb.set_visible(true);
            fb.connect_clicked(move |_| {
                let (d2, ok, wrong) = (d2.clone(), ok.clone(), wrong.clone());
                glib::spawn_future_local(async move {
                    expect_return();
                    if vault::check_biometric().await {
                        if let Some(d) = d2.upgrade() {
                            d.set_close_response("done");
                            d.force_close();
                        }
                        ok();
                    } else if let Some(w) = wrong.upgrade() {
                        w.set_visible(true);
                    }
                });
            });
        });
    }
    d.present(Some(parent));
}

/// Current password, then the new one twice. The vault key stays the same; old backups keep
/// their old password.
pub fn change_password(parent: &impl IsA<gtk::Widget>) {
    let d = adw::AlertDialog::new(Some(t("Change password")), None);
    let b = vbox(10);
    let cur = password_entry(t("Current password"));
    let new = password_entry(t("New password"));
    let rep = password_entry(t("Repeat the password"));
    b.append(&cur);
    b.append(&new);
    b.append(&rep);
    b.append(&label(t("Backups made before keep the old password."), &["dim-label", "caption"]));
    let err = label("", &["error-text", "caption"]);
    err.set_visible(false);
    b.append(&err);
    let working = spinner();
    working.set_visible(false);
    b.append(&working);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.set_response_enabled("ok", false);
    let enable = {
        let (d, cur, new, err) = (d.downgrade(), cur.downgrade(), new.downgrade(), err.downgrade());
        move || {
            if let (Some(d), Some(c), Some(n)) = (d.upgrade(), cur.upgrade(), new.upgrade()) {
                d.set_response_enabled("ok", !c.text().is_empty() && !n.text().is_empty());
            }
            if let Some(e) = err.upgrade() {
                e.set_visible(false);
            }
        }
    };
    for e in [&cur, &new, &rep] {
        let en = enable.clone();
        e.connect_changed(move |_| en());
    }
    // Enter: on to the next field, then save.
    {
        let n2 = new.downgrade();
        cur.connect_activate(move |_| {
            if let Some(n) = n2.upgrade() {
                n.grab_focus();
            }
        });
        let r2 = rep.downgrade();
        new.connect_activate(move |_| {
            if let Some(r) = r2.upgrade() {
                r.grab_focus();
            }
        });
        let d2 = d.downgrade();
        rep.connect_activate(move |_| {
            if let Some(d) = d2.upgrade() {
                d.emit_by_name::<()>("response", &[&"ok"]);
            }
        });
    }
    let busy = Rc::new(Cell::new(false));
    d.connect_response(None, move |d, r| {
        if r != "ok" || busy.get() {
            return;
        }
        d.set_can_close(false);
        let show = |m: &str| {
            err.set_label(m);
            err.set_visible(true);
        };
        let next = Zeroizing::new(new.text().to_string());
        let reopen = |d: &adw::AlertDialog| {
            let d = d.clone();
            glib::idle_add_local_once(move || d.set_can_close(true));
        };
        if next.chars().count() < vault::PASSWORD_MIN {
            show(&f("The password needs at least {n} characters", &[("n", &vault::PASSWORD_MIN)]));
            reopen(d);
            return;
        }
        if next.as_str() != rep.text().as_str() {
            show(t("The two passwords aren't the same"));
            reopen(d);
            return;
        }
        busy.set(true);
        working.set_visible(true);
        let old = Zeroizing::new(cur.text().to_string());
        let (d, err, working, busy) = (d.clone(), err.clone(), working.clone(), busy.clone());
        glib::spawn_future_local(async move {
            let ok = vault::check_password(old).await;
            if !ok {
                busy.set(false);
                working.set_visible(false);
                let left = vault::lockout_remaining();
                err.set_label(&if left > 0 { f("Too many tries. Try again in {n} s", &[("n", &((left + 999) / 1000))]) } else { t("Wrong password").to_string() });
                err.set_visible(true);
                d.set_can_close(true);
                return;
            }
            let saved = vault::change_password(next).await;
            busy.set(false);
            working.set_visible(false);
            d.set_can_close(true);
            if saved {
                d.force_close();
                crate::ui::window::toast(t("Password changed"));
                backups::on_vault_saved();
            } else {
                err.set_label(t("Couldn't save. Is the phone's storage full?"));
                err.set_visible(true);
            }
        });
    });
    d.present(Some(parent));
}
