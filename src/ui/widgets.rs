// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl building blocks (Ctrl.kt, Ui.kt, Forms.kt) as GTK widgets, shared with the other Ctrl
//! ports (VaultCtrl, FilesCtrl).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;

pub fn esc(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    for c in classes {
        l.add_css_class(c);
    }
    l
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn icon(name: &str, size: i32, classes: &[&str]) -> gtk::Image {
    let i = gtk::Image::from_icon_name(name);
    i.set_pixel_size(size);
    for c in classes {
        i.add_css_class(c);
    }
    i
}

/// Empties a box; what goes is freed for good (its closures hold it, release.rs).
pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
        crate::ui::release::removed(&c);
    }
}

/// Mono, upper-case section label (SectionLabel).
pub fn section_label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text.to_uppercase()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["ctrl-label"]).build()
}

/// A name or address goes on in the next line without a hyphen, which would look like part of it.
pub fn no_hyphens(l: &gtk::Label) {
    let plain = gtk::pango::AttrList::new();
    plain.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    l.set_attributes(Some(&plain));
}

/// A scrolled, centred column for a page's content, 20 in from the sides.
pub fn page_column(bottom: i32) -> (gtk::ScrolledWindow, gtk::Box) {
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(20).margin_end(20).margin_bottom(bottom).build();
    let clamp = adw::Clamp::builder().maximum_size(640).tightening_threshold(600).child(&col).build();
    let sw = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build();
    (sw, col)
}

/// A settings group (Group in Ui.kt): mono upper-case label, the rows in a 28px card, a footer.
pub fn group(title: Option<&str>, footer: Option<&str>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    if let Some(t) = title {
        g.set_title(&esc(&t.to_uppercase()));
        // (It has the whole width: a long one goes on in a second line in large text.)
        fn wrap(w: &gtk::Widget) {
            if let Some(l) = w.downcast_ref::<gtk::Label>() {
                l.set_ellipsize(gtk::pango::EllipsizeMode::None);
                l.set_wrap(true);
                l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            }
            let mut c = w.first_child();
            while let Some(x) = c {
                wrap(&x);
                c = x.next_sibling();
            }
        }
        wrap(g.upcast_ref());
    }
    g.add_css_class("ctrl-group");
    g.set_margin_top(10);
    g.set_margin_bottom(10);
    if let Some(f) = footer {
        // Below the card (Group's footer), 16 in, in the small body type.
        let l = label(f, &["dim-label", "caption", "group-footer"]);
        g.add(&l);
    }
    g
}

/// The 36dp rounded tile with an icon (GroupRow's icon).
pub fn tile(icon: &str) -> gtk::Image {
    let i = gtk::Image::from_icon_name(icon);
    i.add_css_class("row-tile");
    i.set_valign(gtk::Align::Center);
    i
}

/// A row with a tile, title and subtitle (GroupRow).
pub fn row(icon: Option<&str>, title: &str, subtitle: Option<&str>) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(esc(title)).build();
    r.set_title_lines(4);
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&esc(s));
        r.set_subtitle_lines(0);
    }
    if let Some(i) = icon {
        r.add_prefix(&tile(i));
    }
    r
}

/// A row that opens something (with the chevron).
pub fn nav_row(title: &str, subtitle: Option<&str>, icon_name: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(icon_name, title, subtitle);
    r.add_suffix(&icon("go-next-symbolic", 16, &["dim-label"]));
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A row that does something when tapped.
pub fn action_row(title: &str, subtitle: Option<&str>, icon_name: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(icon_name, title, subtitle);
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A switch row with its tile (GroupSwitch); ticks like the system switches. [on] only runs when
/// you flip it, not when it's set from code.
pub fn switch_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(esc(title)).active(active).build();
    r.set_title_lines(4);
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&esc(s));
        r.set_subtitle_lines(0);
    }
    if let Some(i) = icon {
        r.add_prefix(&tile(i));
    }
    r.connect_active_notify(move |r| {
        if r.widget_name() == "quiet" {
            return;
        }
        crate::app::haptic(if r.is_active() { crate::haptic::ON } else { crate::haptic::OFF });
        on(r.is_active());
    });
    r
}

