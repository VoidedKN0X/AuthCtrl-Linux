// SPDX-License-Identifier: GPL-3.0-only
//! Test builds only (`testhooks` feature): synthetic vaults and hooks to open every screen on a
//! device without typing. Never in release builds.
//!
//! - `AUTHCTRL_TEST=1`: a separate instance (app id com.vknxworks.AuthCtrl.Test, own folders).
//! - `AUTHCTRL_TEST_SEED=<n>`: with no vault yet, makes one (password `AUTHCTRL_TEST_UNLOCK`) with
//!   n made-up accounts of every type, some favourites, two groups.
//! - `AUTHCTRL_TEST_UNLOCK=<password>`: unlocks at start.
//! - `AUTHCTRL_TAB=codes|vault`, `AUTHCTRL_PAGE=<step>;<step>…` (1.2 s apart): you, settings,
//!   settings-end, groups, iconpacks, add, sort, new, edit:<n>, menu:<n>, qr:<n>, qr-all, google,
//!   import:<path>, picture:<path>, link:<otpauth link>, reauth, password, egg-matrix, egg-gold,
//!   lock, search, reorder, reveal:<n>, scan.
//! - `AUTHCTRL_TEST_SOAK=<s>` / `AUTHCTRL_TEST_FONT=1.25`: soak.rs.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use zeroize::Zeroizing;

use authcore::codec::hex;
use authcore::otp::{Algo, Entry, Group, OtpInfo, OtpType, VaultContent, new_uuid};

use crate::data::vault;
use crate::ui::window::Window;

fn password() -> String {
    crate::hook!("AUTHCTRL_TEST_UNLOCK").unwrap_or_else(|_| "test-password".into())
}

/// Made-up accounts (no real service secrets).
pub fn synthetic(n: usize) -> VaultContent {
    let work = Group { uuid: new_uuid(), name: "Work".into() };
    let home = Group { uuid: new_uuid(), name: "Home".into() };
    let names = ["Example", "Nimbus Mail", "Harbor Bank", "Pixel Forge", "Orbit Cloud", "Quartz Shop", "Lumen Notes", "Cedar Games", "Atlas Maps", "Willow Chat", "Ember Code", "Delta Drive"];
    let mut entries = Vec::new();
    for i in 0..n {
        let mut secret = vec![0u8; 20];
        for (k, b) in secret.iter_mut().enumerate() {
            *b = (i * 31 + k * 7) as u8;
        }
        let info = match i % 9 {
            3 => OtpInfo::full(OtpType::Hotp, secret, Algo::Sha1, 6, 30, i as i64, None),
            5 => OtpInfo::full(OtpType::Steam, secret, Algo::Sha1, 5, 30, 0, None),
            6 => OtpInfo::full(OtpType::Yandex, secret[..16].to_vec(), Algo::Sha256, 8, 30, 0, Some("1234".into())),
            7 => OtpInfo::full(OtpType::Motp, hex::decode("e3152afee62599c8").unwrap_or_default(), Algo::Md5, 6, 10, 0, Some("1234".into())),
            8 => OtpInfo::full(OtpType::Totp, secret, Algo::Sha256, 8, 60, 0, None),
            _ => OtpInfo::new(OtpType::Totp, secret),
        };
        let issuer = format!("{}{}", names[i % names.len()], if i >= names.len() { format!(" {}", i / names.len() + 1) } else { String::new() });
        let mut e = Entry::new(&format!("alex{i}@example.com"), &issuer, info);
        e.favorite = i % 7 == 2;
        e.groups = match i % 4 {
            0 => vec![work.uuid.clone()],
            1 => vec![home.uuid.clone()],
            _ => vec![],
        };
        if i % 5 == 4 {
            e.note = "Recovery codes are in the drawer".into();
        }
        entries.push(e);
    }
    VaultContent { entries, groups: vec![work, home] }
}

