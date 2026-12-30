//! Menus, as `shared::menus` has them, and what Volant asks. A menu pours out
//! of what was pressed; a drop of water goes along behind the line that's
//! pointed at, or that the arrow keys are on; and lines of lines slide in where
//! the menu is. While one's open, one view over the whole window has the
//! pointer and the keyboard, so pressing beside it closes it and does nothing else.

use super::theme::{self, Rgba};
use super::ui::SiteIcon;
use super::views::{self, fill, label, plate, set_text, symbol, Flipped, Hit, Weight};
use super::water::{Paper, Pool, Switch, SWITCH};
use super::{after, anim, glass, ns, rect, with, Browser};
use crate::shared::menus::{Act, Head, Icon, Item, Line, Menu};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityButtonRole, NSAccessibilityFocusedUIElementChangedNotification, NSAccessibilityMenuItemRole, NSAccessibilityMenuRole, NSAccessibilityPostNotification,
    NSAccessibilityRole, NSCursor, NSEvent, NSEventModifierFlags, NSResponder, NSTextAlignment, NSTextField, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{NSArray, NSPoint, NSRect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

/// How wide a menu is, at least and at most.
const WIDE: (f64, f64) = (248.0, 372.0);
/// Between a sheet's edge and its lines.
const PAD: f64 = 7.0;
const LINE: f64 = 31.0;
const TILE: f64 = 56.0;
/// Between lines that don't belong together.
const APART: f64 = 9.0;
const ROUND: f64 = 17.0;
/// How round an answer is, and what flows from one to another.
const ANSWER: f64 = 10.0;
/// Where a line's words begin.
const WORDS: f64 = 38.0;

/// What pressing something does.
#[derive(Clone)]
enum What {
    /// The menu goes, and then this.
    Act(Act),
    /// The menu stays.
    Stay(Act),
    /// Another page of it slides in.
    Go(usize),
    Back,
    /// It's the answer.
    Answer(usize),
}

/// Something the arrow keys stop at.
struct Stop {
    view: Retained<Spot>,
    words: String,
    /// Those beside each other have the same.
    line: usize,
    what: What,
    /// Its words, where they're another colour with water behind them.
    ink: Option<Retained<NSTextField>>,
}

/// The menu's first lines, or lines of lines.
struct Page {
    view: Retained<Flipped>,
    pool: Rc<Pool>,
    stops: Vec<Stop>,
    /// The one that's marked.
    at: Cell<Option<usize>>,
    /// The page it slid in over, and the line there.
    from: Option<(usize, usize)>,
    lines: Vec<Made>,
}

/// A line that's made, but not yet as wide as it will be.
struct Made {
    view: Retained<NSView>,
    /// The room over it.
    over: f64,
    high: f64,
    need: f64,
    lay: Box<dyn Fn(f64)>,
}

type Make = Rc<dyn Fn(&Browser) -> Option<Menu>>;
type Then = Box<dyn FnOnce(&mut Browser, usize)>;

struct Open {
    board: Retained<Board>,
    paper: Paper,
    pages: RefCell<Rc<Vec<Page>>>,
    /// How wide it is, how high its highest page is, and whether they're all level at the foot.
    size: (f64, f64, bool),
    /// Makes it again, for when the colours are others.
    again: Option<Make>,
    front: Cell<usize>,
    going: Cell<bool>,
    /// Where it came out of, on the paper.
    out: NSRect,
    /// What was pressed for it, which stays lit.
    by: Option<Retained<Hit>>,
    /// What had the keyboard.
    before: Option<Retained<NSResponder>>,
    since: Instant,
    /// It asks something: who wants to know, and what it means to leave it.
    then: RefCell<Option<(Then, usize)>>,
}

thread_local!(static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) });

fn now() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

define_class!(
    /// Over the whole window while a menu's open.
    // SAFETY: NSView has no subclassing requirements; Board does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<bool>]
    struct Board;

    impl Board {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _p: NSPoint) -> Option<Retained<NSView>> {
            // Once it's on its way out it's not there.
            (!self.ivars().get()).then(|| self.retain().into_super())
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            pressed_at(e.locationInWindow());
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, e: &NSEvent) {
            pressed_at(e.locationInWindow());
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            released(e.locationInWindow(), true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            pointed(e.locationInWindow());
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            if !self.ivars().get() {
                NSCursor::arrowCursor().set();
                pointed(e.locationInWindow());
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, _e: &NSEvent) {}

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let held = e.modifierFlags().intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
            let letter = e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            if held || !key(e.keyCode(), &letter) {
                unsafe { msg_send![super(self), keyDown: e] }
            }
        }
    }
);

define_class!(
    /// Something in a menu that can be pressed, for those who have the screen read to them too.
    // SAFETY: NSView has no subclassing requirements; Spot does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<usize>]
    struct Spot;

    impl Spot {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn perform_press(&self) -> bool {
            press_stop(self.ivars().get());
            true
        }
    }
);

impl Spot {
    fn new(words: &str, role: &NSAccessibilityRole, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Cell::new(0));
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, 10.0, LINE)] };
        this.setWantsLayer(true);
        this.setAccessibilityElement(true);
        this.setAccessibilityRole(Some(role));
        this.setAccessibilityLabel(Some(&ns(words)));
        // (Its words are its name: nobody needs them twice.)
        unsafe { this.setAccessibilityChildren(Some(&NSArray::new())) };
        this
    }

    /// A line of a menu.
    fn line(words: &str, mtm: MainThreadMarker) -> Retained<Self> {
        Self::new(words, unsafe { NSAccessibilityMenuItemRole }, mtm)
    }
}

