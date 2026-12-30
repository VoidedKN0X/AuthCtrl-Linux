// SPDX-License-Identifier: GPL-3.0-only
//! AuthCtrl for Linux phones: an offline two-factor authenticator with an encrypted vault in the
//! Aegis format, on GTK4/libadwaita. It never goes online.
//!
//!   authctrl                    open the app
//!   authctrl --scan             open the QR scanner (after unlocking)
//!   authctrl otpauth://…        add the account in a link (after unlocking)

/// A test or debug hook from the environment (`AUTHCTRL_TAB`, …): only in builds with the
/// `testhooks` feature; release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod plain;
mod app;
mod camera;
mod data;
mod haptic;
mod picsize;
mod plain_svg;
mod i18n;
mod theme;
mod ui;

use std::cell::RefCell;

use adw::prelude::*;
use gtk::{gio, glib};

/// AUTHCTRL_TEST=1 (test builds): a separate instance with its own app id, folders and keyring
/// items (authctrl-test); it never touches the AuthCtrl you use.
pub fn test_mode() -> bool {
    if !cfg!(feature = "testhooks") {
        return false;
    }
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| crate::hook!("AUTHCTRL_TEST").is_ok())
}

/// The application id (also the keyring items' "application" attribute).
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.AuthCtrl.Test" } else { "com.vknxworks.AuthCtrl" }
}

const RES: &str = "/com/vknxworks/AuthCtrl";

thread_local! {
    /// What the command line asked for, done once the window exists.
    static START: RefCell<Option<&'static str>> = const { RefCell::new(None) };
}

fn startup(app: &adw::Application) {
    app::set(app);
    lock_with_the_phone();
    let p = data::prefs::get();
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_resource_path(&format!("{RES}/icons"));
    }
    theme::init(RES, &p.theme, p.system_accent, p.reduce_transparency);
    #[cfg(feature = "testhooks")]
    ui::soak::font("AUTHCTRL_TEST_FONT");
    let win = ui::window::Window::new(app);
    win.start();
    ui::lock::watch_phone_lock();
    glib::spawn_future_local(data::iconstore::load());

    let scan = gio::SimpleAction::new("scan", None);
    scan.connect_activate(|_, _| {
        if let Some(w) = ui::window::Window::current() {
            w.present();
            w.open_link("authctrl:scan".into());
        }
    });
    app.add_action(&scan);
    let lock = gio::SimpleAction::new("lock", None);
    lock.connect_activate(|_, _| {
        if let Some(w) = ui::window::Window::current() {
            w.lock();
        }
    });
    app.add_action(&lock);
    let quit = gio::SimpleAction::new("quit", None);
    let a = app.clone();
    quit.connect_activate(move |_, _| a.quit());
    app.add_action(&quit);
    app.set_accels_for_action("app.lock", &["<Control>l"]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    #[cfg(feature = "testhooks")]
    ui::testing::start(&win);
}

fn activate(app: &adw::Application) {
    // The window was closed while the app stayed (a copied code waiting to be cleared): a new one.
    if ui::window::Window::current().is_none() {
        let w = ui::window::Window::new(app);
        w.start();
    }
    let Some(w) = ui::window::Window::current() else { return };
    w.present();
    if let Some("scan") = START.with(|s| s.borrow_mut().take()) {
        w.open_link("authctrl:scan".into());
    }
}

unsafe extern "C" {
    fn setrlimit(resource: std::ffi::c_int, rlim: *const [u64; 2]) -> std::ffi::c_int;
}

/// No core dumps: one would hold the vault key and the codes on screen (the core size limit is 0;
/// systemd-coredump then logs a crash without storing memory). As guard.rs does in the other Ctrl
/// apps; the "not dumpable" flag is left alone because the desktop portal refuses such an app.
fn harden_process() {
    const RLIMIT_CORE: std::ffi::c_int = 4;
    unsafe {
        setrlimit(RLIMIT_CORE, &[0u64, 0u64]);
    }
}

/// Locks the vault when the phone locks its screen or is about to sleep (the login service's Lock
/// and PrepareForSleep signals and the shell's screen saver), whatever the "lock after" time is.
fn lock_with_the_phone() {
    fn lock_now() {
        match ui::window::Window::current() {
            Some(w) => w.lock(),
            None => data::vault::close(),
        }
    }
    gio::bus_get(gio::BusType::System, gio::Cancellable::NONE, |conn| {
        let Ok(conn) = conn else { return };
        #[allow(deprecated)]
        conn.signal_subscribe(Some("org.freedesktop.login1"), Some("org.freedesktop.login1.Manager"), Some("PrepareForSleep"), Some("/org/freedesktop/login1"), None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, p| {
            if p.get::<(bool,)>().is_some_and(|(going,)| going) {
                lock_now();
            }
        });
        #[allow(deprecated)]
        conn.signal_subscribe(Some("org.freedesktop.login1"), Some("org.freedesktop.login1.Session"), Some("Lock"), None, None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, _| lock_now());
        std::mem::forget(conn);
    });
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, |conn| {
        let Ok(conn) = conn else { return };
        #[allow(deprecated)]
        conn.signal_subscribe(None, Some("org.gnome.ScreenSaver"), Some("ActiveChanged"), Some("/org/gnome/ScreenSaver"), None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, p| {
            if p.get::<(bool,)>().is_some_and(|(active,)| active) {
                lock_now();
            }
        });
        std::mem::forget(conn);
    });
}

fn main() -> glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    harden_process();
    let mut args: Vec<String> = std::env::args().collect();
    gio::resources_register_include!("authctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(startup);
    app.connect_activate(activate);
    // otpauth://, otpauth-migration:// and motp:// links from the browser or another app.
    app.connect_open(|app, files, _| {
        activate(app);
        if let Some(w) = ui::window::Window::current() {
            for f in files {
                let uri = f.uri().to_string();
                if authcore::uri::is_otp_uri(&uri) || authcore::uri::is_migration_uri(&uri) {
                    w.open_link(uri);
                }
            }
        }
    });
    if let Some(i) = args.iter().position(|a| a == "--scan") {
        args.remove(i);
        if app.register(gio::Cancellable::NONE).is_ok() && app.is_remote() {
            app.activate_action("scan", None);
            return glib::ExitCode::SUCCESS;
        }
        START.with(|s| s.replace(Some("scan")));
    }
    app.run_with_args(&args)
}
