//! Pictures of what's in the Vault: photos through ImageIO, and a frame of a
//! film through AVFoundation, and a PDF's pages through Core Graphics. Not for the main thread.

use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_app_kit::{NSColor, NSFontWeightMedium, NSImage, NSImageSymbolConfiguration};
use objc2_foundation::{NSArray, NSURL};
use super::ns;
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

/// `CGAffineTransform`.
#[repr(C)]
struct Turn([f64; 6]);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGDataProviderCreateWithCFData(data: &CFData) -> *mut c_void;
    fn CGPDFDocumentCreateWithProvider(from: *mut c_void) -> *mut c_void;
    fn CGPDFDocumentIsUnlocked(d: *mut c_void) -> bool;
    fn CGPDFDocumentGetNumberOfPages(d: *mut c_void) -> usize;
    fn CGPDFDocumentGetPage(d: *mut c_void, n: usize) -> *mut c_void;
    fn CGPDFPageGetBoxRect(p: *mut c_void, which: i32) -> CGRect;
    fn CGPDFPageGetRotationAngle(p: *mut c_void) -> i32;
    fn CGPDFPageGetDrawingTransform(p: *mut c_void, which: i32, into: CGRect, turned: i32, keep: bool) -> Turn;
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGBitmapContextCreate(data: *mut c_void, wide: usize, high: usize, bits: usize, row: usize, space: *mut c_void, info: u32) -> *mut c_void;
    fn CGBitmapContextCreateImage(c: *mut c_void) -> *mut CGImage;
    fn CGContextSetRGBFillColor(c: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(c: *mut c_void, r: CGRect);
    fn CGContextScaleCTM(c: *mut c_void, x: f64, y: f64);
    fn CGContextConcatCTM(c: *mut c_void, t: Turn);
    fn CGContextDrawPDFPage(c: *mut c_void, p: *mut c_void);
}

/// kCGPDFCropBox: the part of a page that's for looking at.
const CROP: i32 = 1;

/// What Core Graphics made for us, let go of with this.
struct Held(*mut c_void);
impl Held {
    fn new(p: *mut c_void) -> Option<Self> {
        // (Not `then_some`: that would make one of nothing, and let go of it.)
        if p.is_null() { None } else { Some(Self(p)) }
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: it's ours, from a function that creates.
        unsafe { CFRelease(self.0) }
    }
}

fn document(data: &[u8]) -> Option<Held> {
    // SAFETY: the document keeps what it needs of the others.
    unsafe {
        let from = Held::new(CGDataProviderCreateWithCFData(&CFData::from_bytes(data)))?;
        Held::new(CGPDFDocumentCreateWithProvider(from.0)).filter(|d| CGPDFDocumentIsUnlocked(d.0))
    }
}

/// How big a page is, the way up it's shown.
///
/// # Safety
/// `page` is a page of a document that's still held.
unsafe fn size(page: *mut c_void) -> (f64, f64) {
    let s = CGPDFPageGetBoxRect(page, CROP).size;
    let (w, h) = (s.width.clamp(1.0, 20_000.0), s.height.clamp(1.0, 20_000.0));
    if CGPDFPageGetRotationAngle(page) % 180 == 0 { (w, h) } else { (h, w) }
}

/// The sizes of a PDF's pages. None if it can't be read, or wants a password.
pub fn pages(data: &[u8]) -> Option<Vec<(f64, f64)>> {
    let d = document(data)?;
    // SAFETY: pages count from one, and belong to the document.
    unsafe {
        Some((1..=CGPDFDocumentGetNumberOfPages(d.0)).filter_map(|n| {
            let p = CGPDFDocumentGetPage(d.0, n);
            (!p.is_null()).then(|| size(p))
        }).collect())
    }
}