// ---------------------------------------------------------------- opening and closing

/// Opens a menu under `by`, or over it if there's no room below.
pub fn open(b: &mut Browser, by: &Hit, make: impl Fn(&Browser) -> Option<Menu> + 'static) {
    ready(b);
    let Some(menu) = make(b) else { return };
    let mut w = Writer::new(b);
    w.page(menu.head, menu.parts, None);
    w.again = Some(Rc::new(make));
    show(b, w, Some(by), None);
}

/// The colours are others now: so are an open menu's.
pub fn repaint(b: &Browser) {
    let Some(o) = now() else { return };
    let Some(menu) = o.again.as_ref().and_then(|m| m(b)) else { return };
    let mut w = Writer::new(b);
    w.page(menu.head, menu.parts, None);
    let old = o.pages.replace(Rc::new(w.pages));
    let pages = o.pages();
    if pages.len() != old.len() || pages.iter().zip(&*old).any(|(a, b)| a.stops.len() != b.stops.len()) {
        o.front.set(0);
    }
    lay_out(&pages, &o.paper, o.size, false);
    let (front, was) = (&pages[o.front.get()], &old[o.front.get()]);
    front.view.setHidden(false);
    front.mark(was.at.get());
    o.paper.flow(front.view.frame());
    for p in old.iter() {
        p.view.removeFromSuperview();
    }
}

/// Puts everything on the pages in its place, and them on the paper.
fn lay_out(pages: &[Page], paper: &Paper, (wide, high, up): (f64, f64, bool), asks: bool) {
    let t = theme::current();
    paper.paint(t.sheet);
    for p in pages {
        let h = p.high();
        p.view.setFrame(rect(0.0, if up { high - h } else { 0.0 }, wide, h));
        let mut y = PAD;
        for l in &p.lines {
            y += l.over;
            l.view.setFrame(rect(PAD, y, wide - PAD * 2.0, l.high));
            (l.lay)(wide - PAD * 2.0);
            y += l.high;
        }
        p.pool.paint(if asks { t.accent } else { t.mark }, t.mark);
        p.view.setHidden(true);
        paper.body.addSubview(&p.view);
    }
}

/// Opens one in the middle of the window.
pub fn open_middle(b: &mut Browser, menu: Menu) {
    ready(b);
    let mut w = Writer::new(b);
    w.page(menu.head, menu.parts, None);
    show(b, w, None, None);
}

/// Asks something. `then` gets the number of the word that was pressed; the
/// last one is the likely answer.
pub fn ask(b: &mut Browser, text: &str, words: &[&'static str], then: impl FnOnce(&mut Browser, usize) + 'static) {
    ready(b);
    let mut w = Writer::new(b);
    w.question(text, words);
    let leave = words.iter().position(|w| matches!(*w, "Cancel" | "Not Now")).unwrap_or(words.len().max(1) - 1);
    show(b, w, None, Some((Box::new(then), leave)));
    if let Some(p) = now().map(|o| o.pages()) {
        p[0].mark(p[0].stops.len().checked_sub(1));
    }
}

/// A page of columns, to look at.
pub fn columns(b: &mut Browser, title: &str, all: &[Vec<Vec<(&str, &str)>>], heads: &[Vec<&str>]) {
    ready(b);
    let mut w = Writer::new(b);
    w.columns(title, all, heads);
    show(b, w, None, None);
}

/// Whatever else is open over the window goes.
fn ready(b: &mut Browser) {
    close();
    super::command::close(b);
}

fn show(b: &Browser, w: Writer, by: Option<&Hit>, then: Option<(Then, usize)>) {
    let (t, mtm) = (theme::current(), b.mtm);
    let room = b.ui.root.bounds();
    let board = Board::alloc(mtm).set_ivars(Cell::new(false));
    let board: Retained<Board> = unsafe { msg_send![super(board), initWithFrame: room] };
    board.setWantsLayer(true);
    if by.is_none() {
        fill(&board, t.scrim);
    }
    let opts = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::ActiveInKeyWindow | NSTrackingAreaOptions::InVisibleRect;
    // SAFETY: the board outlives its own tracking area.
    let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), rect(0.0, 0.0, 0.0, 0.0), opts, Some(&board as &AnyObject), None) };
    board.addTrackingArea(&area);
    b.ui.root.addSubview(&board);

    // All its pages are as wide as the widest needs.
    let need = w.pages.iter().flat_map(|p| &p.lines).map(|l| l.need).fold(w.least, f64::max);
    let wide = need.min(w.most).min(room.size.width - 16.0).ceil();
    let (high, first) = (w.pages.iter().map(Page::high).fold(0.0, f64::max), w.pages.first().map_or(0.0, Page::high));
    let (at, up, out) = match by {
        Some(by) => {
            let r = board.convertRect_fromView(by.bounds(), Some(by));
            let (below, above) = (room.size.height - (r.origin.y + r.size.height), r.origin.y);
            let up = below < high + 14.0 && above > below;
            // From the edge of something wide, and the middle of a button.
            let far = r.size.width > 90.0;
            let from = r.size.width.min(150.0);
            let x = if far { r.origin.x } else { r.origin.x + (r.size.width - wide) / 2.0 };
            let x = x.min(room.size.width - wide - 8.0).max(8.0).round();
            let y = if up { r.origin.y - 6.0 - high } else { r.origin.y + r.size.height + 6.0 };
            let y = y.min(room.size.height - high - 8.0).max(8.0).round();
            (rect(x, y, wide, high), up, rect(r.origin.x - x + if far { 0.0 } else { (r.size.width - from) / 2.0 }, if up { high - 10.0 } else { 0.0 }, from, 10.0))
        }
        None => {
            let c = b.ui.content.frame();
            let x = c.origin.x + ((c.size.width - wide) / 2.0).round();
            let y = c.origin.y + ((c.size.height - first) * 0.36).round().max(12.0);
            let x = x.min(room.size.width - wide - 8.0).max(8.0);
            (rect(x, y, wide, high), false, rect(wide * 0.3, first * 0.3, wide * 0.4, first * 0.2))
        }
    };
    let paper = Paper::new(w.round, mtm);
    paper.set_frame(at);
    board.addSubview(&paper.view);
    lay_out(&w.pages, &paper, (wide, high, up), then.is_some());
    let Some(first) = w.pages.first() else { return };
    first.view.setHidden(false);
    paper.pour(out, first.view.frame());
    let n = first.lines.len();
    for (i, l) in first.lines.iter().enumerate() {
        anim::rise(&l.view, if up { n - 1 - i } else { i }, 0.0, if up { 10.0 } else { -10.0 });
    }
    if by.is_none() {
        anim::fade(&board, 0.0, 0.12);
    }
    let before = b.window.firstResponder();
    b.window.makeFirstResponder(Some(&board));
    if let Some(by) = by {
        by.set_hover(true);
    }
    let o = Open { board, paper, pages: RefCell::new(Rc::new(w.pages)), size: (wide, high, up), again: w.again, front: Cell::new(0), going: Cell::new(false), out, by: by.map(|h| h.retain()), before, since: Instant::now(), then: RefCell::new(then) };
    OPEN.with(|p| *p.borrow_mut() = Some(Rc::new(o)));
}

