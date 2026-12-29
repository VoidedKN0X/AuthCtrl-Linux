// SPDX-License-Identifier: GPL-3.0-only
//! Adding an account by hand, checking a scanned one before it's saved, or editing one
//! (EditScreen.kt). No uuid: new (from the scan draft if there is one).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use authcore::codec::{base32, hex};
use authcore::otp::{Algo, Entry, EntryIcon, Group, OtpInfo, OtpType, new_uuid, yandex};

use crate::data::{iconstore, prefs, vault};
use crate::i18n::{f, t};
use crate::ui::codes::type_label;
use crate::ui::widgets::*;
use crate::ui::window::Window;

struct Edit {
    w: Window,
    existing: Option<Entry>,
    start: Option<Entry>,
    issuer: gtk::Entry,
    name: gtk::Entry,
    otp_type: Cell<OtpType>,
    secret: gtk::PasswordEntry,
    secret_caption: gtk::Label,
    pin: gtk::PasswordEntry,
    pin_box: gtk::Box,
    advanced: gtk::Box,
    algo_box: gtk::Box,
    algo_drop: gtk::DropDown,
    digits_box: gtk::Box,
    digits_drop: gtk::DropDown,
    digit_options: RefCell<Vec<i32>>,
    period_box: gtk::Box,
    period: gtk::Entry,
    counter_box: gtk::Box,
    counter: gtk::Entry,
    groups_flow: gtk::FlowBox,
    groups: RefCell<Vec<String>>,
    new_groups: RefCell<Vec<Group>>,
    favorite: adw::SwitchRow,
    note: gtk::TextView,
    error: gtk::Label,
    save: gtk::Button,
    icon: RefCell<Option<EntryIcon>>,
    avatar_box: gtk::Box,
    saving: Cell<bool>,
}

const ALGOS: [Algo; 3] = [Algo::Sha1, Algo::Sha256, Algo::Sha512];

fn caption(text: &str) -> gtk::Label {
    label(text, &["field-caption"])
}

fn entry(max: i32) -> gtk::Entry {
    gtk::Entry::builder().max_length(max).css_classes(["card"]).build()
}

