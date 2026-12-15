// SPDX-License-Identifier: GPL-3.0-only
//! Small drawn widgets: the countdown ring of a code (CountdownRing in CodesScreen.kt), drawn as
//! GSK strokes (no cairo, no textures), and a QR code (QrImage in TransferScreen.kt): black
//! modules on white whatever the theme, with a quiet zone, scaled with sharp edges.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

mod ring_imp {
    use super::*;

    #[derive(Default)]
    pub struct Ring {
        pub fraction: Cell<f32>,
        pub warn: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Ring {
        const NAME: &'static str = "AuthCtrlRing";
        type Type = super::Ring;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Ring {}

    impl WidgetImpl for Ring {
        fn measure(&self, _o: gtk::Orientation, _for: i32) -> (i32, i32, i32, i32) {
            (36, 36, -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let size = (w.width().min(w.height())) as f32;
            let stroke = 3.5f32;
            let r = (size - stroke) / 2.0;
            let (cx, cy) = (w.width() as f32 / 2.0, w.height() as f32 / 2.0);
            // The track in the palette's raised tone (ProgressTrack); the arc in the widget's CSS
            // colour (the accent, or the warning amber for the last 5 seconds).
            let t = crate::theme::palette().track;
            let track = gdk::RGBA::new(t.0, t.1, t.2, 1.0);
            let fg = w.color();
            let b = gsk::PathBuilder::new();
            b.add_circle(&graphene::Point::new(cx, cy), r);
            s.append_stroke(&b.to_path(), &gsk::Stroke::new(stroke), &track);
            let f = self.fraction.get().clamp(0.0, 1.0);
            if f > 0.001 {
                let b = gsk::PathBuilder::new();
                if f >= 0.999 {
                    b.add_circle(&graphene::Point::new(cx, cy), r);
                } else {
                    // Clockwise from the top.
                    let a = std::f32::consts::TAU * f;
                    b.move_to(cx, cy - r);
                    b.svg_arc_to(r, r, 0.0, f > 0.5, true, cx + r * a.sin(), cy - r * a.cos());
                }
                let st = gsk::Stroke::new(stroke);
                st.set_line_cap(gsk::LineCap::Round);
                s.append_stroke(&b.to_path(), &st, &fg);
            }
        }
    }
}

glib::wrapper! {
    pub struct Ring(ObjectSubclass<ring_imp::Ring>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Ring {
    fn default() -> Self {
        let r: Ring = glib::Object::new();
        r.add_css_class("code-ring");
        r
    }
}

impl Ring {
    pub fn set(&self, fraction: f32, warn: bool) {
        let imp = self.imp();
        if (imp.fraction.get() - fraction).abs() < 0.0005 && imp.warn.get() == warn {
            return;
        }
        imp.fraction.set(fraction);
        if imp.warn.replace(warn) != warn {
            if warn {
                self.add_css_class("warn");
            } else {
                self.remove_css_class("warn");
            }
        }
        self.queue_draw();
    }
}

mod qr_imp {
    use super::*;

    #[derive(Default)]
    pub struct Qr {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub modules: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Qr {
        const NAME: &'static str = "AuthCtrlQr";
        type Type = super::Qr;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Qr {}

    impl WidgetImpl for Qr {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            match o {
                gtk::Orientation::Horizontal => (160, 320, -1, -1),
                _ => {
                    let w = if for_size > 0 { for_size } else { 320 };
                    (w.min(360), w.min(360), -1, -1)
                }
            }
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let side = (w.width().min(w.height())) as f32;
            let x0 = (w.width() as f32 - side) / 2.0;
            let rect = graphene::Rect::new(x0, 0.0, side, side);
            // The white card (24 corners, 20 padding), then the code in whole pixels per module.
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(rect, 24.0));
            s.append_color(&gdk::RGBA::WHITE, &rect);
            s.pop();
            let Some(t) = self.texture.borrow().clone() else { return };
            let n = self.modules.get().max(1) as f32;
            let inner = side - 40.0;
            let cell = (inner / n).floor().max(1.0);
            let qside = cell * n;
            let off = (side - qside) / 2.0;
            s.append_scaled_texture(&t, gsk::ScalingFilter::Nearest, &graphene::Rect::new(x0 + off, off, qside, qside));
        }
    }
}

glib::wrapper! {
    pub struct Qr(ObjectSubclass<qr_imp::Qr>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Qr {
    /// A QR code for [text] (error correction medium, as on Android); [description] for screen readers.
    pub fn new(text: &str, description: &str) -> Qr {
        let q: Qr = glib::Object::new();
        q.set_hexpand(true);
        q.update_property(&[gtk::accessible::Property::Label(description)]);
        if let Ok(code) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) {
            let n = code.size();
            let mut px = vec![255u8; (n * n) as usize];
            for y in 0..n {
                for x in 0..n {
                    if code.get_module(x, y) {
                        px[(y * n + x) as usize] = 0;
                    }
                }
            }
            let bytes = glib::Bytes::from_owned(px);
            let t = gdk::MemoryTexture::new(n, n, gdk::MemoryFormat::G8, &bytes, n as usize);
            q.imp().texture.replace(Some(t.upcast()));
            q.imp().modules.set(n);
        }
        q
    }
}