/// Closes the menu that's open, and says whether there was one.
pub fn close() -> bool {
    let Some(o) = OPEN.with(|o| o.borrow_mut().take()) else { return false };
    if let Some((then, leave)) = o.then.take() {
        with(move |b| then(b, leave));
    }
    o.board.ivars().set(true);
    if let Some(w) = o.board.window() {
        let mine = w.firstResponder().is_some_and(|r| Retained::as_ptr(&r) as usize == Retained::as_ptr(&o.board) as usize);
        if mine {
            w.makeFirstResponder(o.before.as_deref());
        }
        if let Some(by) = &o.by {
            let (at, r) = (by.convertPoint_fromView(w.mouseLocationOutsideOfEventStream(), None), by.bounds().size);
            by.set_hover(at.x >= 0.0 && at.y >= 0.0 && at.x < r.width && at.y < r.height);
        }
    }
    // It draws back some of the way, and is gone.
    let page = o.pages()[o.front.get()].view.frame();
    let part = |a: f64, b: f64| a + (b - a) * 0.22;
    let (a, c) = (page.origin, o.out.origin);
    o.paper.flow(rect(part(a.x, c.x), part(a.y, c.y), part(page.size.width, o.out.size.width), part(page.size.height, o.out.size.height)));
    anim::fade_out(&o.board, 0.13, |_| false, |v| v.removeFromSuperview());
    true
}

// ---------------------------------------------------------------- the pointer and the keyboard

impl Page {
    fn high(&self) -> f64 {
        self.lines.iter().map(|l| l.over + l.high).sum::<f64>() + PAD * 2.0
    }

    fn mark(&self, i: Option<usize>) {
        if self.at.replace(i) == i {
            return;
        }
        let t = theme::current();
        for (n, s) in self.stops.iter().enumerate() {
            if let Some(ink) = &s.ink {
                views::recolor(ink, if Some(n) == i { Rgba(1.0, 1.0, 1.0, 1.0) } else { t.text });
            }
        }
        let v = i.and_then(|i| self.stops.get(i)).map(|s| &*s.view as &NSView);
        self.pool.choose(v);
    }

    /// The keyboard's there: whoever has the screen read to them is told.
    fn reach(&self, i: usize) {
        self.mark(Some(i));
        if let Some(s) = self.stops.get(i) {
            unsafe { NSAccessibilityPostNotification(&s.view, NSAccessibilityFocusedUIElementChangedNotification) };
        }
    }
}

impl Open {
    fn pages(&self) -> Rc<Vec<Page>> {
        self.pages.borrow().clone()
    }

    fn stop_at(&self, p: NSPoint) -> Option<usize> {
        self.pages()[self.front.get()].stops.iter().position(|s| inside(&s.view, p))
    }
}

/// Whether the menu that's open came out of `v`.
pub fn is_from(v: &Hit) -> bool {
    now().is_some_and(|o| o.by.as_ref().is_some_and(|h| std::ptr::eq(&**h, v)))
}

/// Whether a place in the window is in `v`.
fn inside(v: &NSView, p: NSPoint) -> bool {
    let (p, r) = (v.convertPoint_fromView(p, None), v.bounds().size);
    p.x >= 0.0 && p.y >= 0.0 && p.x < r.width && p.y < r.height
}

/// The pointer's there.
pub fn pointed(p: NSPoint) {
    let Some(o) = now().filter(|o| !o.going.get()) else { return };
    let at = o.stop_at(p);
    // (One of a question's words is always the one that Return says.)
    if at.is_some() || o.then.borrow().is_none() {
        o.pages()[o.front.get()].mark(at);
    }
}

fn pressed_at(p: NSPoint) {
    let Some(o) = now() else { return };
    if inside(&o.pages()[o.front.get()].view, p) {
        pointed(p);
    } else {
        close();
    }
}