pub fn page(w: &Window, uuid: Option<String>) -> adw::NavigationPage {
    let existing = uuid.and_then(|u| vault::content().entries.iter().find(|e| e.uuid == u).cloned());
    let start = existing.clone().or_else(|| w.take_draft());
    let is_new = existing.is_none();
    let (sw, col) = page_column(24);
    col.set_spacing(12);
    col.set_margin_top(8);

    // Picture
    let pic_row = hbox(14);
    let avatar_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    pic_row.append(&avatar_box);
    let pic_btn = gtk::Button::builder().label(t("Picture")).css_classes(["outline-button", "picture-button"]).build();
    crate::ui::fit::button(&pic_btn);
    pic_btn.set_valign(gtk::Align::Center);
    pic_row.append(&pic_btn);
    col.append(&pic_row);

    let issuer = entry(100);
    issuer.set_input_hints(gtk::InputHints::UPPERCASE_WORDS);
    col.append(&field(t("Service"), &issuer, None));
    let name = entry(200);
    name.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
    col.append(&field(t("Account"), &name, None));
    let type_names: Vec<&str> = OtpType::ALL.iter().map(|t| type_label(*t)).collect();
    let type_drop = gtk::DropDown::from_strings(&type_names);
    type_drop.add_css_class("card");
    col.append(&field(t("Type"), &type_drop, None));
    let secret = gtk::PasswordEntry::builder().show_peek_icon(true).css_classes(["card"]).build();
    let secret_box = vbox(6);
    let secret_caption = caption(t("Secret key (Base32)"));
    secret.update_property(&[gtk::accessible::Property::Label(t("Secret key (Base32)"))]);
    secret_box.append(&secret_caption);
    secret_box.append(&secret);
    col.append(&secret_box);
    let pin = gtk::PasswordEntry::builder().show_peek_icon(true).css_classes(["card"]).build();
    let pin_box = field(t("PIN"), &pin, None);
    col.append(&pin_box);

    let advanced = vbox(12);
    let adv_label = section_label(t("Advanced"));
    adv_label.set_margin_start(4);
    adv_label.set_margin_top(8);
    advanced.append(&adv_label);
    let algo_drop = gtk::DropDown::from_strings(&["SHA-1", "SHA-256", "SHA-512"]);
    algo_drop.add_css_class("card");
    let algo_box = field(t("Hash function"), &algo_drop, None);
    advanced.append(&algo_box);
    let digits_drop = gtk::DropDown::from_strings(&["6"]);
    digits_drop.add_css_class("card");
    let digits_box = field(t("Digits"), &digits_drop, None);
    advanced.append(&digits_box);
    let period = entry(6);
    period.set_input_purpose(gtk::InputPurpose::Digits);
    let period_row = hbox(8);
    period.set_hexpand(true);
    period_row.append(&period);
    period_row.append(&gtk::Label::builder().label(t("s")).css_classes(["dim-label"]).build());
    let period_box = field(t("Period"), &period_row, None);
    advanced.append(&period_box);
    let counter = entry(19);
    counter.set_input_purpose(gtk::InputPurpose::Digits);
    let counter_box = field(t("Counter"), &counter, None);
    advanced.append(&counter_box);
    col.append(&advanced);

    let gl = section_label(t("Groups"));
    gl.set_margin_start(4);
    gl.set_margin_top(8);
    col.append(&gl);
    let groups_flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(8).row_spacing(8).homogeneous(false).max_children_per_line(8).build();
    col.append(&groups_flow);
    let fav_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let favorite = switch_row(t("Favourite"), Some(t("Always at the top of the list")), Some("starred-symbolic"), false, |_| {});
    fav_list.append(&favorite);
    col.append(&fav_list);
    let note = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).css_classes(["note-edit"]).height_request(72).top_margin(12).bottom_margin(12).left_margin(14).right_margin(14).build();
    note.update_property(&[gtk::accessible::Property::Label(t("Note"))]);
    crate::ui::widgets::follows_cursor(&note);
    let note_frame = gtk::Frame::builder().child(&note).css_classes(["note-frame"]).build();
    col.append(&field(t("Note"), &note_frame, None));
    let error = label("", &["error-text"]);
    error.set_visible(false);
    col.append(&error);
    if is_new {
        col.append(&label(t("Check the service and account name; you can change them later. The secret key stays in the encrypted vault."), &["field-note"]));
    }
    let save = if is_new { wide_button("list-add-symbolic", t("Add account"), true, || {}) } else { primary(t("Save")) };
    save.set_margin_top(4);
    col.append(&save);

    let delete = square("user-trash-symbolic", t("Delete"));
    delete.add_css_class("destructive-icon");
    delete.set_visible(!is_new);

    let s = Rc::new(Edit {
        w: w.clone(),
        existing: existing.clone(),
        start: start.clone(),
        issuer: issuer.clone(),
        name: name.clone(),
        otp_type: Cell::new(OtpType::Totp),
        secret: secret.clone(),
        secret_caption,
        pin: pin.clone(),
        pin_box,
        advanced,
        algo_box,
        algo_drop: algo_drop.clone(),
        digits_box,
        digits_drop: digits_drop.clone(),
        digit_options: RefCell::new(vec![6, 7, 8]),
        period_box,
        period: period.clone(),
        counter_box,
        counter: counter.clone(),
        groups_flow,
        groups: RefCell::new(start.as_ref().map(|e| e.groups.clone()).unwrap_or_default()),
        new_groups: RefCell::new(vec![]),
        favorite,
        note: note.clone(),
        error,
        save: save.clone(),
        icon: RefCell::new(start.as_ref().and_then(|e| e.icon.clone())),
        avatar_box,
        saving: Cell::new(false),
    });

    // Fill in what there is.
    if let Some(e) = &start {
        issuer.set_text(&e.issuer);
        name.set_text(&e.name);
        let i = &e.info;
        s.otp_type.set(i.otp_type);
        type_drop.set_selected(OtpType::ALL.iter().position(|x| *x == i.otp_type).unwrap_or(0) as u32);
        secret.set_text(&if i.otp_type == OtpType::Motp { hex::encode(&i.secret) } else { base32::encode(&i.secret) });
        pin.set_text(i.pin.as_deref().unwrap_or(""));
        algo_drop.set_selected(ALGOS.iter().position(|a| *a == i.algo).unwrap_or(0) as u32);
        s.set_digits(i.digits);
        period.set_text(&i.period.to_string());
        counter.set_text(&i.counter.to_string());
        set_quietly(&s.favorite, e.favorite);
        note.buffer().set_text(&e.note);
    } else {
        s.set_digits(6);
        period.set_text("30");
        counter.set_text("0");
    }
    s.show_type();
    s.show_avatar();
    s.show_groups();
    s.update_save();

    // A new account without a picture: the best match from the icon packs, if that's the setting.
    if is_new && s.icon.borrow().is_none() && prefs::get().suggest_icons && !issuer.text().trim().is_empty() {
        let (ws, name) = (Rc::downgrade(&s), issuer.text().to_string());
        glib::spawn_future_local(async move {
            let icons = iconstore::first_suggestions(vec![name]).await;
            if let (Some(s), Some(Some(icon))) = (ws.upgrade(), icons.into_iter().next())
                && s.icon.borrow().is_none() {
                    s.icon.replace(Some(icon));
                    s.show_avatar();
                }
        });
    }

    {
        let ws = Rc::downgrade(&s);
        type_drop.connect_selected_notify(move |d| {
            if let Some(s) = ws.upgrade() {
                s.pick_type(OtpType::ALL[(d.selected() as usize).min(4)]);
            }
        });
        let ws = Rc::downgrade(&s);
        secret.connect_changed(move |_| {
            if let Some(s) = ws.upgrade() {
                s.error.set_visible(false);
                s.update_save();
            }
        });
        let ws = Rc::downgrade(&s);
        pin.connect_changed(move |e| {
            // Digits only, at most 16.
            let clean: String = e.text().chars().filter(char::is_ascii_digit).take(16).collect();
            if clean != e.text().as_str() {
                e.set_text(&clean);
            }
            if let Some(s) = ws.upgrade() {
                s.error.set_visible(false);
            }
        });
        let ws = Rc::downgrade(&s);
        issuer.connect_changed(move |_| {
            if let Some(s) = ws.upgrade()
                && s.icon.borrow().is_none() {
                    s.show_avatar();
                }
        });
        let ws = Rc::downgrade(&s);
        pic_btn.connect_clicked(move |_| {
            let Some(s) = ws.upgrade() else { return };
            let issuer = if s.issuer.text().trim().is_empty() { s.name.text().to_string() } else { s.issuer.text().to_string() };
            let ws = Rc::downgrade(&s);
            crate::ui::iconpicker::open(&s.w, &issuer, s.icon.borrow().is_some(), Rc::new(move |icon| {
                if let Some(s) = ws.upgrade() {
                    s.icon.replace(icon);
                    s.show_avatar();
                }
            }));
        });
        let ws = Rc::downgrade(&s);
        save.connect_clicked(move |_| {
            if let Some(s) = ws.upgrade() {
                s.do_save();
            }
        });
        let ws = Rc::downgrade(&s);
        delete.connect_clicked(move |b| {
            let Some(s) = ws.upgrade() else { return };
            let Some(e) = s.existing.clone() else { return };
            let w = s.w.clone();
            confirm(b, &f("Delete {name}?", &[("name", &e.title())]), t("The account is deleted from the vault right away; there is no bin. Make sure two-factor sign-in is turned off on the website, or that you have another way in."), t("Delete"), true, move || {
                crate::data::usage::reset(&e.uuid);
                let id = e.uuid.clone();
                match vault::update(move |v| authcore::otp::VaultContent { entries: v.entries.iter().filter(|x| x.uuid != id).cloned().collect(), groups: v.groups.clone() }) {
                    Ok(()) => w.pop(),
                    Err(_) => w.toast(t("Couldn't save. Is the phone's storage full?")),
                }
            });
        });
    }
    let _ = crate::ui::release::tie(&col, s.clone());
    sub_page(if is_new { t("New account") } else { t("Edit account") }, &sw, &[delete.upcast_ref()])
}