/// Sets a switch row from code without calling its handler.
pub fn set_quietly(r: &adw::SwitchRow, on: bool) {
    if r.is_active() == on {
        return;
    }
    r.set_widget_name("quiet");
    r.set_active(on);
    r.set_widget_name("");
}

/// A row that shows the current value; tapping it opens a list to pick another (GroupChoice).
pub fn choice_row<T: Clone + PartialEq + 'static>(title: &str, icon: Option<&str>, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let r = row(icon, title, None);
    let value = gtk::Label::builder().css_classes(["ctrl-meta"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).build();
    value.set_label(&options.iter().find(|o| o.0 == selected).map(|o| o.1.clone()).unwrap_or_default());
    // A value too long to stand beside the title ("Every two weeks" in German) goes under it, whole.
    let below = options.iter().any(|o| o.1.chars().count() > 14);
    if below {
        r.set_subtitle(&glib::markup_escape_text(&value.label()));
    } else {
        r.add_suffix(&value);
    }
    r.add_suffix(&icon_name_img("go-next-symbolic"));
    r.set_activatable(true);
    let on = Rc::new(on);
    let title = title.to_string();
    let selected = Rc::new(RefCell::new(selected));
    let options = Rc::new(options);
    r.connect_activated(move |row| {
        let (value, row2) = (value.clone(), row.clone());
        let (on, sel) = (on.clone(), selected.clone());
        let cur = sel.borrow().clone();
        choice_dialog(row, &title, options.as_ref().clone(), Some(cur), move |v| {
            sel.replace(v.clone());
            on(v);
        }, Some(Box::new(move |l: &str| if below { row2.set_subtitle(&glib::markup_escape_text(l)) } else { value.set_label(l) })));
    });
    r
}

fn icon_name_img(name: &str) -> gtk::Image {
    icon(name, 16, &["dim-label"])
}

/// Picks one of [options] in a dialog (ChoiceSheet); the current one is ticked.
pub fn choice_dialog<T: Clone + PartialEq + 'static>(parent: &impl IsA<gtk::Widget>, title: &str, options: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static, show: Option<Box<dyn Fn(&str)>>) {
    let d = adw::AlertDialog::new(Some(title), None);
    let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let on = Rc::new(on);
    let show = Rc::new(show);
    let mut first: Option<gtk::CheckButton> = None;
    for (v, name) in options {
        let cb = gtk::CheckButton::builder().active(selected.as_ref() == Some(&v)).valign(gtk::Align::Center).build();
        cb.set_can_focus(false);
        if let Some(f) = &first {
            cb.set_group(Some(f));
        } else {
            first = Some(cb.clone());
        }
        let r = adw::ActionRow::builder().title(esc(&name)).build();
        r.set_title_lines(0);
        r.add_prefix(&cb);
        activates(&r, &cb);
        let (on, show, d2) = (on.clone(), show.clone(), d.clone());
        cb.connect_toggled(move |cb| {
            if cb.is_active() {
                if let Some(s) = show.as_ref() {
                    s(&name);
                }
                on(v.clone());
                d2.close();
            }
        });
        lb.append(&r);
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(420).child(&lb).build();
    d.set_extra_child(Some(&sc));
    d.add_response("close", t("Cancel"));
    d.set_close_response("close");
    d.present(Some(parent));
}

/// Makes [row] toggle [w] when tapped, like AdwActionRow's activatable-widget, without the
/// handler ids libadwaita keeps on [w] (gone once a closed screen is released).
pub fn activates(row: &adw::ActionRow, w: &impl IsA<gtk::Widget>) {
    row.set_activatable(true);
    let w = w.downgrade();
    row.connect_activated(move |_| {
        if let Some(w) = w.upgrade() {
            w.activate();
        }
    });
}

