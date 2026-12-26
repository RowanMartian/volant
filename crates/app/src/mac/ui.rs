//! The window: a sidebar of tabs on the left and the page in a rounded panel
//! inset on the right. No toolbar, no borders, no shadows.

use super::delegate::Delegate;
use super::theme::{self, Rgba};
use super::views::{self, fill, label, plate, set_text, symbol, Flipped, Hit, IconButton, Kind, Scroller, Weight};
use super::switcher::{self, Switcher};
use super::water::{Paper, Pool};
use super::{anim, ns, rect, sheet, Browser};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use std::cell::Cell;
use std::rc::Rc;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSImage, NSImageView, NSScrollerStyle, NSTextField, NSView,
    NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSData, NSPoint, NSSize};
use objc2_quartz_core::CACurrentMediaTime;
use crate::shared::palette::{tile, TILE_COLORS};
use crate::shared::places::{self, PLACES};
use crate::shared::{logins, spaces};
use crate::shared::suggest::{self, tab_title};
use volant_core::omnibox;
use volant_core::tabs::{SpaceId, TabId};
use volant_core::water::{Spring, PANEL};

pub const SIDEBAR_W: f64 = 252.0;
pub const INSET: f64 = 8.0;
/// With the sidebar hidden, a slim strip above the page holds the window
/// buttons and the button that brings the sidebar back.
/// The window buttons stay exactly where they are with the sidebar shown, and
/// the Show Sidebar button sits beside them at the height of the sidebar's
/// own buttons (y 13–41), so nothing moves when the sidebar hides.
const STRIP_H: f64 = 50.0;
const ROW_H: f64 = 34.0;
const ROW_GAP: f64 = 2.0;
/// Below the switcher.
const NEW_TAB: f64 = 130.0;
const LIST_TOP: f64 = 168.0;
const CLOSE_ALL: f64 = 66.0;
const FOOTER_H: f64 = 46.0;
/// From one of the holder's buttons to the next.
const HOLDER_STEP: f64 = 30.0;
/// The shield's glyph is drawn smaller than Reader's page glyph at the same
/// point size, so it gets a point more to look the same size beside it.
const SHIELD_PT: f64 = 13.0;

/// A small site icon: the favicon when we have one, else a coloured letter tile.
pub struct SiteIcon {
    pub tile: Retained<Flipped>,
    pub letter: Retained<NSTextField>,
    pub img: Retained<NSImageView>,
}

impl SiteIcon {
    pub fn new(x: f64, y: f64, size: f64, mtm: MainThreadMarker) -> Self {
        let tile = plate(rect(x, y, size, size), (size * 0.26).round(), mtm);
        let letter = label("", (size * 0.58).round(), Weight::Bold, Rgba(1.0, 1.0, 1.0, 1.0), mtm);
        letter.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        let lh = (size * 0.58).round() + 4.0;
        letter.setFrame(rect(0.0, ((size - lh) / 2.0).round(), size, lh));
        let img = views::image_view(None, rect(0.0, 0.0, size, size), None, mtm);
        img.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyUpOrDown);
        tile.addSubview(&letter);
        tile.addSubview(&img);
        Self { tile, letter, img }
    }

    pub fn set(&self, b: &Browser, url: &str) {
        if let Some(img) = icon_for(b, url) {
            self.img.setImage(Some(&img));
            self.img.setHidden(false);
            self.letter.setHidden(true);
            fill(&self.tile, Rgba(0.0, 0.0, 0.0, 0.0));
        } else {
            let host = omnibox::host(url);
            let ch = host.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "•".into());
            set_text(&self.letter, &ch);
            self.img.setHidden(true);
            self.letter.setHidden(false);
            fill(&self.tile, tile_color(host));
        }
    }
}

/// The colour the internal pages pick for a host.
fn tile_color(host: &str) -> Rgba {
    let v = TILE_COLORS[tile(host)];
    Rgba(((v >> 16) & 255) as f64 / 255.0, ((v >> 8) & 255) as f64 / 255.0, (v & 255) as f64 / 255.0, 1.0)
}

thread_local! {
    static APP_ICON: Option<Retained<NSImage>> = {
        let data = NSData::with_bytes(include_bytes!("../../../../assets/icon-64.png"));
        NSImage::initWithData(NSImage::alloc(), &data)
    };
}

pub fn app_icon() -> Option<Retained<NSImage>> {
    APP_ICON.with(|i| i.clone())
}

fn icon_for(b: &Browser, url: &str) -> Option<Retained<NSImage>> {
    if omnibox::is_internal(url) {
        return app_icon();
    }
    b.icons.get(omnibox::host(url)).cloned()
}

pub struct Row {
    pub id: TabId,
    pub hit: Retained<Hit>,
    pub icon: SiteIcon,
    pub title: Retained<NSTextField>,
    pub close: Retained<Hit>,
    pub close_img: Retained<NSImageView>,
    pub pin: Retained<NSImageView>,
}