impl Edit {
    fn set_digits(&self, digits: i32) {
        let mut opts = vec![6, 7, 8];
        if !opts.contains(&digits) {
            opts.push(digits);
            opts.sort();
        }
        let strings: Vec<String> = opts.iter().map(|d| d.to_string()).collect();
        let refs: Vec<&str> = strings.iter().map(String::as_str).collect();
        self.digits_drop.set_model(Some(&gtk::StringList::new(&refs)));
        self.digits_drop.set_selected(opts.iter().position(|d| *d == digits).unwrap_or(0) as u32);
        self.digit_options.replace(opts);
    }

    fn digits(&self) -> i32 {
        self.digit_options.borrow().get(self.digits_drop.selected() as usize).copied().unwrap_or(6)
    }

    fn show_type(&self) {
        let t = self.otp_type.get();
        let name = if t == OtpType::Motp { crate::i18n::t("Secret key (hex)") } else { crate::i18n::t("Secret key (Base32)") };
        self.secret_caption.set_label(name);
        self.secret.update_property(&[gtk::accessible::Property::Label(name)]);
        self.pin_box.set_visible(t == OtpType::Yandex || t == OtpType::Motp);
        self.advanced.set_visible(matches!(t, OtpType::Totp | OtpType::Hotp | OtpType::Steam));
        self.algo_box.set_visible(t != OtpType::Steam);
        self.digits_box.set_visible(t != OtpType::Steam);
        self.period_box.set_visible(t != OtpType::Hotp);
        self.counter_box.set_visible(t == OtpType::Hotp);
    }

