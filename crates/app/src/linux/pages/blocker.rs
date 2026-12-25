//! The blocker's settings: what it does, its lists, your filters and trusted sites.

use super::settings::toggle;
use super::{blocker_status, sheet, News, Page};
use crate::os::ffi::*;
use crate::os::gtk::{self, action_row, add, add_rows, class, column, group, icon, row, set_text, show, spring, when, when_changed, word_button, words, CENTER};
use crate::os::{water, Browser};
use crate::shared::pages::handle;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::c_int;
use std::rc::Rc;

struct Blocker {
    root: P,
    on: P,
    status: P,
    /// Text that's edited, and whether it's been changed since it was saved.
    edited: Vec<Rc<Cell<bool>>>,
}

impl Page for Blocker {
    fn root(&self) -> P {
        self.root
    }
    fn hear(&self, b: &Browser, news: &News) {
        if let News::Blocker = news {
            set_text(self.status, &blocker_status(b));
            unsafe {
                if (gtk_switch_get_active(self.on) != 0) != b.settings.ublock {
                    gtk_switch_set_active(self.on, b.settings.ublock as c_int);
                }
            }
        }
    }
    fn unsaved(&self) -> bool {
        self.edited.iter().any(|e| e.get())
    }
}

pub fn make(b: &mut Browser) -> Rc<dyn Page> {
    let s = b.settings.clone();
    let page = sheet("", 680);
    unsafe {
        let on = water::switch(s.ublock);
        when_changed(on, "active", move |b| {
            let want = gtk_switch_get_active(on) != 0;
            if want != b.settings.ublock {
                handle(b, None, "set", &format!("ublock={}", want as u8));
            }
        });
        let head = row(14);
        let titles = column(2);
        add(titles, &[words("Block Ads and Trackers", "title-1"), words("Powered by uBlock", "dim-label")]);
        add(head, &[icon("security-high", 32), titles, spring(), on]);
        let status = words(&blocker_status(b), "dim-label");
        add(page.column, &[head, status]);

        let panes = gtk_stack_new();
        // Only as big as the one that shows.
        gtk_stack_set_vhomogeneous(panes, 0);
        gtk_stack_set_hhomogeneous(panes, 0);
        let cols: Rc<RefCell<Vec<P>>> = Rc::default();
        let all = cols.clone();
        let switcher = water::Choice::new(&["Settings", "Filter Lists", "My Filters", "Trusted Sites"], 0, move |_, i| {
            if let Some(col) = all.borrow().get(i) {
                gtk_stack_set_visible_child(panes, *col);
            }
        }).root;
        // It comes from the side that was pressed.
        gtk_stack_set_transition_type(panes, 6);
        gtk_stack_set_transition_duration(panes, 220);
        gtk_stack_set_interpolate_size(panes, 1);
        // (In a narrow window it's swiped along.)
        let bar = gtk_scrolled_window_new();
        gtk_scrolled_window_set_policy(bar, 3, 2);
        gtk_scrolled_window_set_propagate_natural_width(bar, 1);
        gtk_scrolled_window_set_child(bar, switcher);
        gtk_widget_set_halign(bar, CENTER);
        add(page.column, &[bar, panes]);
        let pane = || {
            let col = column(18);
            gtk_stack_add_child(panes, col);
            cols.borrow_mut().push(col);
            col
        };

        // ---- settings
        let col = pane();
        let what = group("");
        add_rows(what, &[
            toggle("Hide Page Elements", "Cosmetic filtering: removes the empty boxes and banners ads leave behind", "ublock_cosmetic", s.ublock_cosmetic),
            toggle("Disable Hyperlink Auditing", "Stops links from reporting your clicks with <a ping>", "ublock_pings", s.ublock_pings),
            toggle("Prevent WebRTC From Leaking Local IP Addresses", "Some video calls may stop working", "ublock_webrtc", s.ublock_webrtc),
            toggle("Block Remote Fonts", "Faster pages and less tracking; some icons may become letters", "ublock_fonts", s.ublock_fonts),
            toggle("Disable JavaScript", "Everywhere except trusted sites. Many sites won’t work", "ublock_noscript", s.ublock_noscript),
        ]);
        let how = group("On a Page");
        add_rows(how, &[
            action_row("Turn Blocking Off for a Site", "Click the shield in the address bar. The site is added to Trusted Sites", &[]),
            action_row("Block an Element", "Right-click the shield → Block Element… (Ctrl+Alt+B), then click the part of the page to remove", &[]),
        ]);
        add(col, &[what, how]);

        // ---- lists, grouped as uBlock Origin groups them
        let col = pane();
        let catalog = &b.blocking.shield.catalog();
        let saved: BTreeSet<String> = catalog.iter().filter(|l| s.ublock_lists.contains(&l.id)).map(|l| l.id.clone()).collect();
        let (saved, chosen) = (Rc::new(RefCell::new(saved.clone())), Rc::new(RefCell::new(saved)));
        let note = words("", "dim-label");
        let total = catalog.len();
        let count = move |n: usize| set_text(note, &format!("{n} of {total} lists on"));
        count(chosen.borrow().len());
        let (sv, ch) = (saved.clone(), chosen.clone());
        let apply = gtk_button_new_with_label(c"Apply Changes".as_ptr());
        class(apply, "suggested-action");
        show(apply, false);
        gtk::when_clicked(apply, move |b| {
            let ids: Vec<String> = ch.borrow().iter().cloned().collect();
            *sv.borrow_mut() = ch.borrow().clone();
            show(apply, false);
            handle(b, None, "ublockLists", &ids.join(","));
        });
        let mut groups: Vec<(String, P)> = Vec::new();
        for l in catalog.iter() {
            let to = match groups.iter().find(|g| g.0 == l.group) {
                Some(g) => g.1,
                None => {
                    let g = group(&l.group);
                    add(col, &[g]);
                    groups.push((l.group.clone(), g));
                    g
                }
            };
            let check = gtk_check_button_new();
            gtk_widget_set_valign(check, CENTER);
            gtk_check_button_set_active(check, chosen.borrow().contains(&l.id) as c_int);
            let (id, ch, sv) = (l.id.clone(), chosen.clone(), saved.clone());
            when(check, "toggled", move |_| {
                let mut all = ch.borrow_mut();
                if gtk_check_button_get_active(check) != 0 { all.insert(id.clone()) } else { all.remove(&id) };
                count(all.len());
                show(apply, *all != *sv.borrow());
            });
            let r = action_row(&l.title, if l.default_on { "On by default" } else { "" }, &[]);
            adw_action_row_add_prefix(r, check);
            adw_action_row_set_activatable_widget(r, check);
            add_rows(to, &[r]);
        }
        let line = row(8);
        add(line, &[note, spring(), word_button("Update Now", "", |b| handle(b, None, "ublockUpdate", "")), apply]);
        add(col, &[line]);

        // ---- text to edit
        let mine = b.blocking.shield.my_filters.clone();
        let trusted = b.blocking.shield.trusted_text();
        let mut edited = Vec::new();
        for (help, text, height, cmd) in [
            (
                "One filter per line, in uBlock Origin’s syntax: example.com##.banner hides an element, ||ads.example^ blocks a server, @@||site.example^ makes an exception, example.com##+js(set, adsEnabled, false) runs a scriptlet. Lines starting with ! are comments.",
                mine,
                300,
                "ublockMyFilters",
            ),
            ("Blocking is off on these sites, one per line. The shield in the address bar adds or removes the site you’re on.", trusted, 200, "ublockTrusted"),
        ] {
            let col = pane();
            let view = gtk_text_view_new();
            gtk_text_view_set_monospace(view, 1);
            gtk_text_view_set_wrap_mode(view, 3);
            let buffer = gtk_text_view_get_buffer(view);
            gtk_text_buffer_set_text(buffer, c(&text).as_ptr(), -1);
            let scroll = gtk_scrolled_window_new();
            gtk_scrolled_window_set_min_content_height(scroll, height);
            gtk_scrolled_window_set_child(scroll, view);
            class(scroll, "filters");
            let changed = Rc::new(Cell::new(false));
            let saved = Rc::new(RefCell::new(text));
            let read = move || {
                let mut t: *mut std::ffi::c_char = std::ptr::null_mut();
                g_object_get(buffer, c"text".as_ptr(), &mut t as *mut _, NONE);
                take_text(t)
            };
            let apply = gtk_button_new_with_label(c"Apply Changes".as_ptr());
            class(apply, "suggested-action");
            gtk_widget_set_sensitive(apply, 0);
            let (ch, sv) = (changed.clone(), saved.clone());
            gtk::when_clicked(apply, move |b| {
                let now = read();
                handle(b, None, cmd, &now);
                *sv.borrow_mut() = now;
                ch.set(false);
                gtk_widget_set_sensitive(apply, 0);
            });
            let ch = changed.clone();
            when(buffer, "changed", move |_| {
                ch.set(read() != *saved.borrow());
                gtk_widget_set_sensitive(apply, ch.get() as c_int);
            });
            edited.push(changed);
            let line = row(8);
            add(line, &[spring(), apply]);
            add(col, &[words(help, "dim-label"), scroll, line]);
        }

        let credit = words(
            "Volant uses uBlock Origin’s filter lists, default list selection, filter syntax and scriptlets, compiled into WebKit’s native content blocker. Volant follows uBlock Origin’s latest release on its own: its scriptlets and list catalogue update with it, and the lists update when they expire. uBlock Origin is by Raymond Hill and contributors (GPLv3); the lists are by their maintainers.",
            "caption dim-label",
        );
        gtk_label_set_justify(credit, 2);
        gtk_label_set_xalign(credit, 0.5);
        let link = word_button("uBlock Origin", "flat", |b| crate::os::actions::navigate(b, "https://github.com/gorhill/uBlock"));
        gtk_widget_set_halign(link, CENTER);
        add(page.column, &[credit, link]);
        Rc::new(Blocker { root: page.root, on, status, edited })
    }
}