pub fn start(w: &Window) {
    if !crate::test_mode() {
        return;
    }
    let w = w.clone();
    shots(&w);
    frame_count(&w);
    glib::spawn_future_local(async move {
        if let Some(n) = crate::hook!("AUTHCTRL_TEST_SEED").ok().and_then(|v| v.parse::<usize>().ok())
            && !vault::exists() && vault::create(Zeroizing::new(password())).await.is_ok() {
                let content = synthetic(n);
                let _ = vault::update(move |_| content);
                crate::data::prefs::update(|p| p.unbacked_changes = false);
                w.show_home();
            }
        if crate::hook!("AUTHCTRL_TEST_UNLOCK").is_ok() && vault::exists() && !vault::is_open() {
            eprintln!("TEST unlock: {:?}", vault::unlock_with_password(Zeroizing::new(password()), || true).await);
            if vault::is_open() {
                w.show_home();
            }
        }
        if let Ok(steps) = crate::hook!("AUTHCTRL_PAGE") {
            run_steps(&w, steps.split([';', '|']).map(str::to_string).collect());
        }
        soak(&w);
    });
}

fn run_steps(w: &Window, steps: Vec<String>) {
    let steps = Rc::new(std::cell::RefCell::new(steps.into_iter().rev().collect::<Vec<_>>()));
    let w = w.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(1200), move || {
        let Some(step) = steps.borrow_mut().pop() else { return glib::ControlFlow::Break };
        open_named(&w, &step);
        glib::ControlFlow::Continue
    });
}

fn nth(i: &str) -> Option<Entry> {
    let i: usize = i.parse().ok()?;
    vault::content().entries.get(i).cloned()
}