pub struct Ui {
    pub root: Retained<Flipped>,
    pub sidebar: Retained<Flipped>,
    pub back: IconButton,
    pub forward: IconButton,
    pub reload: IconButton,
    pub address: Retained<Hit>,
    pub address_icon: Retained<NSImageView>,
    pub address_text: Retained<NSTextField>,
    pub reader: IconButton,
    /// Fills in a password the system has for this page.
    pub key: IconButton,
    /// uBlock's power button: blocking on or off for the site in front.
    pub shield: IconButton,
    pub new_tab: Retained<Hit>,
    pub new_tab_icon: Retained<NSImageView>,
    pub new_tab_label: Retained<NSTextField>,
    /// Which space is in front, and the way to the others.
    pub switcher: Switcher,
    /// The space the tabs that are listed belong to.
    listed: Cell<SpaceId>,
    /// The one the marked tab is in, and how far to the side its tabs came from.
    marked: Cell<SpaceId>,
    aside: Cell<f64>,
    close_private: Retained<Hit>,
    close_private_label: Retained<NSTextField>,
    pub scroll: Retained<Scroller>,
    pub list: Retained<Flipped>,
    pub rows: Vec<Row>,
    pub settings: IconButton,
    pub toggle: IconButton,
    /// Mail, Notes and the Vault, in a holder of their own.
    holder: Retained<Flipped>,
    pub places: [IconButton; 3],
    news: Retained<Flipped>,
    /// The water behind the buttons at the top, the ones in the address, the
    /// tabs, and Mail, Notes and the Vault.
    pools: [Rc<Pool>; 4],
    pub downloads: Retained<Hit>,
    pub downloads_label: Retained<NSTextField>,
    pub update: Retained<Hit>,
    pub update_label: Retained<NSTextField>,
    pub update_dot: Retained<Flipped>,
    pub content: Retained<Flipped>,
    /// The sidebar, coming and going.
    panel: Panel,
    /// A waking tab's picture, over its page until that's back.
    cover: std::cell::RefCell<Option<Retained<Hit>>>,
    /// What's being said over the page.
    notice: std::cell::RefCell<Option<Rc<Paper>>>,
    pub progress: Retained<Flipped>,
    /// The tab whose loading the line shows.
    loading: Cell<Option<TabId>>,
    /// Whether the reload button is a stop button.
    stops: Cell<bool>,
    pub show_sidebar: IconButton,
}

pub fn make_window(delegate: &Delegate, mtm: MainThreadMarker) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, 1320.0, 860.0), style, NSBackingStoreType::Buffered, false)
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&ns("Volant"));
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setMovableByWindowBackground(true);
    window.setMinSize(NSSize::new(720.0, 480.0));
    window.center();
    window.setFrameAutosaveName(&ns("VolantMain"));
    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window
}

