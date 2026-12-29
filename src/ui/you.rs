// SPDX-License-Identifier: GPL-3.0-only
//! The You page (YouScreen.kt), opened from the profile picture on both tabs. AuthCtrl has no
//! online account, so the card at the top is your vault; then the way into Settings, and the
//! About section every Ctrl app ends with.

use adw::prelude::*;

use crate::data::vault;
use crate::i18n::{f, plural, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/AuthCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/AuthCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

pub fn page(w: &Window) -> adw::NavigationPage {
    let (sw, col) = page_column(24);
    let card = hbox(16);
    card.set_margin_top(10);
    card.set_margin_bottom(14);
    let tile = gtk::Box::builder().css_classes(["avatar-tile"]).hexpand(false).valign(gtk::Align::Center).build();
    let i = icon("authctrl-key-symbolic", 30, &[]);
    i.set_hexpand(true);
    tile.append(&i);
    card.append(&tile);
    let who = vbox(4);
    who.set_valign(gtk::Align::Center);
    who.append(&gtk::Label::builder().label(t("Your vault")).xalign(0.0).wrap(true).css_classes(["title-2"]).build());
    let n = vault::content().entries.len() as i64;
    who.append(&label(&format!("{} · {}", plural(n, "{n} account", "{n} accounts", &[]), t("Offline · nothing leaves this phone")), &["mono", "dim-label"]));
    card.append(&who);
    col.append(&card);

    let g = group(Some(t("App")), None);
    let w2 = w.clone();
    g.add(&nav_row(t("Settings"), Some(t("Appearance, codes, password and privacy")), Some("authctrl-tune-symbolic"), move || w2.push(&crate::ui::settings::page(&w2))));
    col.append(&g);

    let g = group(Some(t("About")), None);
    let w2 = w.clone();
    g.add(&nav_row(t("Report a bug"), Some(t("Found a problem or have an idea? Open an issue on GitHub")), Some("authctrl-bug-symbolic"), move || open_uri(w2.widget(), ISSUES_URL)));
    let w2 = w.clone();
    g.add(&nav_row(t("Source code"), Some("github.com/VoidedKN0X/AuthCtrl-Linux"), Some("authctrl-code-symbolic"), move || open_uri(w2.widget(), REPO_URL)));
    let w2 = w.clone();
    let lic = action_row(t("Licence"), Some("GNU General Public License v3.0"), Some("authctrl-gavel-symbolic"), move || open_uri(w2.widget(), LICENCE_URL));
    lic.add_suffix(&gtk::Label::builder().label("GPL-3.0").css_classes(["mono", "dim-label"]).build());
    col.append(&g);
    g.add(&lic);

    let foot = vbox(12);
    foot.set_margin_top(18);
    let w2 = w.clone();
    foot.append(&wide_button("authctrl-heart-symbolic", t("Support AuthCtrl"), true, move || open_uri(w2.widget(), SPONSOR_URL)));
    foot.append(&gtk::Label::builder().label(t("Google-free · Telemetry-free · arm64").to_uppercase()).justify(gtk::Justification::Center).wrap(true).css_classes(["footer-badges"]).build());
    foot.append(&gtk::Label::builder().label(f("AuthCtrl {version} · VKNXWorks", &[("version", &env!("CARGO_PKG_VERSION"))])).justify(gtk::Justification::Center).wrap(true).css_classes(["mono", "dim-label"]).build());
    col.append(&foot);
    sub_page(t("You"), &sw, &[])
}