/// A 44 square icon button (CtrlSquareButton) with a tooltip.
pub fn square(icon_name: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon_name).tooltip_text(tooltip).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    b
}

/// The main button (CtrlButton): the strong accent tone, fully round; a long label wraps.
pub fn primary(text: &str) -> gtk::Button {
    let b = gtk::Button::builder().child(&gtk::Label::builder().label(text).justify(gtk::Justification::Center).build()).css_classes(["accent-button"]).build();
    crate::ui::fit::button(&b);
    b
}

/// A full-width button with an icon and a label: [accent] for the main action, else outlined.
pub fn wide_button(icon_name: &str, text: &str, accent: bool, on: impl Fn() + 'static) -> gtk::Button {
    let content = adw::ButtonContent::builder().icon_name(icon_name).label(text).build();
    let b = gtk::Button::builder().child(&content).css_classes([if accent { "accent-button" } else { "outline-button" }]).build();
    crate::ui::fit::button(&b);
    b.connect_clicked(move |_| on());
    b
}

/// Text so large (above 1.35 times) that what stands side by side goes under each other.
pub fn large_text() -> bool {
    gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()) > 98304 * 27 / 20
}

/// The title of a top bar: up to three lines at large text, two else, then "…". A word that alone is wider than the room
/// the buttons leave gets smaller letters first, and breaks only when they'd be too small. `bar`: what stands in the bar.
pub fn title_fits(title: &gtk::Label, bar: &adw::HeaderBar) {
    fn fit(l: &gtk::Label, room: i32) {
        use gtk::pango::{AttrFloat, AttrList, EllipsizeMode, WrapMode};
        l.set_attributes(None);
        if room <= 0 {
            return;
        }
        l.set_lines(if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304) { 3 } else { 2 });
        l.set_ellipsize(EllipsizeMode::None);
        l.set_wrap_mode(WrapMode::Word);
        let mut scale = 1.0;
        for _ in 0..3 {
            let word = l.measure(gtk::Orientation::Horizontal, -1).0;
            if word <= room {
                break;
            }
            scale = f64::max(scale * room as f64 / word as f64 * 0.98, 0.65);
            let small = AttrList::new();
            small.insert(AttrFloat::new_scale(scale));
            l.set_attributes(Some(&small));
        }
        l.set_wrap_mode(WrapMode::WordChar);
        l.set_ellipsize(EllipsizeMode::End);
    }
    // (The bar's own padding, and the gaps between what stands in it.)
    fn beside(l: &gtk::Label, bar: &adw::HeaderBar) -> i32 {
        fn walk(w: &gtk::Widget, title: &gtk::Widget) -> i32 {
            if w == title || !w.is_visible() {
                return 0;
            }
            if w.is::<gtk::Button>() || w.is::<gtk::MenuButton>() {
                return w.measure(gtk::Orientation::Horizontal, -1).1 + 7;
            }
            let (mut sum, mut c) = (0, w.first_child());
            while let Some(x) = c {
                sum += walk(&x, title);
                c = x.next_sibling();
            }
            sum
        }
        walk(bar.upcast_ref(), l.upcast_ref()) + 40
    }
    let b = bar.downgrade();
    let again = move |l: &gtk::Label, width: i32| {
        if let Some(b) = b.upgrade().filter(|_| width > 0) {
            fit(l, width - beside(l, &b));
        }
    };
    let b2 = again.clone();
    crate::ui::fit::when_sized(title, move |l, width| again(l, width));
    title.connect_label_notify(move |l| {
        if l.is_mapped() {
            b2(l, l.root().map_or(0, |r| r.width()));
        }
    });
}

