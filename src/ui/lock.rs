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

pub use crate::data::away::expect_return;
use crate::data::fprint::{self, Answer};
use crate::data::{away, backups, prefs, vault};
use crate::i18n::{f, t};
use crate::ui::cover;
use crate::ui::widgets::*;
use crate::ui::window::Window;

thread_local! {
    static TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static KEYRING: Cell<u32> = const { Cell::new(0) };
    /// Away since the keyring was asked, and not back yet.
    static KEYRING_TRIP: Cell<bool> = const { Cell::new(false) };
}

/// While the phone's keyring is asked for the key: it may want to be unlocked in a window of its own, and only a
/// window that comes in that time isn't leaving. (A pass given beforehand stayed for seconds when none came.)
struct AskingKeyring;

impl AskingKeyring {
    fn new() -> Self {
        KEYRING.with(|k| k.set(k.get() + 1));
        AskingKeyring
    }
}

impl Drop for AskingKeyring {
    fn drop(&mut self) {
        KEYRING.with(|k| k.set(k.get() - 1));
        // Its window is gone soon after the answer. Still away then: you left, and the time counts from now on.
        // (Not for a trip that began later, such as the file chooser after a confirmed question.)
        if KEYRING.with(|k| k.get()) == 0 && KEYRING_TRIP.with(|t| t.get()) {
            glib::timeout_add_local_once(std::time::Duration::from_secs(1), || {
                if KEYRING.with(|k| k.get()) == 0 && KEYRING_TRIP.with(|t| t.replace(false)) {
                    away::here();
                    activity_changed(false);
                }
            });
        }
    }
}

/// A trip away of at most this long that the app started itself (file picker, browser) doesn't lock.
const EXEMPT_TRIP_MAX: i64 = 5 * 60_000;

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

/// "Lock again" in milliseconds; None: only when AuthCtrl restarts.
fn timeout_ms() -> Option<i64> {
    let ms = prefs::get().lock_timeout.millis();
    (ms >= 0).then_some(ms)
}

/// Locks when the time away is up. A trip the app started itself gets its five minutes first.
fn arm(ms: i64) {
    let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms as u64), move || {
        TIMER.with(|t| t.borrow_mut().take());
        if away::must_lock(timeout_ms()) {
            lock_now();
        } else if Window::current().is_some_and(|w| !w.widget().is_active()) && ms < EXEMPT_TRIP_MAX {
            arm(EXEMPT_TRIP_MAX + 1_000);
        }
    });
    TIMER.with(|t| t.replace(Some(id)));
}

/// The window gained or lost focus: you left AuthCtrl or came back (onBackground/onForeground).
pub fn activity_changed(active: bool) {
    if !active {
        if KEYRING.with(|k| k.get()) > 0 {
            expect_return();
            KEYRING_TRIP.with(|t| t.set(true));
        }
        away::left();
        if let (true, Some(ms)) = (vault::is_open(), timeout_ms()) {
            // "As soon as you leave": the key goes while the app is in the background, as soon as it's
            // sure that this isn't a menu opening (data/away.rs).
            cancel_timer();
            arm(ms.max(400) + 50); // (a little later, so the time is surely up by the clock)
        }
        if let Some(w) = Window::current().filter(|_| vault::is_open()) {
            shield_later(&w);
        }
    } else {
        KEYRING_TRIP.with(|t| t.set(false));
        cancel_timer();
        // Timers don't run while the phone sleeps: check the time away on the way back too.
        let expired = vault::is_open() && away::must_lock(timeout_ms());
        away::here();
        if expired {
            lock_now();
        }
        unshield();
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

// ---------------------------------------------------------------------------------------- out of sight

thread_local! {
    static SHIELD: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
}

/// Away from AuthCtrl for a second: the window shows only the app's name, so the overview of open apps
/// shows nothing of the vault. Not a lock. Only where a window fills the screen: with windows side by
/// side you may be reading a code in one and typing it in the other. (A menu opening is much shorter.)
fn shield_later(w: &Window) {
    shield_in_a_second(w, false);
}

/// `own`: a second ago AuthCtrl's own file window was in front.
fn shield_in_a_second(w: &Window, own: bool) {
    unshield_timer();
    if !w.widget().is_maximized() {
        return;
    }
    let id = glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
        SHIELD.with(|s| s.borrow_mut().take());
        let Some(w) = Window::current() else { return };
        // (AuthCtrl's own file window is in front, where the phone has no portal for it: you haven't left. Hidden, it
        // gave the way back to the app, and showing it again then counted as leaving: the vault locked before a file was chosen.)
        if own_window(&w, |o| o.is_active()) {
            return shield_in_a_second(&w, true);
        }
        // (Now it isn't, and neither is the app: something else came over the file window. That is leaving.)
        if let (true, true, false, Some(ms)) = (own, vault::is_open(), w.widget().is_active(), timeout_ms()) {
            away::here();
            away::left();
            cancel_timer();
            arm(ms.max(400) + 50);
        }
        if vault::is_open() && !w.widget().is_active() && !cover::shown(w.widget()) {
            cover::show(w.widget(), &page(&frame("AuthCtrl").0, "away"));
        }
    });
    SHIELD.with(|s| s.replace(Some(id)));
}