/// Opens one screen or does one thing (a test step).
pub fn open_named(w: &Window, step: &str) {
    eprintln!("TEST step {step}");
    let (name, arg) = step.split_once(':').unwrap_or((step, ""));
    match name {
        "codes" | "vault" => w.select_tab(name),
        "you" => w.push(&crate::ui::you::page(w)),
        "toast" => w.toast("A message that is long enough to wrap over two lines"),
        "settings" | "settings-end" => w.push(&crate::ui::settings::page(w)),
        "groups" => w.push(&crate::ui::groups::page(w)),
        "iconpacks" => w.push(&crate::ui::iconpacks::page(w)),
        "add" => crate::ui::add::add_sheet(w),
        "new" => {
            w.set_draft(None);
            w.push(&crate::ui::edit::page(w, None));
        }
        "edit" => {
            if let Some(e) = nth(arg) {
                w.push(&crate::ui::edit::page(w, Some(e.uuid)));
            }
        }
        "qr" => {
            if let Some(e) = nth(arg) {
                w.push(&crate::ui::transfer::page(w, vec![e.uuid], false));
            }
        }
        "qr-all" => w.push(&crate::ui::transfer::page(w, vec![], false)),
        "google" => w.push(&crate::ui::transfer::page(w, vec![], true)),
        "link" => w.open_link(arg.to_string()),
        "import" => {
            let bytes = std::fs::read(arg).unwrap_or_default();
            match authcore::importers::read(&bytes) {
                Ok(authcore::importers::ImportStep::Done(r)) => {
                    w.set_pending_import(Some(r));
                    w.push(&crate::ui::import::page(w));
                }
                Ok(authcore::importers::ImportStep::NeedsPassword(f, d)) => {
                    let w2 = w.clone();
                    crate::ui::add::ask_file_password(w, f, d, Rc::new(move |r| {
                        w2.set_pending_import(Some(r));
                        w2.push(&crate::ui::import::page(&w2));
                    }), Rc::new(|| {}));
                }
                Err(e) => eprintln!("TEST import: {e}"),
            }
        }
        "decode" => {
            let bytes = std::fs::read(arg).unwrap_or_default();
            let r = gtk::gdk::Texture::from_bytes(&glib::Bytes::from(&bytes));
            eprintln!("TEST decode {arg}: {} bytes, {:?}", bytes.len(), r.map(|t| (t.width(), t.height())));
        }
        "picture" => {
            let text = crate::ui::images::qr_from_file(arg.into());
            eprintln!("TEST picture: {}", if text.is_some() { "QR code found" } else { "none" });
            if let Some(t) = text {
                crate::ui::add::open_found(w, &t);
            }
        }
        "reauth" => crate::ui::lock::reauth(w.widget(), "Export without encryption", || eprintln!("TEST reauth: confirmed"), || {}),
        "password" => crate::ui::lock::change_password(w.widget()),
        "egg-matrix" => crate::ui::egg::fire(w, Some(crate::i18n::t("Every code is just math and the time")), crate::ui::egg::Kind::Matrix),
        "egg-gold" => crate::ui::egg::fire(w, Some(crate::i18n::t("A clean slate. Nothing to guard yet")), crate::ui::egg::Kind::Gold),
        "lock" => w.lock(),
        "menu" => crate::ui::codes::test_menu(arg.parse().unwrap_or(0)),
        "tap" => crate::ui::codes::test_tap(arg.parse().unwrap_or(0)),
        "cliptest" => clip_test(w),
        "minimise" => minimise_test(w),
        "reorder" => crate::ui::codes::test_reorder(arg != "off"),
        "search" => click_labelled(w.widget().upcast_ref(), crate::i18n::t("Search")),
        "sort" => click_labelled(w.widget().upcast_ref(), crate::i18n::t("Sort")),
        "prefs" => {
            // prefs:<key>=<value>,… for checking settings' effects (a settings backup's keys).
            let mut o = authcore::json::JObj::new().with("app", "AuthCtrl");
            let mut s = authcore::json::JObj::new();
            for kv in arg.split(',') {
                if let Some((k, v)) = kv.split_once('=') {
                    let j = match v {
                        "true" => authcore::json::J::Bool(true),
                        "false" => authcore::json::J::Bool(false),
                        n if n.parse::<i64>().is_ok() => authcore::json::J::Num(n.into()),
                        t => authcore::json::J::Str(t.into()),
                    };
                    s.set(k, j);
                }
            }
            o.set("settings", s);
            let r = crate::data::prefs::import(&authcore::json::write(&authcore::json::J::Obj(o), 0));
            eprintln!("TEST prefs: {}", r.is_ok());
            if let Ok(p) = r {
                crate::theme::apply(&p.theme);
                crate::theme::set_options(p.system_accent, p.reduce_transparency);
            }
        }
        "scan" => crate::ui::scan::open(w),
        "back" => w.pop(),
        "home" => {
            if let Some(h) = w.nav().find_page("home") {
                w.nav().pop_to_page(&h);
            }
        }
        "close-dialog" => {
            if let Some(d) = w.widget().visible_dialog() {
                d.force_close();
            }
        }
        "button" => click_labelled(w.widget().upcast_ref(), arg),
        "iconpack" => {
            let path = std::path::PathBuf::from(arg);
            glib::spawn_future_local(async move {
                let r = crate::data::iconstore::install(path).await;
                eprintln!("TEST iconpack: {:?}", r.map(|p| (p.name.clone(), p.icons.len())));
            });
        }
        "dialogpw" => type_text_into_dialog(w, arg),
        "wait" => {}
        _ => eprintln!("TEST unknown step {step}"),
    }
}

/// Clicks the first button whose tooltip or label is [text] (to walk through a flow).
fn click_labelled(root: &gtk::Widget, text: &str) {
    fn find(w: &gtk::Widget, text: &str) -> Option<gtk::Button> {
        if let Some(b) = w.downcast_ref::<gtk::Button>()
            && b.is_mapped() && (b.tooltip_text().as_deref() == Some(text) || b.label().as_deref() == Some(text) || b.child().and_downcast::<gtk::Label>().is_some_and(|l| l.label() == text)) {
                return Some(b.clone());
            }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(b) = find(&ch, text) {
                return Some(b);
            }
            c = ch.next_sibling();
        }
        None
    }
    let mut roots = vec![root.clone()];
    if let Some(d) = root.downcast_ref::<adw::ApplicationWindow>().and_then(|w| w.visible_dialog()) {
        roots.insert(0, d.upcast());
    }
    for r in roots {
        if let Some(b) = find(&r, text) {
            b.emit_clicked();
            eprintln!("TEST clicked {text}");
            return;
        }
    }
    eprintln!("TEST no button {text}");
}

