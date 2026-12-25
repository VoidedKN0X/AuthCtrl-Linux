// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl easter eggs (EasterEgg.kt): small hidden surprises that play over the whole screen for
//! a moment and go away by themselves. AuthCtrl has two: seven quick taps on "Your codes" (falling
//! green code) and holding the empty list (a golden glow). They never change any data, and draw
//! only while they play (GSK nodes, no cairo).

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    Matrix,
    Gold,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct EggArea {
        pub kind: Cell<Kind>,
        pub start: Cell<i64>,
        pub fade_at: Cell<f64>,
        pub cols: RefCell<Vec<(f32, f32, String)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EggArea {
        const NAME: &'static str = "AuthCtrlEgg";
        type Type = super::EggArea;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for EggArea {}

    impl WidgetImpl for EggArea {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let t = (glib::monotonic_time() - self.start.get()) as f64 / 1e6;
            let fade = self.fade_at.get();
            let alpha = if t > fade { (1.0 - (t - fade) / 0.5).clamp(0.0, 1.0) } else { 1.0 } as f32;
            let rect = graphene::Rect::new(0.0, 0.0, w, h);
            match self.kind.get() {
                Kind::Matrix => {
                    s.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.8 * alpha), &rect);
                    let green = gdk::RGBA::new(0x3C as f32 / 255.0, 1.0, 0x7A as f32 / 255.0, alpha);
                    let layout = obj.create_pango_layout(None);
                    let mut fd = gtk::pango::FontDescription::from_string("monospace");
                    fd.set_absolute_size(14.0 * gtk::pango::SCALE as f64);
                    layout.set_font_description(Some(&fd));
                    layout.set_spacing(2 * gtk::pango::SCALE);
                    for (x, speed, glyphs) in self.cols.borrow().iter() {
                        let top = h * (-0.4 + t as f32 * speed * 0.45);
                        if top > h {
                            continue;
                        }
                        layout.set_text(glyphs);
                        s.save();
                        s.translate(&graphene::Point::new(w * x, top));
                        s.append_layout(&layout, &green);
                        s.restore();
                    }
                }
                Kind::Gold => {
                    let r = w.max(h) * 0.75;
                    let gold = |a: f32| gdk::RGBA::new(1.0, 0xD5 as f32 / 255.0, 0x4F as f32 / 255.0, a);
                    s.append_radial_gradient(&rect, &graphene::Point::new(w / 2.0, h / 2.0), r, r, 0.0, 1.0, &[gsk::ColorStop::new(0.0, gold(0.4 * alpha)), gsk::ColorStop::new(1.0, gold(0.0))]);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct EggArea(ObjectSubclass<imp::EggArea>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

thread_local! {
    static SHOWING: RefCell<Option<(gtk::Widget, glib::SourceId)>> = const { RefCell::new(None) };
}

/// Forgets an egg that's playing (the window closed).
pub fn stop_all() {
    if let Some((_, id)) = SHOWING.with(|s| s.borrow_mut().take()) {
        id.remove();
    }
}

/// Takes an egg off the screen (locking, or a new one).
pub fn stop(w: &Window) {
    if let Some((widget, id)) = SHOWING.with(|s| s.borrow_mut().take()) {
        id.remove();
        w.top().remove_overlay(&widget);
    }
}

/// A small deterministic random sequence (the falling columns).
fn rand(seed: &mut u64) -> f32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed >> 33) as f64 / (1u64 << 31) as f64) as f32
}

pub fn fire(w: &Window, text: Option<&str>, kind: Kind) {
    stop(w);
    crate::app::haptic(crate::haptic::FIRM);
    let total_ms: u64 = if kind == Kind::Matrix { 3400 } else { 2800 };
    let fade_at = if kind == Kind::Matrix { 2.8 } else { 2.2 };
    let area: EggArea = glib::Object::new();
    area.set_can_target(false);
    let imp = area.imp();
    imp.kind.set(kind);
    imp.start.set(glib::monotonic_time());
    imp.fade_at.set(fade_at);
    let glyphs: Vec<char> = "ｱｲｳｴｵｶｷｸｹｺ01ﾊﾋﾌﾍﾎ".chars().collect();
    let mut seed = glib::monotonic_time() as u64;
    imp.cols.replace((0..28).map(|_| {
        let x = rand(&mut seed);
        let speed = 0.6 + rand(&mut seed) * 1.2;
        let g: String = (0..14).map(|_| glyphs[(rand(&mut seed) * glyphs.len() as f32) as usize % glyphs.len()].to_string()).collect::<Vec<_>>().join("\n");
        (x, speed, g)
    }).collect());
    let layer = gtk::Overlay::builder().can_target(false).build();
    layer.set_child(Some(&area));
    if let Some(text) = text {
        let bubble = gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).css_classes(["egg-bubble"]).halign(gtk::Align::Center).valign(gtk::Align::Start).margin_top(18).margin_start(24).margin_end(24).build();
        layer.add_overlay(&bubble);
        let b = bubble.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis((fade_at * 1000.0) as u64), move || {
            if let Some(b) = b.upgrade() {
                b.add_css_class("fading");
            }
        });
    }
    // Draws on the frame clock only while it plays.
    area.add_tick_callback(|a, _| {
        a.queue_draw();
        glib::ControlFlow::Continue
    });
    w.top().add_overlay(&layer);
    let w2 = w.clone();
    let id = glib::timeout_add_local_once(std::time::Duration::from_millis(total_ms), move || {
        if let Some((widget, _)) = SHOWING.with(|s| s.borrow_mut().take()) {
            w2.top().remove_overlay(&widget);
        }
    });
    SHOWING.with(|s| s.replace(Some((layer.upcast(), id))));
}
