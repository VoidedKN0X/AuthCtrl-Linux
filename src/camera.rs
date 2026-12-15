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
}

/// One frame: RGBX/BGRX pixels (4 bytes each), rows [stride] bytes apart.
pub struct Frame<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

pub type Handler = Box<dyn FnMut(&Frame) + Send>;

/// The back camera's id (or the first one), from libcamera's list; None without cameras.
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
    let list = authcore::json::parse(&text).ok()?;
    let cams = list.as_arr()?;
    let pick = cams.iter().filter_map(|c| c.as_obj()).find(|c| c.opt_int("location") == Some(1)).or_else(|| cams.iter().filter_map(|c| c.as_obj()).next())?;
    pick.opt_str("id")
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
        if c.data.is_null() || c.width == 0 || c.height == 0 {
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
        Ok(Session { p, user, rotation })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: ccam_close stops the camera; no callback runs after it returns.
        unsafe {
            ccam_close(self.p);
            drop(Box::from_raw(self.user));
        }
    }
}