/// One page (from 0) on white, about this wide.
pub fn page(data: &[u8], n: usize, across: f64) -> Option<Vec<u8>> {
    let d = document(data)?;
    // SAFETY: as above; what's created is held and let go of.
    unsafe {
        let p = CGPDFDocumentGetPage(d.0, n + 1);
        if p.is_null() {
            return None;
        }
        let (w, h) = size(p);
        // (A very long page would take too much memory.)
        let k = (across / w).min(8000.0 / h);
        let (wide, high) = ((w * k).round().max(1.0), (h * k).round().max(1.0));
        let space = Held::new(CGColorSpaceCreateDeviceRGB())?;
        // (kCGImageAlphaNoneSkipLast)
        let c = Held::new(CGBitmapContextCreate(std::ptr::null_mut(), wide as usize, high as usize, 8, 0, space.0, 5))?;
        CGContextSetRGBFillColor(c.0, 1.0, 1.0, 1.0, 1.0);
        CGContextFillRect(c.0, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(wide, high)));
        CGContextScaleCTM(c.0, wide / w, high / h);
        CGContextConcatCTM(c.0, CGPDFPageGetDrawingTransform(p, CROP, CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w, h)), 0, true));
        CGContextDrawPDFPage(c.0, p);
        saved(&CFRetained::from_raw(NonNull::new(CGBitmapContextCreateImage(c.0))?))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pdf_is_drawn() {
        // Two pages: a black square on the first, and the second lies on its side.
        let parts = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Count 2/Kids[3 0 R 5 0 R]>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]/Resources<<>>/Contents 4 0 R>>",
            "<</Length 18>>\nstream\n0 0 100 150 re f  \nendstream",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]/Resources<<>>/Rotate 90>>",
        ];
        let (mut body, mut table) = (String::from("%PDF-1.4\n"), String::from("xref\n0 6\n0000000000 65535 f \n"));
        for (i, p) in parts.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", body.len());
            body += &format!("{} 0 obj\n{p}\nendobj\n", i + 1);
        }
        let at = body.len();
        body += &format!("{table}trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
        assert_eq!(super::pages(body.as_bytes()), Some(vec![(200.0, 300.0), (300.0, 200.0)]));
        let jpeg = super::page(body.as_bytes(), 0, 400.0).unwrap();
        let small = super::small(&jpeg, 100).unwrap();
        assert_eq!((small.wide, small.high), (400, 600));
        assert!(super::page(body.as_bytes(), 2, 400.0).is_none() && super::pages(b"no").is_none());
    }
}

/// The symbols of Apple's that a page of Volant's may show in the Mac's own look, and the colour of
/// what's beside or below the cloud in the weather's. (A cloud is grey: white wouldn't show on glass.)
const SYMBOLS: [(&str, Option<Symbol>); 13] = [
    ("magnifyingglass", None),
    ("pencil", None),
    ("sun.max.fill", Some(Symbol::Sun)),
    ("moon.stars.fill", Some(Symbol::Moon)),
    ("cloud.sun.fill", Some(Symbol::Sun)),
    ("cloud.moon.fill", Some(Symbol::Moon)),
    ("cloud.fill", Some(Symbol::Rain)),
    ("cloud.drizzle.fill", Some(Symbol::Rain)),
    ("cloud.rain.fill", Some(Symbol::Rain)),
    ("cloud.snow.fill", Some(Symbol::Rain)),
    ("cloud.bolt.fill", Some(Symbol::Sun)),
    ("cloud.fog.fill", Some(Symbol::Fog)),
    ("plus", None),
];

#[derive(Clone, Copy)]
enum Symbol {
    Sun,
    Moon,
    Rain,
    Fog,
}

/// One of those as a PNG, large enough for any screen. What has no colours is black: it's for a mask.
pub fn symbol(name: &str) -> Option<Vec<u8>> {
    let (name, colors) = SYMBOLS.iter().find(|s| s.0 == name)?;
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)?;
    let mut how = NSImageSymbolConfiguration::configurationWithPointSize_weight(96.0, unsafe { NSFontWeightMedium });
    if let Some(c) = colors {
        let own = match c {
            Symbol::Sun => NSColor::systemYellowColor(),
            Symbol::Moon => NSColor::systemIndigoColor(),
            Symbol::Rain => NSColor::systemCyanColor(),
            Symbol::Fog => NSColor::systemGrayColor(),
        };
        let first = if name.starts_with("cloud") { NSColor::systemGrayColor() } else { own.clone() };
        how = how.configurationByApplyingConfiguration(&NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_retained_slice(&[first, own])));
    }
    let image = image.imageWithSymbolConfiguration(&how)?;
    // SAFETY: there's nothing in particular to draw it for.
    let drawn = unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    saved(&drawn)
}