impl Ui {
    pub fn build(window: &NSWindow, _delegate: &Delegate, mtm: MainThreadMarker) -> Self {
        let size = window.contentView().map(|v| v.frame().size).unwrap_or(NSSize::new(1320.0, 860.0));
        let (w, h) = (size.width, size.height);
        let root = Flipped::new(rect(0.0, 0.0, w, h), mtm);
        root.mark_root();
        window.setContentView(Some(&root));

        let sidebar = Flipped::new(rect(0.0, 0.0, SIDEBAR_W, h), mtm);
        sidebar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        root.addSubview(&sidebar);

        let nav_x = SIDEBAR_W - 10.0 - 28.0 * 3.0 - 4.0;
        let back = IconButton::new(Kind::Back, "chevron.left", 14.0, rect(nav_x, 13.0, 28.0, 28.0), "Back (⌘[)", mtm);
        let forward = IconButton::new(Kind::Forward, "chevron.right", 14.0, rect(nav_x + 30.0, 13.0, 28.0, 28.0), "Forward (⌘])", mtm);
        let reload = IconButton::new(Kind::Reload, "arrow.clockwise", 13.0, rect(nav_x + 60.0, 13.0, 28.0, 28.0), "Reload (⌘R)", mtm);
        for b in [&back, &forward, &reload] {
            sidebar.addSubview(&b.hit);
        }
        let nav = Pool::with(&sidebar, 9.0, &[&back.hit, &forward.hit, &reload.hit]);

        let address = Hit::new(Kind::Address, 0, rect(10.0, 50.0, SIDEBAR_W - 20.0, 36.0), true, mtm);
        if let Some(l) = address.layer() {
            l.setCornerRadius(10.0);
        }
        let address_icon = views::image_view(None, rect(11.0, 10.0, 16.0, 16.0), None, mtm);
        let address_text = label("", 13.0, Weight::Medium, theme::current().text, mtm);
        address_text.setFrame(rect(34.0, 9.0, SIDEBAR_W - 20.0 - 72.0, 18.0));
        let reader = IconButton::new(Kind::Reader, "doc.plaintext", 12.0, rect(SIDEBAR_W - 20.0 - 34.0, 6.0, 26.0, 24.0), "Show Reader (⇧⌘R)", mtm);
        address.addSubview(&address_icon);
        address.addSubview(&address_text);
        address.addSubview(&reader.hit);
        let shield = IconButton::new(Kind::Shield, "shield", SHIELD_PT, rect(SIDEBAR_W - 20.0 - 62.0, 6.0, 26.0, 24.0), "Blocking is on for this site", mtm);
        address.addSubview(&shield.hit);
        let key = IconButton::new(Kind::Key, "key", 12.0, rect(SIDEBAR_W - 20.0 - 90.0, 6.0, 26.0, 24.0), "Fill in your password", mtm);
        key.hit.setHidden(true);
        address.addSubview(&key.hit);
        let pill = Pool::with(&address, 7.0, &[&key.hit, &shield.hit, &reader.hit]);
        address.setToolTip(Some(&ns("Search or enter an address (⌘L)")));
        sidebar.addSubview(&address);

        let new_tab = Hit::new(Kind::NewTab, 0, rect(10.0, NEW_TAB, SIDEBAR_W - 20.0, 32.0), true, mtm);
        let new_tab_icon = views::image_view(symbol("plus", 13.0, Weight::Medium).as_deref(), rect(10.0, 8.0, 16.0, 16.0), None, mtm);
        let new_tab_label = label("New Tab", 13.0, Weight::Regular, theme::current().text2, mtm);
        new_tab_label.setFrame(rect(34.0, 7.0, 160.0, 18.0));
        new_tab.addSubview(&new_tab_icon);
        new_tab.addSubview(&new_tab_label);
        new_tab.setToolTip(Some(&ns("New Tab (⌘T)")));
        sidebar.addSubview(&new_tab);
        let switcher = Switcher::new(&sidebar, mtm);
        let close_private = Hit::new(Kind::ClosePrivate, 0, rect(SIDEBAR_W - 10.0 - CLOSE_ALL, NEW_TAB + 4.0, CLOSE_ALL, 24.0), true, mtm);
        if let Some(l) = close_private.layer() {
            l.setCornerRadius(7.0);
        }
        let close_private_label = label("Close All", 11.5, Weight::Medium, theme::current().text2, mtm);
        close_private_label.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        close_private_label.setFrame(rect(0.0, 4.0, CLOSE_ALL, 16.0));
        close_private.addSubview(&close_private_label);
        close_private.setToolTip(Some(&ns("Close every private tab")));
        close_private.setHidden(true);
        sidebar.addSubview(&close_private);

        let scroll = Scroller::new(rect(0.0, LIST_TOP, SIDEBAR_W, h - LIST_TOP - FOOTER_H), mtm);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        let list = Flipped::new(rect(0.0, 0.0, SIDEBAR_W, 10.0), mtm);
        scroll.setDocumentView(Some(&list));
        let tabs = Pool::new(&list, 9.0);
        sidebar.addSubview(&scroll);

        let settings = IconButton::new(Kind::Settings, "gearshape", 14.0, rect(10.0, h - 38.0, 28.0, 28.0), "Settings (⌘,)", mtm);
        let toggle = IconButton::new(Kind::Sidebar, "sidebar.left", 14.0, rect(SIDEBAR_W - 38.0, h - 38.0, 28.0, 28.0), "Hide Sidebar (⌘S)", mtm);
        let downloads = Hit::new(Kind::Downloads, 0, rect(10.0, h - 74.0, SIDEBAR_W - 20.0, 28.0), true, mtm);
        let downloads_label = label("", 11.5, Weight::Medium, theme::current().text2, mtm);
        downloads_label.setFrame(rect(8.0, 6.0, SIDEBAR_W - 36.0, 16.0));
        downloads.addSubview(&downloads_label);
        downloads.setHidden(true);
        let update = Hit::new(Kind::Update, 0, rect(10.0, h - 74.0, SIDEBAR_W - 20.0, 28.0), true, mtm);
        let update_dot = plate(rect(9.0, 11.0, 6.0, 6.0), 3.0, mtm);
        let update_label = label("Update available", 12.0, Weight::Semibold, theme::current().accent, mtm);
        update_label.setFrame(rect(21.0, 6.0, SIDEBAR_W - 50.0, 16.0));
        update.addSubview(&update_dot);
        update.addSubview(&update_label);
        update.setToolTip(Some(&ns("A newer build of Volant is ready. Click to update.")));
        update.setHidden(true);
        for v in [&settings.hit, &toggle.hit, &downloads, &update] {
            sidebar.addSubview(v);
        }
        let holder = plate(rect(44.0, h - 38.0, HOLDER_STEP * 3.0 + 2.0, 28.0), 9.0, mtm);
        let places = std::array::from_fn(|i| {
            let p = IconButton::new(Kind::Place, ["envelope", "square.and.pencil", "lock.square"][i], 13.0, rect(2.0, 2.0, HOLDER_STEP - 2.0, 24.0), PLACES[i].name, mtm);
            p.hit.set_data(i as u64);
            holder.addSubview(&p.hit);
            p
        });
        let news = plate(rect(18.0, 4.0, 6.0, 6.0), 3.0, mtm);
        news.setHidden(true);
        let bar = Pool::with(&holder, 7.0, &places.each_ref().map(|p| &*p.hit));
        places[0].hit.addSubview(&news);
        sidebar.addSubview(&holder);

        let content = plate(rect(SIDEBAR_W, INSET, w - SIDEBAR_W - INSET, h - INSET * 2.0), 10.0, mtm);
        if let Some(l) = content.layer() {
            l.setMasksToBounds(true);
        }
        root.addSubview(&content);
        let progress = Flipped::new(rect(0.0, 0.0, 0.0, 2.5), mtm);
        progress.setHidden(true);
        let show_sidebar = IconButton::new(Kind::ShowSidebar, "sidebar.left", 14.0, rect(84.0, 13.0, 28.0, 28.0), "Show Sidebar (⌘S)", mtm);
        show_sidebar.hit.setHidden(true);
        root.addSubview(&show_sidebar.hit);

        Self {
            root,
            sidebar,
            back,
            forward,
            reload,
            address,
            address_icon,
            address_text,
            reader,
            key,
            shield,
            new_tab,
            new_tab_icon,
            new_tab_label,
            switcher,
            listed: Cell::new(0),
            marked: Cell::new(0),
            aside: Cell::new(0.0),
            panel: Panel::default(),
            close_private,
            close_private_label,
            scroll,
            list,
            rows: Vec::new(),
            settings,
            toggle,
            holder,
            places,
            news,
            pools: [nav, pill, tabs, bar],
            downloads,
            downloads_label,
            update,
            update_label,
            update_dot,
            content,
            cover: Default::default(),
            notice: Default::default(),
            progress,
            loading: Cell::new(None),
            stops: Cell::new(false),
            show_sidebar,
        }
    }
}

/// The sidebar, coming and going. It and the page beside it are one sheet that's
/// pushed along by Core Animation. Sent back on the way, it turns round where it is.
struct Panel {
    /// 1 while the sidebar's there, 0 while it isn't, and when that was so.
    there: Cell<Spring>,
    since: Cell<f64>,
    moves: Cell<bool>,
    /// Which time this is.
    turn: Cell<u32>,
}

impl Default for Panel {
    fn default() -> Self {
        // (It's nowhere yet: the first time, it's put where it belongs.)
        Self { there: Cell::new(Spring::new(-1.0)), since: Cell::new(0.0), moves: Cell::new(false), turn: Cell::new(0) }
    }
}

