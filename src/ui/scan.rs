// SPDX-License-Identifier: GPL-3.0-only
//! The QR scanner (QrScanDialog in AddFlows.kt): the back camera full screen, reading one QR code
//! on the phone (rqrr). Frames stay in memory and are never saved; the camera is only open while
//! the scanner shows.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene};

use crate::camera;
use crate::i18n::t;
use crate::ui::window::Window;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Viewfinder {
        pub texture: RefCell<Option<gdk::Texture>>,
        /// Degrees clockwise the frames are turned to stand upright.
        pub rotation: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Viewfinder {
        const NAME: &'static str = "AuthCtrlViewfinder";
        type Type = super::Viewfinder;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Viewfinder {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }
    }

    impl WidgetImpl for Viewfinder {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            s.append_color(&gdk::RGBA::BLACK, &graphene::Rect::new(0.0, 0.0, w, h));
            let Some(t) = self.texture.borrow().clone() else { return };
            let rot = self.rotation.get().rem_euclid(360);
            let (tw, th) = (t.width() as f32, t.height() as f32);
            let (rw, rh) = if rot % 180 == 90 { (th, tw) } else { (tw, th) };
            // Filling the screen, like PreviewView's FILL_CENTER.
            let scale = (w / rw).max(h / rh);
            s.save();
            s.translate(&graphene::Point::new(w / 2.0, h / 2.0));
            s.rotate(rot as f32);
            s.scale(scale, scale);
            s.append_texture(&t, &graphene::Rect::new(-tw / 2.0, -th / 2.0, tw, th));
            s.restore();
        }

        fn measure(&self, _o: gtk::Orientation, _for: i32) -> (i32, i32, i32, i32) {
            (32, 320, -1, -1)
        }
    }
}

glib::wrapper! {
    pub struct Viewfinder(ObjectSubclass<imp::Viewfinder>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// A frame for the screen (made small) or a result.
enum Msg {
    Frame(Vec<u8>, u32, u32),
    Found(String),
}

/// The whole frame turned grey at about [width] pixels wide (for reading the code).
fn luma(f: &camera::Frame, width: u32) -> (Vec<u8>, usize, usize) {
    let step = (f.width / width.max(1)).max(1);
    let (w, h) = ((f.width / step) as usize, (f.height / step) as usize);
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let row = y * step as usize * f.stride as usize;
        for x in 0..w {
            let i = row + x * step as usize * 4;
            if let Some(p) = f.data.get(i..i + 3) {
                out[y * w + x] = ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
            }
        }
    }
    (out, w, h)
}

/// A smaller copy of the frame for the screen (every [f]th pixel), RGBX without padding.
fn small(f: &camera::Frame, target: u32) -> (Vec<u8>, u32, u32) {
    let step = (f.width / target.max(1)).max(1);
    let (w, h) = (f.width / step, f.height / step);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let row = y * step as usize * f.stride as usize;
        for x in 0..w as usize {
            let s = row + x * step as usize * 4;
            if let Some(p) = f.data.get(s..s + 4) {
                out[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 4].copy_from_slice(p);
            }
        }
    }
    (out, w, h)
}

