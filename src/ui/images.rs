// SPDX-License-Identifier: GPL-3.0-only
//! Account pictures and icon pack files as paintables (IconImages.kt): PNG and JPEG with GTK's own
//! loaders, SVG with the system's drawing reader after two checks have passed the file (no scripts, no
//! links; simple enough), all made small on a worker thread. Results are kept in a small cache, emptied when AuthCtrl
//! locks. Also: account pictures from your files, and QR codes read from pictures.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use authcore::codec::b64;
use authcore::iconpacks::{self, MIME_JPEG, MIME_PNG, MIME_SVG};
use authcore::otp::EntryIcon;

use crate::picsize;

/// Pictures are drawn at most this big (44 in the list, 56 on the edit screen, at scale 3).
const SIZE_PX: u32 = 168;
/// What the cache may hold (bytes of pixels), like Android's 4 MiB.
const CACHE_BYTES: usize = 4 * 1024 * 1024;

thread_local! {
    static CACHE: RefCell<VecDeque<(String, gdk::Paintable, usize)>> = const { RefCell::new(VecDeque::new()) };
}

/// Locking: every decoded picture goes.
pub fn clear() {
    CACHE.with(|c| c.borrow_mut().clear());
}

fn cached(key: &str) -> Option<gdk::Paintable> {
    CACHE.with(|c| c.borrow().iter().find(|(k, _, _)| k == key).map(|(_, p, _)| p.clone()))
}

fn remember(key: String, p: gdk::Paintable, bytes: usize) {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.push_back((key, p, bytes));
        while c.iter().map(|(_, _, b)| b).sum::<usize>() > CACHE_BYTES && c.len() > 1 {
            c.pop_front();
        }
    });
}

/// Decoded pixels made at most [SIZE_PX] on their longest side (a worker thread may do this).
fn small_texture(bytes: &[u8]) -> Option<gdk::Texture> {
    if !picsize::sent_opens(bytes) {
        return None;
    }
    let _turn = picsize::turn_for(bytes);
    let t = gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()?;
    let (w, h) = (t.width() as u32, t.height() as u32);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    if w.max(h) <= SIZE_PX {
        return Some(t);
    }
    Some(scale(&t, SIZE_PX))
}

/// [t] made at most [max] pixels on its longest side (a box filter), as RGBA.
fn scale(t: &gdk::Texture, max: u32) -> gdk::Texture {
    let (w, h) = (t.width() as usize, t.height() as usize);
    let mut d = gdk::TextureDownloader::new(t);
    d.set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied);
    let (src, stride) = d.download_bytes();
    let f = (w.max(h) as f64 / max as f64).max(1.0);
    let (nw, nh) = (((w as f64 / f).round() as usize).max(1), ((h as f64 / f).round() as usize).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let (y0, y1) = ((y as f64 * f) as usize, (((y + 1) as f64 * f) as usize).min(h).max((y as f64 * f) as usize + 1));
        for x in 0..nw {
            let (x0, x1) = ((x as f64 * f) as usize, (((x + 1) as f64 * f) as usize).min(w).max((x as f64 * f) as usize + 1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = yy * stride + xx * 4;
                    for k in 0..4 {
                        acc[k] += src[i + k] as u32;
                    }
                    n += 1;
                }
            }
            let o = (y * nw + x) * 4;
            for k in 0..4 {
                out[o + k] = (acc[k] / n.max(1)) as u8;
            }
        }
    }
    gdk::MemoryTexture::new(nw as i32, nh as i32, gdk::MemoryFormat::R8g8b8a8Premultiplied, &glib::Bytes::from_owned(out), nw * 4).upcast()
}

/// A drawing (SVG) as pixels, [SIZE_PX] on its longest side; None for one that isn't surely safe and simple: a small file can
/// keep the reader busy without end. A worker thread does this.
fn svg_texture(bytes: &[u8]) -> Option<gdk::Texture> {
    if !iconpacks::svg_safe(bytes) || !crate::plain_svg::plain(bytes) {
        return None;
    }
    let from = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(bytes));
    let p = gtk::gdk_pixbuf::Pixbuf::from_stream_at_scale(&from, SIZE_PX as i32, SIZE_PX as i32, true, gio::Cancellable::NONE).ok()?;
    Some(pixels(&p))
}