/// AUTHCTRL_SHOTS=<ms>:<file>,… renders the window (dialogs included) to PNG files at those times
/// after start (the cairo renderer: no blur), and logs what sticks out of the window then.
/// AUTHCTRL_QUIT_AFTER=<ms> quits.
fn shots(w: &Window) {
    if let Ok(list) = crate::hook!("AUTHCTRL_SHOTS") {
        for item in list.split(',') {
            let Some((ms, file)) = item.split_once(':') else { continue };
            let Ok(ms) = ms.parse::<u64>() else { continue };
            let (w, file) = (w.clone(), file.to_string());
            glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                save(w.widget().upcast_ref(), &file);
                crate::ui::soak::overflow(w.widget().upcast_ref::<gtk::Window>(), &file);
            });
        }
    }
    if let Some(ms) = crate::hook!("AUTHCTRL_QUIT_AFTER").ok().and_then(|v| v.parse::<u64>().ok()) {
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms), || {
            if let Some(app) = crate::app::get() {
                app.quit();
            }
        });
    }
}

fn save(win: &gtk::Widget, path: &str) {
    let (w, h) = (win.width(), win.height());
    // At the screen's scale, with the window's own renderer (the GPU one: blur included) when it has one.
    let k = win.scale_factor().max(1) as f32;
    let p = gtk::WidgetPaintable::new(Some(win));
    let s = gtk::Snapshot::new();
    s.scale(k, k);
    p.snapshot(&s, w as f64, h as f64);
    let Some(node) = s.to_node() else { return };
    let rect = gtk::graphene::Rect::new(0.0, 0.0, w as f32 * k, h as f32 * k);
    let tex = match win.native().and_then(|n| n.renderer()) {
        Some(r) => r.render_texture(&node, Some(&rect)),
        None => {
            let r = gtk::gsk::CairoRenderer::new();
            if r.realize(None).is_err() {
                return;
            }
            let t = r.render_texture(&node, Some(&rect));
            r.unrealize();
            t
        }
    };
    let _ = tex.save_to_png(path);
    eprintln!("TEST shot {path} ({w}x{h} x{k})");
}

/// Copies the first account's code the way a tap does, checks what the clipboard offers, waits for
/// the timed clear (the shortest setting, 15 s) and checks it cleared only our code; then puts back
/// the text that was on the clipboard before (if any).
fn clip_test(w: &Window) {
    let Some(display) = gtk::gdk::Display::default() else { return };
    let cb = display.clipboard();
    let w = w.clone();
    glib::spawn_future_local(async move {
        let before = cb.read_text_future().await.ok().flatten().map(|s| s.to_string());
        eprintln!("TEST clip: before: {}", if before.is_some() { "some text (kept aside)" } else { "no text" });
        crate::data::prefs::update(|p| p.clipboard_clear = crate::data::prefs::ClipboardClear::Seconds15);
        crate::ui::codes::test_tap(0);
        glib::timeout_future(std::time::Duration::from_millis(500)).await;
        let formats = cb.formats();
        eprintln!("TEST clip: mime types: {:?}, local: {}", formats.mime_types().iter().map(|m| m.to_string()).collect::<Vec<_>>(), cb.is_local());
        let got = cb.read_text_future().await.ok().flatten().map(|s| s.to_string());
        eprintln!("TEST clip: copied code is {} digits", got.as_deref().map(|s| s.chars().filter(char::is_ascii_digit).count()).unwrap_or(0));
        glib::timeout_future(std::time::Duration::from_millis(15_500)).await;
        let after = cb.read_text_future().await.ok().flatten().map(|s| s.to_string());
        eprintln!("TEST clip: after 15 s: {}", match &after { None => "cleared".to_string(), Some(t) if Some(t) == got.as_ref() => "STILL THE CODE".to_string(), Some(_) => "other text".to_string() });
        if let Some(b) = before {
            cb.set_text(&b);
            eprintln!("TEST clip: earlier text put back");
        }
        let _ = w;
    });
}

