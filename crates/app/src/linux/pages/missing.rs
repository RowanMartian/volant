//! What's shown when a page couldn't be: why, and a way to try again.

use super::{Page, P};
use crate::os::ffi::*;
use crate::os::gtk::{class, column, word_button, words, CENTER};
use crate::os::{actions, Browser};
use std::rc::Rc;
use volant_core::omnibox;
use volant_core::tabs::TabId;

struct Missing {
    root: P,
    again: P,
}

impl Page for Missing {
    fn root(&self) -> P {
        self.root
    }
    fn focus(&self) {
        unsafe { gtk_widget_grab_focus(self.again) };
    }
}

/// What went wrong, said plainly: an icon, a title and a hint.
fn say(why: &str) -> (&'static str, &'static str, &'static str) {
    let w = why.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|x| w.contains(x));
    if has(&["resolv", "name or service", "no address", "not known"]) {
        ("system-search", "Can’t Find This Site", "Check the address for typos, or search for it instead.")
    } else if has(&["network is unreachable", "offline"]) {
        ("network-offline", "You’re Offline", "Check your Wi-Fi or network connection, then try again.")
    } else if has(&["timed out", "timeout"]) {
        ("document-open-recent", "This Site Is Taking Too Long", "The server didn’t answer in time.")
    } else if has(&["certificate"]) {
        ("channel-insecure", "This Site’s Certificate Isn’t Trusted", "Someone could be pretending to be this site. Volant didn’t open it.")
    } else if has(&["tls", "ssl"]) {
        ("channel-insecure", "Can’t Open This Page Securely", "The site’s secure connection couldn’t be set up.")
    } else if has(&["connect", "refused"]) {
        ("network-wired-disconnected", "Can’t Connect to This Site", "The server refused the connection or is down.")
    } else {
        ("dialog-warning", "Can’t Open This Page", "")
    }
}

pub fn title(b: &Browser, id: TabId) -> &'static str {
    say(b.webs.get(&id).and_then(|w| w.failed.as_ref()).map_or("", |f| &f.why)).1
}

pub fn make(b: &Browser, id: TabId) -> Rc<dyn Page> {
    let (url, why) = b.webs.get(&id).and_then(|w| w.failed.as_ref()).map_or((String::new(), String::new()), |f| (f.url.clone(), f.why.clone()));
    let (icon, title, hint) = say(&why);
    unsafe {
        let root = adw_status_page_new();
        class(root, "page");
        adw_status_page_set_icon_name(root, c(&format!("{icon}-symbolic")).as_ptr());
        adw_status_page_set_title(root, c(title).as_ptr());
        adw_status_page_set_description(root, c(hint).as_ptr());
        let col = column(24);
        let host = omnibox::host(&url);
        let detail = words(&if host.is_empty() { why } else { format!("{host} · {why}") }, "dim-label");
        gtk_label_set_justify(detail, 2);
        gtk_label_set_xalign(detail, 0.5);
        gtk_box_append(col, detail);
        let again = word_button("Try Again", "pill suggested-action", move |b| actions::navigate(b, &url));
        gtk_widget_set_halign(again, CENTER);
        gtk_box_append(col, again);
        adw_status_page_set_child(root, col);
        Rc::new(Missing { root, again })
    }
}

#[cfg(test)]
mod tests {
    use super::say;

    #[test]
    fn reasons() {
        assert_eq!(say("Error resolving “exmaple.cmo”: Name or service not known").1, "Can’t Find This Site");
        assert_eq!(say("Unacceptable TLS certificate").1, "This Site’s Certificate Isn’t Trusted");
        assert_eq!(say("Could not connect to localhost: Connection refused").1, "Can’t Connect to This Site");
        assert_eq!(say("something else").1, "Can’t Open This Page");
    }
}