fn pixels(p: &gtk::gdk_pixbuf::Pixbuf) -> gdk::Texture {
    let format = if p.has_alpha() { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
    gdk::MemoryTexture::new(p.width(), p.height(), format, &p.read_pixel_bytes(), p.rowstride() as usize).upcast()
}

/// An account's picture for [done], or None when it can't be shown (the letter tile instead).
/// Decoded on a worker thread.
pub fn entry_paintable(icon: &EntryIcon, done: impl FnOnce(Option<gdk::Paintable>) + 'static) {
    let key = format!("e:{}", icon.hash.clone().unwrap_or_else(|| format!("{}:{}", icon.data.len(), &icon.data[..icon.data.len().min(64)])));
    if let Some(p) = cached(&key) {
        done(Some(p));
        return;
    }
    let Ok(bytes) = b64::decode(&icon.data) else {
        done(None);
        return;
    };
    // Aegis treats a picture without a MIME type as JPEG.
    let mime = icon.mime.clone().map(|m| m.to_lowercase()).unwrap_or_else(|| MIME_JPEG.into());
    decode(key, bytes, mime, done);
}

/// An icon file of an installed pack, for [done].
pub fn file_paintable(path: PathBuf, mime: &'static str, done: impl FnOnce(Option<gdk::Paintable>) + 'static) {
    let key = format!("f:{}", path.display());
    if let Some(p) = cached(&key) {
        done(Some(p));
        return;
    }
    glib::spawn_future_local(async move {
        let bytes = gio::spawn_blocking(move || std::fs::read(path).ok().filter(|b| b.len() <= iconpacks::MAX_ICON_BYTES)).await.ok().flatten();
        match bytes {
            Some(b) => decode(key, b, mime.to_string(), done),
            None => done(None),
        }
    });
}

/// A picture as large as the letter tile it takes the place of. (A gtk::Picture took the size of its pixels: twice as large.)
pub fn tile(p: &gdk::Paintable, size: i32) -> gtk::Image {
    let i = gtk::Image::builder().paintable(p).pixel_size(size).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["avatar-picture"]).build();
    i.set_overflow(gtk::Overflow::Hidden);
    i
}

fn decode(key: String, bytes: Vec<u8>, mime: String, done: impl FnOnce(Option<gdk::Paintable>) + 'static) {
    let read = match mime.as_str() {
        MIME_SVG => svg_texture,
        MIME_PNG | MIME_JPEG => small_texture,
        _ => return done(None),
    };
    glib::spawn_future_local(async move {
        let t = gio::spawn_blocking(move || read(&bytes)).await.ok().flatten();
        let p: Option<gdk::Paintable> = t.map(|t| {
            let size = (t.width() * t.height() * 4) as usize;
            let p: gdk::Paintable = t.upcast();
            remember(key, p.clone(), size);
            p
        });
        done(p);
    });
}

/// A photo that was taken with the phone turned, the right way up; None when it is already.
fn upright(bytes: &[u8]) -> Option<gdk::Texture> {
    let from = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(bytes));
    let p = gtk::gdk_pixbuf::Pixbuf::from_stream(&from, gio::Cancellable::NONE).ok()?;
    if p.option("orientation").is_none_or(|o| o == "1") {
        return None;
    }
    Some(pixels(&p.apply_embedded_orientation()?))
}

/// A picture from your files as an account picture: at most 512 by 512 pixels like Aegis; a PNG
/// or JPEG that's small enough is kept as it is, anything else becomes a PNG. Off the main thread.
pub fn entry_icon_from_file(path: PathBuf) -> Option<EntryIcon> {
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > 32 * 1024 * 1024 || !picsize::opens(&bytes, picsize::OWN) {
        return None;
    }
    let _turn = picsize::turn_for(&bytes);
    let t = gdk::Texture::from_bytes(&glib::Bytes::from(&bytes)).ok()?;
    let (w, h) = (t.width() as u32, t.height() as u32);
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let is_png = iconpacks::looks_like(MIME_PNG, &bytes);
    let is_jpeg = iconpacks::looks_like(MIME_JPEG, &bytes);
    // A phone's photo says how it was held; GTK's own reading leaves it on its side.
    let turned = if is_jpeg { upright(&bytes) } else { None };
    if turned.is_none() && w.max(h) <= 512 && (is_png || is_jpeg) {
        return Some(iconpacks::entry_icon(&bytes, if is_png { MIME_PNG } else { MIME_JPEG }));
    }
    let t = turned.unwrap_or(t);
    let small = if w.max(h) > 512 { scale(&t, 512) } else { t };
    let png = small.save_to_png_bytes();
    Some(iconpacks::entry_icon(&png, MIME_PNG))
}