impl Panel {
    /// Has it come or go, if it isn't there or doing so. Whether that's to be played.
    fn go(&self, there: bool) -> bool {
        let (mut s, to) = (self.there.get(), there as u8 as f64);
        if s.to == to || s.to < 0.0 {
            return false;
        }
        s.step(if self.moves.get() { CACurrentMediaTime() - self.since.get() } else { 0.0 }, PANEL);
        s.to = to;
        self.there.set(s);
        self.moves.set(true);
        self.turn.set(self.turn.get() + 1);
        true
    }

    fn play(&self, ui: &Ui) {
        let turn = self.turn.get();
        let mut s = self.there.get();
        let mut all = vec![s.at];
        while all.len() < 90 && !s.is_still(0.003) {
            s.step(1.0 / 60.0, PANEL);
            all.push(s.at);
        }
        all.push(s.to);
        self.since.set(CACurrentMediaTime());
        self.carry(ui, &all);
        if s.to == 0.0 {
            anim::fade(&ui.show_sidebar.hit, 0.0, 0.3);
        }
        super::after((all.len() - 1) as f64 / 60.0, move || {
            super::with(move |b| {
                if b.ui.panel.turn.get() == turn {
                    b.ui.panel.moves.set(false);
                    layout(b);
                }
            })
        });
    }

    /// The sheet goes through these.
    fn carry(&self, ui: &Ui, all: &[f64]) {
        anim::carry(&ui.sidebar, all.iter().map(|p| (-SIDEBAR_W * (1.0 - p), 0.0)));
        anim::carry(&ui.content, all.iter().map(|p| ((SIDEBAR_W - INSET) * p, (INSET - STRIP_H) * p)));
        // The window's own buttons stay where they are: these are gone before they'd be under them.
        for b in [&ui.back, &ui.forward, &ui.reload] {
            anim::veil(&b.hit, all.iter().map(|p| ((p - 0.74) / 0.26).clamp(0.0, 1.0)));
        }
    }

    /// It's where it belongs.
    fn rest(&self, ui: &Ui, there: bool) {
        self.there.set(Spring::new(there as u8 as f64));
        self.moves.set(false);
        anim::release(&ui.sidebar);
        anim::release(&ui.content);
        for b in [&ui.back, &ui.forward, &ui.reload] {
            anim::release(&b.hit);
        }
    }
}

/// Holds the sidebar where it is when that much of it is there, or lets it go (for the smoke test).
pub fn hold_sidebar(b: &mut Browser, p: Option<f64>) {
    b.ui.panel.turn.set(b.ui.panel.turn.get() + 1);
    b.ui.panel.moves.set(p.is_some());
    layout(b);
    if let Some(p) = p {
        b.ui.panel.carry(&b.ui, &[p, p, p]);
    }
}

/// Positions everything for the current window size.
pub fn layout(b: &mut Browser) {
    let size = b.ui.root.frame().size;
    let (w, h) = (size.width, size.height);
    let show = b.settings.sidebar;
    let ui = &b.ui;
    // It comes or goes; or it's on its way, and this is about something else.
    let seen = b.window.isVisible() && anim::on();
    let goes = seen && ui.panel.go(show);
    let moves = seen && ui.panel.moves.get();
    ui.sidebar.setHidden(!show && !moves);
    ui.sidebar.setFrame(rect(0.0, 0.0, SIDEBAR_W, h));
    super::lights::place();
    ui.show_sidebar.hit.setHidden(show);
    let full_screen = b.window.styleMask().contains(NSWindowStyleMask::FullScreen);
    ui.show_sidebar.hit.setFrame(rect(if full_screen { 10.0 } else { super::lights::end() + 12.0 }, 13.0, 28.0, 28.0));
    if moves {
        // The size it has without the sidebar, but as high as it is beside it: the page is
        // laid out for that once, and it's put back when that can't be seen.
        ui.content.setFrame(rect(INSET, STRIP_H, w - INSET * 2.0, h - INSET * 2.0));
        if goes {
            ui.panel.play(ui);
        }
    } else {
        ui.panel.rest(ui, show);
        let (cx, cy) = if show { (SIDEBAR_W, INSET) } else { (INSET, STRIP_H) };
        ui.content.setFrame(rect(cx, cy, w - cx - INSET, h - cy - INSET));
    }
    let cb = ui.content.bounds();
    if let Some(t) = b.tabs.active.and_then(|id| b.webs.get(&id)) {
        t.web.setFrame(cb);
    }
    let says = if ui.downloads.isHidden() && ui.update.isHidden() { 0.0 } else { 34.0 };
    ui.scroll.setFrame(rect(0.0, LIST_TOP, SIDEBAR_W, h - LIST_TOP - FOOTER_H - says));
    let fy = h - 38.0;
    ui.settings.hit.setFrame(rect(10.0, fy, 28.0, 28.0));
    ui.toggle.hit.setFrame(rect(SIDEBAR_W - 38.0, fy, 28.0, 28.0));
    ui.downloads.setFrame(rect(10.0, fy - 36.0, SIDEBAR_W - 20.0, 28.0));
    ui.update.setFrame(rect(10.0, fy - 36.0, SIDEBAR_W - 20.0, 28.0));
    place_holder(b);
    layout_rows(b);
    update_progress(b);
    super::command::layout(b);
    super::find::layout(b);
}

