//! Notes: they're in the private folder, a file each, and saved as they're
//! written.

use super::locker;
use super::pages::{tell, News};
use crate::os::{after, now, with, Browser};
use std::collections::HashSet;
use volant_core::notes::{Note, Stroke, MOST};

#[derive(Default)]
pub struct State {
    pub all: Vec<Note>,
    /// They've been read.
    pub loaded: bool,
    /// Changed, and not saved yet.
    dirty: HashSet<u64>,
}

fn name(id: u64) -> String {
    format!("note.{id}")
}

/// The folder was opened: reads them.
pub fn opened(b: &mut Browser) {
    locker::work(b, |s| {
        let ids = s.names("note.").into_iter().filter_map(|n| n.strip_prefix("note.")?.parse().ok());
        ids.filter_map(|id| Note::load(id, &s.read_text(&name(id))?)).collect::<Vec<_>>()
    }, |b, mut all| {
        // (One may have been started while they were read.)
        all.retain(|n| b.notes.all.iter().all(|o| o.id != n.id));
        b.notes.all.extend(all);
        b.notes.loaded = true;
        tell(b, News::Notes);
    });
}

pub fn get(b: &Browser, id: u64) -> Option<&Note> {
    b.notes.all.iter().find(|n| n.id == id)
}

/// A new note, or the empty one there already is.
pub fn add(b: &mut Browser) -> u64 {
    locker::touch(b);
    let id = match b.notes.all.iter().find(|n| n.is_empty()) {
        Some(n) => n.id,
        None => (b.notes.all.iter().map(|n| n.id).max().unwrap_or(0) + 1).max(now()),
    };
    match b.notes.all.iter_mut().find(|n| n.id == id) {
        Some(n) => n.edited = now(),
        None => b.notes.all.push(Note { id, edited: now(), ..Note::default() }),
    }
    tell(b, News::Notes);
    id
}

/// What's in a note now. Pages that show it aren't told: it's theirs.
pub fn write(b: &mut Browser, id: u64, text: Option<String>, ink: Option<Vec<Stroke>>) {
    let Some(n) = b.notes.all.iter_mut().find(|n| n.id == id) else { return };
    let (text, ink) = (text.filter(|t| *t != n.text), ink.filter(|i| *i != n.ink));
    if text.is_none() && ink.is_none() {
        return;
    }
    if let Some(t) = text {
        n.text = t;
    }
    if let Some(i) = ink {
        n.ink = i;
    }
    n.edited = now();
    locker::touch(b);
    later_save(b, id);
}

fn later_save(b: &mut Browser, id: u64) {
    let first = b.notes.dirty.is_empty();
    b.notes.dirty.insert(id);
    if first {
        after(0.7, || with(|b| {
            closing(b);
            tell(b, News::Notes);
        }));
    }
}

/// Saves what isn't yet.
pub fn closing(b: &mut Browser) {
    let Some(s) = b.locker.store.clone() else { return };
    for id in std::mem::take(&mut b.notes.dirty) {
        let Some(n) = get(b, id) else { continue };
        let text = n.save();
        let saved = if text.len() > MOST { Err("it’s too big".to_string()) } else { s.write(&name(id), text.as_bytes()).map_err(|e| e.to_string()) };
        if let Err(e) = saved {
            tell(b, News::Say(&format!("The note couldn’t be saved: {e}")));
        }
    }
}

pub fn pin(b: &mut Browser, id: u64, on: bool) {
    if let Some(n) = b.notes.all.iter_mut().find(|n| n.id == id) {
        n.pinned = on;
        later_save(b, id);
        tell(b, News::Notes);
    }
}

pub fn remove(b: &mut Browser, id: u64) {
    b.notes.all.retain(|n| n.id != id);
    b.notes.dirty.remove(&id);
    if let Some(s) = &b.locker.store {
        s.remove(&name(id));
    }
    tell(b, News::Notes);
}

/// What the Notes page says, in words.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    let (id, rest) = value.split_once('\n').unwrap_or((value, ""));
    let id = id.parse().unwrap_or(0);
    match cmd {
        "noteAdd" => {
            let id = add(b);
            tell(b, News::NoteAdded(id));
        }
        "noteWrite" => {
            if let Some(n) = Note::load(id, rest).filter(|_| rest.len() <= MOST) {
                write(b, id, Some(n.text), Some(n.ink));
            }
        }
        // The Mac's page has the names of them all, and one whole.
        #[cfg(target_os = "macos")]
        "noteOpen" => tell(b, News::NoteAdded(id)),
        "notePin" => pin(b, id, rest == "1"),
        "noteRemove" => remove(b, id),
        "noteCopy" => {
            if let Some(t) = get(b, id).map(|n| n.text.clone()) {
                crate::os::system::copy_text(b, &t);
                tell(b, News::Say("Copied"));
            }
        }
        _ => {}
    }
}
