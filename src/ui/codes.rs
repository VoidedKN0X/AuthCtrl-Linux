// SPDX-License-Identifier: GPL-3.0-only
//! The Codes tab (CodesScreen.kt): every account with its current code and countdown ring, search,
//! groups, sorting, drag-to-reorder, tap to copy or reveal, and the touch-and-hold menu.
//!
//! One clock for the whole list: a tick about once a second, aligned to the second, updates only
//! the rows on screen (codes change on their step, rings move); it stops when the list isn't shown,
//! the window is hidden or the app locks.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use authcore::arrange::{self, NO_GROUP};
use authcore::otp::{self, Entry, OtpType, VaultContent};

use crate::data::prefs::{self, CopyBehavior, SortOrder};
use crate::data::{usage, vault};
use crate::i18n::{f, plural, t};
use crate::ui::ring::Ring;
use crate::ui::widgets::*;
use crate::ui::window::{self, Changed, Window};

/// The letter tiles' colours: the Ctrl series' accent family (Tailwind 400 hues).
const TILE_HUES: usize = 9;

/// Java's String.hashCode (the tile colour is picked as on Android).
fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// The first letter of [title] on a tile coloured by the name (LetterTile).
pub fn letter_tile(title: &str, size: i32) -> gtk::Widget {
    let letter = title.trim().chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "?".into());
    let hue = java_hash(&title.to_lowercase()).rem_euclid(TILE_HUES as i32);
    let l = gtk::Label::builder().label(letter).css_classes(["letter-tile", &format!("hue-{hue}")]).width_request(size).height_request(size).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    if size > 48 {
        l.add_css_class("big");
    }
    l.upcast()
}

/// The entry's own picture, or its first letter on a coloured tile (EntryAvatar).
pub fn avatar(e: &Entry, size: i32, show_icon: bool) -> gtk::Widget {
    let holder = gtk::Box::builder().width_request(size).height_request(size).valign(gtk::Align::Center).css_classes(["avatar-holder"]).build();
    holder.append(&letter_tile(e.title(), size));
    if let (true, Some(icon)) = (show_icon, e.icon.as_ref()) {
        let h = holder.downgrade();
        crate::ui::images::entry_paintable(icon, move |p| {
            let (Some(h), Some(p)) = (h.upgrade(), p) else { return };
            while let Some(c) = h.first_child() {
                h.remove(&c);
            }
            h.append(&crate::ui::images::tile(&p, size));
        });
    }
    holder.upcast()
}

pub fn type_label(t: OtpType) -> &'static str {
    match t {
        OtpType::Totp => crate::i18n::t("TOTP (time)"),
        OtpType::Hotp => crate::i18n::t("HOTP (counter)"),
        OtpType::Steam => "Steam Guard",
        OtpType::Yandex => "Yandex",
        OtpType::Motp => "mOTP",
    }
}

/// Whether a row counts as on screen: y is its top edge below the top of what's in view (negative above
/// it). A little more than what shows is kept up to date, so a slow scroll never meets an old code.
fn on_screen(y: f64, height: f64, page: f64) -> bool {
    const NEAR: f64 = 200.0;
    y < page + NEAR && y + height > -NEAR
}

fn now_ms() -> i64 {
    crate::data::now_ms()
}

/// One account in the list.
struct Row {
    entry: Entry,
    card: gtk::Box,
    code: gtk::Label,
    next: gtk::Label,
    ring: Ring,
    secs: gtk::Label,
    ring_box: gtk::Overlay,
    paused_icon: gtk::Image,
    hotp: gtk::Button,
    handle: gtk::Image,
    /// The step (or counter) the shown code is for.
    step: Cell<i64>,
    code_text: RefCell<Option<String>>,
    next_text: RefCell<Option<String>>,
    /// The second this row was last brought up to date.
    stamp: Cell<i64>,
}

struct Codes {
    w: Window,
    root: gtk::Box,
    list: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    pages: gtk::Stack,
    banners: gtk::Box,
    no_match: gtk::Widget,
    chips: gtk::Box,
    chips_scroll: gtk::ScrolledWindow,
    search: gtk::SearchEntry,
    hint: gtk::Label,
    normal_actions: Vec<gtk::Widget>,
    done: gtk::Button,
    query: RefCell<String>,
    group: RefCell<Option<String>>,
    revealed: RefCell<HashMap<String, i64>>,
    focused: RefCell<Option<String>>,
    focused_at: Cell<i64>,
    reorder: Cell<bool>,
    visible: RefCell<Vec<Entry>>,
    rows: RefCell<Vec<Rc<Row>>>,
    tick: RefCell<Option<glib::SourceId>>,
    ntp_timer: RefCell<Option<glib::SourceId>>,
    auto_time_off: Cell<bool>,
    drag: RefCell<Option<Drag>>,
    pending_tap: RefCell<Option<glib::SourceId>>,
    /// The settings the rows are built with (others only need a refresh).
    shape: RefCell<(SortOrder, bool, bool)>,
}

/// The settings that change how the list is built: the order and the pictures (the rest is drawn
/// on each refresh).
fn list_settings() -> (SortOrder, bool, bool) {
    let p = prefs::get();
    (p.sort_order, p.show_icons, p.highlight_on_tap || p.pause_focused)
}

struct Drag {
    uuid: String,
    start_index: usize,
    /// The finger, from the top of the list's window, and whether it moved yet.
    finger: f64,
    moved: bool,
}