/// A sub screen's top bar (ScreenTopBar / CtrlBackBar): a 44 square back button, the title in bold
/// on the left, actions on the right.
pub fn back_bar(title: &str, actions: &[&gtk::Widget]) -> (adw::HeaderBar, gtk::Label) {
    let hb = adw::HeaderBar::builder().show_back_button(false).show_start_title_buttons(false).show_end_title_buttons(false).css_classes(["ctrl-backbar"]).build();
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(t("Back")).css_classes(["square-button"]).valign(gtk::Align::Center).action_name("navigation.pop").build();
    back.update_property(&[gtk::accessible::Property::Label(t("Back"))]);
    hb.pack_start(&back);
    let tl = gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["back-title"]).valign(gtk::Align::Center).build();
    hb.pack_start(&crate::ui::title_slot::Slot::around(&tl));
    title_fits(&tl, &hb);
    for a in actions.iter().rev() {
        hb.pack_end(*a);
    }
    (hb, tl)
}

/// A sub screen: the back bar over [content].
pub fn sub_page(title: &str, content: &impl IsA<gtk::Widget>, actions: &[&gtk::Widget]) -> adw::NavigationPage {
    let (hb, _) = back_bar(title, actions);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&hb);
    tv.set_content(Some(content));
    adw::NavigationPage::builder().title(title).child(&tv).build()
}

/// The buttons of a question show their whole text, on two lines when it's long in large text.
pub fn whole_buttons(w: &gtk::Widget) {
    if let Some(l) = w.downcast_ref::<gtk::Button>().and_then(|b| b.child()).and_downcast::<gtk::Label>() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        // (The dialog counts with one line: the room for a second one is asked for when its width is known.)
        l.add_tick_callback(|l, _| {
            if l.width() == 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            l.set_height_request(-1); // (what was asked for a longer text)
            l.set_height_request(l.measure(gtk::Orientation::Vertical, l.width()).1);
            gtk::glib::ControlFlow::Break
        });
        return;
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        whole_buttons(&ch);
        c = ch.next_sibling();
    }
}

/// Asks before doing something that can't be undone (ConfirmDialog: the confirm button in red).
pub fn confirm(parent: &impl IsA<gtk::Widget>, title: &str, body: &str, action: &str, destructive: bool, then: impl Fn() + 'static) -> adw::AlertDialog {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", action)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            then();
        }
    });
    d.present(Some(parent));
    d
}

/// The buttons of a dialog that checks something first. An AlertDialog closes the moment one of its own
/// responses is tapped, so what is wrong could never be said in it; these keep it open. Returns the
/// button that goes on (off until the fields are filled); Cancel gives the dialog's close response.
pub fn dialog_buttons(d: &adw::AlertDialog, body: &gtk::Box, action: &str) -> gtk::Button {
    let ok = gtk::Button::builder().label(action).css_classes(["suggested-action"]).sensitive(false).build();
    let cancel = gtk::Button::with_label(t("Cancel"));
    let weak = d.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.close();
        }
    });
    crate::ui::fit::button(&ok);
    crate::ui::fit::button(&cancel);
    let b = vbox(10);
    b.set_margin_top(8);
    b.append(&ok);
    b.append(&cancel);
    body.append(&b);
    ok
}

/// An information dialog with one button.
pub fn info(parent: &impl IsA<gtk::Widget>, title: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.add_response("ok", t("Done"));
    d.present(Some(parent));
}

/// A dialog asking for one line of text (NameDialog); [max] characters at most.
pub fn ask_text(parent: &impl IsA<gtk::Widget>, title: &str, initial: &str, confirm_label: &str, max: i32, on: impl Fn(String) + 'static) {
    let d = adw::AlertDialog::new(Some(title), None);
    let entry = gtk::Entry::builder().text(initial).activates_default(true).max_length(max).build();
    d.set_extra_child(Some(&entry));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.set_response_enabled("ok", !initial.trim().is_empty());
    let d2 = d.clone();
    entry.connect_changed(move |e| d2.set_response_enabled("ok", !e.text().trim().is_empty()));
    let e2 = entry.clone();
    d.connect_response(None, move |_, r| {
        if r == "ok" && !e2.text().trim().is_empty() {
            on(e2.text().trim().to_string());
        }
    });
    d.present(Some(parent));
    glib::idle_add_local_once(move || {
        entry.grab_focus();
    });
}

