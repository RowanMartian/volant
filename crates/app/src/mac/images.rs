//! Pictures of what's in the Vault: photos through ImageIO, and a frame of a
//! film through AVFoundation. Not for the main thread.

use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::NSURL;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;

/// A small picture, and the size of what it's of.
pub struct Small {
    pub wide: u32,
    pub high: u32,
    pub data: Vec<u8>,
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageSourceCreateWithData(data: &CFData, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCopyPropertiesAtIndex(source: *mut c_void, i: usize, options: *const c_void) -> *mut CFDictionary;
    fn CGImageSourceCreateThumbnailAtIndex(source: *mut c_void, i: usize, options: *const c_void) -> *mut CGImage;
    fn CGImageDestinationCreateWithData(to: &CFMutableData, kind: &CFString, count: usize, options: *const c_void) -> *mut c_void;
    fn CGImageDestinationAddImage(to: *mut c_void, image: &CGImage, properties: *const c_void);
    fn CGImageDestinationFinalize(to: *mut c_void) -> bool;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static CFString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static CFString;
    static kCGImagePropertyPixelWidth: &'static CFString;
    static kCGImagePropertyPixelHeight: &'static CFString;
    static kCGImagePropertyOrientation: &'static CFString;
    static kCGImageDestinationLossyCompressionQuality: &'static CFString;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(o: *const c_void);
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

/// `CMTime`: a time in parts of a second.
#[repr(C)]
#[derive(Clone, Copy)]
struct Time {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}
// SAFETY: as in CMTime.h.
unsafe impl Encode for Time {
    const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]);
}
unsafe impl RefEncode for Time {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

fn number(d: &CFDictionary, key: &CFString) -> Option<i64> {
    // SAFETY: ImageIO's dictionaries have strings for keys, and these are numbers.
    unsafe {
        let v = d.value(key as *const CFString as *const c_void) as *const CFType;
        v.as_ref()?.downcast_ref::<CFNumber>()?.as_i64()
    }
}

fn dictionary(all: &[(&CFString, &CFNumber)]) -> CFRetained<CFDictionary<CFString, CFNumber>> {
    let (keys, values): (Vec<&CFString>, Vec<&CFNumber>) = all.iter().copied().unzip();
    CFDictionary::from_slices(&keys, &values)
}

fn saved(image: &CGImage) -> Option<Vec<u8>> {
    // (Only a PNG can be see-through.)
    let clear = !matches!(CGImage::alpha_info(Some(image)).0, 0 | 5 | 6);
    let out = CFMutableData::new(None, 0)?;
    let quality = dictionary(&[(unsafe { kCGImageDestinationLossyCompressionQuality }, &CFNumber::new_f64(0.85))]);
    // SAFETY: what's created here is released here.
    let done = unsafe {
        let kind = CFString::from_str(if clear { "public.png" } else { "public.jpeg" });
        let to = CGImageDestinationCreateWithData(&out, &kind, 1, std::ptr::null());
        if to.is_null() {
            return None;
        }
        CGImageDestinationAddImage(to, image, CFRetained::as_ptr(&quality).as_ptr() as *const c_void);
        let done = CGImageDestinationFinalize(to);
        CFRelease(to);
        done
    };
    done.then(|| out.to_vec())
}

pub fn small(data: &[u8], most: u32) -> Option<Small> {
    let data = CFData::from_bytes(data);
    // SAFETY: what's created here is released here.
    unsafe {
        let source = CGImageSourceCreateWithData(&data, std::ptr::null());
        if source.is_null() {
            return None;
        }
        let about = NonNull::new(CGImageSourceCopyPropertiesAtIndex(source, 0, std::ptr::null())).map(|p| CFRetained::from_raw(p));
        let how = dictionary(&[
            (kCGImageSourceCreateThumbnailFromImageAlways, &CFNumber::new_i32(1)),
            (kCGImageSourceCreateThumbnailWithTransform, &CFNumber::new_i32(1)),
            (kCGImageSourceThumbnailMaxPixelSize, &CFNumber::new_i32(most as i32)),
        ]);
        let image = NonNull::new(CGImageSourceCreateThumbnailAtIndex(source, 0, CFRetained::as_ptr(&how).as_ptr() as *const c_void)).map(|p| CFRetained::from_raw(p));
        CFRelease(source);
        let (about, image) = (about?, image?);
        let n = |key| number(&about, key).unwrap_or(0) as u32;
        let (w, h) = (n(kCGImagePropertyPixelWidth), n(kCGImagePropertyPixelHeight));
        let (wide, high) = if n(kCGImagePropertyOrientation) >= 5 { (h, w) } else { (w, h) };
        Some(Small { wide, high, data: saved(&image)? })
    }
}

/// A frame from near the start of a film.
pub fn film(path: &Path, most: u32) -> Option<Small> {
    let url = NSURL::fileURLWithPath(&super::ns(&path.to_string_lossy()));
    AnyClass::get(c"AVAssetImageGenerator")?;
    // SAFETY: these are their types in AVFoundation's headers; "copy" gives a
    // reference that's ours.
    let image = unsafe {
        let asset: Retained<AnyObject> = msg_send![class!(AVURLAsset), assetWithURL: &*url];
        let maker: Retained<AnyObject> = msg_send![class!(AVAssetImageGenerator), assetImageGeneratorWithAsset: &*asset];
        let _: () = msg_send![&*maker, setAppliesPreferredTrackTransform: true];
        let _: () = msg_send![&*maker, setMaximumSize: CGSize::new(most as f64, most as f64)];
        let long: Time = msg_send![&*asset, duration];
        let secs = if long.scale > 0 { long.value as f64 / long.scale as f64 } else { 0.0 };
        // (The very first is often black.)
        let at = Time { value: ((secs / 10.0).min(20.0) * 600.0) as i64, scale: 600, flags: 1, epoch: 0 };
        let image: *mut c_void = msg_send![&*maker, copyCGImageAtTime: at, actualTime: std::ptr::null_mut::<Time>(), error: std::ptr::null_mut::<*mut AnyObject>()];
        CFRetained::from_raw(NonNull::new(image as *mut CGImage)?)
    };
    let (w, h) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
    // (Its shape is what matters: how big the film is isn't told.)
    Some(Small { wide: w as u32, high: h as u32, data: saved(&image)? })
}
