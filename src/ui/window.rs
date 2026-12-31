// SPDX-License-Identifier: GPL-3.0-only
//! The window (MainActivity.kt, AppContainer.kt): navigation, toasts, the lock gate (nothing of the
//! app is shown while the vault is locked), links other apps hand over, and a small change bus so
//! screens refresh themselves.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::glib;

use authcore::importers::ImportResult;
use authcore::otp::Entry;

use crate::data::vault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The decrypted vault changed (an edit, unlock, lock).
    Vault,
    Prefs,
    Usage,
    IconPacks,
}

type Listener = dyn Fn(Changed);

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
    /// Weak: each screen keeps its own listener (release::tie), so a closed screen goes with it.
    static LISTENERS: RefCell<Vec<Weak<Listener>>> = const { RefCell::new(Vec::new()) };
}

/// Calls [f] on every change while [owner] (its screen) lives.
pub fn subscribe(owner: &impl IsA<gtk::Widget>, f: impl Fn(Changed) + 'static) {
    let f: Rc<Listener> = Rc::new(f);
    let weak = crate::ui::release::tie(owner, f);
    LISTENERS.with(|l| l.borrow_mut().push(weak));
}

/// Tells every screen that [c] changed.
pub fn changed(c: Changed) {
    // From a copy: a listener may subscribe another, or close its screen.
    let list: Vec<Rc<Listener>> = LISTENERS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|w| w.strong_count() > 0);
        l.iter().filter_map(Weak::upgrade).collect()
    });
    for f in list {
        f(c);
    }
}

/// A short message at the bottom of the window.
pub fn toast(text: &str) {
    if let Some(w) = Window::current() {
        w.toast(text);
    }
}

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    /// Over everything: the easter eggs.
    top: gtk::Overlay,
    /// otpauth:// links handed over, shown once the vault is unlocked.
    links: RefCell<Vec<String>>,
    /// Messages that came while the vault was locked, shown once it's unlocked.
    told: RefCell<Vec<String>>,
    /// Entries a scan, link or file brought in, waiting on the preview screen. Cleared on locking.
    pending_import: RefCell<Option<Rc<ImportResult>>>,
    /// One scanned entry being checked on the edit screen before it's saved. Cleared on locking.
    draft: RefCell<Option<Entry>>,
    /// Goes up every time the app locks.
    lock_count: Cell<u32>,
}

impl Window {
    pub fn new(app: &adw::Application) -> Window {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let top = gtk::Overlay::new();
        top.set_child(Some(&toasts));
        let win = adw::ApplicationWindow::builder().application(app).title("AuthCtrl").default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::cover::install(&win, &top);
        // Typing in a question goes on when the window gets lower or is turned (calm.rs).
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        crate::ui::release::watch(&win, &nav);
        let this = Window(Rc::new(Inner { win, nav, toasts, top, links: RefCell::new(vec![]), told: RefCell::new(vec![]), pending_import: RefCell::new(None), draft: RefCell::new(None), lock_count: Cell::new(0) }));
        this.0.win.connect_is_active_notify(|w| crate::ui::lock::activity_changed(w.is_active()));
        this.0.win.connect_close_request(|_| {
            // Closing locks: the key leaves memory. The app may stay a little longer only to keep a
            // copied code pasteable (clip.rs); opening it again makes a new window.
            vault::close();
            crate::data::backups::on_locked();
            crate::ui::egg::stop_all();
            CURRENT.with(|c| c.replace(None));
            glib::Propagation::Proceed
        });
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    #[cfg_attr(not(feature = "testhooks"), allow(dead_code))]
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn top(&self) -> &gtk::Overlay {
        &self.0.top
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    pub fn present(&self) {
        self.0.win.present();
    }
    pub fn lock_count(&self) -> u32 {
        self.0.lock_count.get()
    }

    /// Messages sit above the floating tab bar while the tabs show, not on it.
    fn lift_toasts(&self) {
        if self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home") {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
    }
    pub fn toast(&self, text: &str) {
        self.lift_toasts();
        let (text, w, at, again) = (text.to_string(), self.clone(), self.lock_count(), Cell::new(false));
        crate::ui::says::say(&self.0.win, &self.0.toasts, move || {
            let toast = message(&text);
            // Made again: its sheet closed. When the app was locked since, the message ends there too.
            if again.replace(true) && w.lock_count() != at {
                let toast = toast.clone();
                glib::idle_add_local_once(move || toast.dismiss());
            }
            toast
        });
    }

    /// A message that isn't lost behind the lock: it shows now, or once the vault is unlocked.
    pub fn tell(&self, text: &str) {
        if vault::is_open() {
            self.toast(text);
        } else {
            self.0.told.borrow_mut().push(text.to_string());
        }
    }

    /// Whether the vault locked since [at] (`lock_count()` when a file window opened): then what was chosen
    /// isn't used, and the page says so.
    pub fn locked_since(&self, at: u32) -> bool {
        let locked = self.lock_count() != at;
        if locked {
            self.tell(crate::i18n::t("AuthCtrl locked while you were choosing, so nothing was done. Choose again."));
        }
        locked
    }

    pub fn set_draft(&self, e: Option<Entry>) {
        self.0.draft.replace(e);
    }
    pub fn take_draft(&self) -> Option<Entry> {
        self.0.draft.borrow().clone()
    }
    pub fn set_pending_import(&self, r: Option<ImportResult>) {
        self.0.pending_import.replace(r.map(Rc::new));
    }
    pub fn pending_import(&self) -> Option<Rc<ImportResult>> {
        self.0.pending_import.borrow().clone()
    }

    /// Shows [pages] instead of everything open now; what was open is freed (release.rs; a
    /// replace doesn't pop, so the pages are handed over here).
    pub fn replace(&self, pages: &[adw::NavigationPage]) {
        let old: Vec<gtk::Widget> = (0..self.0.nav.navigation_stack().n_items()).filter_map(|i| self.0.nav.navigation_stack().item(i).and_downcast::<gtk::Widget>()).collect();
        self.0.nav.replace(pages);
        for w in old {
            crate::ui::release::removed(&w);
        }
        // Nothing takes the focus (a focused field pops up the on-screen keyboard).
        let win = self.0.win.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(w) = win.upgrade() {
                gtk::prelude::GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
            }
        });
    }

