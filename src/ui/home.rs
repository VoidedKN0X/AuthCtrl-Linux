// SPDX-License-Identifier: GPL-3.0-only
//! The two tabs on the floating tab bar (AppRoot.kt): Codes and Vault. Settings and About open
//! from the profile picture at the top right of both tabs.

use std::cell::RefCell;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::widgets::*;
use crate::ui::window::Window;

thread_local! {
    static STACK: RefCell<Option<glib::WeakRef<adw::ViewStack>>> = const { RefCell::new(None) };
}

use gtk::glib;

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, the selected tab a soft
/// accent pill with its icon and name, the others just their icon.
fn tab_bar(stack: &adw::ViewStack, tabs: &[(&'static str, &'static str, &'static str)]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Image, gtk::Label)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::from_icon_name(icon_name);
        // Shortens (…) before the floating bar gets wider than the screen (large text, long translations).
        let label = gtk::Label::builder().label(*title).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["ctrl-tab-label"]).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.downgrade(), *name);
        b.connect_clicked(move |_| {
            let Some(st) = st.upgrade() else { return };
            if st.visible_child_name().as_deref() != Some(n) {
                crate::app::haptic("button-pressed");
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((name, b, img, label));
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b, img, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            img.set_pixel_size(if sel { 18 } else { 20 });
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

pub fn select_tab(name: &str) {
    // Not borrowed while switching: the tab's notify handlers run at once.
    if let Some(st) = STACK.with(|s| s.borrow().as_ref().and_then(|w| w.upgrade())) {
        st.set_visible_child_name(name);
    }
}

/// The profile picture (ProfileButton): a person on a square tile with the accent badge (the
/// vault lock is on), opening You.
pub fn profile_button(w: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().icon_name("avatar-default-symbolic").css_classes(["profile-button"]).tooltip_text(t("You")).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(t("You"))]);
    let w = w.clone();
    b.connect_clicked(move |_| w.push(&crate::ui::you::page(&w)));
    let o = gtk::Overlay::new();
    o.set_child(Some(&b));
    let badge = gtk::Box::builder().css_classes(["profile-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).can_target(false).build();
    o.add_overlay(&badge);
    o.set_valign(gtk::Align::Center);
    o.upcast()
}

/// A tab's top (TabTitle): the "AuthCtrl" wordmark with [trailing] and the profile picture, then
/// the tab's big title underneath.
pub fn tab_title(w: &Window, title: &str, trailing: &[&gtk::Widget]) -> (gtk::Box, gtk::Label) {
    let b = vbox(2);
    b.add_css_class("tab-head");
    let top = hbox(10);
    top.set_size_request(-1, 44);
    let mark = gtk::Label::builder().label("AuthCtrl").css_classes(["wordmark"]).xalign(0.0).hexpand(true).build();
    top.append(&mark);
    for t in trailing {
        top.append(*t);
    }
    top.append(&profile_button(w));
    b.append(&top);
    let l = gtk::Label::builder().label(title).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["tab-title"]).build();
    b.append(&l);
    (b, l)
}

pub fn page(w: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    stack.add_css_class("ctrl-blur-source");
    stack.add_titled(&crate::ui::codes::view(w), Some("codes"), t("Codes"));
    stack.add_titled(&crate::ui::vault_tab::view(w), Some("vault"), t("Vault"));
    let bar = tab_bar(&stack, &[("codes", t("Codes"), "authctrl-password-symbolic"), ("vault", t("Vault"), "authctrl-shield-symbolic")]);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    // The page scrolls on under the bar, blurred (blurbar.rs, like Android's Haze blur of 44dp
    // behind the floating bar; solid with "Reduce transparency").
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bar_blur.set_halign(gtk::Align::Center);
    bar_blur.set_valign(gtk::Align::End);
    overlay.add_overlay(&bar_blur);
    STACK.with(|s| s.replace(Some(stack.downgrade())));
    #[cfg(feature = "testhooks")]
    crate::ui::frametest::schedule(&stack, "AUTHCTRL_TEST_FRAMES");
    if let Ok(t) = crate::hook!("AUTHCTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    adw::NavigationPage::builder().title("AuthCtrl").tag("home").child(&overlay).build()
}