fn place_holder(b: &Browser) {
    let (ui, shown) = (&b.ui, places::shown(b));
    let mut x = 2.0;
    for (p, on) in ui.places.iter().zip(shown) {
        p.hit.setHidden(!on);
        if on {
            p.hit.setFrame(rect(x, 2.0, HOLDER_STEP - 2.0, 24.0));
            x += HOLDER_STEP;
        }
    }
    ui.holder.setHidden(!shown.contains(&true));
    ui.holder.setFrame(rect(((SIDEBAR_W - x) / 2.0).round(), ui.root.frame().size.height - 38.0, x, 28.0));
    ui.pools[3].choose(places::front(b).and_then(|i| ui.places.get(i)).filter(|p| !p.hit.isHidden()).map(|p| &*p.hit as &NSView));
}

/// The holder in the middle of the bottom bar: what's in it, which one is in front, and whether there's mail.
pub fn update_bar(b: &Browser) {
    place_holder(b);
    let (t, front) = (theme::current(), places::front(b));
    fill(&b.ui.holder, t.fill);
    fill(&b.ui.news, t.accent);
    for (i, p) in b.ui.places.iter().enumerate() {
        views::tint(&p.img, if front == Some(i) { t.accent } else { t.text2 });
        p.hit.setToolTip(Some(&ns(&places::tip(b, i))));
        p.hit.restyle();
    }
    b.ui.news.setHidden(!places::has_news(b, 0));
}

fn layout_rows(b: &Browser) {
    let ui = &b.ui;
    let mut y = 0.0;
    let mut last_pinned = None;
    for r in &ui.rows {
        let pinned = b.tabs.get(r.id).map(|t| t.pinned).unwrap_or(false);
        if last_pinned == Some(true) && !pinned {
            y += 12.0;
        }
        last_pinned = Some(pinned);
        r.hit.setFrame(rect(10.0, y, SIDEBAR_W - 20.0, ROW_H));
        y += ROW_H + ROW_GAP;
    }
    let vh = ui.scroll.contentSize().height;
    ui.list.setFrame(rect(0.0, 0.0, SIDEBAR_W, y.max(vh)));
    // Which of them is under the pointer now.
    let at = b.window.mouseLocationOutsideOfEventStream();
    let in_list = inside(&ui.scroll, at);
    let mut near = None;
    for r in &ui.rows {
        let here = in_list && inside(&r.hit, at) && !sheet::is_open();
        r.hit.set_hover(here);
        near = near.or(here.then_some(&r.hit));
    }
    mark_tab(b);
    match near {
        Some(h) => ui.pools[2].point(h, true),
        None => ui.pools[2].leave(),
    }
}

/// Has the pointer over that tab, or none (for the smoke test).
pub fn point_at_tab(b: &Browser, at: Option<usize>) {
    for (i, r) in b.ui.rows.iter().enumerate() {
        r.hit.set_hover(at == Some(i));
    }
}

/// Where the plate and the light are on the screen (for the smoke test).
pub fn tabs_on_screen(b: &Browser) -> [[f64; 3]; 2] {
    b.ui.pools[2].on_screen()
}

/// The middle of that tab, on the screen from its top left (for the smoke test).
pub fn tab_at(b: &Browser, i: usize) -> Option<(f64, f64)> {
    let r = b.ui.rows.get(i)?;
    let on = b.window.convertRectToScreen(r.hit.convertRect_toView(r.hit.bounds(), None));
    let high = objc2_app_kit::NSScreen::screens(b.mtm).firstObject()?.frame().size.height;
    Some((on.origin.x + 90.0, high - on.origin.y - on.size.height / 2.0))
}

/// Whether that tab's lit, and the light's all there (for the smoke test).
pub fn is_tab_lit(b: &Browser, i: usize) -> bool {
    b.ui.rows.get(i).is_some_and(|r| b.ui.pools[2].is_lit(&r.hit))
}

/// The plate goes behind the tab in front.
fn mark_tab(b: &Browser) {
    if b.ui.marked.replace(b.tabs.space()) != b.tabs.space() {
        // Another space's tabs, which slide in: a plate comes with them, and the one there was has gone.
        if let Some(r) = b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active) {
            let aside = b.ui.aside.get();
            return b.ui.pools[2].come(&r.hit, aside);
        }
    }
    b.ui.pools[2].choose(b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active).map(|r| &*r.hit as &NSView));
}

fn inside(v: &objc2_app_kit::NSView, at: NSPoint) -> bool {
    let (p, s) = (v.convertPoint_fromView(at, None), v.bounds());
    p.x >= s.origin.x && p.y >= s.origin.y && p.x < s.origin.x + s.size.width && p.y < s.origin.y + s.size.height
}

fn make_row(b: &Browser, id: TabId) -> Row {
    let mtm = b.mtm;
    let t = theme::current();
    let w = SIDEBAR_W - 20.0;
    let hit = Hit::new(Kind::Tab, id, rect(10.0, 0.0, w, ROW_H), true, mtm);
    let icon = SiteIcon::new(10.0, 9.0, 16.0, mtm);
    let title = label("", 13.0, Weight::Regular, t.text, mtm);
    title.setFrame(rect(34.0, 8.0, w - 34.0 - 30.0, 18.0));
    let close = Hit::new(Kind::CloseTab, id, rect(w - 27.0, 6.0, 22.0, 22.0), true, mtm);
    if let Some(l) = close.layer() {
        l.setCornerRadius(6.0);
    }
    hit.wet(&b.ui.pools[2]);
    let close_img = views::image_view(symbol("xmark", 10.0, Weight::Semibold).as_deref(), rect(0.0, 0.0, 22.0, 22.0), Some(t.text2), mtm);
    close.addSubview(&close_img);
    close.setToolTip(Some(&ns("Close Tab (⌘W)")));
    let pin = views::image_view(symbol("pin.fill", 9.0, Weight::Medium).as_deref(), rect(w - 24.0, 11.0, 12.0, 12.0), Some(t.text3), mtm);
    hit.addSubview(&icon.tile);
    hit.addSubview(&title);
    hit.addSubview(&pin);
    hit.addSubview(&close);
    hit.set_aux(&close);
    Row { id, hit, icon, title, close, close_img, pin }
}