pub fn view(w: &Window) -> gtk::Widget {
    let root = vbox(0);
    let search_btn = square("system-search-symbolic", t("Search"));
    let sort_btn = square("view-sort-descending-symbolic", t("Sort"));
    let add_btn = square("list-add-symbolic", t("Add account"));
    let done = square("object-select-symbolic", t("Done reordering"));
    done.set_visible(false);
    let (head, title) = crate::ui::home::tab_title(w, t("Your codes"), &[search_btn.upcast_ref(), sort_btn.upcast_ref(), add_btn.upcast_ref(), done.upcast_ref()]);
    // (With the keyboard open on a phone on its side the search field stands at the top.)
    crate::ui::room::only_with(w.widget(), &head);
    root.append(&head);
    let hint = gtk::Label::builder().label(t("Touch and hold the handle of an account, then drag it to its new place. Tap the check mark when you're done.")).wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).margin_start(20).margin_end(20).margin_top(4).margin_bottom(4).visible(false).build();
    root.append(&hint);
    let search = gtk::SearchEntry::builder().placeholder_text(t("Service, account or note")).css_classes(["card"]).margin_start(20).margin_end(20).margin_top(4).margin_bottom(4).visible(false).build();
    search.update_property(&[gtk::accessible::Property::Label(t("Search service, account or note"))]);
    crate::ui::hint::fits(&search);
    root.append(&search);
    let chips = hbox(8);
    chips.set_margin_start(20);
    chips.set_margin_end(20);
    let chips_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&chips).margin_top(6).margin_bottom(6).visible(false).build();
    // (Its own box: whether there are groups at all is said by the chips' own visibility.)
    let chips_room = vbox(0);
    chips_room.append(&chips_scroll);
    crate::ui::room::only_with(w.widget(), &chips_room);
    root.append(&chips_room);

    let col = vbox(0);
    col.set_margin_top(4);
    col.set_margin_bottom(100);
    let banners = vbox(0);
    col.append(&banners);
    let no_match = message_view("system-search-symbolic", t("Nothing matches"), None, None);
    no_match.set_visible(false);
    col.append(&no_match);
    let list = vbox(0);
    list.add_css_class("code-list");
    col.append(&list);
    let clamp = adw::Clamp::builder().maximum_size(640).tightening_threshold(600).child(&col).build();
    let scrolled = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    // (A phone on its side leaves little height here: then only the words, right below the field
    // and at its left, beside the tabs and not behind them.)
    let nm = no_match.clone();
    scrolled.vadjustment().connect_page_size_notify(move |a| {
        let (nm, low) = (nm.clone(), a.page_size() < 260.0);
        glib::idle_add_local_once(move || {
            if let Some(tile) = nm.first_child() {
                tile.set_visible(!low);
            }
            nm.set_margin_top(if low { 0 } else { 32 });
            nm.set_margin_start(if low { 20 } else { 32 });
            nm.set_halign(if low { gtk::Align::Start } else { gtk::Align::Center });
        });
    });

    let pages = gtk::Stack::builder().vexpand(true).build();
    pages.add_named(&scrolled, Some("list"));
    let empty_holder = vbox(0);
    // Scrolls: otherwise this page, even hidden, makes the window taller than the phone on its side, and
    // the tabs fall off below.
    let empty_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&empty_holder).build();
    pages.add_named(&empty_scroll, Some("empty"));
    root.append(&pages);

    let c = Rc::new(Codes {
        w: w.clone(),
        root: root.clone(),
        list,
        scrolled: scrolled.clone(),
        pages: pages.clone(),
        banners,
        no_match: no_match.upcast(),
        chips,
        chips_scroll,
        search: search.clone(),
        hint,
        normal_actions: vec![search_btn.clone().upcast(), sort_btn.clone().upcast(), add_btn.clone().upcast()],
        done: done.clone(),
        query: RefCell::new(String::new()),
        group: RefCell::new(None),
        revealed: RefCell::new(HashMap::new()),
        focused: RefCell::new(None),
        focused_at: Cell::new(0),
        reorder: Cell::new(false),
        visible: RefCell::new(vec![]),
        rows: RefCell::new(vec![]),
        tick: RefCell::new(None),
        ntp_timer: RefCell::new(None),
        auto_time_off: Cell::new(false),
        drag: RefCell::new(None),
        pending_tap: RefCell::new(None),
        shape: RefCell::new(list_settings()),
    });

    // The empty state (MessageView), held down for a while: the gold easter egg.
    {
        let wc = Rc::downgrade(&c);
        let add: Box<dyn Fn()> = Box::new(move || {
            if let Some(c) = wc.upgrade() {
                crate::ui::add::add_sheet(&c.w);
            }
        });
        let empty = message_view("authctrl-key-symbolic", t("No accounts yet"), Some(t("Scan the QR code a website shows when you turn on two-factor sign-in, or import your accounts from another app.")), Some((t("Add account"), add)));
        let hold = gtk::GestureLongPress::new();
        hold.set_delay_factor(1.6);
        let w2 = w.clone();
        hold.connect_pressed(move |_, _, _| crate::ui::egg::fire(&w2, Some(t("A clean slate. Nothing to guard yet")), crate::ui::egg::Kind::Gold));
        empty.add_controller(hold);
        empty_holder.append(&empty);
    }
    // Seven quick taps on the title: falling green code.
    {
        let taps = Rc::new(Cell::new((0u32, 0i64)));
        let g = gtk::GestureClick::new();
        let w2 = w.clone();
        g.connect_released(move |_, _, _, _| {
            let now = now_ms();
            let (n, last) = taps.get();
            let n = if now - last <= 600 { n + 1 } else { 1 };
            taps.set((n, now));
            if n >= 7 {
                taps.set((0, 0));
                crate::ui::egg::fire(&w2, Some(t("Every code is just math and the time")), crate::ui::egg::Kind::Matrix);
            }
        });
        title.add_controller(g);
    }

    {
        let wc = Rc::downgrade(&c);
        search_btn.connect_clicked(move |_| {
            if let Some(c) = wc.upgrade() {
                let on = !c.search.is_visible();
                c.search.set_visible(on);
                if on {
                    c.search.grab_focus();
                } else {
                    c.search.set_text("");
                }
            }
        });
        let wc = Rc::downgrade(&c);
        search.connect_search_changed(move |e| {
            if let Some(c) = wc.upgrade() {
                c.query.replace(e.text().to_string());
                c.rebuild();
            }
        });
        let wc = Rc::downgrade(&c);
        sort_btn.connect_clicked(move |b| {
            let Some(_c) = wc.upgrade() else { return };
            let options = SortOrder::ALL.iter().map(|s| (*s, sort_label(*s).to_string())).collect();
            choice_dialog(b, t("Sort"), options, Some(prefs::get().sort_order), |o| {
                prefs::update(|p| p.sort_order = o);
            }, None);
        });
        let w2 = w.clone();
        add_btn.connect_clicked(move |_| crate::ui::add::add_sheet(&w2));
        let wc = Rc::downgrade(&c);
        done.connect_clicked(move |_| {
            if let Some(c) = wc.upgrade() {
                c.set_reorder(false);
            }
        });
    }
    // "Search on open".
    if prefs::get().search_on_open {
        search.set_visible(true);
    }

    // Updates: the vault, the settings and the usage counts.
    {
        let wc = Rc::downgrade(&c);
        window::subscribe(&root, move |ch| {
            let Some(c) = wc.upgrade() else { return };
            match ch {
                Changed::Vault => c.rebuild(),
                // Usage counts only change the usage orders.
                Changed::Usage => {
                    if matches!(prefs::get().sort_order, SortOrder::Usage | SortOrder::LastUsed) {
                        c.rebuild();
                    }
                }
                Changed::Prefs => {
                    let now = list_settings();
                    if *c.shape.borrow() != now {
                        c.shape.replace(now);
                        c.rebuild();
                    } else {
                        c.rebuild_banners(&vault::content());
                        c.refresh_all();
                    }
                }
                Changed::IconPacks => {}
            }
        });
    }
    // The clock: only while the list is on screen and the window visible.
    {
        let wc = Rc::downgrade(&c);
        root.connect_map(move |_| {
            if let Some(c) = wc.upgrade() {
                c.start_tick();
                c.start_ntp_check();
            }
        });
        let wc = Rc::downgrade(&c);
        root.connect_unmap(move |_| {
            if let Some(c) = wc.upgrade() {
                c.stop_tick();
            }
        });
        let wc = Rc::downgrade(&c);
        w.widget().connect_suspended_notify(move |win| {
            let Some(c) = wc.upgrade() else { return };
            if win.is_suspended() {
                c.stop_tick();
            } else if c.root.is_mapped() {
                c.start_tick();
            }
        });
        let wc = Rc::downgrade(&c);
        scrolled.vadjustment().connect_value_changed(move |_| {
            if let Some(c) = wc.upgrade() {
                c.update_visible(false);
            }
        });
    }
    // The state lives as long as the view (tie: dropped when the screen goes).
    let wc = Rc::downgrade(&c);
    crate::ui::release::on_close(&root, move || {
        if let Some(c) = wc.upgrade() {
            c.stop_tick();
            if let Some(id) = c.pending_tap.borrow_mut().take() {
                id.remove();
            }
        }
    });
    CURRENT.with(|cur| cur.replace(Rc::downgrade(&c)));
    let _ = crate::ui::release::tie(&root, c.clone());
    c.rebuild();
    // (Asks for no height itself: with the keyboard open on its side the title, the field and the chips together would
    // keep the window higher than the screen, and the chips would never step aside. With room it changes nothing.)
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vscrollbar_policy(gtk::PolicyType::External).child(&root).build().upcast()
}