    /// The first screen: the set-up before the first vault exists, otherwise the lock screen.
    pub fn start(&self) {
        if !vault::exists() {
            self.replace(&[crate::ui::lock::setup_page(self)]);
        } else if vault::is_open() {
            self.show_home();
        } else {
            self.cover_with_lock();
        }
    }

    /// The vault is open: the tabs, then whatever waited for the unlock.
    pub fn show_home(&self) {
        self.replace(&[crate::ui::home::page(self)]);
        crate::ui::cover::hide(&self.0.win);
        self.tell_unreadable();
        self.run_links();
        for m in self.0.told.take() {
            self.toast(&m);
        }
    }

    /// Says once what of AuthCtrl's own files couldn't be read.
    fn tell_unreadable(&self) {
        use crate::data::{config_dir, data_dir, kept};
        use crate::i18n::t;
        // (Every folder's note is taken, also after the first.)
        let notes = [config_dir(), data_dir()].iter().filter(|d| kept::take_notice(d)).count();
        let mut lines = vec![];
        if kept::has_copy(&config_dir(), "settings.json") {
            lines.push(t("Settings: some are back to how they were at first, and codes are hidden until you tap them. Check when AuthCtrl locks, and the automatic backups."));
        }
        if kept::has_copy(&data_dir(), "usage.json") {
            lines.push(t("How often each code was used: that starts counting again."));
        }
        if kept::has_copy(&data_dir(), "vault-state.json") {
            lines.push(t("Fingerprint unlock: turn it on again if you used it."));
        }
        if notes == 0 || lines.is_empty() {
            return;
        }
        lines.push(t("What couldn't be read was not deleted. Your accounts are all there."));
        let d = adw::AlertDialog::new(Some(t("Something saved couldn't be read")), Some(&lines.join("\n\n")));
        d.add_response("ok", t("OK"));
        d.present(Some(&self.0.win));
    }

    /// A link to show once unlocked (now if unlocked).
    pub fn open_link(&self, link: String) {
        self.0.links.borrow_mut().push(link);
        if vault::is_open() {
            self.run_links();
        }
    }

    fn run_links(&self) {
        let list = self.0.links.take();
        for l in list {
            if l == "authctrl:scan" {
                crate::ui::scan::open(self);
            } else {
                crate::ui::add::open_found(self, &l);
            }
        }
    }

    /// Locks: the key and the decrypted entries leave memory, the lock screen covers everything.
    pub fn lock(&self) {
        if !vault::is_open() {
            return;
        }
        vault::close();
        crate::data::backups::on_locked();
        self.0.pending_import.replace(None);
        self.0.draft.replace(None);
        crate::ui::images::clear();
        self.0.lock_count.set(self.0.lock_count.get() + 1);
        let mut dialog = self.0.win.visible_dialog();
        while let Some(d) = dialog {
            // (Hidden first: its closing would go on once the window is back, over the lock.)
            d.set_visible(false);
            d.force_close();
            dialog = self.0.win.visible_dialog();
        }
        crate::ui::egg::stop(self);
        self.cover_with_lock();
    }

    /// "Forgot password?": back to the set-up screen.
    pub fn show_setup(&self) {
        self.replace(&[crate::ui::lock::setup_page(self)]);
        crate::ui::cover::hide(&self.0.win);
    }

    fn cover_with_lock(&self) {
        crate::ui::cover::show(&self.0.win, &crate::ui::lock::lock_page(self));
        self.replace(&[Self::blank()]);
    }

    /// An empty page under the lock: nothing of the vault is left in the window.
    fn blank() -> adw::NavigationPage {
        adw::NavigationPage::builder().title("AuthCtrl").child(&gtk::Box::new(gtk::Orientation::Vertical, 0)).build()
    }

    /// Back to the tabs, showing [name] ("codes" or "vault").
    pub fn select_tab(&self, name: &str) {
        if let Some(h) = self.0.nav.find_page("home") {
            self.0.nav.pop_to_page(&h);
        }
        crate::ui::home::select_tab(name);
    }
}

/// A message: long text on several lines, never wider than the screen.
fn message(text: &str) -> adw::Toast {
    // A long text wraps (a toast wider than the phone would stick out of the window).
    let toast = adw::Toast::new("");
    // Fewer characters a line when the text is large, or the message is measured wider than the screen,
    // too low for its lines, and the first and last line are cut off.
    let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
    let label = gtk::Label::builder().label(text).wrap(text.chars().count() as i32 > chars).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
    toast.set_custom_title(Some(&label));
    toast.set_timeout(3);
    toast
}