fn fill_row(b: &Browser, r: &Row) {
    let Some(tab) = b.tabs.get(r.id) else { return };
    let t = theme::current();
    let title = tab_title(tab);
    set_text(&r.title, &title);
    // (The tab in front needs none; and one that's up goes when it's said again, and comes back.)
    let tip = (b.tabs.active != Some(r.id)).then(|| format!("{}\n{}", title, omnibox::display(&tab.url)));
    if r.hit.toolTip().map(|t| t.to_string()) != tip {
        r.hit.setToolTip(tip.map(|t| ns(&t)).as_deref());
    }
    r.icon.set(b, &tab.url);
    views::recolor(&r.title, if tab.asleep { t.text2 } else { t.text });
    r.pin.setHidden(!tab.pinned);
    r.hit.set_selected(b.tabs.active == Some(r.id));
}

/// Brings the tab list up to date. Tabs that stay keep their rows, which move to where they are now.
pub fn sync_tabs(b: &mut Browser) {
    let ids: Vec<TabId> = b.tabs.here().map(|t| t.id).collect();
    let have: Vec<TabId> = b.ui.rows.iter().map(|r| r.id).collect();
    if ids != have {
        let mut old = std::mem::take(&mut b.ui.rows);
        // Another space's tabs: they're all others.
        let others = !ids.iter().any(|id| have.contains(id));
        // To the right of the last one, or to the left: that's where they come from.
        let space = b.tabs.space();
        let before = b.ui.listed.replace(space);
        let aside = if before == space { 0.0 } else if spaces::is_after(b, space, before) { 36.0 } else { -36.0 };
        b.ui.aside.set(aside);
        let mut was = Vec::with_capacity(ids.len());
        let mut rows = Vec::with_capacity(ids.len());
        for &id in &ids {
            match old.iter().position(|r| r.id == id) {
                Some(i) => {
                    let r = old.swap_remove(i);
                    was.push(Some(r.hit.frame().origin.y));
                    rows.push(r);
                }
                None => {
                    let r = make_row(b, id);
                    b.ui.list.addSubview(&r.hit);
                    was.push(None);
                    rows.push(r);
                }
            }
        }
        b.ui.rows = rows;
        layout_rows(b);
        for (r, was) in b.ui.rows.iter().zip(was) {
            match was {
                Some(y) => anim::glide(&r.hit, 0.0, y - r.hit.frame().origin.y),
                None if others => {
                    anim::fade(&r.hit, 0.0, 0.2);
                    anim::glide(&r.hit, aside, 0.0);
                }
                None => {
                    anim::fade(&r.hit, 0.0, 0.16);
                    anim::glide(&r.hit, -14.0, 0.0);
                }
            }
        }
        for r in old {
            if others {
                r.hit.removeFromSuperview();
            } else {
                anim::fade_out(&r.hit, 0.12, |_| false, |v| v.removeFromSuperview());
            }
        }
    }
    for r in &b.ui.rows {
        fill_row(b, r);
    }
    mark_tab(b);
    update_chrome(b);
    super::mark_dirty(b);
}

/// Refreshes one tab's row (title, icon) without touching the rest.
pub fn update_row(b: &Browser, id: TabId) {
    if let Some(r) = b.ui.rows.iter().find(|r| r.id == id) {
        fill_row(b, r);
    }
}

pub fn scroll_to_active(b: &Browser) {
    if let Some(r) = b.ui.rows.iter().find(|r| Some(r.id) == b.tabs.active) {
        r.hit.scrollRectToVisible(r.hit.bounds());
    }
}

/// Says something for a moment, over the page.
pub fn notice(b: &Browser, what: &str) {
    let t = theme::current();
    if let Some(old) = b.ui.notice.take() {
        old.view.removeFromSuperview();
    }
    let words = label(what, 13.0, Weight::Medium, t.text, b.mtm);
    let size = words.intrinsicContentSize();
    let area = b.ui.content.bounds().size;
    let w = (size.width.ceil() + 40.0).min(area.width - 40.0);
    // It wells up at the foot of the page, and sinks back.
    let paper = Rc::new(Paper::new(19.0, b.mtm));
    paper.set_frame(rect(((area.width - w) / 2.0).round(), area.height - 62.0, w, 38.0));
    paper.paint(t.sheet);
    words.setFrame(rect(8.0, 10.0, w - 16.0, 18.0));
    words.setAlignment(objc2_app_kit::NSTextAlignment::Center);
    paper.body.addSubview(&words);
    b.ui.content.addSubview(&paper.view);
    let small = rect(w / 2.0 - 20.0, 28.0, 40.0, 10.0);
    paper.pour(small, rect(0.0, 0.0, w, 38.0));
    anim::rise(&words, 2, 0.0, 8.0);
    b.ui.notice.replace(Some(paper.clone()));
    super::after(3.6, move || {
        super::with(move |b| {
            if b.ui.notice.borrow().as_ref().is_some_and(|n| Rc::ptr_eq(n, &paper)) {
                b.ui.notice.replace(None);
                paper.flow(small);
                anim::fade_out(&paper.view, 0.2, |_| false, |v| v.removeFromSuperview());
            }
        })
    });
}

/// The address pill says something for a moment.
pub fn say(b: &mut Browser, what: &'static str) {
    b.says = Some(what);
    update_chrome(b);
    super::after(1.4, || {
        super::with(|b| {
            b.says = None;
            update_chrome(b);
        })
    });
}

