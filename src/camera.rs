// SPDX-License-Identifier: GPL-3.0-only
//! The camera, through the same small libcamera bridge as CameraCtrl (cpp/ccam.h): the cameras
//! libcamera knows, and a processed viewfinder stream whose frames are lent to a callback on
//! libcamera's thread. Only used while the QR scanner is open; frames stay in memory.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

#[repr(C)]
struct CImage {
    data: *const u8,
    len: usize,
    width: u32,
    height: u32,
    stride: u32,
    fourcc: u32,
    packed: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Meta {
    have: u32,
    sequence: u32,
    timestamp_ns: i64,
    exposure_us: i32,
    gain: f32,
    lens: f32,
    af_state: i32,
    colour_temp: i32,
    colour_gains: [f32; 2],
    ccm: [f32; 9],
    frame_duration_us: i64,
    lux: f32,
    black_levels: [i32; 4],
}

const SET_AF_MODE: u32 = 1 << 6;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Controls {
    set: u32,
    ae: i32,
    exposure_us: i32,
    gain: f32,
    ev: f32,
    awb: i32,
    colour_gains: [f32; 2],
    af_mode: i32,
    lens: f32,
    af_trigger: i32,
    frame_duration_us: [i64; 2],
}

#[repr(C)]
struct CSession {
    _private: [u8; 0],
}

type FrameCb = extern "C" fn(*mut c_void, *const CImage, *const CImage, *const Meta);

unsafe extern "C" {
    fn ccam_info_json() -> *mut c_char;
    fn ccam_free(s: *mut c_char);
    fn ccam_open(id: *const c_char, w: u32, h: u32, raw: c_int, initial: *const Controls, cb: FrameCb, user: *mut c_void, orientation: *mut c_int, err: *mut c_char, errlen: usize) -> *mut CSession;
    fn ccam_close(s: *mut CSession);
    /// The bridge's rule for how much of a frame is read (cpp/ccam_bounds.h).
    #[cfg(test)]
    fn ccam_frame_len_checked(plane_offset: u64, plane_length: u64, map_len: u64, used: u64) -> usize;
}

/// One frame: RGBX/BGRX pixels (4 bytes each), rows [stride] bytes apart.
pub struct Frame<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

pub type Handler = Box<dyn FnMut(&Frame) + Send>;

/// The main back camera's id (or the first camera), from libcamera's list; None without cameras.
pub fn back_camera() -> Option<String> {
    let text = unsafe {
        let p = ccam_info_json();
        if p.is_null() {
            return None;
        }
        let s = CStr::from_ptr(p).to_string_lossy().to_string();
        ccam_free(p);
        s
    };
    pick_back(&text)
}

/// Of the cameras on the back the one with the largest sensor (the main camera, not the
/// wide-angle one): libcamera lists cameras in the order their drivers happened to load, which
/// differs from start to start, so "the first on the back" was sometimes the wide-angle lens.
fn pick_back(info: &str) -> Option<String> {
    let list = authcore::json::parse(info).ok()?;
    let cams: Vec<&authcore::json::JObj> = list.as_arr()?.iter().filter_map(|c| c.as_obj()).collect();
    let area = |c: &authcore::json::JObj| -> i64 {
        let v: Vec<i64> = c.opt_arr("pixel_array").map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
        if v.len() == 2 { v[0].max(0).saturating_mul(v[1].max(0)) } else { 0 }
    };
    let mut back: Vec<&&authcore::json::JObj> = cams.iter().filter(|c| c.opt_int("location") == Some(1)).collect();
    // Largest first; equal sensors by id, so the choice never depends on the list's order.
    back.sort_by_key(|c| (std::cmp::Reverse(area(c)), c.opt_str("id").unwrap_or_default()));
    back.first().map(|c| **c).or_else(|| cams.first().copied())?.opt_str("id")
}

/// Whether [len] bytes hold [height] rows of 4-byte pixels, [stride] apart (the last row needn't
/// be padded to the stride): a frame shorter than its rows is never handed on.
fn holds(len: usize, width: u32, height: u32, stride: u32) -> bool {
    let (h, stride, row) = (height as usize, stride as usize, (width as usize).saturating_mul(4));
    if width == 0 || h == 0 || stride < row {
        return false;
    }
    stride.checked_mul(h - 1).and_then(|n| n.checked_add(row)).is_some_and(|need| len >= need)
}

extern "C" fn trampoline(user: *mut c_void, main: *const CImage, _raw: *const CImage, _meta: *const Meta) {
    if main.is_null() || user.is_null() {
        return;
    }
    // SAFETY: [user] is the Box<Handler> made in open(), alive until ccam_close returns; the image
    // is lent for the duration of this call.
    unsafe {
        let h = &mut *(user as *mut Handler);
        let c = &*main;
        if c.data.is_null() || !holds(c.len, c.width, c.height, c.stride) {
            return;
        }
        let f = Frame { data: std::slice::from_raw_parts(c.data, c.len), width: c.width, height: c.height, stride: c.stride };
        h(&f);
    }
}

/// An open camera: frames go to the handler until it's dropped.
pub struct Session {
    p: *mut CSession,
    user: *mut Handler,
    /// Set in a test with a made-up picture instead of the camera; false ends it.
    test: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Degrees clockwise to turn the frames upright.
    pub rotation: i32,
}

// SAFETY: the session is only opened, kept and closed; libcamera calls back on its own thread.
unsafe impl Send for Session {}

impl Session {
    pub fn open(id: &str, width: u32, height: u32, handler: Handler) -> Result<Session, String> {
        let cid = CString::new(id).map_err(|_| "id".to_string())?;
        let user = Box::into_raw(Box::new(handler));
        let mut err = [0 as c_char; 256];
        let mut orientation: c_int = 1;
        // Continuous autofocus, for codes held close.
        let initial = Controls { set: SET_AF_MODE, af_mode: 2, ..Default::default() };
        let p = unsafe { ccam_open(cid.as_ptr(), width, height, 0, &initial, trampoline, user as *mut c_void, &mut orientation, err.as_mut_ptr(), err.len()) };
        if p.is_null() {
            unsafe { drop(Box::from_raw(user)) };
            return Err(unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().to_string());
        }
        let rotation = match orientation {
            6 => 90,
            3 => 180,
            8 => 270,
            _ => 0,
        };
        Ok(Session { p, user, test: None, rotation })
    }
}

impl Session {
    /// For checking the scanner without a camera (`AUTHCTRL_TEST_CAMERA`, test builds only): grey frames of a
    /// moving bar, ten a second. The phone's camera isn't opened.
    #[cfg(feature = "testhooks")]
    pub fn made_up(mut handler: Handler) -> Session {
        use std::sync::atomic::{AtomicBool, Ordering};
        let on = std::sync::Arc::new(AtomicBool::new(true));
        let run = on.clone();
        eprintln!("TEST camera: on");
        std::thread::spawn(move || {
            let (w, h) = (640usize, 480usize);
            let mut n = 0usize;
            while run.load(Ordering::Relaxed) {
                let px: Vec<u8> = (0..w * h).flat_map(|i| if (i % w).abs_diff(n * 16 % w) < 20 { [230u8, 230, 230, 255] } else { [70u8, 70, 70, 255] }).collect();
                handler(&Frame { data: &px, width: w as u32, height: h as u32, stride: (w * 4) as u32 });
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            eprintln!("TEST camera: off after {n} frames");
        });
        Session { p: std::ptr::null_mut(), user: std::ptr::null_mut(), test: Some(on), rotation: 0 }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(on) = &self.test {
            on.store(false, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        // SAFETY: ccam_close stops the camera; no callback runs after it returns.
        unsafe {
            ccam_close(self.p);
            drop(Box::from_raw(self.user));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn len(offset: u64, length: u64, map: u64, used: u64) -> usize {
        unsafe { ccam_frame_len_checked(offset, length, map, used) }
    }

    /// The frame size rule with the layouts real cameras report: a real frame is always handed on
    /// whole, and nothing is ever read past the plane or its mapping.
    #[test]
    fn frame_len_real_layouts() {
        // The scanner's 1280x960 and 1600x1200 XBGR8888 frames: the plane is the picture.
        for (w, h) in [(1280u64, 960u64), (1600, 1200), (1920, 1080)] {
            let plane = w * 4 * h;
            assert_eq!(len(0, plane, plane, plane), plane as usize);
            assert!(holds(plane as usize, w as u32, h as u32, (w * 4) as u32));
            // Drivers that report nothing filled (0) for every frame: the whole plane.
            assert_eq!(len(0, plane, plane, 0), plane as usize);
            // A plane rounded up to whole pages, or at an offset inside a larger mapping.
            let pages = plane.div_ceil(4096) * 4096;
            assert_eq!(len(0, pages, pages, plane), plane as usize);
            assert_eq!(len(4096, plane, plane + 8192, plane), plane as usize);
        }
        // A stride wider than the row; the last row without its padding.
        assert!(holds(5200 * 959 + 5120, 1280, 960, 5200));
    }

    /// The main back camera whatever order libcamera lists the cameras in.
    #[test]
    fn back_camera_choice() {
        let cams = [
            r#"{"id":"front","model":"s5kkd1","location":0,"pixel_array":[6528,4896]}"#,
            r#"{"id":"wide","model":"ov13b10","location":1,"pixel_array":[4208,3120]}"#,
            r#"{"id":"main","model":"imx896","location":1,"pixel_array":[8192,6144]}"#,
        ];
        for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let json = format!("[{}]", order.iter().map(|i| cams[*i]).collect::<Vec<_>>().join(","));
            assert_eq!(pick_back(&json).as_deref(), Some("main"));
        }
        // Only a front camera, or none.
        assert_eq!(pick_back(&format!("[{}]", cams[0])).as_deref(), Some("front"));
        assert_eq!(pick_back("[]"), None);
        assert_eq!(pick_back("nonsense"), None);
    }

    /// What a faulty driver could say: never more than the plane, never outside the mapping.
    #[test]
    fn frame_len_hostile() {
        let plane = 6400u64 * 1200;
        assert_eq!(len(0, plane, plane, plane + 1), plane as usize);
        assert_eq!(len(0, plane, plane, u64::MAX), plane as usize);
        assert_eq!(len(0, plane, plane - 1, plane), 0);
        assert_eq!(len(1, plane, plane, plane), 0);
        assert_eq!(len(u64::MAX, 16, plane, 16), 0);
        assert_eq!(len(16, u64::MAX, plane, 16), 0);
        assert_eq!(len(0, 0, plane, 0), 0);
        assert!(!holds(6400 * 1199 + 6399, 1600, 1200, 6400));
        assert!(!holds(1 << 20, 1600, 1200, 100));
        assert!(!holds(usize::MAX, 0, 1200, 6400));
        assert!(!holds(100, 4, u32::MAX, u32::MAX));
    }
}