/// Whether another window of AuthCtrl's own (GTK's file window) is `so`.
fn own_window(w: &Window, so: impl Fn(&gtk::Window) -> bool) -> bool {
    let main: &gtk::Window = w.widget().upcast_ref();
    gtk::Window::toplevels().iter::<gtk::Widget>().flatten().any(|o| o.downcast::<gtk::Window>().is_ok_and(|o| o != *main && so(&o)))
}

fn unshield_timer() {
    if let Some(id) = SHIELD.with(|s| s.borrow_mut().take()) {
        id.remove();
    }
}

/// Back in AuthCtrl: only when it isn't locked (then the lock is what covers it).
fn unshield() {
    unshield_timer();
    if let Some(w) = Window::current().filter(|w| vault::is_open() && cover::shown(w.widget())) {
        cover::hide(w.widget());
    }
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

/// Back to the message, with the password field right under it: on its side the page is longer than the window, and who had
/// scrolled down to the button saw no "Wrong password". (Once after a try, never from the countdown or for a finger.)
fn to_text(msg: &gtk::Label) {
    if let Some(v) = msg.ancestor(gtk::Viewport::static_type()).and_downcast::<gtk::Viewport>()
        && let (Some(a), Some(b)) = (v.vadjustment(), v.child().and_then(|c| msg.compute_bounds(&c))) {
            a.set_value((b.y() as f64 - 12.0).max(0.0));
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
                to_text(&msg);
                return;
            }
            if p.as_str() != repeat.text().as_str() {
                set_message(&msg, t("The two passwords aren't the same"), true);
                to_text(&msg);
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
                    to_text(&msg);
                    return;
                }
                pw.set_text("");
                repeat.set_text("");
                unlocked(&w);
                if use_bio {
                    enable_biometric(&w, w.lock_count(), || true, Rc::new(|_| {}));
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
    away::here();
    w.show_home();
    // (A file window from before the lock is back in front: again a trip of its own, five minutes at most.)
    if own_window(w, |o| o.is_visible()) {
        expect_return();
    }
    backups::on_unlocked();
}

// ---------------------------------------------------------------------------------------- fingerprint

/// True while the page that shows now stays in front: a question to the reader belongs to that page, and ends with it.
pub fn page_stays(win: &Window) -> impl Fn() -> bool + Clone + 'static {
    let nav = win.nav().clone();
    let page = nav.visible_page();
    move || nav.visible_page() == page
}

/// Turns on fingerprint unlock: a fingerprint, then a fingerprint slot in the vault. Only after the password was typed; it
/// ends when AuthCtrl is locked meanwhile (`at`: the lock count from before the password), or the page isn't there any more (`stays`).
pub fn enable_biometric(w: &Window, at: u32, stays: impl Fn() -> bool + 'static, done: Rc<dyn Fn(bool)>) {
    // (Closed once, the keyring's own password prompt comes back when somebody asks for something that needs it.)
    crate::data::guard::ask_again();
    let w = w.clone();
    glib::spawn_future_local(async move {
        let Some(fingers) = fprint::fingers().await.filter(|f| !f.is_empty()) else {
            w.toast(t("Couldn't turn on fingerprint unlock"));
            done(false);
            return;
        };
        w.toast(t("Touch the sensor to confirm"));
        // (A finger while another window is in front, or after a lock, turns nothing on.)
        let ok = fprint::ask(Some(&fingers), || w.lock_count() == at && w.widget().is_active() && stays()).await == Answer::Match;
        if w.lock_count() != at {
            return done(false);
        }
        if !ok {
            w.toast(t("Couldn't turn on fingerprint unlock"));
            done(false);
            return;
        }
        let ok = {
            let _asking = AskingKeyring::new();
            vault::enable_biometric(fingers, || w.lock_count() == at).await
        };
        if !ok && w.lock_count() == at {
            w.toast(t("Couldn't turn on fingerprint unlock"));
        }
        done(ok);
    });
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
    fc.append(&gtk::Label::builder().label(t("Use fingerprint")).wrap(true).natural_wrap_mode(gtk::NaturalWrapMode::None).build());
    finger.set_child(Some(&fc));
    body.append(&finger);
    let checking = spinner();
    checking.set_visible(false);
    body.append(&checking);
    let forgot = gtk::Button::builder().label(t("Forgot password?")).css_classes(["flat", "dim-label"]).halign(gtk::Align::Center).build();
    crate::ui::fit::button(&forgot);
    body.append(&forgot);

    let reminder_due = vault::password_due(prefs::get().password_reminder.days());
    let busy = Rc::new(Cell::new(false));
    let lockout_msg = |ms: i64| f("Too many tries. Try again in {n} s", &[("n", &((ms + 999) / 1000))]);
    let default_msg = move || if reminder_due && vault::biometric_enabled() { t("Time to type your password, so you don't forget it. The fingerprint works again after this.") } else { t("Enter your password to see your codes") };
    let show_state: Rc<dyn Fn()> = {
        let (msg, pw, unlock, busy) = (msg.downgrade(), pw.downgrade(), unlock.downgrade(), busy.clone());
        Rc::new(move || {
            let (Some(msg), Some(pw), Some(unlock)) = (msg.upgrade(), pw.upgrade(), unlock.upgrade()) else { return };
            let left = vault::lockout_remaining();
            if left > 0 {
                set_message(&msg, &lockout_msg(left), true);
                pw.set_sensitive(false);
                unlock.set_sensitive(false);
            } else {
                pw.set_sensitive(!busy.get());
                unlock.set_sensitive(!busy.get() && !pw.text().is_empty());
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
            vault::UnlockResult::LockedOut | vault::UnlockResult::Left | vault::UnlockResult::NoKeyring | vault::UnlockResult::KeyGone => {}
            vault::UnlockResult::Damaged => set_message(&msg, t("The vault file can't be read. It may be damaged."), true),
        }
    };
    let submit: Rc<dyn Fn()> = {
        let (w, pw, unlock, checking, busy, show_state, watch_lockout, msg, opened, forgot) = (w.clone(), pw.clone(), unlock.clone(), checking.clone(), busy.clone(), show_state.clone(), watch_lockout.clone(), msg.clone(), opened.clone(), forgot.clone());
        Rc::new(move || {
            if busy.get() || pw.text().is_empty() || vault::lockout_remaining() > 0 {
                return;
            }
            busy.set(true);
            forgot.set_sensitive(false);
            let p = Zeroizing::new(pw.text().to_string());
            unlock.set_visible(false);
            checking.set_visible(true);
            pw.set_sensitive(false);
            set_message(&msg, default_msg(), false);
            let (w, pw, unlock, checking, busy, show_state, watch_lockout, msg, opened, forgot) = (w.clone(), pw.clone(), unlock.clone(), checking.clone(), busy.clone(), show_state.clone(), watch_lockout.clone(), msg.clone(), opened.clone(), forgot.clone());
            glib::spawn_future_local(async move {
                // scrypt is slow on purpose (it makes guessing slow too): on a worker thread.
                let r = vault::unlock_with_password(p, || here(&w)).await;
                busy.set(false);
                forgot.set_sensitive(true);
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
                let failed = r != vault::UnlockResult::Ok;
                opened(r);
                if failed {
                    to_text(&msg);
                }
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
    let p = page(&sw, "lock");
    // Fingerprint: shown when it's on, the phone has one, and the password reminder isn't due. Asked for while this
    // page shows in the window in front.
    if vault::biometric_enabled() && !reminder_due {
        let said = Cell::new(false);
        let ask = fprint::offer(&p, fprint::Page {
            fingers: {
                let busy = busy.clone();
                Box::new(move || Some(vault::biometric_fingers()).filter(|_| vault::biometric_enabled() && !busy.get() && vault::lockout_remaining() == 0))
            },
            asking: {
                let (finger, msg, busy) = (finger.downgrade(), msg.downgrade(), busy.clone());
                Box::new(move |on| {
                    let (Some(b), Some(m)) = (finger.upgrade(), msg.upgrade()) else { return };
                    b.set_sensitive(!on);
                    if !b.get_visible() || busy.get() || vault::lockout_remaining() > 0 {
                        return;
                    }
                    if on {
                        said.set(true);
                        set_message(&m, t("Touch the fingerprint sensor"), false);
                    } else if said.replace(false) {
                        set_message(&m, default_msg(), false);
                    }
                })
            },
            answer: {
                let (w, msg, finger, opened, busy) = (w.clone(), msg.downgrade(), finger.downgrade(), opened.clone(), busy.clone());
                Box::new(move |a| {
                    let (Some(m), Some(b)) = (msg.upgrade(), finger.upgrade()) else { return };
                    match a {
                        Answer::Match => {
                            let (w, opened, busy, at) = (w.clone(), opened.clone(), busy.clone(), w.lock_count());
                            glib::spawn_future_local(async move {
                                let r = {
                                    crate::data::guard::ask_again();
                                    let _asking = AskingKeyring::new();
                                    vault::unlock_with_biometric(|| w.lock_count() == at && here(&w) && cover::shown(w.widget()) && vault::lockout_remaining() == 0).await
                                };
                                if busy.get() && r != vault::UnlockResult::Ok {
                                    return;
                                }
                                match r {
                                    vault::UnlockResult::NoKeyring => set_message(&m, t("Your finger is right, but this phone's keyring isn't answering. Try again, or use your password."), true),
                                    vault::UnlockResult::KeyGone => set_message(&m, t("Your finger is right, but the key behind it is gone from this phone's keyring. Use your password, then turn fingerprint unlock off and on in Settings."), true),
                                    other => opened(other),
                                }
                            });
                        }
                        // A fingerprint added or removed since turning this on: the password is needed.
                        Answer::Changed => {
                            b.set_visible(false);
                            glib::spawn_future_local(vault::disable_biometric());
                            if !busy.get() {
                                set_message(&m, t("A fingerprint was added to the phone, so fingerprint unlock was turned off. Use your password, then turn it on again in Settings."), true);
                            }
                        }
                        Answer::Busy | Answer::Left => {}
                        Answer::No => {
                            if b.get_visible() && !busy.get() && vault::lockout_remaining() == 0 {
                                set_message(&m, t("Couldn't unlock with your fingerprint. Use your password."), true);
                            }
                        }
                    }
                })
            },
        });
        finger.connect_clicked(move |_| ask());
        let finger = finger.downgrade();
        glib::spawn_future_local(async move {
            if fprint::available().await
                && let Some(b) = finger.upgrade() {
                    b.set_visible(true);
                }
        });
    }
    {
        let (w, msg, show_state) = (w.clone(), msg.clone(), show_state.clone());
        // Nothing can be typed or tapped here while the phone's own prompt is there.
        let (pw, b, finger) = (pw.downgrade(), forgot.downgrade(), finger.downgrade());
        let asking: Rc<dyn Fn(bool)> = Rc::new(move |on| {
            let (Some(pw), Some(b), Some(finger)) = (pw.upgrade(), b.upgrade(), finger.upgrade()) else { return };
            busy.set(on);
            if on {
                pw.set_text("");
            }
            b.set_sensitive(!on);
            finger.set_sensitive(!on);
            show_state();
        });
        forgot.connect_clicked(move |b| forget_everything(&w, b, &msg, &asking));
    }
    p
}

/// `w` is still AuthCtrl's window (a closed one opens nothing any more).
fn here(w: &Window) -> bool {
    Window::current().is_some_and(|c| c.widget() == w.widget())
}

/// True once the phone's own password was given (its polkit prompt), so that someone who merely holds the unlocked
/// phone can't delete the vault, and AuthCtrl stayed locked all the while.
async fn owner_agrees(w: &Window, msg: &gtk::Label, asking: &dyn Fn(bool)) -> bool {
    let at = w.lock_count();
    // (A finger may have opened it while the question was there.)
    let locked = || !vault::is_open() && w.lock_count() == at && here(w) && msg.is_mapped();
    if !locked() {
        return false;
    }
    asking(true);
    set_message(msg, t("Confirm with your phone's password"), false);
    let yes = phone_password().await;
    asking(false);
    // (Or while the prompt was there; locked again, it asks anew.)
    if !locked() {
        return false;
    }
    if !yes {
        set_message(msg, t("Couldn't confirm it's you. Nothing was deleted."), true);
        to_text(msg);
    }
    yes
}

/// "Forgot password?": the password can't be recovered, so the only way on is a new, empty vault,
/// after a confirmation and the phone's own password (polkit, as ClockCtrl does).
fn forget_everything(w: &Window, anchor: &gtk::Button, msg: &gtk::Label, asking: &Rc<dyn Fn(bool)>) {
    let (w, msg, asking) = (w.clone(), msg.clone(), asking.clone());
    cover::own(|| confirm(anchor, t("Start over with an empty vault?"), t("Your password can't be recovered: without it nobody, including you, can open the vault. The only way on is to delete the vault with every account in it and start again. Backups in your backup folder stay, but they need the old password too. If your phone has a screen lock, you'll confirm with it first."), t("Delete everything"), true, move || {
        let (w, msg, asking) = (w.clone(), msg.clone(), asking.clone());
        glib::spawn_future_local(async move {
            if !owner_agrees(&w, &msg, &*asking).await {
                return;
            }
            crate::data::guard::ask_again();
            if !vault::wipe().await {
                set_message(&msg, t("Not everything could be deleted. Try again."), true);
                to_text(&msg);
                return;
            }
            // (What is left of these holds no accounts: only how AuthCtrl looks, and counts.)
            prefs::reset();
            crate::data::usage::clear();
            w.set_pending_import(None);
            w.set_draft(None);
            w.show_setup();
        });
    }));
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
    crate::ui::fit::button(&finger);
    b.append(&finger);
    let working = spinner();
    working.set_visible(false);
    b.append(&working);
    d.set_extra_child(Some(&b));
    let confirm = dialog_buttons(&d, &b, t("Confirm"));
    d.set_close_response("cancel");
    // The dialog checks the password itself and only closes once it's right.
    d.set_prefer_wide_layout(false);
    // Since the question came up: what was asked for before a lock isn't done after it.
    let at = lock_count();
    let same = move || lock_count() == at && vault::is_open();
    let on_confirmed: Rc<dyn Fn()> = Rc::new(on_confirmed);
    let on_cancel: Rc<dyn Fn()> = Rc::new(on_cancel);
    let busy = Rc::new(Cell::new(false));
    {
        let (confirm, wrong) = (confirm.downgrade(), wrong.downgrade());
        pw.connect_changed(move |e| {
            if let Some(c) = confirm.upgrade() {
                c.set_sensitive(!e.text().is_empty());
            }
            if let Some(w) = wrong.upgrade() {
                w.set_visible(false);
            }
        });
    }
    let check: Rc<dyn Fn()> = {
        let (d2, pw, wrong, working, busy, ok) = (d.downgrade(), pw.downgrade(), wrong.clone(), working.clone(), busy.clone(), on_confirmed.clone());
        Rc::new(move || {
            // Weak: the field keeps this closure, and must be freed (with what was typed) with the dialog.
            let Some(pw) = pw.upgrade() else { return };
            if busy.get() || pw.text().is_empty() {
                return;
            }
            busy.set(true);
            working.set_visible(true);
            pw.set_sensitive(false);
            let p = Zeroizing::new(pw.text().to_string());
            let (d2, pw, wrong, working, busy, ok) = (d2.clone(), pw.clone(), wrong.clone(), working.clone(), busy.clone(), ok.clone());
            glib::spawn_future_local(async move {
                let answer = vault::check_password(p, same).await;
                busy.set(false);
                working.set_visible(false);
                pw.set_sensitive(true);
                if answer == vault::Checked::Right {
                    if let Some(d) = d2.upgrade() {
                        d.set_close_response("done");
                        d.force_close();
                    }
                    ok();
                } else if answer == vault::Checked::Wrong {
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
        confirm.connect_clicked(move |_| check());
        d.connect_response(Some("cancel"), move |_, _| cancel());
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
                    // (For as long as the question is there, in front.)
                    let asked = d2.clone();
                    let front = move || same() && asked.upgrade().is_some_and(|d| d.is_mapped() && d.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active()));
                    let answer = fprint::ask(Some(&vault::biometric_fingers()), front).await;
                    if matches!(answer, Answer::Left | Answer::Busy) {
                        return;
                    }
                    if answer == Answer::Changed {
                        vault::disable_biometric().await;
                    }
                    let right = answer == Answer::Match && {
                        crate::data::guard::ask_again();
                        let _asking = AskingKeyring::new();
                        vault::check_biometric().await
                    };
                    if !same() {
                        return;
                    }
                    if right {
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

fn lock_count() -> u32 {
    Window::current().map_or(0, |w| w.lock_count())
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
    let ok = dialog_buttons(&d, &b, t("Save"));
    let enable = {
        let (ok, cur, new, err) = (ok.downgrade(), cur.downgrade(), new.downgrade(), err.downgrade());
        move || {
            if let (Some(ok), Some(c), Some(n)) = (ok.upgrade(), cur.upgrade(), new.upgrade()) {
                ok.set_sensitive(!c.text().is_empty() && !n.text().is_empty());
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
        let ok = ok.downgrade();
        rep.connect_activate(move |_| {
            if let Some(ok) = ok.upgrade() {
                ok.emit_clicked();
            }
        });
    }
    let busy = Rc::new(Cell::new(false));
    let weak = d.downgrade();
    ok.connect_clicked(move |_| {
        let Some(d) = weak.upgrade() else { return };
        if busy.get() {
            return;
        }
        let show = |m: &str| {
            err.set_label(m);
            err.set_visible(true);
        };
        let next = Zeroizing::new(new.text().to_string());
        if next.chars().count() < vault::PASSWORD_MIN {
            show(&f("The password needs at least {n} characters", &[("n", &vault::PASSWORD_MIN)]));
            return;
        }
        if next.as_str() != rep.text().as_str() {
            show(t("The two passwords aren't the same"));
            return;
        }
        busy.set(true);
        d.set_can_close(false);
        working.set_visible(true);
        let old = Zeroizing::new(cur.text().to_string());
        let (d, err, working, busy) = (d, err.clone(), working.clone(), busy.clone());
        let at = lock_count();
        glib::spawn_future_local(async move {
            let same = || lock_count() == at;
            if vault::check_password(old, same).await != vault::Checked::Right {
                busy.set(false);
                working.set_visible(false);
                let left = vault::lockout_remaining();
                err.set_label(&if left > 0 { f("Too many tries. Try again in {n} s", &[("n", &((left + 999) / 1000))]) } else { t("Wrong password").to_string() });
                err.set_visible(true);
                d.set_can_close(true);
                return;
            }
            let saved = vault::change_password(next, same).await;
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