/// The address pill and back/forward/reload state for the tab in front.
pub fn update_chrome(b: &Browser) {
    let t = theme::current();
    let ui = &b.ui;
    let tab = b.tabs.active_tab();
    let url = tab.map(|t| t.url.clone()).unwrap_or_default();
    let web = b.tabs.active.and_then(|id| b.webs.get(&id));
    let suggest::Address { mut text, mut mark, mut dim, web: on_web } = suggest::address(b);
    if let Some(says) = b.says {
        (text, mark, dim) = (says.into(), suggest::Mark::Page, false);
    }
    let icon = match mark {
        suggest::Mark::Search => "magnifyingglass",
        suggest::Mark::Secure => "lock.fill",
        suggest::Mark::NotSecure => "exclamationmark.triangle.fill",
        suggest::Mark::Page => "doc",
    };
    let reading = b.tabs.active.map(|id| super::actions::in_reader(b, id)).unwrap_or(false);
    let reader_shown = reading || on_web;
    ui.reader.hit.setHidden(!reader_shown);
    // The shield (Powered by uBlock): on, or off for this site.
    let web_host = if on_web { omnibox::host(&url).to_string() } else { String::new() };
    let shield_shown = !web_host.is_empty() && !reading;
    let protected = shield_shown && super::blocking::site_on(b, &web_host);
    ui.shield.hit.setHidden(!shield_shown);
    let pill_w = SIDEBAR_W - 20.0;
    ui.reader.hit.setFrame(rect(pill_w - 34.0, 6.0, 26.0, 24.0));
    ui.shield.hit.setFrame(rect(pill_w - if reader_shown { 62.0 } else { 34.0 }, 6.0, 26.0, 24.0));
    let key_shown = !logins::choices(b).is_empty();
    ui.key.hit.setHidden(!key_shown);
    ui.key.hit.setFrame(rect(pill_w - 34.0 - 28.0 * (reader_shown as i32 + shield_shown as i32) as f64, 6.0, 26.0, 24.0));
    // Drawn like the Reader button beside it: an outline in the same grey.
    ui.shield.img.setImage(symbol(if protected { "shield" } else { "shield.slash" }, SHIELD_PT, Weight::Medium).as_deref());
    views::tint(&ui.shield.img, if protected { t.text2 } else { t.text3 });
    ui.shield.hit.setToolTip(Some(&ns(&if !b.settings.ublock {
        "Blocking is off (Settings → Block ads and trackers)".to_string()
    } else if protected {
        format!("Blocking ads and trackers on {web_host}. Click to turn off for this site. Powered by uBlock")
    } else {
        format!("Blocking is off for {web_host}. Click to turn it back on")
    })));
    // The text gets the room the buttons would use when they aren't there.
    let buttons = (reader_shown as i32 + shield_shown as i32 + key_shown as i32) as f64;
    ui.address_text.setFrame(rect(34.0, 9.0, pill_w - 44.0 - 28.0 * buttons, 18.0));
    views::tint(&ui.reader.img, if reading { t.accent } else { t.text2 });
    ui.reader.hit.setToolTip(Some(&ns(if reading { "Hide Reader (⇧⌘R)" } else { "Show Reader (⇧⌘R)" })));
    if ui.address_text.stringValue().to_string() != text {
        set_text(&ui.address_text, &text);
        anim::fade(&ui.address_text, 0.0, 0.18);
    }
    views::recolor(&ui.address_text, if dim { t.text3 } else { t.text });
    ui.address_icon.setImage(symbol(icon, 11.0, Weight::Semibold).as_deref());
    views::tint(&ui.address_icon, if dim { t.text3 } else { t.text2 });
    ui.back.set_enabled(web.map(|w| unsafe { w.web.canGoBack() }).unwrap_or(false));
    ui.forward.set_enabled(web.map(|w| unsafe { w.web.canGoForward() }).unwrap_or(false));
    let loading = web.map(|w| unsafe { w.web.isLoading() }).unwrap_or(false);
    ui.reload.img.setImage(symbol(if loading { "xmark" } else { "arrow.clockwise" }, if loading { 12.0 } else { 13.0 }, Weight::Medium).as_deref());
    if ui.stops.replace(loading) != loading {
        anim::press(&ui.reload.img, anim::Press::Quarter);
    }
    ui.reload.hit.setToolTip(Some(&ns(if loading { "Stop (⌘.)" } else { "Reload (⌘R)" })));
    let private = b.tabs.is_private();
    ui.close_private.setHidden(!private);
    set_text(&ui.new_tab_label, if private { "New Private Tab" } else { "New Tab" });
    ui.new_tab.setFrame(rect(10.0, NEW_TAB, SIDEBAR_W - 20.0 - if private { CLOSE_ALL + 4.0 } else { 0.0 }, 32.0));
    switcher::update(b);
    update_bar(b);
    let title = tab.map(tab_title).unwrap_or_else(|| "Volant".into());
    if b.window.title().to_string() != title {
        b.window.setTitle(&ns(&title));
    }
}

/// Asks the person something. `then` gets the number of the word that was
/// pressed; the last one is the likely answer.
pub fn question(b: &mut Browser, text: &str, words: &[&'static str], then: impl FnOnce(&mut Browser, usize) + 'static) {
    sheet::ask(b, text, words, then);
}

/// Shows a tab's picture over the page, if the page is still that size.
pub fn cover(b: &Browser, kept: &volant_core::tabs::Kept) -> bool {
    uncover(b);
    let area = b.ui.content.bounds();
    if (area.size.width as u32, area.size.height as u32) != kept.size {
        return false;
    }
    let data = objc2_foundation::NSData::with_bytes(&kept.picture);
    let Some(image) = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &data) else { return false };
    let hit = Hit::new(Kind::Cover, 0, area, false, b.mtm);
    let view = objc2_app_kit::NSImageView::imageViewWithImage(&image, b.mtm);
    view.setImageScaling(objc2_app_kit::NSImageScaling::ScaleAxesIndependently);
    view.setFrame(area);
    hit.addSubview(&view);
    b.ui.content.addSubview(&hit);
    b.ui.cover.replace(Some(hit));
    true
}