thread_local! {
    static CURRENT: RefCell<std::rc::Weak<Codes>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// Test builds: the touch-and-hold menu of the [i]th account in the list.
#[cfg(feature = "testhooks")]
pub fn test_menu(i: usize) {
    if let Some(c) = CURRENT.with(|c| c.borrow().upgrade()) {
        let id = c.visible.borrow().get(i).map(|e| e.uuid.clone());
        if let Some(id) = id {
            c.menu(&id);
        }
    }
}

/// Test builds: a tap on the [i]th account (copy, reveal, focus, as set).
#[cfg(feature = "testhooks")]
pub fn test_tap(i: usize) {
    if let Some(c) = CURRENT.with(|c| c.borrow().upgrade()) {
        let id = c.visible.borrow().get(i).map(|e| e.uuid.clone());
        if let Some(id) = id {
            c.clicked(&id, 1);
        }
    }
}

/// Test builds: reorder mode on or off.
#[cfg(feature = "testhooks")]
pub fn test_reorder(on: bool) {
    if let Some(c) = CURRENT.with(|c| c.borrow().upgrade()) {
        c.set_reorder(on);
    }
}

pub fn sort_label(s: SortOrder) -> &'static str {
    match s {
        SortOrder::Custom => t("Your own order"),
        SortOrder::IssuerAz => t("Service, A to Z"),
        SortOrder::IssuerZa => t("Service, Z to A"),
        SortOrder::AccountAz => t("Account, A to Z"),
        SortOrder::AccountZa => t("Account, Z to A"),
        SortOrder::Usage => t("Most used first"),
        SortOrder::LastUsed => t("Recently used first"),
    }
}

impl Codes {
    fn can_move(&self) -> bool {
        prefs::get().sort_order == SortOrder::Custom && self.query.borrow().trim().is_empty() && self.group.borrow().is_none()
    }

    fn set_reorder(self: &Rc<Self>, on: bool) {
        if self.reorder.replace(on) == on {
            return;
        }
        for a in &self.normal_actions {
            a.set_visible(!on);
        }
        self.done.set_visible(on);
        self.hint.set_visible(on);
        if on {
            self.search.set_visible(false);
        }
        self.rebuild();
    }

    /// The list again: what's in the vault, filtered, searched and sorted.
    fn rebuild(self: &Rc<Self>) {
        let content: Rc<VaultContent> = vault::content();
        let p = prefs::get();
        // A group that was deleted isn't a filter any more.
        let gone = self.group.borrow().as_ref().is_some_and(|g| g != NO_GROUP && !content.groups.iter().any(|x| &x.uuid == g));
        if gone {
            self.group.replace(None);
        }
        if self.reorder.get() && !self.can_move() {
            self.reorder.set(false);
            for a in &self.normal_actions {
                a.set_visible(true);
            }
            self.done.set_visible(false);
            self.hint.set_visible(false);
        }
        let focused_gone = self.focused.borrow().as_ref().is_some_and(|f| !content.entries.iter().any(|e| &e.uuid == f) || (!p.highlight_on_tap && !p.pause_focused));
        if focused_gone {
            self.focused.replace(None);
        }
        let u = usage::get();
        let visible = arrange::visible(&content.entries, &self.query.borrow(), self.group.borrow().as_deref(), p.sort_order.order(), &u.counts, &u.last_used, &content.groups);
        self.visible.replace(visible.clone());
        self.rebuild_chips(&content);
        self.rebuild_banners(&content);
        self.pages.set_visible_child_name(if content.entries.is_empty() { "empty" } else { "list" });
        self.no_match.set_visible(visible.is_empty() && !content.entries.is_empty());
        clear(&self.list);
        let rows: Vec<Rc<Row>> = visible.iter().map(|e| self.make_row(e)).collect();
        for r in &rows {
            self.list.append(&r.card);
        }
        self.rows.replace(rows);
        self.update_visible(true);
    }

