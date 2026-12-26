//! The first time: a few steps, side by side.

use super::home::wordmark;
use super::{News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, action_row, add, add_rows, clamp, class, column, group, icon, row, set_text, show, spring, word_button, words, CENTER};
use crate::os::{system, Browser};
use crate::shared::import::sources_here;
use crate::shared::pages::handle;
use std::ffi::c_int;
use std::rc::Rc;
use volant_core::search::ENGINES;

struct Welcome {
    root: P,
    first: P,
    imported: P,
    looks: super::looks::Looks,
    set_default: P,
    is_default: P,
    after_default: P,
}

impl Page for Welcome {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(self.first) };
    }
    fn hear(&self, b: &Browser, news: &News) {
        match news {
            News::Tabs => self.looks.tell(b),
            News::Imported(what) => set_text(self.imported, what),
            News::DefaultBrowser(yes) => self.show_default(*yes),
            _ => {}
        }
    }
}

impl Welcome {
    fn show_default(&self, yes: bool) {
        show(self.set_default, !yes);
        show(self.is_default, yes);
        unsafe { gtk_button_set_label(self.after_default, if yes { c"Continue" } else { c"Not Now" }.as_ptr()) };
        gtk::set_class(self.after_default, "suggested-action", yes);
    }
}

fn note(engine: &str) -> &'static str {
    match engine {
        "duckduckgo" => "Private search, no tracking",
        "google" => "The most popular search engine",
        "brave" => "Independent index, private",
        "kagi" => "Paid, ad-free search",
        "bing" => "Search by Microsoft",
        "ecosia" => "Plants trees with ad revenue",
        _ => "",
    }
}

/// Rows with one of them chosen. `all`: (value, title, note).
fn choices(all: &[(&str, &str, &str)], now: &str, key: &'static str) -> P {
    let g = group("");
    let mut first = NULL;
    for (value, title, note) in all {
        unsafe {
            let dot = gtk_check_button_new();
            gtk_widget_set_valign(dot, CENTER);
            if first.is_null() {
                first = dot;
            } else {
                gtk_check_button_set_group(dot, first);
            }
            gtk_check_button_set_active(dot, (*value == now) as c_int);
            let set = format!("{key}={value}");
            gtk::when(dot, "toggled", move |b| if gtk_check_button_get_active(dot) != 0 { handle(b, None, "set", &set) });
            let r = action_row(title, note, &[]);
            adw_action_row_add_prefix(r, dot);
            adw_action_row_set_activatable_widget(r, dot);
            add_rows(g, &[r]);
        }
    }
    g
}