    /// Each type comes with its own fixed or usual settings; an mOTP secret is written in hex, the
    /// others in Base32, so what's typed is converted when switching between them.
    fn pick_type(&self, t: OtpType) {
        let old = self.otp_type.get();
        if t == old {
            return;
        }
        let was_motp = old == OtpType::Motp;
        let was_yandex = old == OtpType::Yandex;
        let text = self.secret.text().to_string();
        if was_motp != (t == OtpType::Motp) && !text.trim().is_empty() {
            let converted = if was_motp { hex::decode(&text.replace(' ', "")).map(|b| base32::encode(&b)) } else { base32::decode(&text).map(|b| hex::encode(&b)) };
            if let Ok(c) = converted {
                self.secret.set_text(&c);
            }
        }
        self.otp_type.set(t);
        let algo = ALGOS.get(self.algo_drop.selected() as usize).copied().unwrap_or(Algo::Sha1);
        let new_algo = match t {
            OtpType::Yandex => Algo::Sha256,
            OtpType::Motp => Algo::Md5,
            _ if was_yandex => Algo::Sha1,
            _ => algo,
        };
        if let Some(i) = ALGOS.iter().position(|a| *a == new_algo) {
            self.algo_drop.set_selected(i as u32);
        }
        self.set_digits(OtpInfo::default_digits(t));
        self.period.set_text(&OtpInfo::default_period(t).to_string());
        self.error.set_visible(false);
        self.show_type();
    }

    fn show_avatar(&self) {
        clear(&self.avatar_box);
        let issuer = self.issuer.text().to_string();
        let mut e = Entry::new(&self.name.text(), &issuer, OtpInfo::new(OtpType::Totp, vec![1]));
        e.icon = self.icon.borrow().clone();
        self.avatar_box.append(&crate::ui::codes::avatar(&e, 56, true));
    }

    fn show_groups(self: &Rc<Self>) {
        let flow = &self.groups_flow;
        while let Some(c) = flow.first_child() {
            flow.remove(&c);
            crate::ui::release::removed(&c);
        }
        let mut all = vault::content().groups.clone();
        all.extend(self.new_groups.borrow().iter().cloned());
        for g in all {
            let on = self.groups.borrow().contains(&g.uuid);
            let b = gtk::ToggleButton::builder().label(if g.name.trim().is_empty() { "…" } else { &g.name }).css_classes(["group-chip"]).active(on).build();
            let (ws, id) = (Rc::downgrade(self), g.uuid.clone());
            b.connect_toggled(move |b| {
                let Some(s) = ws.upgrade() else { return };
                let mut gs = s.groups.borrow_mut();
                gs.retain(|x| *x != id);
                if b.is_active() {
                    gs.push(id.clone());
                }
            });
            flow.append(&b);
        }
        let add = gtk::Button::builder().label(format!("+ {}", t("New group"))).css_classes(["group-chip"]).build();
        let ws = Rc::downgrade(self);
        add.connect_clicked(move |b| {
            let ws = ws.clone();
            ask_text(b, t("New group"), "", t("Create"), 40, move |n| {
                let Some(s) = ws.upgrade() else { return };
                let g = Group { uuid: new_uuid(), name: n };
                s.groups.borrow_mut().push(g.uuid.clone());
                s.new_groups.borrow_mut().push(g);
                s.show_groups();
            });
        });
        flow.append(&add);
    }

    fn update_save(&self) {
        self.save.set_sensitive(!self.saving.get() && !self.secret.text().trim().is_empty());
    }