    fn rebuild_chips(self: &Rc<Self>, content: &VaultContent) {
        clear(&self.chips);
        let show = !content.groups.is_empty() && !self.reorder.get();
        self.chips_scroll.set_visible(show);
        if !show {
            return;
        }
        let cur = self.group.borrow().clone();
        let chip = |label: &str, id: Option<String>| {
            let b = gtk::ToggleButton::builder().label(label).css_classes(["group-chip"]).active(cur == id).build();
            let wc = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                let Some(c) = wc.upgrade() else { return };
                let now = c.group.borrow().clone();
                // Tapping the chosen chip again shows all.
                c.group.replace(if now == id { None } else { id.clone() });
                glib::idle_add_local_once(move || c.rebuild());
            });
            b
        };
        self.chips.append(&chip(t("All"), None));
        for g in &content.groups {
            self.chips.append(&chip(if g.name.trim().is_empty() { "…" } else { &g.name }, Some(g.uuid.clone())));
        }
        let any_ungrouped = content.entries.iter().any(|e| !e.groups.iter().any(|id| content.groups.iter().any(|g| &g.uuid == id)));
        if any_ungrouped {
            self.chips.append(&chip(t("No group"), Some(NO_GROUP.to_string())));
        }
    }

    fn rebuild_banners(self: &Rc<Self>, content: &VaultContent) {
        clear(&self.banners);
        let p = prefs::get();
        if self.reorder.get() {
            return;
        }
        if p.warn_time_sync && self.auto_time_off.get() {
            let w = self.w.clone();
            self.banners.append(&banner(t("Your phone doesn't set its date and time automatically. Codes depend on the exact time: if the clock is off, they won't work."), "alarm-symbolic", t("Date and time settings"), Box::new(move || open_time_settings(&w)), Box::new(|| {
                prefs::update(|p| p.warn_time_sync = false);
            })));
        }
        let backups_on = p.auto_backup && !p.backup_folder.is_empty();
        if p.backup_reminder && p.unbacked_changes && !backups_on && !content.entries.is_empty() {
            let w = self.w.clone();
            self.banners.append(&banner(t("You changed accounts since your last backup or export, and automatic backups are off."), "authctrl-backup-symbolic", t("Back up"), Box::new(move || w.select_tab("vault")), Box::new(|| {
                prefs::update(|p| p.unbacked_changes = false);
            })));
        }
    }

    fn make_row(self: &Rc<Self>, e: &Entry) -> Rc<Row> {
        let p = prefs::get();
        let card = hbox(14);
        card.add_css_class("code-card");
        card.append(&avatar(e, 44, p.show_icons));
        let mid = vbox(0);
        mid.set_hexpand(true);
        mid.set_valign(gtk::Align::Center);
        let title_row = hbox(6);
        let title = gtk::Label::builder().label(if e.title().trim().is_empty() { "?" } else { e.title() }).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["code-title"]).build();
        title_row.append(&title);
        if e.favorite {
            title_row.append(&icon("starred-symbolic", 14, &["accent-text"]));
        }
        mid.append(&title_row);
        if !e.issuer.trim().is_empty() && !e.name.trim().is_empty() {
            let account = gtk::Label::builder().label(&e.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["code-account"]).build();
            crate::ui::widgets::no_hyphens(&account);
            mid.append(&account);
        }
        // A long code at a large text size wraps at its middle space instead of widening the screen; one of eight letters has
        // no space and goes on in a next line, without a hyphen, which would look like part of the code.
        let code = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["code-readout"]).build();
        let plain = gtk::pango::AttrList::new();
        plain.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
        code.set_attributes(Some(&plain));
        mid.append(&code);
        let next = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["code-next"]).visible(false).build();
        mid.append(&next);
        card.append(&mid);
        // The end of the row: the ring, the pause sign, HOTP's next-code button or the drag handle.
        let ring = Ring::default();
        ring.set_size_request(36, 36);
        let secs = gtk::Label::builder().css_classes(["ring-seconds"]).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let ring_box = gtk::Overlay::builder().child(&ring).width_request(40).height_request(40).valign(gtk::Align::Center).visible(false).build();
        ring_box.add_overlay(&secs);
        card.append(&ring_box);
        let paused_icon = icon("media-playback-pause-symbolic", 20, &["accent-text"]);
        paused_icon.set_size_request(40, 40);
        paused_icon.set_visible(false);
        paused_icon.set_tooltip_text(Some(t("Paused")));
        card.append(&paused_icon);
        let hotp = square("view-refresh-symbolic", t("Next code"));
        hotp.add_css_class("small-square");
        hotp.set_visible(false);
        card.append(&hotp);
        let handle = icon("list-drag-handle-symbolic", 20, &["dim-label", "drag-handle"]);
        handle.set_size_request(44, 44);
        handle.set_visible(false);
        let move_label = f("Move {name}", &[("name", &e.title())]);
        handle.update_property(&[gtk::accessible::Property::Label(&move_label)]);
        card.append(&handle);
        let description = f("{title}, {name}. Tap to copy the code, touch and hold for more", &[("title", &e.title()), ("name", &e.name)]);
        card.update_property(&[gtk::accessible::Property::Label(&description)]);

        let row = Rc::new(Row {
            entry: e.clone(),
            card: card.clone(),
            code,
            next,
            ring,
            secs,
            ring_box,
            paused_icon,
            hotp: hotp.clone(),
            handle: handle.clone(),
            step: Cell::new(i64::MIN),
            code_text: RefCell::new(None),
            next_text: RefCell::new(None),
            stamp: Cell::new(0),
        });

        // Tap, double tap and touch-and-hold.
        let held = Rc::new(Cell::new(false));
        let click = gtk::GestureClick::new();
        click.set_button(0);
        {
            let (wc, uuid, held1) = (Rc::downgrade(self), e.uuid.clone(), held.clone());
            click.connect_pressed(move |_, _, _, _| held1.set(false));
            let held2 = held.clone();
            click.connect_released(move |g, n, _, _| {
                if held2.get() {
                    return;
                }
                let Some(c) = wc.upgrade() else { return };
                if c.reorder.get() {
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                c.clicked(&uuid, n);
            });
        }
        card.add_controller(click);
        let hold = gtk::GestureLongPress::new();
        {
            let (wc, uuid) = (Rc::downgrade(self), e.uuid.clone());
            hold.connect_pressed(move |g, _, _| {
                g.set_state(gtk::EventSequenceState::Claimed);
                held.set(true);
                let Some(c) = wc.upgrade() else { return };
                if c.reorder.get() {
                    return;
                }
                if prefs::get().haptics {
                    crate::app::haptic(crate::haptic::FIRM);
                }
                let c2 = c.clone();
                let uuid = uuid.clone();
                glib::idle_add_local_once(move || c2.menu(&uuid));
            });
        }
        card.add_controller(hold);
        {
            let (wc, uuid) = (Rc::downgrade(self), e.uuid.clone());
            hotp.connect_clicked(move |_| {
                let Some(c) = wc.upgrade() else { return };
                c.save(|v| {
                    let mut v = v.clone();
                    for x in v.entries.iter_mut().filter(|x| x.uuid == uuid) {
                        x.info.counter += 1;
                    }
                    v
                });
            });
        }
        // Drag to reorder (by the handle, in reorder mode).
        let drag = gtk::GestureDrag::new();
        {
            let (wc, uuid) = (Rc::downgrade(self), e.uuid.clone());
            drag.connect_drag_begin(move |g, _, y| {
                let Some(c) = wc.upgrade() else { return };
                if !c.reorder.get() {
                    return;
                }
                g.set_state(gtk::EventSequenceState::Claimed);
                c.drag_begin(&uuid, g, y);
            });
            let wc = Rc::downgrade(self);
            drag.connect_drag_update(move |g, _, _| {
                if let Some(c) = wc.upgrade() {
                    c.drag_update(g);
                }
            });
            let wc = Rc::downgrade(self);
            drag.connect_drag_end(move |_, _, _| {
                if let Some(c) = wc.upgrade() {
                    c.drag_end();
                }
            });
        }
        handle.add_controller(drag);
        row
    }

    /// Brings the rows on screen up to date ([all]: every row, for a rebuilt list).
    /// True when a row whose ring counts down was brought up to date.
    fn update_visible(&self, all: bool) -> bool {
        let mut any = false;
        let now = now_ms();
        let second = now / 1000;
        let p = prefs::get();
        let vadj = self.scrolled.vadjustment();
        let (value, page) = (vadj.value(), vadj.page_size());
        // Places are measured in the whole page, not in the part in view (the scrolled window's own child,
        // whose places already have the scrolling taken off) and hold before the next layout too.
        let content = self.scrolled.child().and_downcast::<gtk::Viewport>().and_then(|v| v.child());
        let rows = self.rows.borrow().clone();
        // Revealed codes go back to dots when their time is up.
        self.revealed.borrow_mut().retain(|_, until| *until > now);
        for r in rows.iter() {
            if !all && r.stamp.get() == second {
                continue;
            }
            let shown = match content.as_ref().and_then(|c| r.card.compute_bounds(c)) {
                Some(b) if b.height() > 0.0 => on_screen(b.y() as f64 - value, b.height() as f64, page),
                // Not laid out yet: the first rows are the ones that will show.
                _ => all,
            };
            if !shown {
                continue;
            }
            r.stamp.set(second);
            self.render(r, now, &p);
            any |= r.ring_box.is_visible();
        }
        any
    }

    fn render(&self, r: &Row, now: i64, p: &prefs::Prefs) {
        let info = &r.entry.info;
        let time_based = info.otp_type.time_based();
        let focused_here = self.focused.borrow().as_deref() == Some(r.entry.uuid.as_str());
        let paused = p.pause_focused && focused_here;
        let at = if paused { self.focused_at.get() } else { now };
        let step = if time_based { otp::step(at / 1000, info.period) } else { info.counter };
        if r.step.get() != step {
            r.step.set(step);
            r.code_text.replace(otp::code(info, at / 1000).ok());
            r.next_text.replace(if time_based { otp::code(info, at / 1000 + info.period as i64).ok() } else { None });
        }
        let hidden = p.tap_to_reveal && self.revealed.borrow().get(&r.entry.uuid).is_none_or(|u| *u < now);
        let code = r.code_text.borrow().clone();
        let shown = match &code {
            None => t("No code").to_string(),
            Some(c) if hidden => {
                let n = c.chars().count();
                let dots = "•".repeat(n);
                if p.group_digits && n >= 6 {
                    let half: String = "•".repeat(n / 2);
                    format!("{half} {}", "•".repeat(n - n / 2))
                } else {
                    dots
                }
            }
            Some(c) if p.group_digits => arrange::grouped(c),
            Some(c) => c.clone(),
        };
        if r.code.label() != shown {
            r.code.set_label(&shown);
        }
        let (secs, fraction) = if time_based { otp::remaining(info, at) } else { (0, 0.0) };
        let warn = time_based && !paused && secs <= 5;
        if warn {
            r.code.add_css_class("warn");
        } else {
            r.code.remove_css_class("warn");
        }
        let next = if p.show_next_code && time_based && !paused && !hidden { r.next_text.borrow().clone() } else { None };
        match next {
            Some(n) => {
                r.next.set_label(&f("Next: {code}", &[("code", &if p.group_digits { arrange::grouped(&n) } else { n.clone() })]));
                r.next.set_visible(true);
            }
            None => r.next.set_visible(false),
        }
        let reorder = self.reorder.get();
        r.handle.set_visible(reorder);
        r.paused_icon.set_visible(!reorder && paused);
        r.ring_box.set_visible(!reorder && !paused && time_based);
        r.hotp.set_visible(!reorder && !paused && !time_based);
        if r.ring_box.is_visible() {
            r.ring.set(fraction, warn);
            let s = secs.to_string();
            if r.secs.label() != s {
                r.secs.set_label(&s);
            }
        }
        let focused = self.focused.borrow().clone();
        let dimmed = p.highlight_on_tap && focused.is_some() && !focused_here;
        r.card.set_opacity(if dimmed { 0.45 } else { 1.0 });
        if p.highlight_on_tap && focused_here {
            r.card.add_css_class("highlighted");
        } else {
            r.card.remove_css_class("highlighted");
        }
    }

    fn start_tick(self: &Rc<Self>) {
        if self.tick.borrow().is_some() || !vault::is_open() {
            return;
        }
        self.update_visible(true);
        self.schedule_tick();
    }

    fn schedule_tick(self: &Rc<Self>) {
        // To the next whole second, so every ring and code moves together.
        let ms = 1000 - (now_ms().rem_euclid(1000)) as u64 + 5;
        let wc = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            let Some(c) = wc.upgrade() else { return };
            c.tick.replace(None);
            if !c.root.is_mapped() || !vault::is_open() || c.w.widget().is_suspended() {
                return;
            }
            if c.update_visible(false) {
                crate::ui::home::page_ticked();
            }
            c.schedule_tick();
        });
        self.tick.replace(Some(id));
    }

    fn stop_tick(&self) {
        if let Some(id) = self.tick.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.ntp_timer.borrow_mut().take() {
            id.remove();
        }
    }

    /// Codes depend on the clock: is the phone's automatic time (NTP) on? Checked every 30 s.
    fn start_ntp_check(self: &Rc<Self>) {
        if self.ntp_timer.borrow().is_some() {
            return;
        }
        let wc = Rc::downgrade(self);
        let check = move || {
            let wc = wc.clone();
            glib::spawn_future_local(async move {
                let off = ntp_off().await;
                let Some(c) = wc.upgrade() else { return };
                if c.auto_time_off.replace(off) != off {
                    c.rebuild_banners(&vault::content());
                }
            });
        };
        check();
        let wc = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(30, move || {
            let Some(c) = wc.upgrade() else { return glib::ControlFlow::Break };
            if !c.root.is_mapped() {
                c.ntp_timer.replace(None);
                return glib::ControlFlow::Break;
            }
            check();
            glib::ControlFlow::Continue
        });
        self.ntp_timer.replace(Some(id));
    }

    fn entry(&self, uuid: &str) -> Option<Entry> {
        vault::content().entries.iter().find(|e| e.uuid == uuid).cloned()
    }

    fn clicked(self: &Rc<Self>, uuid: &str, n: i32) {
        let p = prefs::get();
        if p.copy_behavior == CopyBehavior::DoubleTap {
            if n >= 2 {
                if let Some(id) = self.pending_tap.borrow_mut().take() {
                    id.remove();
                }
                if let Some(e) = self.entry(uuid) {
                    self.copy(&e);
                }
                return;
            }
            // A single tap waits a moment in case a second one follows.
            let (wc, uuid) = (Rc::downgrade(self), uuid.to_string());
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
                if let Some(c) = wc.upgrade() {
                    c.pending_tap.replace(None);
                    c.tap(&uuid);
                }
            });
            if let Some(old) = self.pending_tap.replace(Some(id)) {
                old.remove();
            }
            return;
        }
        if n == 1 {
            self.tap(uuid);
        }
    }

    fn tap(self: &Rc<Self>, uuid: &str) {
        let Some(e) = self.entry(uuid) else { return };
        let p = prefs::get();
        let now = now_ms();
        let focusing = p.highlight_on_tap || p.pause_focused;
        let until = self.revealed.borrow().get(uuid).copied().unwrap_or(0);
        if p.tap_to_reveal && until < now {
            self.revealed.borrow_mut().insert(uuid.to_string(), now + p.reveal_time.millis());
            if focusing {
                self.focused.replace(Some(uuid.to_string()));
                self.focused_at.set(now);
            }
            self.refresh_all();
            return;
        }
        if focusing {
            let same = self.focused.borrow().as_deref() == Some(uuid);
            if same {
                self.focused.replace(None);
            } else {
                self.focused.replace(Some(uuid.to_string()));
                self.focused_at.set(now);
            }
            self.refresh_all();
        }
        if p.copy_behavior == CopyBehavior::Tap {
            self.copy(&e);
        }
    }

    /// Every row again (the focus or a reveal changed).
    fn refresh_all(&self) {
        for r in self.rows.borrow().iter() {
            r.step.set(i64::MIN);
            r.stamp.set(0);
        }
        self.update_visible(true);
    }

    fn copy(self: &Rc<Self>, e: &Entry) {
        let p = prefs::get();
        let focused_here = self.focused.borrow().as_deref() == Some(e.uuid.as_str());
        let at = if p.pause_focused && focused_here { self.focused_at.get() } else { now_ms() };
        let Ok(code) = otp::code(&e.info, at / 1000) else { return };
        crate::ui::clip::copy(&code, p.clipboard_clear.millis());
        usage::used(&e.uuid);
        if p.haptics {
            crate::app::haptic(crate::haptic::FIRM);
        }
        self.w.toast(t("Code copied"));
        if p.minimize_on_copy {
            // "Leave after copying": back to whatever was open before.
            // Phosh doesn't minimise windows: when the window is still in front a moment later, it
            // steps aside (hidden; the launcher brings it back, locked as set).
            let win = self.w.widget().clone();
            win.minimize();
            glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
                if win.is_active() && !win.is_suspended() {
                    win.set_visible(false);
                }
            });
        }
    }

    fn save(self: &Rc<Self>, f: impl FnOnce(&VaultContent) -> VaultContent) {
        if vault::update(f).is_err() {
            self.w.toast(t("Couldn't save. Is the phone's storage full?"));
        }
    }

    /// The touch-and-hold menu (a bottom sheet).
    fn menu(self: &Rc<Self>, uuid: &str) {
        let Some(e) = self.entry(uuid) else { return };
        let visible = self.visible.borrow().clone();
        let index = visible.iter().position(|x| x.uuid == uuid);
        let can_move = self.can_move();
        let u = usage::get();
        let uses = u.counts.get(uuid).copied().unwrap_or(0);
        let last = u.last_used.get(uuid).copied().unwrap_or(0);
        let b = vbox(8);
        b.set_margin_start(12);
        b.set_margin_end(12);
        b.set_margin_bottom(16);
        let head = vbox(2);
        head.set_margin_start(12);
        head.append(&gtk::Label::builder().label(e.title()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-2"]).build());
        if !e.issuer.trim().is_empty() && !e.name.trim().is_empty() {
            let account = gtk::Label::builder().label(&e.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build();
            crate::ui::widgets::no_hyphens(&account);
            head.append(&account);
        }
        b.append(&head);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        b.append(&list);
        let d = sheet(&self.w.widget().clone(), "", &b);
        let close = {
            let d = d.downgrade();
            move || {
                if let Some(d) = d.upgrade() {
                    d.close();
                }
            }
        };
        macro_rules! item {
            ($icon:expr, $title:expr, $sub:expr, $danger:expr, $body:expr) => {{
                let close = close.clone();
                let c = self.clone();
                let e = e.clone();
                let body: Box<dyn Fn(&Rc<Codes>, &Entry)> = Box::new($body);
                sheet_row(&list, $icon, $title, $sub, $danger, move || {
                    close();
                    body(&c, &e);
                });
            }};
        }
        item!("edit-copy-symbolic", t("Copy code"), None, false, |c, e| c.copy(e));
        item!("document-edit-symbolic", t("Edit"), None, false, |c, e| c.w.push(&crate::ui::edit::page(&c.w, Some(e.uuid.clone()))));
        let fav = e.favorite;
        item!(if fav { "non-starred-symbolic" } else { "starred-symbolic" }, if fav { t("Remove from favourites") } else { t("Add to favourites") }, None, false, move |c, e| {
            let id = e.uuid.clone();
            c.save(|v| {
                let mut v = v.clone();
                for x in v.entries.iter_mut().filter(|x| x.uuid == id) {
                    x.favorite = !fav;
                }
                v
            });
        });
        if let (true, Some(i)) = (can_move, index) {
            if i > 0 && visible[i - 1].favorite == e.favorite {
                let target = visible[i - 1].uuid.clone();
                item!("go-up-symbolic", t("Move up"), None, false, move |c, e| {
                    let (id, target) = (e.uuid.clone(), target.clone());
                    c.save(move |v| VaultContent { entries: arrange::move_to(&v.entries, &id, &target), groups: v.groups.clone() });
                });
            }
            if i + 1 < visible.len() && visible[i + 1].favorite == e.favorite {
                let target = visible[i + 1].uuid.clone();
                item!("go-down-symbolic", t("Move down"), None, false, move |c, e| {
                    let (id, target) = (e.uuid.clone(), target.clone());
                    c.save(move |v| VaultContent { entries: arrange::move_to(&v.entries, &id, &target), groups: v.groups.clone() });
                });
            }
        }
        if can_move && visible.len() > 1 {
            item!("list-drag-handle-symbolic", t("Reorder by dragging"), Some(t("Drag accounts to put them in your own order")), false, |c, _| c.set_reorder(true));
        }
        if uses > 0 || last > 0 {
            let sub = plural(uses, "Copied {n} time", "Copied {n} times", &[]);
            item!("authctrl-history-symbolic", t("Reset usage count"), Some(&sub), false, |_, e| usage::reset(&e.uuid));
        }
        item!("authctrl-qr-symbolic", t("Show as QR code"), Some(t("To add this account to another phone or app")), false, |c, e| c.w.push(&crate::ui::transfer::page(&c.w, vec![e.uuid.clone()], false)));
        item!("user-trash-symbolic", t("Delete"), None, true, |c, e| c.confirm_delete(e));
    }

    fn confirm_delete(self: &Rc<Self>, e: &Entry) {
        let c = self.clone();
        let id = e.uuid.clone();
        confirm(&self.w.widget().clone(), &f("Delete {name}?", &[("name", &e.title())]), t("The account is deleted from the vault right away; there is no bin. Make sure two-factor sign-in is turned off on the website, or that you have another way in."), t("Delete"), true, move || {
            usage::reset(&id);
            let id = id.clone();
            c.save(move |v| VaultContent { entries: v.entries.iter().filter(|x| x.uuid != id).cloned().collect(), groups: v.groups.clone() });
        });
    }

    // ---------------------------------------------------------------- drag to reorder

    fn drag_begin(self: &Rc<Self>, uuid: &str, g: &gtk::GestureDrag, y: f64) {
        let rows = self.rows.borrow().clone();
        let Some(i) = rows.iter().position(|r| r.entry.uuid == uuid) else { return };
        let Some(finger) = self.finger(g, y) else { return };
        rows[i].card.add_css_class("dragging");
        if prefs::get().haptics {
            crate::app::haptic(crate::haptic::FIRM);
        }
        self.drag.replace(Some(Drag { uuid: uuid.to_string(), start_index: i, finger, moved: false }));
        // Near the top or bottom edge the list scrolls along, also while the finger keeps still.
        let wc = Rc::downgrade(self);
        self.scrolled.add_tick_callback(move |sc, _| {
            let Some(c) = wc.upgrade() else { return glib::ControlFlow::Break };
            let Some((y, moved)) = c.drag.borrow().as_ref().map(|d| (d.finger, d.moved)) else { return glib::ControlFlow::Break };
            let adj = sc.vadjustment();
            let step = if !moved { 0.0 } else if y < 80.0 { -6.0 } else if y > sc.height() as f64 - 80.0 { 6.0 } else { 0.0 };
            let before = adj.value();
            adj.set_value(before + step);
            if adj.value() != before {
                c.drag_place();
            }
            glib::ControlFlow::Continue
        });
    }

    /// Where the finger is, from the top of the list's window. The handle it went down on moves along with its row and with
    /// the scrolling, so a distance measured on the handle isn't the finger's.
    fn finger(&self, g: &gtk::GestureDrag, y: f64) -> Option<f64> {
        g.widget()?.compute_point(&self.scrolled, &gtk::graphene::Point::new(0.0, y as f32)).map(|p| p.y() as f64)
    }

    fn drag_update(self: &Rc<Self>, g: &gtk::GestureDrag) {
        let Some(y) = g.start_point().zip(g.offset()).and_then(|(start, by)| self.finger(g, start.1 + by.1)) else { return };
        if let Some(d) = self.drag.borrow_mut().as_mut() {
            d.finger = y;
            d.moved = true;
        }
        self.drag_place();
    }

    /// The dragged row goes to where the finger is.
    fn drag_place(self: &Rc<Self>) {
        let Some((uuid, finger)) = self.drag.borrow().as_ref().map(|d| (d.uuid.clone(), d.finger)) else { return };
        let Some(y) = self.scrolled.compute_point(&self.list, &gtk::graphene::Point::new(0.0, finger as f32)).map(|p| p.y() as f64) else { return };
        let rows = self.rows.borrow().clone();
        let Some(from) = rows.iter().position(|r| r.entry.uuid == uuid) else { return };
        let fav = rows[from].entry.favorite;
        let bounds = |i: usize| rows[i].card.compute_bounds(&self.list).map(|b| (b.y() as f64, b.height() as f64));
        // Past the middle of the next or previous account (of the same kind: favourites stay on top).
        let mut to = from;
        if from + 1 < rows.len() && rows[from + 1].entry.favorite == fav
            && let Some((ty, th)) = bounds(from + 1)
                && y > ty + th / 2.0 {
                    to = from + 1;
                }
        if to == from && from > 0 && rows[from - 1].entry.favorite == fav
            && let Some((ty, th)) = bounds(from - 1)
                && y < ty + th / 2.0 {
                    to = from - 1;
                }
        if to != from {
            let mut rows = rows;
            let r = rows.remove(from);
            rows.insert(to, r.clone());
            if to == 0 {
                self.list.reorder_child_after(&r.card, None::<&gtk::Widget>);
            } else {
                self.list.reorder_child_after(&r.card, Some(&rows[to - 1].card));
            }
            self.rows.replace(rows);
        }
    }

    fn drag_end(self: &Rc<Self>) {
        let Some(d) = self.drag.replace(None) else { return };
        let rows = self.rows.borrow().clone();
        for r in &rows {
            r.card.remove_css_class("dragging");
        }
        let Some(end) = rows.iter().position(|r| r.entry.uuid == d.uuid) else { return };
        if end != d.start_index {
            let before = self.visible.borrow().clone();
            let start = d.start_index;
            self.save(move |v| VaultContent { entries: arrange::move_index(&v.entries, &before, start, end), groups: v.groups.clone() });
        }
    }
}

/// A dismissible note above the list (clock not automatic, changes not backed up).
fn banner(text: &str, icon_name: &str, action: &str, on_action: Box<dyn Fn()>, on_dismiss: Box<dyn Fn()>) -> gtk::Box {
    let b = vbox(4);
    b.add_css_class("banner-card");
    let top = hbox(12);
    top.append(&icon(icon_name, 22, &["warning"]));
    let l = label(text, &[]);
    l.set_hexpand(true);
    top.append(&l);
    b.append(&top);
    let buttons = hbox(4);
    buttons.set_halign(gtk::Align::End);
    let dismiss = gtk::Button::builder().label(t("Not now")).css_classes(["flat", "dim-label"]).build();
    dismiss.connect_clicked(move |_| on_dismiss());
    let act = gtk::Button::builder().label(action).css_classes(["flat", "accent-text"]).build();
    for b in [&dismiss, &act] {
        crate::ui::fit::button(b);
    }
    act.connect_clicked(move |_| on_action());
    buttons.append(&dismiss);
    buttons.append(&act);
    b.append(&buttons);
    b
}

/// Whether the phone's automatic time (timedated's NTP) is off. False when it can't be asked.
async fn ntp_off() -> bool {
    let Ok(conn) = gio::bus_get_future(gio::BusType::System).await else { return false };
    let r = conn.call_future(Some("org.freedesktop.timedate1"), "/org/freedesktop/timedate1", "org.freedesktop.DBus.Properties", "Get", Some(&("org.freedesktop.timedate1", "NTP").to_variant()), None, gio::DBusCallFlags::NONE, 3000).await;
    match r {
        Ok(v) => v.child_value(0).as_variant().and_then(|x| x.get::<bool>()).is_some_and(|on| !on),
        Err(_) => false,
    }
}

/// The phone's date and time settings (GNOME Settings, as Phosh uses it).
fn open_time_settings(w: &Window) {
    crate::ui::lock::expect_return();
    match gio::AppInfo::create_from_commandline("gnome-control-center datetime", Some("Settings"), gio::AppInfoCreateFlags::NONE) {
        Ok(app) => {
            if app.launch(&[], gio::AppLaunchContext::NONE).is_err() {
                w.toast(t("Couldn't open the phone's settings"));
            }
        }
        Err(_) => w.toast(t("Couldn't open the phone's settings")),
    }
}

#[cfg(test)]
mod tests {
    use super::on_screen;

    #[test]
    fn rows_count_as_on_screen_wherever_the_list_stands() {
        // 60 rows of 110 px, 800 px in view: at every place the rows in view are the ones brought up to date.
        for scrolled in (0..=5800).step_by(50) {
            for i in 0..60 {
                let y = i as f64 * 110.0 - scrolled as f64;
                let seen = y < 800.0 && y + 110.0 > 0.0;
                let far = !(-310.0..1000.0).contains(&y);
                assert!(!seen || on_screen(y, 110.0, 800.0), "row {i} at {scrolled} is in view");
                assert!(!far || !on_screen(y, 110.0, 800.0), "row {i} at {scrolled} is far away");
            }
        }
    }
}