/// A password field with a show/hide button (PasswordField): never remembered or suggested.
pub fn password_entry(placeholder: &str) -> gtk::PasswordEntry {
    let e = gtk::PasswordEntry::builder().show_peek_icon(true).placeholder_text(placeholder).css_classes(["card"]).build();
    crate::ui::hint::fits(&e);
    e.update_property(&[gtk::accessible::Property::Label(placeholder)]);
    e
}

/// A labelled field (CtrlTextField): a caption above, an optional hint below.
pub fn field(caption: &str, entry: &impl IsA<gtk::Widget>, hint: Option<&str>) -> gtk::Box {
    // The caption is the field's name for a screen reader too.
    entry.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label(caption)]);
    let b = vbox(6);
    b.append(&label(caption, &["field-caption"]));
    b.append(entry);
    if let Some(h) = hint {
        b.append(&label(h, &["field-note"]));
    }
    b
}

/// How wide a sheet asks to be: 520, or the window where that's narrower. (Its height is measured at this width: at 520
/// on a phone the text took fewer lines than on the page, and the last line stood on the edge of the screen.)
fn sheet_width(parent: &impl IsA<gtk::Widget>) -> i32 {
    match parent.as_ref().root().map_or(0, |r| r.width()) {
        w if w > 0 => w.min(520),
        _ => 520,
    }
}

/// A bottom sheet (CtrlBottomSheet): a dialog that slides up on a phone, with [child].
pub fn sheet(parent: &impl IsA<gtk::Widget>, title: &str, child: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::builder().content_width(sheet_width(parent)).title(title).build();
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    hb.add_css_class("sheet-bar");
    tv.add_top_bar(&hb);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(child).build();
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    crate::ui::says::says(&d);
    // Shown once the caller has filled it in: a bottom sheet takes its height when it opens.
    let (d2, parent) = (d.clone(), parent.as_ref().clone());
    glib::idle_add_local_once(move || d2.present(Some(&parent)));
    d
}

/// A row in a sheet's list (GroupRow inside CtrlBottomSheet): tile, title, subtitle; red when [danger].
pub fn sheet_row(list: &gtk::ListBox, icon_name: &str, title: &str, subtitle: Option<&str>, danger: bool, on: impl Fn() + 'static) {
    let r = action_row(title, subtitle, Some(icon_name), on);
    if danger {
        r.add_css_class("danger-row");
    }
    list.append(&r);
}

/// A big message in the middle of a page (MessageView): an icon tile, a title, a body and an
/// optional button.
pub fn message_view(icon_name: &str, title: &str, body: Option<&str>, action: Option<(&str, Box<dyn Fn()>)>) -> gtk::Box {
    let b = vbox(12);
    b.set_valign(gtk::Align::Center);
    b.set_halign(gtk::Align::Center);
    b.set_vexpand(true);
    b.set_margin_top(32);
    b.set_margin_bottom(32);
    b.set_margin_start(32);
    b.set_margin_end(32);
    let tile = gtk::Box::builder().css_classes(["message-tile"]).halign(gtk::Align::Center).build();
    let i = icon(icon_name, 30, &["dim-label"]);
    i.set_hexpand(true);
    tile.append(&i);
    b.append(&tile);
    b.append(&gtk::Label::builder().label(title).wrap(true).justify(gtk::Justification::Center).max_width_chars(28).css_classes(["title-3"]).build());
    if let Some(body) = body {
        b.append(&gtk::Label::builder().label(body).wrap(true).justify(gtk::Justification::Center).max_width_chars(36).css_classes(["dim-label"]).build());
    }
    if let Some((l, on)) = action {
        let btn = gtk::Button::builder().label(l).css_classes(["pill-button"]).halign(gtk::Align::Center).build();
        crate::ui::fit::button(&btn);
        btn.connect_clicked(move |_| on());
        b.append(&btn);
    }
    b
}