/// The button was let go there: of a press on the menu itself, or the one that opened it.
pub fn released(p: NSPoint, own: bool) {
    let Some(o) = now() else { return };
    if own || o.since.elapsed().as_millis() > 350 {
        if let Some(i) = o.stop_at(p) {
            press_stop(i);
        }
    }
}

fn press_stop(i: usize) {
    let Some(o) = now().filter(|o| !o.going.get()) else { return };
    let pages = o.pages();
    let page = &pages[o.front.get()];
    let Some((view, what)) = page.stops.get(i).map(|s| (s.view.clone(), s.what.clone())) else { return };
    page.mark(Some(i));
    match what {
        What::Go(to) => go(&o, to, true),
        What::Back => back(&o),
        What::Stay(act) => with(move |b| act(b)),
        What::Act(act) => {
            o.going.set(true);
            anim::press(&view, anim::Press::Give);
            after(if anim::on() { 0.07 } else { 0.0 }, move || {
                close();
                // And the page has the keyboard again.
                super::later(move || with(move |b| act(b)));
            });
        }
        What::Answer(i) => {
            o.going.set(true);
            anim::press(&view, anim::Press::Give);
            let then = o.then.take();
            after(if anim::on() { 0.07 } else { 0.0 }, move || {
                close();
                if let Some((then, _)) = then {
                    super::later(move || with(move |b| then(b, i)));
                }
            });
        }
    }
}

fn go(o: &Rc<Open>, to: usize, onward: bool) {
    let (from, pages) = (o.front.replace(to), o.pages());
    let (Some(page), Some(was)) = (pages.get(to), pages.get(from)) else { return };
    let x = if onward { 1.0 } else { -1.0 };
    was.view.setAlphaValue(0.0);
    anim::leave(&was.view, -70.0 * x);
    was.mark(None);
    page.view.setAlphaValue(1.0);
    page.view.setHidden(false);
    for (i, l) in page.lines.iter().enumerate() {
        anim::rise(&l.view, i, 60.0 * x, 0.0);
    }
    o.paper.flow(page.view.frame());
    page.reach(if onward { 1.min(page.stops.len().saturating_sub(1)) } else { was.from.map_or(0, |f| f.1) });
    let o = o.clone();
    after(0.2, move || {
        if o.front.get() != from {
            pages[from].view.setHidden(true);
        }
    });
}

fn back(o: &Rc<Open>) {
    if let Some((to, _)) = o.pages()[o.front.get()].from {
        go(o, to, false);
    }
}

/// A key while a menu's open. False if it's not for the menu.
pub fn key(code: u16, letter: &str) -> bool {
    let Some(o) = now().filter(|o| !o.going.get()) else { return false };
    let pages = o.pages();
    let page = &pages[o.front.get()];
    let (at, n, stops) = (page.at.get(), page.stops.len(), &page.stops);
    if code == 53 {
        if page.from.is_some() { back(&o) } else { close(); }
        return true;
    }
    if n == 0 {
        return false;
    }
    let line = |i: usize| stops[i].line;
    let last = line(n - 1);
    match code {
        // Down and up, from line to line and round.
        125 | 126 => {
            let to = match (at, code) {
                (None, 125) => 0,
                (None, _) => last,
                (Some(i), 125) => if line(i) == last { 0 } else { line(i) + 1 },
                (Some(i), _) => if line(i) == 0 { last } else { line(i) - 1 },
            };
            if let Some(i) = stops.iter().position(|s| s.line == to) {
                page.reach(i);
            }
        }
        // Home and End, and Tab through them all.
        115 => page.reach(0),
        119 => page.reach(n - 1),
        48 => page.reach(at.map_or(0, |i| (i + 1) % n)),
        // Sideways among those beside each other, into lines of lines and out again.
        123 | 124 => {
            let to = at.and_then(|i| if code == 124 { Some(i + 1) } else { i.checked_sub(1) }.filter(|t| *t < n && line(*t) == line(i)));
            match (to, at.map(|i| (i, &stops[i].what))) {
                (Some(to), _) => page.reach(to),
                (None, Some((i, What::Go(_)))) if code == 124 => press_stop(i),
                (None, _) if code == 123 && page.from.is_some() => back(&o),
                _ => {}
            }
        }
        36 | 76 | 49 => match at {
            Some(i) => press_stop(i),
            None => return false,
        },
        _ => {
            // Its first letter, and again for the next with that.
            let Some(ch) = letter.to_lowercase().chars().next().filter(|c| c.is_alphanumeric()) else { return false };
            let from = at.map_or(0, |i| i + 1);
            let Some(i) = (from..n).chain(0..from).find(|i| stops[*i].words.to_lowercase().starts_with(ch)) else { return false };
            page.reach(i);
        }
    }
    true
}

// ---------------------------------------------------------------- for the smoke test

/// Presses the line that says this. False if there's none.
pub fn press(words: &str) -> bool {
    let i = now().and_then(|o| o.pages()[o.front.get()].stops.iter().position(|s| s.words == words));
    i.map(press_stop).is_some()
}

/// What the lines in front say, whether the drop is behind the marked one, and how big the paper is this moment.
pub fn says() -> (Vec<String>, bool, (f64, f64)) {
    let Some(o) = now() else { return Default::default() };
    let pages = o.pages();
    let p = &pages[o.front.get()];
    let right = p.at.get().is_none_or(|i| p.pool.plate.is_for(p.view.convertRect_fromView(p.stops[i].view.bounds(), Some(&p.stops[i].view))));
    (p.stops.iter().map(|s| s.words.clone()).collect(), right, o.paper.seen())
}

