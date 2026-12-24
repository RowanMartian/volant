//! Import: bookmarks and history from other browsers.

use super::{sheet, News, Page};
use crate::os::gtk::{self, action_row, add, add_rows, group, set_text, show, word_button, words};
use crate::os::{actions, Browser};
use crate::shared::import::sources_here;
use crate::shared::pages::handle;
use std::rc::Rc;

use super::P;

struct Import {
    root: P,
    note: P,
}

impl Page for Import {
    fn root(&self) -> P {
        self.root
    }
    fn hear(&self, _: &Browser, news: &News) {
        if let News::Imported(what) = news {
            set_text(self.note, what);
            show(self.note, true);
        }
    }
}

pub fn make(_: &mut Browser) -> Rc<dyn Page> {
    let page = sheet("Bring Your Things", 600);
    let note = words("", "heading");
    show(note, false);
    add(page.column, &[words("Your bookmarks and history, from the browsers on this computer. They’re only read, and nothing leaves it.", "dim-label"), note]);
    let from = sources_here();
    if !from.is_empty() {
        let browsers = group("Browsers");
        for name in from {
            let source = name.clone();
            let take = word_button("Import", "suggested-action", move |b| {
                set_text(note, "Importing…");
                show(note, true);
                handle(b, None, "importFrom", &source);
            });
            add_rows(browsers, &[action_row(&name, "Bookmarks and history", &[take])]);
        }
        add(page.column, &[browsers]);
    }
    let files = group("Files");
    add_rows(files, &[
        action_row("Bookmarks", "The HTML file any browser can export its bookmarks to", &[word_button("Choose File…", "", |b| {
            gtk::choose_file(b, "Import Bookmarks", "Bookmarks exported from a browser", &["html", "htm"], |b, text| handle(b, None, "importFile", &text));
        })]),
        action_row("Passwords", "From the CSV file any browser can export its passwords to", &[word_button("Passwords…", "", |b| actions::navigate(b, "volant://passwords"))]),
    ]);
    add(page.column, &[files]);
    Rc::new(Import { root: page.root, note })
}
