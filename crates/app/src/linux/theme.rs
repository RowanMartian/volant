//! The look: GNOME's own (libadwaita's colours, fonts and light or dark), kept
//! flat. Surfaces are told apart by fill alone: no borders, shadows or gradients.

use super::ffi::*;
use super::gtk::{set_class, when_changed};
use super::{web, Browser};
use crate::shared::palette::TILE_COLORS;
use std::cell::Cell;
use volant_core::store::Appearance;

thread_local! {
    static PROVIDER: Cell<P> = const { Cell::new(NULL) };
    static PRIVATE: Cell<bool> = const { Cell::new(false) };
}

/// One of the look's colours, by the name libadwaita has for it.
pub fn color(b: &Browser, name: &str) -> Color {
    let mut col = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    unsafe { gtk_style_context_lookup_color(gtk_widget_get_style_context(b.window), c(name).as_ptr(), &mut col) };
    col
}

pub fn css_color(c: Color) -> String {
    let n = |x: f32| (x * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", n(c.r), n(c.g), n(c.b))
}

pub fn start(b: &mut Browser) {
    unsafe {
        let p = gtk_css_provider_new();
        // Above libadwaita's, below the person's own (800).
        gtk_style_context_add_provider_for_display(gdk_display_get_default(), p, 700);
        PROVIDER.with(|c| c.set(p));
        let look = adw_style_manager_get_default();
        // (The desktop's accent colour can be chosen from GNOME 47 on.)
        when_changed(look, "accent-color", repaint);
        when_changed(look, "dark", refresh);
        // (The desktop's own setting, while it's running.)
        when_changed(gtk_settings_get_default(), "gtk-enable-animations", show_motion);
    }
    // What the desktop says first.
    let on = std::mem::replace(&mut b.settings.motion, true);
    calm(b);
    b.settings.motion = on;
    apply_motion(b);
    refresh(b);
}

/// The person chose an appearance in Settings.
pub fn apply(b: &mut Browser, _: Appearance) {
    refresh(b);
}

/// Private tabs look different: the space in front may have changed.
pub fn follow(b: &mut Browser) {
    if PRIVATE.with(|p| p.get()) != b.tabs.is_private() {
        refresh(b);
    }
}

/// Whether the desktop asks for things not to move.
pub fn calm(b: &Browser) -> bool {
    thread_local!(static CALM: Cell<bool> = const { Cell::new(false) });
    // (While Volant's own setting is off, GTK's says no for it.)
    if b.settings.motion {
        let mut on: std::ffi::c_int = 1;
        unsafe { g_object_get(gtk_settings_get_default(), ANIMATIONS.as_ptr(), &mut on as *mut std::ffi::c_int, NONE) };
        CALM.with(|c| c.set(on == 0));
    }
    CALM.with(|c| c.get())
}

const ANIMATIONS: &std::ffi::CStr = c"gtk-enable-animations";

/// Whether things move now.
pub fn lively(b: &Browser) -> bool {
    b.settings.motion && !calm(b)
}

/// Things move into place, or are just there: GTK's own, and Volant's.
pub fn apply_motion(b: &mut Browser) {
    unsafe {
        let all = gtk_settings_get_default();
        if b.settings.motion {
            gtk_settings_reset_property(all, ANIMATIONS.as_ptr());
        } else {
            g_object_set(all, ANIMATIONS.as_ptr(), 0 as std::ffi::c_int, NONE);
        }
    }
    show_motion(b);
}

fn show_motion(b: &mut Browser) {
    let on = lively(b);
    set_class(b.window, "lively", on);
    super::water::set_lively(on);
    crate::shared::flights::look(b);
}

/// Works out the look and repaints everything in it.
pub fn refresh(b: &mut Browser) {
    let private = b.tabs.is_private();
    PRIVATE.with(|p| p.set(private));
    unsafe {
        // Whatever the desktop says (0), light (1) or dark (4). Pages follow it too.
        let scheme = match b.settings.appearance {
            _ if private => 4,
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 4,
        };
        adw_style_manager_set_color_scheme(adw_style_manager_get_default(), scheme);
        // Menus stand clear of the page and of the window's side, with nothing
        // drawn round them.
        let colors = match super::pages::is_dark() {
            _ if private => PRIVATE_COLORS,
            true => "@define-color raised shade(@view_bg_color, 3.1); @define-color sheet shade(@popover_bg_color, 1.16);",
            false => "@define-color raised @view_bg_color; @define-color sheet shade(@popover_bg_color, .86);",
        };
        let css = colors.to_string() + CSS + &tile_css();
        gtk_css_provider_load_from_data(PROVIDER.with(|p| p.get()), c(&css).as_ptr(), -1);
    }
    repaint(b);
}

/// What GTK doesn't draw follows too.
fn repaint(b: &mut Browser) {
    for w in b.webs.values() {
        web::paint_background(b, w.view.ptr());
    }
    super::pages::tell(b, super::pages::News::Motion);
}

/// The colours of the letter tiles, which are the same in light and dark.
fn tile_css() -> String {
    let pots: String = volant_core::notes::PALETTE.iter().enumerate().map(|(i, c)| format!(".volant .pot{i} {{ background-color: {}; }}\n", c[super::pages::is_dark() as usize])).collect();
    pots + &TILE_COLORS.iter().enumerate().map(|(i, c)| format!(".volant .letter.tile{i} {{ background-color: #{c:06x}; }}\n")).collect::<String>()
}

/// Private tabs, whatever the rest looks like.
const PRIVATE_COLORS: &str = "
@define-color accent_color #c4b0ff;
@define-color accent_bg_color #7c5cd6;
@define-color accent_fg_color #ffffff;
@define-color window_bg_color #2a2440;
@define-color view_bg_color #1f1b2e;
@define-color headerbar_bg_color #2a2440;
@define-color sidebar_bg_color #2a2440;
@define-color popover_bg_color #3a3357;
@define-color sheet #443b66;
@define-color dialog_bg_color #352e50;
@define-color raised #5b4f8a;
";

/// (GTK gives an overlay's children classes like "top" and "left": not names for ours.)
const CSS: &str = "
.volant { background-color: @sidebar_bg_color; }
.volant .sidebar-pane { background: none; border: none; box-shadow: none; }
.volant .sidebar-pane.over { background-color: @sidebar_bg_color; }
.volant overlay-split-view > .content-pane { background: none; }
.volant overlay-split-view > shadow, .volant overlay-split-view > border { background: none; min-width: 0; }
.volant toolbarview, .volant headerbar { background: none; box-shadow: none; border: none; }
.volant toolbarview > .top-bar, .volant toolbarview > .bottom-bar { background: none; box-shadow: none; }
.volant undershoot, .volant overshoot { background: none; box-shadow: none; }

.volant .address { background-color: alpha(currentColor, .08); border-radius: 9px; padding-right: 3px; }
.volant .address button { min-height: 28px; min-width: 28px; padding: 0; border-radius: 6px; }
.volant .address button.go { min-height: 36px; padding: 0 4px 0 10px; border-radius: 9px; font-weight: normal; background: none; }
.volant .address button.go.dim label, .volant .address button.off { opacity: .55; }
.volant .address button.on { color: @accent_color; }
.volant .switcher .track { background-color: alpha(currentColor, .08); border-radius: 9px; min-height: 30px; padding: 2px; }
.volant .switcher button.place { font-weight: 500; font-size: .92em; min-height: 26px; min-width: 0; padding: 0; margin: 2px 0; border-radius: 7px; background: none; }
.volant .switcher button.place label, .volant .switcher button.place image { opacity: .65; }
.volant .switcher button.place:hover label, .volant .switcher button.place:hover image, .volant .switcher button.place.on label, .volant .switcher button.place.on image { opacity: 1; }
.volant .switcher .dot { background-color: @accent_color; border-radius: 3px; min-width: 6px; min-height: 6px; }
.volant .switcher button.plus { min-width: 30px; min-height: 30px; padding: 0; }
.volant .switcher entry { min-height: 34px; padding: 0 10px; border-radius: 9px; }
.volant button.new-tab { font-weight: normal; padding: 0 10px; min-height: 34px; min-width: 0; }
.volant button.named { background-color: alpha(currentColor, .08); font-weight: normal; font-size: .9em; padding: 0 10px; min-height: 26px; }
.volant .wet > row:hover, .volant .wet > row:active { background: none; }
.volant .tab { padding: 0 4px 0 10px; border-radius: 9px; }
.volant .tab.small { padding: 0 12px; }
.volant .along .tab button { margin-left: -5px; }
.volant .tab.tight .title, .volant .tab.far .title { opacity: 0; }
.volant .tab.held { background-color: mix(@sidebar_bg_color, currentColor, .1); }
.volant .tab:focus-visible { outline: 2px solid alpha(@accent_color, .6); outline-offset: -2px; }
.volant .tab.asleep .title { opacity: .55; }
.volant .tab button { min-width: 24px; min-height: 24px; padding: 0; opacity: 0; }
.volant .tab:hover button, .volant .tab.on button, .volant .tab button:focus-visible { opacity: 1; }
.volant .tab.pinned button { opacity: 0; }
.volant .tab .pin { opacity: .55; }
.volant button.downloads { font-weight: normal; font-size: .9em; padding: 0 8px; }

.volant .holder { background-color: alpha(currentColor, .08); border-radius: 9px; padding: 2px; margin: 0 2px; }
.volant .holder button { min-width: 30px; min-height: 30px; padding: 0; border-radius: 7px; }
.volant .holder button.news image { color: @accent_color; }

.volant .letter { color: white; border-radius: 4px; font-size: 9px; font-weight: 700; min-width: 16px; min-height: 16px; }
.volant .big .letter { border-radius: 6px; font-size: 13px; min-width: 24px; min-height: 24px; }
.volant .tile { background-color: alpha(currentColor, .08); border-radius: 12px; min-width: 48px; min-height: 48px; }
.volant .tile .letter { border-radius: 12px; font-size: 20px; min-width: 48px; min-height: 48px; }

.volant .stage { background-color: @view_bg_color; border-radius: 12px; }
.volant .stage.full { border-radius: 0; }
.volant .loadbar { background-color: @accent_bg_color; border-radius: 0 2px 2px 0; }
.volant .scrim { background-color: alpha(black, .25); }

.volant .panel { padding: 8px; }
.volant .panel > entry { background: none; outline: none; min-height: 44px; font-size: 1.25em; padding: 0 10px; }
.volant .panel .row { border-radius: 9px; min-height: 46px; padding: 0 12px; }
.volant .panel .row:hover { background-color: alpha(currentColor, .05); }
.volant .panel .row.on { background: none; }

.volant .bar { padding: 6px; }
.volant .bar > label { margin: 0 8px; }

tooltip, tooltip.background { background-color: @sheet; color: @window_fg_color; border: none; box-shadow: none; outline: none; border-radius: 9px; }
tooltip > box { padding: 5px 9px; }
.volant popover > contents { background-color: @sheet; border: none; box-shadow: none; }
/* Volant's own menus: a drop of water goes behind the lines. */
.volant popover.fluid, .volant popover.fluid > contents { padding: 0; margin: 0; background: none; border: none; box-shadow: none; }
.volant .bank { padding: 14px; }
.volant .flows button, .volant .flows button:hover, .volant .flows button:active { background: none; box-shadow: none; }
popover.fluid .sheet-of { padding: 7px; }
popover.fluid .line { padding: 0 11px; min-height: 34px; border-radius: 10px; font-weight: normal; }
popover.fluid button.line, popover.fluid button.line:hover, popover.fluid button.line:active, popover.fluid button.tile-of, popover.fluid button.tile-of:hover, popover.fluid button.tile-of:active { background: none; outline: none; box-shadow: none; }
popover.fluid .line image { opacity: .75; }
popover.fluid .line .keys, popover.fluid .line .note { opacity: .5; font-size: .92em; }
popover.fluid .line .ticked { color: @accent_color; opacity: 1; }
popover.fluid .danger { color: @error_color; }
popover.fluid .apart { margin-top: 9px; }
popover.fluid .about { padding: 6px 11px 9px 9px; }
popover.fluid .emblem-of { background-color: alpha(currentColor, .1); border-radius: 9px; min-width: 32px; min-height: 32px; }
popover.fluid .tiles { padding-bottom: 2px; }
popover.fluid button.tile-of { padding: 9px 6px 7px; border-radius: 12px; min-width: 62px; font-weight: normal; font-size: .88em; }
popover.fluid button.tile-of.chosen { color: @accent_color; }
popover.fluid .line.plain { padding-right: 5px; }
popover.fluid .dial button { min-height: 26px; min-width: 26px; padding: 0; border-radius: 9px; outline: none; }
popover.fluid .dial button, popover.fluid .dial button:hover, popover.fluid .dial button:active { background: none; }
popover.fluid .dial .says { min-width: 52px; font-weight: normal; }
popover.fluid .back label { font-weight: bold; }

.volant dialog-host > dialog.floating sheet, .volant dialog.alert sheet, .volant dialog sheet { box-shadow: none; outline: none; }
.volant toast { box-shadow: none; outline: none; }
.volant switch > slider, .volant scale slider { box-shadow: none; }
.volant list.boxed-list, .volant .card { background-color: alpha(currentColor, .05); box-shadow: none; border-radius: 12px; }
.volant list.boxed-list > row { border: none; background: none; }
.volant list.boxed-list > row.activatable:hover { background-color: alpha(currentColor, .05); }
.volant list.boxed-list > row:first-child { border-top-left-radius: 12px; border-top-right-radius: 12px; }
.volant list.boxed-list > row:last-child { border-bottom-left-radius: 12px; border-bottom-right-radius: 12px; }

.volant .page { background-color: @view_bg_color; }
.volant .sheet { padding: 48px 18px 48px 18px; }
.volant .listhead { padding: 40px 24px 12px 24px; }
.volant .things { background: none; padding: 0 12px 36px 12px; }
.volant .things > row { padding: 0; border-radius: 9px; }
.volant .things > row .entry { padding: 0 6px 0 12px; min-height: 46px; }
.volant .things > row .entry button { opacity: 0; }
.volant .things > row:hover .entry button, .volant .things > row .entry button:focus-visible { opacity: 1; }
.volant .things > row .head { padding: 20px 12px 6px 12px; }
.volant .home entry { border-radius: 14px; min-height: 48px; padding: 0 16px; }
.volant .home .favourite { padding: 12px 4px 8px 4px; border-radius: 12px; font-weight: normal; }
.volant .home flowbox { padding: 0; }
.volant .home flowboxchild { padding: 0; background: none; }
.volant .weather { background-color: alpha(currentColor, .05); border-radius: 15px; padding: 12px 18px 12px 14px; margin: 18px; }
.volant .weather .degrees { font-size: 1.9em; font-weight: 700; }
.volant .edit { margin: 18px; }
.volant .facts > box { background-color: alpha(currentColor, .05); border-radius: 12px; padding: 14px; }
.volant textview, .volant textview > text { background: none; }
.volant .filters { background-color: alpha(currentColor, .05); border-radius: 12px; padding: 12px; }

.volant .private .head { padding: 18px 18px 8px 18px; }
.volant .hold { background-color: alpha(currentColor, .08); border-radius: 9px; padding: 2px; }
.volant .hold button { min-height: 28px; min-width: 30px; padding: 0 10px; border-radius: 7px; background: none; font-weight: 500; }
.volant .hold button.image-button { padding: 0; }
.volant .hold button label, .volant .hold button image { opacity: .65; }
.volant .hold button:hover label, .volant .hold button:hover image, .volant .hold button.on label, .volant .hold button.on image { opacity: 1; }
.volant list.wet { background: none; }
.volant list.wet > row:selected { background: none; }
.volant switch.water { background: none; padding: 3px; }
.volant .private .tools button.on, .volant .private .head button.on { color: @accent_color; }
.volant .private button.starry.on, .volant .private .star { color: #e5a50a; }
.volant .private .offer { background-color: alpha(@accent_bg_color, .12); border-radius: 12px; padding: 8px 8px 8px 14px; margin: 0 18px 8px 18px; }
.volant .private .sheet .offer, .volant .private .letterbox .offer { margin: 0; }
.volant .private .emblem { background-color: alpha(currentColor, .07); border-radius: 18px; padding: 18px; }
.volant .private .lock entry, .volant .private .sheet entry { border-radius: 10px; }
.volant .private entry, .volant .private passwordentry { outline: none; transition: background-color 130ms ease-out; }
.volant .private entry:focus-within { background-color: alpha(currentColor, .13); }
.volant .private .side { padding: 0 4px 12px 18px; }
.volant .private .side.alone { padding-right: 18px; }
.volant .private .side list, .volant .private .side listview { background: none; padding: 0; }
.volant .private .tools { padding: 4px 18px; }
.volant .private .notes > row { padding: 9px 12px; margin: 0 0 2px 0; border-radius: 10px; min-height: 0; }
.volant .private .paper { font-size: 1.12em; }
.volant .private .hint { font-size: 1.12em; }
.volant .private .pots { background-color: @sheet; border-radius: 16px; padding: 4px 8px; margin: 14px; }
.volant .private button.dip { min-width: 28px; min-height: 32px; padding: 0; border-radius: 9px; }
.volant .private button.dip.on { background-color: alpha(currentColor, .14); }
.volant .private .pot { min-width: 16px; min-height: 16px; border-radius: 8px; }
.volant .private .pot.pot0 { background-color: currentColor; }
.volant .private .nib { background-color: currentColor; border-radius: 99px; }
.volant button.chooser { min-height: 32px; padding: 0 12px; border-radius: 9px; font-weight: normal; background-color: alpha(currentColor, .07); }
.volant .private button.chooser { min-height: 28px; padding: 0 10px; border-radius: 8px; font-weight: 600; background-color: alpha(currentColor, .07); }
.volant .private button.chooser.on { background-color: @accent_bg_color; color: @accent_fg_color; }
.volant .private .mail > row { padding: 10px 12px; margin: 0 0 2px 0; border-radius: 10px; min-height: 0; }
.volant .private .mail > row.new .from, .volant .private .mail > row.new .subject { font-weight: 700; }
.volant .private .dot { min-width: 7px; min-height: 7px; border-radius: 4px; background-color: @accent_bg_color; }
.volant .private .state { padding: 0 4px; opacity: .7; }
.volant .private .state.error { opacity: 1; }
.volant .private button.more { font-weight: 600; margin: 6px 0; }
.volant .private .letterbox { padding: 0 24px 18px 20px; }
.volant .private .letterbox .tools { padding: 0; }
.volant .letter.face { border-radius: 11px; font-size: 16px; min-width: 40px; min-height: 40px; }
.volant .private .letterpaper { border-radius: 12px; }
.volant .private .letterpaper.white { background-color: white; }
.volant .private button.clip { border-radius: 10px; padding: 6px 12px; font-weight: 500; background-color: alpha(currentColor, .07); }
.volant .private flowboxchild { padding: 0; background: none; }
.volant .private button.service { border-radius: 14px; padding: 14px 6px 12px 6px; font-weight: 500; background-color: alpha(currentColor, .05); }
.volant .private button.service.on { background-color: alpha(@accent_bg_color, .2); }
.volant .private .photos { background: none; padding: 0 24px 24px 24px; }
.volant .private .photos > row { padding: 0 0 6px 0; background: none; }
.volant .private .month { padding: 16px 0 6px 0; font-size: 1.15em; }
.volant .private button.shot { padding: 0; min-width: 0; min-height: 0; border-radius: 8px; background: none; }
.volant .private .cell { border-radius: 8px; background-color: alpha(currentColor, .07); }
.volant .private .badge { color: white; background-color: alpha(black, .45); border-radius: 99px; padding: 5px; margin: 6px; }
.volant .private .tick { color: transparent; background-color: alpha(white, .7); border-radius: 99px; padding: 5px; margin: 6px; opacity: 0; }
.volant .private.choosing .tick, .volant .private .choosing .tick { opacity: 1; }
.volant .private button.shot.chosen .tick { color: @accent_fg_color; background-color: @accent_bg_color; }
.volant .private button.shot.chosen .cell { opacity: .72; }
.volant .private .footbar { padding: 10px 18px 14px 18px; }
.volant .private .files > row { padding: 7px 10px; margin: 0 0 2px 0; border-radius: 10px; }
.volant .private .filedesk { padding: 0 18px 18px 8px; }
.volant .private .filefoot { padding: 12px 0 0 4px; }
.volant .private .reading { background-color: alpha(currentColor, .05); border-radius: 12px; }
.volant .private .viewer { background-color: @view_bg_color; }
.volant .private .viewer .top { padding: 12px 14px 8px 14px; }
.volant .private .viewer .strip { padding: 10px; }
.volant .private .viewer .strip button.shot { opacity: .55; }
.volant .private .viewer .strip button.shot.on { opacity: 1; }
.volant .private .viewer button.arrow { min-width: 38px; min-height: 38px; margin: 0 14px; background-color: alpha(@view_bg_color, .8); }
.lively .private .viewer .strip button.shot { transition: opacity 130ms ease-out; }
.lively .private button.shot .cell { transition: opacity 130ms ease-out; }
.lively .private .letterbox { animation: appear 160ms ease-out; }
.lively .private .lock { animation: arrive 220ms ease-out; }
/* Things that move, once each and then they're still. Only in a lively window. */
@keyframes arrive { from { opacity: 0; transform: translateY(8px); } }
@keyframes appear { from { opacity: 0; } }
@keyframes appear-too { from { opacity: 0; } }
@keyframes go { to { opacity: 0; } }
@keyframes turn { from { transform: rotate(-90deg); } }
@keyframes turn-too { from { transform: rotate(-90deg); } }
.lively.volant, .lively .stage, .lively .page, .lively .sidebar-pane, .lively .track, .lively .holder, .lively .address { transition: background-color 260ms ease-out; }
.lively .opens { animation: appear 90ms ease-out; }
.lively .opens.scrim { animation: appear 160ms ease-out; }
.lively .goes { animation: go 120ms ease-in forwards; }
.lively .switcher .place label, .lively .switcher .place image { transition: opacity 130ms ease-out; }
.lively .tab .title { transition: opacity 150ms ease-out; }
.lively .tab.far .title { transition: opacity 70ms ease-out; }
.lively .tab button, .lively .things .entry button { transition: opacity 130ms ease-out, background-color 130ms ease-out; }
.lively .address button.go.one label { animation: appear 180ms ease-out; }
.lively .address button.go.two label { animation: appear-too 180ms ease-out; }
.lively button image { transition: transform 320ms cubic-bezier(.2, 2, .4, 1), opacity 130ms ease-out; }
/* Pressed, it gives; let go, it comes back a little further than it was. */
.lively button { transition: transform 340ms cubic-bezier(.2, 2.4, .4, 1), background-color 150ms ease-out, color 150ms ease-out, opacity 130ms ease-out; }
.lively button:active { transform: scale(.94); transition: transform 70ms ease-out, background-color 70ms ease-out; }
.lively .address button.go:active, .lively button.new-tab:active { transform: scale(.985); }
.lively windowcontrols button:active { transform: scale(.86); }
.lively list.boxed-list > row.activatable:active > box { transform: scale(.99); }
.lively list.boxed-list > row > box { transition: transform 300ms cubic-bezier(.2, 2, .4, 1); }
.lively button.back:hover image { transform: translateX(-2px); }
.lively button.back:active image { transform: translateX(-5px); }
.lively button.forward:hover image { transform: translateX(2px); }
.lively button.forward:active image { transform: translateX(5px); }
.lively button.reload image { animation: turn 260ms ease-out; }
.lively button.reload.stops image { animation: turn-too 260ms ease-out; }
.lively button.plus:hover image { transform: rotate(90deg); }
.lively button.gear:hover image { transform: rotate(60deg); }
.lively button.dips:active image { transform: scale(.8); }
.lively .home .come { animation: arrive 340ms ease-out backwards; }
.lively .home .come.second { animation-delay: 50ms; }
.lively .home .come.third { animation-delay: 100ms; }
.lively .home .favourite .tile { transition: transform 200ms ease-out; }
.lively .home .favourite:hover .tile { transform: translateY(-3px) scale(1.05); }
.lively .home .favourite:active .tile { transform: scale(.95); }
.lively .home .edit image { transition: transform 220ms ease-out; }
.lively .home .edit:hover image { transform: rotate(-10deg); }
.lively popover.fluid .sheet-of > * { animation: rise 300ms cubic-bezier(.22, 1.3, .4, 1) backwards; }
.lively popover.fluid.up .sheet-of > * { animation-name: sink; }
.lively popover.fluid .sheet-of > .n0 { animation-delay: 14ms; }
.lively popover.fluid .sheet-of > .n1 { animation-delay: 30ms; }
.lively popover.fluid .sheet-of > .n2 { animation-delay: 46ms; }
.lively popover.fluid .sheet-of > .n3 { animation-delay: 62ms; }
.lively popover.fluid .sheet-of > .n4 { animation-delay: 78ms; }
.lively popover.fluid .sheet-of > .n5 { animation-delay: 94ms; }
.lively popover.fluid .sheet-of > .n6 { animation-delay: 110ms; }
.lively popover.fluid .sheet-of > .n7 { animation-delay: 126ms; }
.lively popover.fluid .sheet-of > .n8 { animation-delay: 142ms; }
.lively popover.fluid .sheet-of > .n9 { animation-delay: 158ms; }
.lively popover.fluid .sheet-of > .n10 { animation-delay: 174ms; }
.lively popover.fluid .sheet-of > .n11 { animation-delay: 190ms; }
@keyframes rise { from { opacity: 0; transform: translateY(-9px); } }
@keyframes sink { from { opacity: 0; transform: translateY(9px); } }
@keyframes gives { 35% { transform: scale(1.16); } }
@keyframes gives-too { 35% { transform: scale(1.16); } }
.lively .dial .says.one label { animation: gives 260ms ease-out; }
.lively .dial .says.two label { animation: gives-too 260ms ease-out; }
.lively popover.fluid button.line image, .lively popover.fluid button.tile-of image { transition: transform 320ms cubic-bezier(.2, 2, .4, 1); }
.lively popover.fluid button.line:hover image { transform: scale(1.12); }
.lively popover.fluid button.tile-of:hover image { transform: translateY(-2px) scale(1.1); }
.lively popover.fluid button.line:active, .lively popover.fluid button.tile-of:active { transform: scale(.97); }
.lively popover.fluid button.line, .lively popover.fluid button.tile-of { transition: transform 260ms cubic-bezier(.2, 2, .4, 1); }
.lively .sheet, .lively .listhead, .lively .things { animation: arrive 260ms ease-out backwards; }
.volant .looks { background-color: alpha(currentColor, .05); border-radius: 15px; padding: 3px; }
.volant button.look { padding: 11px 6px 12px; border-radius: 12px; background: none; font-weight: normal; }
.volant button.have:hover { background-color: alpha(currentColor, .06); }
.volant button.have.on { background-color: alpha(@accent_bg_color, .22); }
.volant button.have image { opacity: .55; }
.volant button.have.on image { opacity: 1; color: @accent_color; transform: scale(1.12); }
.volant .small-window { background-color: mix(@sidebar_bg_color, currentColor, .06); border-radius: 9px; }
.volant .small-window.light { background-color: #dededf; color: #2e2e33; }
.volant .small-window.light .leaf { background-color: #ffffff; }
.volant .small-window.dark { background-color: #47474c; color: #ffffff; }
.volant .small-window.dark .leaf { background-color: #1d1d20; }
.volant .small-window.first-half { border-radius: 9px 0 0 9px; }
.volant .small-window.second-half { border-radius: 0 9px 9px 0; }
.volant .beside button { min-height: 36px; padding: 0 12px; border-radius: 9px; background: none; font-weight: normal; }
.volant .beside button label, .volant .beside button image { opacity: .75; }
.volant .beside button:hover label, .volant .beside button:hover image, .volant .beside button.on label, .volant .beside button.on image { opacity: 1; }
.volant .beside button.on label { font-weight: bold; }
.volant .beside button.on image { color: @accent_color; }
.volant .small-window .leaf { background-color: @view_bg_color; border-radius: 5px; }
.volant .small-window .bit { background-color: alpha(currentColor, .22); border-radius: 4px; }
.volant .small-window .bit.lit { background-color: @accent_bg_color; }
.volant .key { background-color: alpha(currentColor, .1); border-radius: 6px; padding: 2px 8px; font-size: .9em; }
";