/// Opens the scanner; a code found goes to [crate::ui::add::open_found].
pub fn open(w: &Window) {
    let d = adw::Dialog::builder().title(t("Scan a QR code")).content_width(480).content_height(800).build();
    d.add_css_class("scanner");
    let overlay = gtk::Overlay::new();
    let vf: Viewfinder = glib::Object::new();
    vf.set_hexpand(true);
    vf.set_vexpand(true);
    overlay.set_child(Some(&vf));
    let bottom = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(16).valign(gtk::Align::End).halign(gtk::Align::Fill).margin_start(24).margin_end(24).margin_bottom(32).build();
    let prompt = gtk::Label::builder().label(t("Point the camera at the QR code")).wrap(true).justify(gtk::Justification::Center).css_classes(["scan-prompt"]).build();
    bottom.append(&prompt);
    let cancel = crate::ui::widgets::primary(t("Cancel"));
    bottom.append(&cancel);
    overlay.add_overlay(&bottom);
    d.set_child(Some(&overlay));
    {
        let d2 = d.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(d) = d2.upgrade() {
                d.close();
            }
        });
    }

    let (tx, rx) = async_channel::bounded::<Msg>(2);
    let session: std::rc::Rc<RefCell<Option<camera::Session>>> = Default::default();
    // One flag for each time the camera is opened: true ends that time.
    let stop: std::rc::Rc<RefCell<Arc<AtomicBool>>> = std::rc::Rc::new(RefCell::new(Arc::new(AtomicBool::new(true))));
    let halt = {
        let (session, stop) = (session.clone(), stop.clone());
        move || {
            stop.borrow().store(true, Ordering::Relaxed);
            // Closing the camera waits for libcamera: on a worker thread.
            if let Some(s) = session.borrow_mut().take() {
                std::thread::spawn(move || drop(s));
            }
        }
    };
    // The camera runs only while the scanner is in front of you: not behind another app or the app lock.
    {
        let (session, tx, vf_weak, prompt, halt) = (session.clone(), tx.clone(), vf.downgrade(), prompt.downgrade(), halt.clone());
        crate::ui::in_front::watch(&vf, move |on| {
            if !on {
                halt();
                return;
            }
            let stop = {
                let new = Arc::new(AtomicBool::new(false));
                stop.replace(new.clone());
                new
            };
            let (session, tx, vf, prompt) = (session.clone(), tx.clone(), vf_weak.clone(), prompt.clone());
            // Open the camera on a worker thread (libcamera takes a moment to start).
            let closed = stop.clone();
            glib::spawn_future_local(async move {
                let opened = gio::spawn_blocking(move || -> Result<camera::Session, String> {
                    let n = AtomicU32::new(0);
                    let found = AtomicBool::new(false);
                    let handler: camera::Handler = Box::new(move |f| {
                        if stop.load(Ordering::Relaxed) || found.load(Ordering::Relaxed) {
                            return;
                        }
                        let i = n.fetch_add(1, Ordering::Relaxed);
                        if i.is_multiple_of(2) {
                            let (px, w, h) = small(f, 640);
                            let _ = tx.try_send(Msg::Frame(px, w, h));
                        }
                        // Every third frame is read for a code (the others keep the picture moving).
                        if i.is_multiple_of(3) {
                            let (l, w, h) = luma(f, 960);
                            if let Some(text) = authcore::qr::decode_luma(&l, w, h) {
                                found.store(true, Ordering::Relaxed);
                                let _ = tx.try_send(Msg::Found(text));
                            }
                        }
                    });
                    #[cfg(feature = "testhooks")]
                    if crate::hook!("AUTHCTRL_TEST_CAMERA").is_ok() {
                        return Ok(camera::Session::made_up(handler));
                    }
                    let id = camera::back_camera().ok_or_else(|| "no camera".to_string())?;
                    camera::Session::open(&id, 1280, 720, handler)
                })
                .await;
                match opened {
                    Ok(Ok(s)) => match vf.upgrade() {
                        Some(v) if !closed.load(Ordering::Relaxed) => {
                            v.imp().rotation.set(s.rotation);
                            session.replace(Some(s));
                        }
                        // Closed before the camera was ready: closed again at once.
                        _ => {
                            std::thread::spawn(move || drop(s));
                        }
                    },
                    _ => {
                        if let Some(p) = prompt.upgrade() {
                            p.set_label(t("AuthCtrl can't open the camera. You can add the account from a picture or by hand."));
                        }
                    }
                }
            });
        });
    }
    {
        let (vf, d2, w2) = (vf.downgrade(), d.downgrade(), w.clone());
        glib::spawn_future_local(async move {
            while let Ok(m) = rx.recv().await {
                match m {
                    Msg::Frame(px, fw, fh) => {
                        let Some(v) = vf.upgrade() else { break };
                        let t = gdk::MemoryTexture::new(fw as i32, fh as i32, gdk::MemoryFormat::R8g8b8x8, &glib::Bytes::from_owned(px), (fw * 4) as usize);
                        v.imp().texture.replace(Some(t.upcast()));
                        v.queue_draw();
                    }
                    Msg::Found(text) => {
                        if let Some(d) = d2.upgrade() {
                            d.close();
                        }
                        crate::ui::add::open_found(&w2, &text);
                        break;
                    }
                }
            }
        });
    }
    d.connect_closed(move |_| halt());
    drop(tx);
    d.present(Some(w.widget()));
}