pub fn uncover(b: &Browser) {
    if let Some(cover) = b.ui.cover.take() {
        anim::fade_out(&cover, 0.12, |_| false, |v| v.removeFromSuperview());
    }
}

/// The thin loading line along the top of the page.
pub fn update_progress(b: &Browser) {
    let ui = &b.ui;
    let web = b.tabs.active.and_then(|id| b.webs.get(&id));
    let (loading, p) = web.map(|w| unsafe { (w.web.isLoading(), w.web.estimatedProgress()) }).unwrap_or((false, 0.0));
    let w = ui.content.bounds().size.width;
    let front = b.tabs.active;
    if loading && p < 1.0 {
        let to = rect(0.0, 0.0, (w * p.max(0.08)).round(), 2.5);
        if ui.loading.replace(front) != front {
            // It starts over for another page.
            ui.progress.setFrame(rect(0.0, 0.0, 0.0, 2.5));
            ui.progress.setAlphaValue(1.0);
            ui.progress.setHidden(false);
            ui.progress.setFrame(to);
        } else if to.size.width != ui.progress.frame().size.width {
            anim::widen(&ui.progress, to);
        }
        // Above the web view.
        ui.content.addSubview(&ui.progress);
    } else if let Some(id) = ui.loading.take() {
        if Some(id) == front {
            // It gets there, and goes.
            anim::widen(&ui.progress, rect(0.0, 0.0, w, 2.5));
            anim::fade_out(&ui.progress, 0.3, |b| b.ui.loading.get().is_some(), |v| v.setHidden(true));
        } else {
            ui.progress.setHidden(true);
        }
    }
}

/// Refreshes the download line once a second, only while something is downloading.
pub fn watch_downloads(b: &mut Browser) {
    update_downloads(b);
    let busy = b.downloads.iter().any(|d| !d.done && !d.failed);
    let recent = b.downloads.iter().any(|d| super::now().saturating_sub(d.finished_at) < 61);
    if busy || recent {
        super::after(if busy { 1.0 } else { 5.0 }, || super::with(watch_downloads));
    }
}

pub fn update_downloads(b: &Browser) {
    let ui = &b.ui;
    let now = super::now();
    let active: Vec<&super::Download> = b.downloads.iter().filter(|d| !d.done && !d.failed).collect();
    let text = if let Some(d) = active.first() {
        let p = objc2_foundation::NSProgressReporting::progress(&*d.obj);
        let frac = p.fractionCompleted();
        let more = if active.len() > 1 { format!(" +{}", active.len() - 1) } else { String::new() };
        Some(format!("↓  {}  {}%{}", d.name, (frac * 100.0).round() as i64, more))
    } else {
        b.downloads.iter().rev().find(|d| now.saturating_sub(d.finished_at) < 60).map(|d| {
            if d.failed {
                format!("Couldn't download {}", d.name)
            } else {
                format!("✓  {}", d.name)
            }
        })
    };
    match text {
        Some(t) => {
            set_text(&ui.downloads_label, &t);
            if ui.downloads.isHidden() {
                anim::arrive(&ui.downloads, -8.0);
            }
            ui.downloads.setHidden(false);
        }
        None => ui.downloads.setHidden(true),
    }
    // Downloads take the slot first; otherwise it tells you about a new Volant.
    let offer = b.update.installing || b.update.available.is_some();
    let shown = offer && ui.downloads.isHidden();
    if shown && ui.update.isHidden() {
        anim::arrive(&ui.update, -8.0);
    }
    ui.update.setHidden(!shown);
    let room = ui.root.frame().size.height - LIST_TOP - FOOTER_H - if ui.downloads.isHidden() && !shown { 0.0 } else { 34.0 };
    if ui.scroll.frame().size.height != room {
        ui.scroll.setFrame(rect(0.0, LIST_TOP, SIDEBAR_W, room));
        layout_rows(b);
    }
    set_text(&ui.update_label, if b.update.installing { "Updating Volant…" } else { "Update available" });
}

/// Applies the current theme's colours everywhere.
pub fn repaint(b: &mut Browser) {
    let t = theme::current();
    b.window.setBackgroundColor(Some(&theme::ns(t.side)));
    let ui = &b.ui;
    fill(&ui.root, t.side);
    fill(&ui.content, t.content);
    fill(&ui.progress, t.accent);
    ui.address.set_fill(Some(t.fill));
    for (p, plate) in ui.pools.iter().zip([t.active, t.active, t.active, t.raised]) {
        p.paint(views::blend(t.side, plate), t.hover);
    }
    for btn in [&ui.back, &ui.forward, &ui.reload, &ui.settings, &ui.toggle, &ui.reader, &ui.show_sidebar, &ui.shield, &ui.key] {
        views::tint(&btn.img, t.text2);
        btn.hit.restyle();
    }
    views::tint(&ui.new_tab_icon, t.text2);
    super::switcher::repaint(b);
    views::recolor(&ui.close_private_label, t.text2);
    ui.close_private.set_fill(Some(t.fill));
    views::recolor(&ui.new_tab_label, t.text2);
    views::recolor(&ui.downloads_label, t.text2);
    views::recolor(&ui.update_label, t.accent);
    fill(&ui.update_dot, t.accent);
    ui.update.restyle();
    ui.new_tab.restyle();
    ui.downloads.restyle();
    for r in &ui.rows {
        views::tint(&r.close_img, t.text2);
        views::tint(&r.pin, t.text3);
        r.hit.restyle();
        r.close.restyle();
        fill_row(b, r);
    }
    for w in b.webs.values() {
        super::web::paint_background(&w.web);
    }
    update_chrome(b);
    super::command::repaint(b);
    super::find::repaint(b);
}