    fn fail(&self, msg: &str) -> Option<Entry> {
        self.error.set_label(msg);
        self.error.set_visible(true);
        None
    }

    fn build(&self) -> Option<Entry> {
        let t = self.otp_type.get();
        let text = self.secret.text().to_string();
        let bytes = if t == OtpType::Motp { hex::decode(&text.replace(' ', "")) } else { base32::decode(&text) };
        let Some(bytes) = bytes.ok().filter(|b| !b.is_empty()) else { return self.fail(crate::i18n::t("That's not a valid secret key")) };
        let secret = if t == OtpType::Yandex {
            match yandex::parse_secret(&bytes) {
                Ok(s) => s,
                Err(_) => return self.fail(crate::i18n::t("A Yandex secret has 26 or 42 characters")),
            }
        } else {
            bytes
        };
        let p = self.period.text().trim().parse::<i32>().ok();
        if t.time_based() && !p.is_some_and(|p| (1..=86_400).contains(&p)) {
            return self.fail(crate::i18n::t("The period must be between 1 and 86400 seconds"));
        }
        let n = self.counter.text().trim().parse::<i64>().ok();
        if t == OtpType::Hotp && !n.is_some_and(|n| n >= 0) {
            return self.fail(crate::i18n::t("The counter must be a whole number, 0 or more"));
        }
        let pin = self.pin.text().trim().to_string();
        if (t == OtpType::Yandex || t == OtpType::Motp) && pin.is_empty() {
            return self.fail(crate::i18n::t("This type needs its PIN"));
        }
        let algo = match t {
            OtpType::Yandex => Algo::Sha256,
            OtpType::Motp => Algo::Md5,
            OtpType::Steam => Algo::Sha1,
            _ => ALGOS.get(self.algo_drop.selected() as usize).copied().unwrap_or(Algo::Sha1),
        };
        let digits = match t {
            OtpType::Steam => 5,
            OtpType::Yandex => 8,
            OtpType::Motp => self.start.as_ref().filter(|e| e.info.otp_type == OtpType::Motp).map(|e| e.info.digits).unwrap_or(6),
            _ => self.digits(),
        };
        let info = OtpInfo::full(t, secret, algo, digits, p.unwrap_or(30), if t == OtpType::Hotp { n.unwrap_or(0) } else { 0 }, (t == OtpType::Yandex || t == OtpType::Motp).then_some(pin));
        if let Some(problem) = info.problem() {
            return self.fail(&crate::i18n::reason(&problem));
        }
        let issuer = self.issuer.text().trim().to_string();
        let name = self.name.text().trim().to_string();
        if issuer.is_empty() && name.is_empty() {
            return self.fail(crate::i18n::t("Fill in the service or the account"));
        }
        let buf = self.note.buffer();
        let note: String = buf.text(&buf.start_iter(), &buf.end_iter(), false).chars().take(2000).collect();
        let base = self.start.clone().unwrap_or_else(|| Entry::new("", "", info.clone()));
        Some(Entry { uuid: self.existing.as_ref().map(|e| e.uuid.clone()).unwrap_or_else(|| base.uuid.clone()), issuer, name, note, favorite: self.favorite.is_active(), icon: self.icon.borrow().clone(), groups: self.groups.borrow().clone(), info })
    }

    fn do_save(self: &Rc<Self>) {
        if self.saving.get() {
            return;
        }
        let Some(entry) = self.build() else { return };
        self.saving.set(true);
        self.update_save();
        let is_new = self.existing.is_none();
        let added: Vec<Group> = self.new_groups.borrow().iter().filter(|g| entry.groups.contains(&g.uuid)).cloned().collect();
        let r = vault::update(move |v| {
            let mut v = v.clone();
            if is_new {
                let mut e = entry.clone();
                if v.entries.iter().any(|x| x.uuid == e.uuid) {
                    e.uuid = new_uuid();
                }
                v.entries.push(e);
            } else {
                for x in v.entries.iter_mut().filter(|x| x.uuid == entry.uuid) {
                    *x = entry.clone();
                }
            }
            v.groups.extend(added);
            v
        });
        self.saving.set(false);
        self.update_save();
        match r {
            Ok(()) => {
                self.w.set_draft(None);
                self.w.pop();
            }
            Err(_) => self.w.toast(t("Couldn't save. Is the phone's storage full?")),
        }
    }
}
