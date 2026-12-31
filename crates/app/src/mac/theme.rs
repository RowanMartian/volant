//! The palette as AppKit colours, following the system's appearance.

use super::{ui, Browser};
pub use super::palette::{Rgba, Theme, DARK, LIGHT, PRIVATE};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor};
use objc2_core_graphics::CGColor;
use objc2_foundation::NSArray;
use std::cell::Cell;
use volant_core::store::Appearance;

thread_local! {
    static CURRENT: Cell<Theme> = const { Cell::new(LIGHT) };
}

pub fn current() -> Theme {
    CURRENT.with(|c| c.get())
}

pub fn ns(c: Rgba) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(c.0, c.1, c.2, c.3)
}

pub fn cg(c: Rgba) -> Retained<CGColor> {
    ns(c).CGColor()
}

pub fn is_dark(mtm: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let appearance = app.effectiveAppearance();
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    appearance.bestMatchFromAppearancesWithNames(&names).map(|n| &*n == unsafe { NSAppearanceNameDarkAqua }).unwrap_or(false)
}

pub fn apply_appearance(a: Appearance, mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let appearance = match a {
        Appearance::System => None,
        Appearance::Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
        Appearance::Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
    };
    app.setAppearance(appearance.as_deref());
}

/// The person chose an appearance in Settings.
pub fn apply(b: &mut Browser, a: Appearance) {
    apply_appearance(a, b.mtm);
    refresh(b);
}

/// Private tabs look different: the space in front may have changed.
pub fn follow(b: &mut Browser) {
    if is_private(&current()) == b.tabs.is_private() {
        return;
    }
    // The system's own parts, and pages, are dark along with it.
    let dark = if b.tabs.is_private() { NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) } else { None };
    b.window.setAppearance(dark.as_deref());
    let was = current();
    refresh(b);
    // The one colour turns into the other.
    super::anim::refill(&b.ui.root, &cg(was.side));
    super::anim::refill(&b.ui.content, &cg(was.content));
    super::switcher::refill(b, was.fill);
}

/// Things move into place, or are just there.
pub fn apply_motion(b: &mut Browser) {
    super::anim::refresh(b);
    crate::shared::flights::look(b);
}

/// Whether those are private tabs' colours, whatever they lie on.
pub fn is_private(t: &Theme) -> bool {
    t.side == PRIVATE.side
}

/// The Mac's own look, or Volant's.
pub fn apply_glass(b: &mut Browser) {
    // (A menu that's open is made of the other.)
    super::sheet::close();
    super::glass::refresh(b);
    b.webs.values().filter(|w| super::web::current_is_internal(&w.web)).for_each(|w| super::web::give_glass(&w.web, true));
    refresh(b);
    // (The jet rests in the one, and flies in the other.)
    crate::shared::flights::look(b);
}

/// Recomputes the theme from the current appearance and repaints everything.
pub fn refresh(b: &mut Browser) {
    let t = if b.tabs.is_private() { PRIVATE } else if is_dark(b.mtm) { DARK } else { LIGHT };
    CURRENT.with(|c| c.set(super::glass::colors(t)));
    ui::repaint(b);
    super::sheet::repaint(b);
}