// ---------------------------------------------------------------- what's in them

struct Writer<'a> {
    b: &'a Browser,
    pages: Vec<Page>,
    least: f64,
    most: f64,
    round: f64,
    again: Option<Make>,
}

/// It takes something away.
fn danger(t: &theme::Theme) -> Rgba {
    if t.dark { Rgba(1.0, 0.45, 0.42, 1.0) } else { Rgba(0.80, 0.08, 0.10, 1.0) }
}

fn wide(l: &NSTextField) -> f64 {
    l.intrinsicContentSize().width.ceil()
}

impl<'a> Writer<'a> {
    fn new(b: &'a Browser) -> Self {
        Self { b, pages: Vec::new(), least: WIDE.0, most: WIDE.1, round: ROUND, again: None }
    }

    /// Makes a page of these lines. Those of lines of lines are made with it.
    fn page(&mut self, head: Option<Head>, parts: Vec<Vec<Line>>, from: Option<(usize, usize, &str)>) {
        let me = self.pages.len();
        self.blank(from.map(|f| (f.0, f.1)), 10.0);
        if let Some(h) = head {
            let l = self.head(h);
            self.pages[me].lines.push(l);
        }
        if let Some((_, _, words)) = from {
            // The way back, in the place of its name.
            let l = self.back(me, words);
            self.pages[me].lines.push(l);
        }
        let mut later_on = Vec::new();
        for part in parts.into_iter().filter(|p| !p.is_empty()) {
            for (k, l) in part.into_iter().enumerate() {
                let mut made = match l {
                    Line::Do(i) => self.line(me, i),
                    Line::Row(all) => self.tiles(me, all),
                    Line::Dial { words, icon, now, less, back, more } => self.dial(me, &words, icon, now, [less, back, more]),
                    Line::Pick { words, icon, all, now, set } => self.pick(me, &words, icon, &all, now, set),
                    Line::Switch { words, icon, on, set } => self.switch(me, &words, icon, on, set),
                    Line::More { words, icon, note, lines } => {
                        later_on.push((self.pages[me].stops.len(), words.clone(), lines));
                        self.more(me, &words, icon, &note)
                    }
                };
                if k == 0 && !self.pages[me].lines.is_empty() {
                    made.over = APART;
                }
                self.pages[me].lines.push(made);
            }
        }
        for (at, words, lines) in later_on {
            let to = self.pages.len();
            if let Some(s) = self.pages[me].stops.get_mut(at) {
                s.what = What::Go(to);
            }
            self.page(None, vec![lines], Some((me, at, &words)));
        }
    }

