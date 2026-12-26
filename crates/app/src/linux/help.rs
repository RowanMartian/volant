//! The keyboard shortcuts window and About Volant.

use super::ffi::*;
use super::{later, Browser, APP_ID};

const KEYS: &[(&str, &[(&str, &str)])] = &[
    ("Tabs", &[
        ("New tab", "&lt;Control&gt;t"),
        ("New private tab", "&lt;Control&gt;&lt;Shift&gt;n"),
        ("Close tab", "&lt;Control&gt;w"),
        ("Reopen a closed tab", "&lt;Control&gt;&lt;Shift&gt;t"),
        ("Pin or unpin the tab", "&lt;Control&gt;d"),
        ("Next tab", "&lt;Control&gt;Tab"),
        ("Previous tab", "&lt;Control&gt;&lt;Shift&gt;Tab"),
        ("Go to a tab by its place", "&lt;Control&gt;1...9"),
        ("Next space", "&lt;Control&gt;&lt;Shift&gt;Page_Down"),
        ("Previous space", "&lt;Control&gt;&lt;Shift&gt;Page_Up"),
    ]),
    ("Pages", &[
        ("Edit the address", "&lt;Control&gt;l"),
        ("Back", "&lt;Alt&gt;Left"),
        ("Forward", "&lt;Alt&gt;Right"),
        ("Reload", "&lt;Control&gt;r"),
        ("Reload without the cache", "&lt;Control&gt;&lt;Shift&gt;r"),
        ("Find on the page", "&lt;Control&gt;f"),
        ("Show Reader", "&lt;Control&gt;&lt;Alt&gt;r"),
        ("Block an element", "&lt;Control&gt;&lt;Alt&gt;b"),
        ("Zoom in", "&lt;Control&gt;plus"),
        ("Zoom out", "&lt;Control&gt;minus"),
        ("Normal size", "&lt;Control&gt;0"),
        ("Copy the address", "&lt;Control&gt;&lt;Shift&gt;c"),
        ("Print", "&lt;Control&gt;p"),
        ("Web inspector", "F12"),
    ]),
    ("Volant", &[
        ("Show or hide the tabs", "&lt;Control&gt;s"),
        ("Tabs at the side or along the top", "&lt;Control&gt;&lt;Alt&gt;s"),
        ("Bookmark the page", "&lt;Control&gt;&lt;Shift&gt;d"),
        ("Bookmarks", "&lt;Control&gt;&lt;Shift&gt;o"),
        ("History", "&lt;Control&gt;h"),
        ("Settings", "&lt;Control&gt;comma"),
        ("Bookmarks, history and more", "F10"),
        ("Full screen", "F11"),
        ("Keyboard shortcuts", "&lt;Control&gt;question"),
        ("Quit", "&lt;Control&gt;q"),
    ]),
];

pub fn shortcuts(b: &mut Browser) {
    let mut xml = String::from("<interface><object class='GtkShortcutsWindow' id='keys'><property name='modal'>1</property><child><object class='GtkShortcutsSection'><property name='section-name'>all</property><property name='max-height'>14</property>");
    for (group, keys) in KEYS {
        xml += &format!("<child><object class='GtkShortcutsGroup'><property name='title'>{group}</property>");
        for (what, key) in *keys {
            xml += &format!("<child><object class='GtkShortcutsShortcut'><property name='title'>{what}</property><property name='accelerator'>{key}</property></object></child>");
        }
        xml += "</object></child>";
    }
    xml += "</object></child></object></interface>";
    let window = b.window;
    later(move || unsafe {
        let builder = Obj::own(gtk_builder_new_from_string(c(&xml).as_ptr(), -1));
        let keys = gtk_builder_get_object(builder.ptr(), c"keys".as_ptr());
        gtk_window_set_transient_for(keys, window);
        gtk_window_present(keys);
    });
}

pub fn about(b: &mut Browser) {
    let window = b.window;
    let version = crate::VERSION.to_string() + &crate::COMMIT.map(|c| format!(" ({})", &c[..c.len().min(7)])).unwrap_or_default();
    later(move || unsafe {
        let d = adw_about_dialog_new();
        for (name, value) in [
            (c"application-name", "Volant"),
            (c"application-icon", APP_ID),
            (c"version", &version),
            (c"comments", "A featherweight web browser. Pages are drawn by WebKitGTK, with Canard riding on top; blocking is powered by uBlock Origin’s filter lists."),
            (c"website", "https://rowanmartian.github.io/volant/"),
            (c"issue-url", "https://github.com/RowanMartian/volant/issues"),
            (c"developer-name", "The Volant project"),
        ] {
            g_object_set(d, name.as_ptr(), c(value).as_ptr(), NONE);
        }
        g_object_set(d, c"license-type".as_ptr(), 7 as std::ffi::c_int, NONE); // MIT
        adw_dialog_present(d, window);
    });
}