/// A card with an icon and a text (WarningCard).
pub fn warning_card(text: &str, icon_name: &str) -> gtk::Box {
    let b = hbox(14);
    b.add_css_class("ctrl-card");
    b.append(&icon(icon_name, 22, &["error-icon"]));
    let l = label(text, &[]);
    l.set_hexpand(true);
    b.append(&l);
    b
}

/// Opens a link in the browser (doesn't count as leaving for the lock).
pub fn open_uri(parent: &impl IsA<gtk::Widget>, uri: &str) {
    let win = parent.as_ref().root().and_downcast::<gtk::Window>();
    crate::ui::lock::expect_return();
    gtk::UriLauncher::new(uri).launch(win.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
}

/// A spinner for "working…" (shown only while it spins).
pub fn spinner() -> adw::Spinner {
    adw::Spinner::builder().width_request(28).height_request(28).halign(gtk::Align::Center).build()
}

/// A text view without a scroller of its own only knows its own lines: while you type past the edge, its page stays where it
/// is and you no longer see what you write. So after each change you make, the page follows the line with the cursor, if that
/// is out of sight or under the floating tab bar.
pub fn follows_cursor(view: &gtk::TextView) {
    use gtk::prelude::*;
    let (view, asked) = (view.downgrade(), std::rc::Rc::new(std::cell::Cell::new(false)));
    let Some(buffer) = view.upgrade().map(|v| v.buffer()) else { return };
    // (Typing, Enter, deleting and pasting; not a text the app puts in.)
    buffer.connect_end_user_action(move |_| {
        let Some(v) = view.upgrade().filter(|v| v.has_focus() && !asked.replace(true)) else { return };
        // The text, and with it the page, gets its new height in the frames after this.
        let (asked, height, frames) = (asked.clone(), std::cell::Cell::new(-1.0), std::cell::Cell::new(0));
        v.add_tick_callback(move |v, _| {
            frames.set(frames.get() + 1);
            let page = v.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
            let upper = page.as_ref().map_or(0.0, |p| p.vadjustment().upper());
            if frames.get() < 3 || (height.replace(upper) != upper && frames.get() < 12) {
                return gtk::glib::ControlFlow::Continue;
            }
            asked.set(false);
            if let Some(page) = page {
                line_in_sight(v, &page);
            }
            gtk::glib::ControlFlow::Break
        });
    });
}

fn line_in_sight(v: &gtk::TextView, page: &gtk::ScrolledWindow) {
    use gtk::prelude::*;
    let line = v.cursor_locations(None).0;
    let (x, y) = v.buffer_to_window_coords(gtk::TextWindowType::Widget, line.x(), line.y());
    let at = |w: &gtk::Widget, x: i32, y: i32| v.compute_point(w, &gtk::graphene::Point::new(x as f32, y as f32));
    let Some(top) = at(page.upcast_ref(), x, y).map(|p| f64::from(p.y())) else { return };
    let (a, bottom) = (page.vadjustment(), top + f64::from(line.height()));
    let room = a.page_size();
    // The tab bar lies over the middle of the end of the page.
    let covered = || {
        let root = v.root()?.upcast::<gtk::Widget>();
        let p = at(&root, v.width() / 2, y + line.height() / 2)?;
        let on = root.pick(f64::from(p.x()), f64::from(p.y()), gtk::PickFlags::INSENSITIVE)?;
        Some(on != *v.upcast_ref::<gtk::Widget>() && !on.is_ancestor(v) && !v.is_ancestor(&on))
    };
    let by = if top < 0.0 {
        top - 8.0
    } else if bottom > room {
        bottom + 8.0 - room
    } else if top > room / 2.0 && covered().unwrap_or(false) {
        (bottom + 96.0 - room).clamp(0.0, top)
    } else {
        return;
    };
    a.set_value(a.value() + by);
}