/// "Leave after copying": copies with the setting on and reports whether the window went away.
fn minimise_test(w: &Window) {
    crate::data::prefs::update(|p| p.minimize_on_copy = true);
    crate::ui::codes::test_tap(0);
    let w = w.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
        let surf = w.widget().surface().and_downcast::<gtk::gdk::Toplevel>();
        eprintln!("TEST minimise: state {:?}, visible {}, suspended {}, active {}", surf.map(|t| t.state()), w.widget().is_visible(), w.widget().is_suspended(), w.widget().is_active());
        crate::data::prefs::update(|p| p.minimize_on_copy = false);
        // And back, as the launcher would.
        let w2 = w.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(2000), move || {
            w2.present();
            let w3 = w2.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || eprintln!("TEST minimise: back: visible {}, active {}, unlocked {}", w3.widget().is_visible(), w3.widget().is_active(), crate::data::vault::is_open()));
        });
    });
}

/// AUTHCTRL_TEST_FRAMECOUNT=<s>: how many frames the window drew in [s] seconds (idle checks).
fn frame_count(w: &Window) {
    let Some(secs) = crate::hook!("AUTHCTRL_TEST_FRAMECOUNT").ok().and_then(|v| v.parse::<u32>().ok()) else { return };
    let w = w.clone();
    glib::timeout_add_seconds_local_once(8, move || {
        let Some(clock) = w.widget().frame_clock() else { return };
        let n = Rc::new(std::cell::Cell::new(0u32));
        let n2 = n.clone();
        let h = clock.connect_after_paint(move |_| n2.set(n2.get() + 1));
        let c2 = clock.clone();
        let h = std::cell::RefCell::new(Some(h));
        glib::timeout_add_seconds_local_once(secs, move || {
            if let Some(h) = h.borrow_mut().take() {
                c2.disconnect(h);
            }
            eprintln!("TEST framecount: {} frames in {secs} s", n.get());
        });
    });
}

fn soak(w: &Window) {
    let names: Vec<(&'static str, &'static str)> = vec![
        ("codes", "codes"),
        ("vault", "vault"),
        ("you", "you"),
        ("settings", "settings"),
        ("groups", "groups"),
        ("iconpacks", "iconpacks"),
        ("add", "add"),
        ("new", "new"),
        ("edit", "edit:0"),
        ("qr", "qr:1"),
        ("google", "google"),
        ("egg", "egg-matrix"),
        ("lock", "lock"),
    ];
    let steps: Vec<crate::ui::soak::Step> = names
        .into_iter()
        .map(|(n, target)| {
            let w = w.clone();
            let f: Rc<dyn Fn()> = Rc::new(move || {
                if !vault::is_open() {
                    // The lock step: unlock again for the next round.
                    let w = w.clone();
                    glib::spawn_future_local(async move {
                        if vault::unlock_with_password(Zeroizing::new(password()), || true).await == vault::UnlockResult::Ok {
                            w.show_home();
                        }
                    });
                    return;
                }
                open_named(&w, target);
                // A reauth dialog (QR pages) is confirmed with the test password.
                if target.starts_with("qr") || target == "google" {
                    let w = w.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || type_into_dialog(&w));
                }
            });
            (n, f)
        })
        .collect();
    crate::ui::soak::start(w.widget(), "AUTHCTRL_TEST_SOAK", "AUTHCTRL_TEST_FONT", steps);
}

/// Types the test password into the open dialog and confirms it.
pub fn type_into_dialog(w: &Window) {
    type_text_into_dialog(w, &password());
}

/// Types [text] into the open dialog's password field and confirms it.
pub fn type_text_into_dialog(w: &Window, text: &str) {
    let Some(d) = w.widget().visible_dialog().and_downcast::<adw::AlertDialog>() else { return };
    fn find(w: &gtk::Widget) -> Option<gtk::PasswordEntry> {
        if let Some(e) = w.downcast_ref::<gtk::PasswordEntry>() {
            return Some(e.clone());
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(e) = find(&ch) {
                return Some(e);
            }
            c = ch.next_sibling();
        }
        None
    }
    if let Some(e) = d.extra_child().and_then(|c| find(&c)) {
        e.set_text(text);
        e.emit_by_name::<()>("activate", &[]);
    }
}