    fn blank(&mut self, from: Option<(usize, usize)>, round: f64) {
        let view = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), self.b.mtm);
        view.setAccessibilityRole(Some(unsafe { NSAccessibilityMenuRole }));
        let pool = Pool::new(&view, round);
        self.pages.push(Page { view, pool, stops: Vec::new(), at: Cell::new(None), from, lines: Vec::new() });
    }

    /// Puts a line on the page.
    fn put(&self, page: usize, v: &NSView, high: f64, need: f64, lay: impl Fn(f64) + 'static) -> Made {
        self.pages[page].view.addSubview(v);
        Made { view: v.retain(), over: 0.0, high, need: need + PAD * 2.0, lay: Box::new(lay) }
    }

    fn stop(&mut self, page: usize, view: &Spot, words: &str, beside: bool, what: What) -> &mut Stop {
        let p = &mut self.pages[page];
        let line = p.stops.last().map_or(0, |s| s.line + !beside as usize);
        view.ivars().set(p.stops.len());
        p.stops.push(Stop { view: view.retain(), words: words.into(), line, what, ink: None });
        p.stops.last_mut().unwrap()
    }

    fn icon(&self, v: &NSView, i: Icon, c: Rgba) {
        v.addSubview(&views::image_view(symbol(i.1, 13.0, Weight::Medium).as_deref(), rect(9.0, 0.0, 20.0, LINE), Some(c), self.b.mtm));
    }

    fn line(&mut self, page: usize, i: Item) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Spot::line(&i.words, mtm);
        let color = if i.danger { danger(&t) } else { t.text };
        if let Some(icon) = i.icon {
            self.icon(&v, icon, if i.danger { color } else { t.text2 });
        }
        let x = if i.icon.is_some() { WORDS } else { 11.0 };
        let words = label(&i.words, 13.0, Weight::Regular, color, mtm);
        v.addSubview(&words);
        let end = if i.key.is_empty() { i.note.as_str() } else { i.key };
        let end = label(end, 12.0, Weight::Regular, t.text2, mtm);
        end.setAlignment(NSTextAlignment::Right);
        v.addSubview(&end);
        let tick = (i.ticked == Some(true)).then(|| {
            let k = views::image_view(symbol("checkmark", 11.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, 14.0, LINE), Some(t.accent), mtm);
            v.addSubview(&k);
            k
        });
        let has = !end.stringValue().is_empty();
        let e = if has { wide(&end).min(140.0) + 14.0 } else { 0.0 } + if tick.is_some() { 20.0 } else { 0.0 };
        let need = x + wide(&words) + 2.0 + e + 14.0;
        self.stop(page, &v, &i.words, false, What::Act(i.act));
        self.put(page, &v, LINE, need, move |w| {
            words.setFrame(rect(x, 7.0, w - x - e - 10.0, 18.0));
            let right = w - 11.0 - if tick.is_some() { 20.0 } else { 0.0 };
            end.setFrame(rect(right - 140.0, 7.5, 140.0, 17.0));
            if let Some(k) = &tick {
                k.setFrame(rect(w - 26.0, 0.0, 16.0, LINE));
            }
        })
    }

    fn more(&mut self, page: usize, words: &str, icon: Icon, note: &str) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Spot::line(words, mtm);
        self.icon(&v, icon, t.text2);
        let l = label(words, 13.0, Weight::Regular, t.text, mtm);
        let end = label(note, 12.0, Weight::Regular, t.text2, mtm);
        end.setAlignment(NSTextAlignment::Right);
        let on = views::image_view(symbol("chevron.right", 10.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, 12.0, LINE), Some(t.text2), mtm);
        v.addSubview(&l);
        v.addSubview(&end);
        v.addSubview(&on);
        let need = WORDS + wide(&l) + wide(&end) + 50.0;
        self.stop(page, &v, words, false, What::Back);
        self.put(page, &v, LINE, need, move |w| {
            l.setFrame(rect(WORDS, 7.0, w - WORDS - 70.0, 18.0));
            end.setFrame(rect(w - 88.0, 7.5, 60.0, 17.0));
            on.setFrame(rect(w - 24.0, 0.0, 14.0, LINE));
        })
    }

    fn back(&mut self, page: usize, words: &str) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Spot::line(&format!("Back from {words}"), mtm);
        v.addSubview(&views::image_view(symbol("chevron.left", 11.0, Weight::Semibold).as_deref(), rect(9.0, 0.0, 20.0, LINE), Some(t.text2), mtm));
        let l = label(words, 13.0, Weight::Semibold, t.text, mtm);
        v.addSubview(&l);
        let need = WORDS + wide(&l) + 14.0;
        self.stop(page, &v, words, false, What::Back);
        self.put(page, &v, LINE, need, move |w| l.setFrame(rect(WORDS, 7.0, w - WORDS - 10.0, 18.0)))
    }

    fn head(&self, h: Head) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), mtm);
        if !h.url.is_empty() {
            let s = SiteIcon::new(8.0, 10.0, 24.0, mtm);
            s.set(self.b, &h.url);
            v.addSubview(&s.tile);
        } else {
            let mark = plate(rect(7.0, 8.0, 28.0, 28.0), 9.0, mtm);
            let img = match h.icon {
                Some(i) => {
                    fill(&mark, t.mark);
                    views::image_view(symbol(i.1, 13.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, 28.0, 28.0), Some(t.text), mtm)
                }
                None => {
                    let i = views::image_view(super::ui::app_icon().as_deref(), rect(0.0, 0.0, 28.0, 28.0), None, mtm);
                    i.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyUpOrDown);
                    i
                }
            };
            mark.addSubview(&img);
            v.addSubview(&mark);
        }
        let title = label(&h.title, 13.0, Weight::Semibold, t.text, mtm);
        let sub = label(&h.sub, 11.5, Weight::Regular, t.text2, mtm);
        v.addSubview(&title);
        v.addSubview(&sub);
        let need = 44.0 + wide(&title).max(wide(&sub)).min(260.0) + 14.0;
        let alone = h.sub.is_empty();
        self.put(self.pages.len() - 1, &v, 44.0, need, move |w| {
            title.setFrame(rect(43.0, if alone { 13.0 } else { 5.0 }, w - 52.0, 18.0));
            sub.setFrame(rect(43.0, 22.0, w - 52.0, 16.0));
        })
    }

    fn tiles(&mut self, page: usize, all: Vec<Item>) -> Made {
        const GAP: f64 = 5.0;
        let (t, mtm) = (theme::current(), self.b.mtm);
        let row = Flipped::new(rect(0.0, 0.0, 10.0, TILE), mtm);
        let mut parts = Vec::new();
        let mut most: f64 = 0.0;
        for (n, i) in all.into_iter().enumerate() {
            let v = Spot::line(&i.words, mtm);
            let on = i.ticked == Some(true);
            if let Some(l) = v.layer() {
                l.setCornerRadius(glass::corner(10.0, TILE));
                views::set_continuous(&l);
            }
            fill(&v, if on { t.accent_soft } else { t.hover });
            let img = views::image_view(symbol(i.icon.map_or("circle", |i| i.1), 16.0, Weight::Medium).as_deref(), rect(0.0, 0.0, 10.0, 10.0), Some(if on { t.accent } else { t.text }), mtm);
            let words = label(&i.words, 11.0, Weight::Medium, if on { t.accent } else { t.text2 }, mtm);
            words.setAlignment(NSTextAlignment::Center);
            v.addSubview(&img);
            v.addSubview(&words);
            most = most.max(wide(&words) + 14.0);
            row.addSubview(&v);
            self.stop(page, &v, &i.words, n > 0, What::Act(i.act));
            parts.push((v, img, words));
        }
        let n = parts.len().max(1) as f64;
        self.put(page, &row, TILE, most * n + GAP * (n - 1.0), move |w| {
            let each = (w - GAP * (n - 1.0)) / n;
            for (i, (v, img, words)) in parts.iter().enumerate() {
                v.setFrame(rect(i as f64 * (each + GAP), 0.0, each, TILE));
                img.setFrame(rect(0.0, 8.0, each, 22.0));
                words.setFrame(rect(2.0, 34.0, each - 4.0, 15.0));
            }
        })
    }

    /// A line that isn't pressed itself: its words, and something of that width at its end.
    fn plain(&self, page: usize, words: &str, icon: Icon, end: Retained<NSView>, size: (f64, f64)) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Flipped::new(rect(0.0, 0.0, 10.0, LINE), mtm);
        self.icon(&v, icon, t.text2);
        let l = label(words, 13.0, Weight::Regular, t.text, mtm);
        v.addSubview(&l);
        v.addSubview(&end);
        let need = WORDS + wide(&l) + size.0 + 26.0;
        self.put(page, &v, LINE + 2.0, need, move |w| {
            l.setFrame(rect(WORDS, 8.0, w - WORDS - size.0 - 12.0, 18.0));
            end.setFrame(rect(w - size.0 - 6.0, ((LINE + 2.0 - size.1) / 2.0).round(), size.0, size.1));
        })
    }

    fn dial(&mut self, page: usize, words: &str, icon: Icon, now: Rc<dyn Fn(&Browser) -> String>, acts: [Act; 3]) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let turn = plate(rect(0.0, 0.0, 112.0, 25.0), glass::corner(9.0, 25.0), mtm);
        fill(&turn, t.hover);
        let says = label(&now(self.b), 12.0, Weight::Medium, t.text, mtm);
        says.setAlignment(NSTextAlignment::Center);
        let mut x = 0.0;
        for (i, (act, (name, w))) in acts.into_iter().zip([("Less", 31.0), ("As It Was", 50.0), ("More", 31.0)]).enumerate() {
            let v = Spot::line(&format!("{words}: {name}"), mtm);
            v.setFrame(rect(x, 0.0, w, 25.0));
            x += w;
            if i == 1 {
                says.setFrame(rect(0.0, views::middle(&says, 25.0), w, 16.0));
                v.addSubview(&says);
            } else {
                v.addSubview(&views::image_view(symbol(if i == 0 { "minus" } else { "plus" }, 11.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, w, 25.0), Some(t.text), mtm));
            }
            turn.addSubview(&v);
            let (says, now) = (says.clone(), now.clone());
            self.stop(page, &v, name, i > 0, What::Stay(Rc::new(move |b| {
                act(b);
                set_text(&says, &now(b));
                anim::press(&says, anim::Press::Dip);
            })));
        }
        self.plain(page, words, icon, turn.into_super(), (112.0, 25.0))
    }

    fn pick(&mut self, page: usize, words: &str, icon: Icon, all: &[&'static str], now: usize, set: Rc<dyn Fn(&mut Browser, usize)>) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let track = plate(rect(0.0, 0.0, 10.0, 25.0), glass::corner(9.0, 25.0), mtm);
        fill(&track, t.hover);
        let pool = Pool::new(&track, 7.0);
        pool.paint(if t.dark { t.text3 } else { t.raised }, t.hover);
        let mut parts: Vec<(Retained<Spot>, Retained<NSTextField>)> = Vec::new();
        let mut x = 2.0;
        for (i, name) in all.iter().enumerate() {
            let l = label(name, 12.0, Weight::Medium, if i == now { t.text } else { t.text2 }, mtm);
            l.setAlignment(NSTextAlignment::Center);
            let w = wide(&l) + 18.0;
            let v = Spot::line(&format!("{words}: {name}"), mtm);
            v.setFrame(rect(x, 2.0, w, 21.0));
            l.setFrame(rect(0.0, views::middle(&l, 21.0), w, 16.0));
            v.addSubview(&l);
            track.addSubview(&v);
            x += w;
            parts.push((v, l));
        }
        if let Some((v, _)) = parts.get(now) {
            pool.plate.put(v.frame());
        }
        let parts = Rc::new(parts);
        for (i, name) in all.iter().enumerate() {
            let (pool, all, set) = (pool.clone(), parts.clone(), set.clone());
            self.stop(page, &parts[i].0, name, i > 0, What::Stay(Rc::new(move |b| {
                // (The colours may be others after it.)
                set(b, i);
                let t = theme::current();
                pool.choose(Some(&all[i].0));
                for (n, (_, l)) in all.iter().enumerate() {
                    views::recolor(l, if n == i { t.text } else { t.text2 });
                }
            })));
        }
        self.plain(page, words, icon, track.into_super(), (x + 2.0, 25.0))
    }

    fn switch(&mut self, page: usize, words: &str, icon: Icon, on: bool, set: Rc<dyn Fn(&mut Browser, bool)>) -> Made {
        let (t, mtm) = (theme::current(), self.b.mtm);
        let v = Spot::line(words, mtm);
        self.icon(&v, icon, t.text2);
        let l = label(words, 13.0, Weight::Regular, t.text, mtm);
        let s = Rc::new(Switch::new(on, t.text3, mtm));
        v.addSubview(&l);
        v.addSubview(&s.track);
        let need = WORDS + wide(&l) + SWITCH.0 + 30.0;
        let turn = s.clone();
        self.stop(page, &v, words, false, What::Stay(Rc::new(move |b| {
            turn.turn(!turn.is_on());
            set(b, turn.is_on());
        })));
        self.put(page, &v, LINE + 2.0, need, move |w| {
            l.setFrame(rect(WORDS, 8.0, w - WORDS - SWITCH.0 - 16.0, 18.0));
            s.track.setFrame(rect(w - SWITCH.0 - 9.0, ((LINE + 2.0 - SWITCH.1) / 2.0).round(), SWITCH.0, SWITCH.1));
        })
    }

    // ---------------------------------------------------------------- in the middle of the window

    fn question(&mut self, text: &str, words: &[&'static str]) {
        const ROOM: f64 = 15.0;
        let (t, mtm) = (theme::current(), self.b.mtm);
        (self.least, self.most, self.round) = (340.0, 420.0, 22.0);
        // (Round all along their ends, as Apple's are, in that look.)
        let answer = if glass::on() { 9.0 } else { ANSWER };
        self.blank(None, answer);
        // What it's about first, and then the rest.
        let end = ["? ", ". "].iter().filter_map(|e| text.find(e)).min().map_or(text.len(), |i| i + 1);
        let (first, rest) = (text[..end].trim_end_matches('.'), text[end..].trim());
        for (i, (part, size, w, c)) in [(first, 15.0, Weight::Semibold, t.text), (rest, 13.0, Weight::Regular, t.text2)].into_iter().enumerate() {
            if part.is_empty() {
                continue;
            }
            let l = NSTextField::wrappingLabelWithString(&ns(part), mtm);
            l.setFont(Some(&views::font(size, w)));
            l.setTextColor(Some(&theme::ns(c)));
            l.setSelectable(false);
            let across = 340.0 - PAD * 2.0 - ROOM * 2.0;
            l.setPreferredMaxLayoutWidth(across);
            let high = l.intrinsicContentSize().height.ceil();
            let v = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), mtm);
            v.addSubview(&l);
            let mut m = self.put(0, &v, high, 0.0, move |w| l.setFrame(rect(ROOM, 0.0, w - ROOM * 2.0, high)));
            m.over = if i == 0 { 13.0 } else { 6.0 };
            self.pages[0].lines.push(m);
        }
        let row = Flipped::new(rect(0.0, 0.0, 10.0, 36.0), mtm);
        let (mut parts, mut need) = (Vec::new(), 0.0);
        for (i, word) in words.iter().enumerate() {
            let v = Spot::new(word, unsafe { NSAccessibilityButtonRole }, mtm);
            if let Some(l) = v.layer() {
                l.setCornerRadius(glass::corner(answer, 36.0));
                views::set_continuous(&l);
            }
            fill(&v, t.hover);
            let l = label(word, 13.0, Weight::Medium, t.text, mtm);
            l.setAlignment(NSTextAlignment::Center);
            v.addSubview(&l);
            row.addSubview(&v);
            need += wide(&l) + 36.0;
            self.stop(0, &v, word, i > 0, What::Answer(i)).ink = Some(l.clone());
            parts.push((v, l));
        }
        let mut m = self.put(0, &row, 36.0, need, move |w| {
            let each = (w - 8.0 * (parts.len() as f64 - 1.0)) / parts.len() as f64;
            for (i, (v, l)) in parts.iter().enumerate() {
                v.setFrame(rect(i as f64 * (each + 8.0), 0.0, each, 36.0));
                l.setFrame(rect(2.0, views::middle(l, 36.0), each - 4.0, 18.0));
            }
        });
        m.over = 18.0;
        self.pages[0].lines.push(m);
    }

    /// Columns of parts, each with a name over it, of things and the keys for them.
    fn columns(&mut self, title: &str, all: &[Vec<Vec<(&str, &str)>>], heads: &[Vec<&str>]) {
        const EACH: f64 = 25.0;
        let (t, mtm) = (theme::current(), self.b.mtm);
        (self.least, self.most, self.round) = (720.0, 760.0, 22.0);
        self.blank(None, 10.0);
        let v = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), mtm);
        let l = label(title, 17.0, Weight::Bold, t.text, mtm);
        l.setFrame(rect(15.0, 0.0, 400.0, 22.0));
        v.addSubview(&l);
        let mut m = self.put(0, &v, 24.0, 0.0, |_| {});
        m.over = 13.0;
        self.pages[0].lines.push(m);
        let n = all.len().max(1) as f64;
        let body = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), mtm);
        let (mut cols, mut high) = (Vec::new(), 0.0f64);
        for (parts, names) in all.iter().zip(heads) {
            let col = Flipped::new(rect(0.0, 0.0, 10.0, 10.0), mtm);
            let (mut y, mut keys) = (0.0, Vec::new());
            for (part, name) in parts.iter().zip(names) {
                let h = label(name, 12.0, Weight::Semibold, t.accent, mtm);
                h.setFrame(rect(15.0, y, 180.0, 16.0));
                col.addSubview(&h);
                y += EACH;
                for (what, key) in part {
                    let l = label(what, 12.5, Weight::Regular, t.text, mtm);
                    l.setFrame(rect(15.0, y, 160.0, 17.0));
                    let cap = plate(rect(0.0, y - 2.0, 10.0, 21.0), glass::corner(7.0, 21.0), mtm);
                    fill(&cap, t.mark);
                    let k = label(key, 12.0, Weight::Medium, t.text, mtm);
                    k.setAlignment(NSTextAlignment::Center);
                    let w = wide(&k) + 14.0;
                    k.setFrame(rect(0.0, views::middle(&k, 21.0), w, 16.0));
                    cap.addSubview(&k);
                    col.addSubview(&l);
                    col.addSubview(&cap);
                    keys.push((cap, w));
                    y += EACH;
                }
                y += 12.0;
            }
            high = high.max(y);
            body.addSubview(&col);
            cols.push((col, keys));
        }
        let mut m = self.put(0, &body, high, 0.0, move |w| {
            let each = w / n;
            for (i, (col, keys)) in cols.iter().enumerate() {
                col.setFrame(rect(i as f64 * each, 0.0, each, high));
                for (cap, w) in keys {
                    let f = cap.frame();
                    cap.setFrame(rect(each - 12.0 - w, f.origin.y, *w, f.size.height));
                }
                anim::rise(col, i * 3, 0.0, 16.0);
            }
        });
        m.over = 16.0;
        self.pages[0].lines.push(m);
    }
}
