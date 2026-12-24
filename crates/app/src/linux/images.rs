//! Pictures of what's in the Vault: photos through GdkPixbuf, and a frame of a
//! film through GStreamer. Both came with WebKitGTK. Not for the main thread.

use super::ffi::*;
use std::ffi::{c_int, c_uint};
use std::path::Path;

/// A small picture, and the size of what it's of.
pub struct Small {
    pub wide: u32,
    pub high: u32,
    pub data: Vec<u8>,
}

#[repr(C)]
struct Size {
    most: c_int,
    wide: c_int,
    high: c_int,
}

/// Its size is known, and nothing's been drawn yet: says how big to make it.
unsafe extern "C" fn sized(loader: P, wide: c_int, high: c_int, out: P) {
    let s = &mut *(out as *mut Size);
    (s.wide, s.high) = (wide, high);
    let long = wide.max(high);
    if long > s.most {
        let to = |n: c_int| ((n as i64 * s.most as i64 / long as i64) as c_int).max(1);
        gdk_pixbuf_loader_set_size(loader, to(wide), to(high));
    }
}

/// A picture the right way up, no bigger than `most`; and how big it really is.
fn load(data: &[u8], most: u32) -> Option<(Obj, u32, u32)> {
    unsafe {
        let loader = Obj::own(gdk_pixbuf_loader_new());
        let mut size = Size { most: most as c_int, wide: 0, high: 0 };
        g_signal_connect_data(loader.ptr(), c"size-prepared".as_ptr(), sized as *const (), &mut size as *mut Size as P, NULL, 0);
        let mut err = std::ptr::null_mut();
        let fine = gdk_pixbuf_loader_write(loader.ptr(), data.as_ptr(), data.len(), &mut err) != 0;
        // (It has to be closed either way.)
        let mut late = std::ptr::null_mut();
        gdk_pixbuf_loader_close(loader.ptr(), &mut late);
        for e in [err, late] {
            if !e.is_null() {
                take_error(e);
            }
        }
        let raw = gdk_pixbuf_loader_get_pixbuf(loader.ptr());
        if raw.is_null() || !fine {
            return None;
        }
        let turned = text(gdk_pixbuf_get_option(raw, c"orientation".as_ptr())).parse().is_ok_and(|n: u8| n >= 5);
        let up = Obj::take(gdk_pixbuf_apply_embedded_orientation(raw))?;
        let (w, h) = if turned { (size.high, size.wide) } else { (size.wide, size.high) };
        Some((up, w.max(0) as u32, h.max(0) as u32))
    }
}

fn saved(pix: P) -> Option<Vec<u8>> {
    unsafe {
        let (mut out, mut len, mut err) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
        // (Only a PNG can be see-through.)
        let done = if gdk_pixbuf_get_has_alpha(pix) != 0 {
            gdk_pixbuf_save_to_buffer(pix, &mut out, &mut len, c"png".as_ptr(), &mut err, NONE)
        } else {
            gdk_pixbuf_save_to_buffer(pix, &mut out, &mut len, c"jpeg".as_ptr(), &mut err, c"quality".as_ptr(), c"85".as_ptr(), NONE)
        };
        if done == 0 {
            take_error(err);
            return None;
        }
        let data = std::slice::from_raw_parts(out, len).to_vec();
        g_free(out as P);
        Some(data)
    }
}

pub fn small(data: &[u8], most: u32) -> Option<Small> {
    let (pix, wide, high) = load(data, most)?;
    Some(Small { wide, high, data: saved(pix.ptr())? })
}

/// A picture to put on the screen. (Textures may go from thread to thread.)
pub struct Texture(pub Obj);
unsafe impl Send for Texture {}

pub fn texture(data: &[u8], most: u32) -> Option<Texture> {
    let (pix, ..) = load(data, most)?;
    unsafe { Obj::take(gdk_texture_new_for_pixbuf(pix.ptr())).map(Texture) }
}