pub fn make(b: &mut Browser) -> Rc<dyn Page> {
    unsafe {
        let root = column(0);
        class(root, "page");
        let steps = adw_carousel_new();
        gtk_widget_set_vexpand(steps, 1);
        adw_carousel_set_interactive(steps, 1);
        let dots = adw_carousel_indicator_dots_new();
        adw_carousel_indicator_dots_set_carousel(dots, steps);
        gtk_widget_set_margin_bottom(dots, 24);
        add(root, &[steps, dots]);

        // Steps are put in once all are made, so each can go to the next.
        let mut pages: Vec<P> = Vec::new();
        let go = move |by: f64| {
            move |_: &mut Browser| {
                let to = (adw_carousel_get_position(steps).round() + by).max(0.0) as u32;
                adw_carousel_scroll_to(steps, adw_carousel_get_nth_page(steps, to), 1);
            }
        };
        let heading = |title: &str, lead: &str| {
            let col = column(8);
            let l = words(lead, "dim-label");
            add(col, &[words(title, "title-1"), l]);
            (col, l)
        };
        let ends = |next: P| {
            let line = row(8);
            add(line, &[word_button("Back", "flat", go(-1.0)), spring(), next]);
            line
        };
        let onward = || word_button("Continue", "suggested-action", go(1.0));
        let mut step = |all: &[P]| {
            let col = column(24);
            gtk_widget_set_valign(col, CENTER);
            add(col, all);
            let held = clamp(col, 520);
            gtk_widget_set_hexpand(held, 1);
            for side in [gtk_widget_set_margin_start as unsafe extern "C" fn(P, c_int), gtk_widget_set_margin_end, gtk_widget_set_margin_top] {
                side(held, 24);
            }
            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_policy(scroll, 2, 1);
            gtk_scrolled_window_set_child(scroll, held);
            gtk_widget_set_hexpand(scroll, 1);
            pages.push(scroll);
        };

        // ---- hello
        let mark = wordmark(280, true);
        gtk_widget_set_halign(mark, CENTER);
        let lead = words("A featherweight browser for Linux.\nNative, private, and out of your way.", "title-4 dim-label");
        gtk_label_set_justify(lead, 2);
        gtk_label_set_xalign(lead, 0.5);
        let facts = row(12);
        class(facts, "facts");
        g_object_set(facts, c"homogeneous".as_ptr(), 1 as c_int, NONE);
        let size = std::env::current_exe().and_then(std::fs::metadata).map_or("~2 MB".into(), |m| format!("{:.1} MB", m.len() as f64 / 1_048_576.0));
        for (big, small) in [(size.as_str(), "on your disk"), ("0", "trackers by default"), ("100%", "open source")] {
            let col = column(2);
            let (big, small) = (words(big, "title-2"), words(small, "caption dim-label"));
            for l in [big, small] {
                gtk_label_set_xalign(l, 0.5);
                gtk_label_set_justify(l, 2);
            }
            add(col, &[big, small]);
            add(facts, &[col]);
        }
        let first = word_button("Get Started", "pill suggested-action", go(1.0));
        gtk_widget_set_halign(first, CENTER);
        step(&[mark, lead, facts, first]);

        // ---- search
        let engines: Vec<(&str, &str, &str)> = ENGINES.iter().map(|e| (e.id, e.name, note(e.id))).collect();
        let (head, _) = heading("Choose a Search Engine", "Used when what you type isn’t an address. You can change it in Settings at any time.");
        step(&[head, choices(&engines, &b.settings.engine, "engine"), ends(onward())]);

        // ---- tabs
        let (head, _) = heading("Where Do You Want Your Tabs?", "Pick one and watch the window change. You can switch any time with Ctrl+Alt+S.");
        let looks = super::looks::Looks::new(b);
        step(&[head, looks.root, ends(onward())]);

        // ---- blocking
        let (head, _) = heading("Block Ads and Trackers", "Powered by uBlock. Change lists, add your own filters or trust a site any time in Settings.");
        let levels = [("1", "On (Recommended)", "uBlock Origin’s filter lists, compiled into WebKit itself. Pages load faster, not slower."), ("0", "Off", "Load everything pages ask for.")];
        step(&[head, choices(&levels, if b.settings.ublock { "1" } else { "0" }, "ublock"), ends(onward())]);

        // ---- import
        let from = sources_here();
        let (head, imported) = heading("Bring Your Things", "Bookmarks and history from the browser you’re coming from. Passwords can follow, in Settings.");
        if from.is_empty() {
            g_object_ref_sink(head);
        } else {
            let g = group("");
            for name in from {
                let source = name.clone();
                let take = word_button("Import", "", move |b| {
                    set_text(imported, "Importing…");
                    handle(b, None, "importFrom", &source);
                });
                add_rows(g, &[action_row(&name, "", &[take])]);
            }
            step(&[head, g, ends(onward())]);
        }

        // ---- default browser
        let (head, _) = heading("Make Volant Your Browser", "Links you click in other apps will open here. You can switch back in GNOME’s Settings, under Apps.");
        let set_default = word_button("Use Volant", "pill suggested-action", |b| handle(b, None, "makeDefault", ""));
        gtk_widget_set_halign(set_default, CENTER);
        let is_default = row(8);
        gtk_widget_set_halign(is_default, CENTER);
        add(is_default, &[icon("object-select", 16), words("Volant is your default browser", "success heading")]);
        let logo = gtk_image_new_from_icon_name(c(crate::os::APP_ID).as_ptr());
        gtk_image_set_pixel_size(logo, 96);
        let after_default = word_button("Not Now", "", go(1.0));
        step(&[head, logo, set_default, is_default, ends(after_default)]);

        // ---- keys
        let (head, _) = heading("You’re Ready to Fly", "A few keys that make Volant quick:");
        let keys = group("");
        for (what, key) in [
            ("New tab: search or type an address", "Ctrl T"),
            ("Edit the address", "Ctrl L"),
            ("Show or hide the tabs", "Ctrl S"),
            ("Pin the current tab", "Ctrl D"),
            ("Reopen a closed tab", "Ctrl Shift T"),
            ("Find on the page", "Ctrl F"),
        ] {
            let all = row(4);
            for k in key.split(' ') {
                let cap = words(k, "key");
                gtk_widget_set_valign(cap, CENTER);
                add(all, &[cap]);
            }
            add_rows(keys, &[action_row(what, "", &[all])]);
        }
        let id = b.tabs.active;
        step(&[head, keys, ends(word_button("Start Browsing", "suggested-action", move |b| handle(b, id, "onboarded", "")))]);

        for p in &pages {
            adw_carousel_append(steps, *p);
        }
        let page = Welcome { root, first, imported, looks, set_default, is_default, after_default };
        page.show_default(system::is_default());
        Rc::new(page)
    }
}