/// The text of the first QR code in a picture (a screenshot or photo), or None. Off the main thread.
pub fn qr_from_file(path: PathBuf) -> Option<String> {
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > 64 * 1024 * 1024 || !picsize::opens(&bytes, picsize::OWN) {
        return None;
    }
    let _turn = picsize::turn_for(&bytes);
    let t = gdk::Texture::from_bytes(&glib::Bytes::from(&bytes)).ok()?;
    let t = if t.width().max(t.height()) > 2400 { scale(&t, 2400) } else { t };
    let (w, h) = (t.width() as usize, t.height() as usize);
    let mut d = gdk::TextureDownloader::new(&t);
    d.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (px, stride) = d.download_bytes();
    let luma: Vec<u8> = (0..w * h)
        .map(|i| {
            let (y, x) = (i / w, i % w);
            let p = &px[y * stride + x * 4..y * stride + x * 4 + 4];
            // Transparent pixels count as white (a QR code on a see-through background).
            let a = p[3] as u32;
            let l = (p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8;
            ((l * a + 255 * (255 - a)) / 255) as u8
        })
        .collect();
    authcore::qr::decode_luma(&luma, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A QR code in a PNG file (made here, never a real account) is read back, also when big.
    #[test]
    fn qr_codes_from_png_files() {
        let link = "otpauth://totp/Example:alex@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";
        for scale in [4usize, 30] {
            let (px, side) = authcore::qr::render(link, scale);
            let t = gdk::MemoryTexture::new(side as i32, side as i32, gdk::MemoryFormat::G8, &glib::Bytes::from_owned(px), side);
            let path = std::env::temp_dir().join(format!("authctrl-qr-test-{}-{scale}.png", authcore::otp::new_uuid()));
            t.save_to_png(&path).unwrap();
            assert_eq!(Some(link.to_string()), qr_from_file(path.clone()));
            let icon = entry_icon_from_file(path.clone()).unwrap();
            assert_eq!(Some("image/png".to_string()), icon.mime);
            std::fs::remove_file(path).unwrap();
        }
        assert_eq!(None, qr_from_file("/nonexistent/authctrl.png".into()));
    }

    /// A photo of a phone that was held upright (its left edge is the top) becomes an upright picture.
    #[test]
    fn a_turned_photo_is_set_upright() {
        let (w, h) = (400, 200);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [255u8, 0, 0] } else { [0, 0, 255] }).collect();
        let pb = gtk::gdk_pixbuf::Pixbuf::from_bytes(&glib::Bytes::from_owned(px), gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, w, h, w * 3);
        let jpeg = pb.save_to_bufferv("jpeg", &[("quality", "95")]).unwrap();
        let mut turned = jpeg[..2].to_vec();
        turned.extend(b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        turned.extend(&jpeg[2..]);
        let icon = |bytes: &[u8]| {
            let path = std::env::temp_dir().join(format!("authctrl-turned-{}.jpg", authcore::otp::new_uuid()));
            std::fs::write(&path, bytes).unwrap();
            let icon = entry_icon_from_file(path.clone()).unwrap();
            std::fs::remove_file(path).unwrap();
            icon
        };
        assert_eq!(Some("image/jpeg".to_string()), icon(&jpeg).mime);
        let t = gdk::Texture::from_bytes(&glib::Bytes::from_owned(b64::decode(&icon(&turned).data).unwrap())).unwrap();
        assert_eq!((200, 400), (t.width(), t.height()));
        let (px, stride) = gdk::TextureDownloader::new(&t).download_bytes();
        // (Blue, green, red.) What was left is at the top now.
        assert!(px[10 * stride + 402] > 200 && px[390 * stride + 400] > 200);
    }

    /// ICONS=<dir>: how many of the drawings there show, and how long they take.
    #[test]
    fn icons_that_show() {
        let Ok(dir) = std::env::var("ICONS") else { return };
        let (mut all, mut shown, mut longest, from) = (0, 0, 0, std::time::Instant::now());
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let (b, at) = (std::fs::read(e.path()).unwrap(), std::time::Instant::now());
            all += 1;
            shown += svg_texture(&b).is_some_and(|t| t.width().max(t.height()) == SIZE_PX as i32) as u32;
            longest = longest.max(at.elapsed().as_millis());
        }
        eprintln!("{shown} of {all} icons show, {} ms each, {longest} ms the longest", from.elapsed().as_millis() / all.max(1));
    }

    #[test]
    fn what_could_never_end_is_refused() {
        for b in [&b"\xff\x0a\0\0\0\0\0\0"[..], b"\0\0\0\x0cJXL \r\n\x87\n", b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><mask id='m'/></svg>"] {
            assert!(small_texture(b).is_none() && svg_texture(b).is_none());
            let path = std::env::temp_dir().join(format!("authctrl-refused-{}.png", authcore::otp::new_uuid()));
            std::fs::write(&path, b).unwrap();
            assert!(entry_icon_from_file(path.clone()).is_none() && qr_from_file(path.clone()).is_none());
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn downscaled_pictures() {
        let px = vec![200u8; 1000 * 600 * 4];
        let t: gdk::Texture = gdk::MemoryTexture::new(1000, 600, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(px), 4000).upcast();
        let s = scale(&t, 168);
        assert_eq!((168, 101), (s.width(), s.height()));
    }
}

#[cfg(test)]
mod fixture_tests {
    /// QR_FIXTURES=<dir> (made-up codes made with qrencode): every qr-*.png there is read.
    #[test]
    fn fixtures() {
        let Ok(dir) = std::env::var("QR_FIXTURES") else { return };
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("qr-") {
                eprintln!("{n}: {:?}", super::qr_from_file(e.path()).map(|t| t.len()));
            }
        }
    }
}