/// A frame from near the start of a film.
pub fn film(path: &Path, most: u32) -> Option<Small> {
    extern "C" {
        fn dlopen(name: Str, how: c_int) -> P;
        fn dlsym(lib: P, name: Str) -> P;
    }
    const PAUSED: c_int = 3;
    const FLUSH_TO_KEY_FRAME: c_uint = 1 | 4;
    const TIME: c_int = 3;
    const SECOND: i64 = 1_000_000_000;
    unsafe {
        let lib = dlopen(c"libgstreamer-1.0.so.0".as_ptr(), 2);
        if lib.is_null() {
            return None;
        }
        let f = |name: Str| Some(dlsym(lib, name)).filter(|p| !p.is_null());
        // SAFETY: these are their types in GStreamer 1.x's headers.
        let init: unsafe extern "C" fn(P, P, *mut *mut GError) -> c_int = std::mem::transmute(f(c"gst_init_check".as_ptr())?);
        let launch: unsafe extern "C" fn(Str, *mut *mut GError) -> P = std::mem::transmute(f(c"gst_parse_launch".as_ptr())?);
        let by_name: unsafe extern "C" fn(P, Str) -> P = std::mem::transmute(f(c"gst_bin_get_by_name".as_ptr())?);
        let set: unsafe extern "C" fn(P, c_int) -> c_int = std::mem::transmute(f(c"gst_element_set_state".as_ptr())?);
        let get: unsafe extern "C" fn(P, *mut c_int, *mut c_int, u64) -> c_int = std::mem::transmute(f(c"gst_element_get_state".as_ptr())?);
        let length: unsafe extern "C" fn(P, c_int, *mut i64) -> c_int = std::mem::transmute(f(c"gst_element_query_duration".as_ptr())?);
        let seek: unsafe extern "C" fn(P, c_int, c_uint, i64) -> c_int = std::mem::transmute(f(c"gst_element_seek_simple".as_ptr())?);
        let mut err = std::ptr::null_mut();
        if init(NULL, NULL, &mut err) == 0 {
            take_error(err);
            return None;
        }
        let line = c"uridecodebin name=from ! videoconvert ! gdkpixbufsink name=to";
        let Some(pipe) = Obj::take(launch(line.as_ptr(), &mut err)) else {
            take_error(err);
            return None;
        };
        g_object_ref_sink(pipe.ptr());
        let from = Obj::take(by_name(pipe.ptr(), c"from".as_ptr()))?;
        let to = Obj::take(by_name(pipe.ptr(), c"to".as_ptr()))?;
        let file = Obj::own(g_file_new_for_path(c(&path.to_string_lossy()).as_ptr()));
        g_object_set(from.ptr(), c"uri".as_ptr(), c(&take_text(g_file_get_uri(file.ptr()))).as_ptr(), NONE);
        let ready = || get(pipe.ptr(), std::ptr::null_mut(), std::ptr::null_mut(), 8 * SECOND as u64) == 1;
        set(pipe.ptr(), PAUSED);
        let mut pix: P = NULL;
        if ready() {
            let mut long = 0;
            // (The very first is often black.)
            if length(pipe.ptr(), TIME, &mut long) != 0 && long > SECOND && seek(pipe.ptr(), TIME, FLUSH_TO_KEY_FRAME, (long / 10).min(20 * SECOND)) != 0 {
                ready();
            }
            g_object_get(to.ptr(), c"last-pixbuf".as_ptr(), &mut pix as *mut P, NONE);
        }
        set(pipe.ptr(), 1);
        let pix = Obj::take(pix)?;
        let (w, h) = (gdk_pixbuf_get_width(pix.ptr()), gdk_pixbuf_get_height(pix.ptr()));
        let most = (most as c_int).min(w.max(h));
        let to = |n: c_int| ((n as i64 * most as i64 / w.max(h).max(1) as i64) as c_int).max(1);
        let less = Obj::take(gdk_pixbuf_scale_simple(pix.ptr(), to(w), to(h), 2))?;
        Some(Small { wide: w as u32, high: h as u32, data: saved(less.ptr())? })
    }
}
