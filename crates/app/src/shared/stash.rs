//! The Vault: photos and files in the private folder. They're copied in, each
//! with a small picture if it can have one, and copied out again when asked.

use super::locker::{self, Store};
use super::pages::{tell, News};
use super::files;
use crate::os::{crypto, images, now, on_main, system, with, Browser};
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;
use volant_core::shelf::{exif, Item, Kind, Shelf};

const INDEX: &str = "vault";
/// How big the longer side of a small picture is.
const THUMB: u32 = 640;
/// Pictures bigger than this don't get one.
const MOST: u64 = 300 << 20;

#[derive(Default)]
pub struct State {
    pub shelf: Shelf,
    pub loaded: bool,
    /// Files being added: how many are done, of how many.
    pub adding: Option<(usize, usize)>,
    /// Where the files that were added last came from.
    pub originals: Vec<PathBuf>,
}

fn file(id: u64) -> String {
    format!("file.{id}")
}

fn thumb(id: u64) -> String {
    format!("thumb.{id}")
}

pub fn opened(b: &mut Browser) {
    locker::work(b, |s| s.read_text(INDEX).and_then(|t| Shelf::parse(&t)), |b, shelf| {
        let new = std::mem::take(&mut b.stash.shelf.items);
        b.stash.shelf = shelf.unwrap_or_default();
        b.stash.shelf.items.extend(new);
        b.stash.loaded = true;
        tell(b, News::Shelf);
    });
}

fn save(b: &mut Browser) {
    locker::touch(b);
    if let Some(s) = b.locker.store.clone().filter(|_| b.stash.loaded) {
        if let Err(e) = s.write(INDEX, b.stash.shelf.save().as_bytes()) {
            tell(b, News::Say(&format!("The vault couldn’t be saved: {e}")));
        }
    }
    tell(b, News::Shelf);
}

pub fn is_busy(b: &Browser) -> bool {
    b.stash.adding.is_some()
}

/// A number no file has. (It fits a page's numbers, which are good to 2⁵³.)
fn new_id() -> Result<u64, String> {
    let mut r = [0; 8];
    crypto::get()?.random(&mut r);
    Ok((u64::from_le_bytes(r) >> 12).max(1))
}

/// Every file in these, if some are folders.
fn all_files(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let (mut out, mut todo) = (Vec::new(), paths);
    todo.reverse();
    while let Some(p) = todo.pop() {
        // (Links could lead anywhere, and round in circles.)
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.is_dir() {
            let mut inside: Vec<_> = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect();
            inside.sort();
            todo.extend(inside.into_iter().rev());
        } else if m.is_file() {
            out.push(p);
        }
        if out.len() >= 20_000 {
            break;
        }
    }
    out
}

/// Puts one file in: its bytes, and a small picture.
fn bring(s: &Store, path: &std::path::Path) -> Result<Item, String> {
    let why = |e: std::io::Error| e.to_string();
    let id = new_id()?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut from = File::open(path).map_err(why)?;
    let meta = from.metadata().map_err(why)?;
    let changed = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(now(), |d| d.as_secs());
    let mut item = Item { id, name, size: meta.len(), added: now(), taken: changed, ..Item::default() };
    if item.kind() == Kind::Photo && meta.len() <= MOST {
        let mut data = Vec::with_capacity(meta.len() as usize);
        from.read_to_end(&mut data).map_err(why)?;
        put_bytes(s, &mut item, &data)?;
        return Ok(item);
    }
    item.size = s.write_from(&file(id), &mut from).map_err(why)?;
    if item.kind() == Kind::Video {
        picture(s, &mut item, images::film(path, THUMB));
    }
    Ok(item)
}

fn put_bytes(s: &Store, item: &mut Item, data: &[u8]) -> Result<(), String> {
    s.write(&file(item.id), data).map_err(|e| e.to_string())?;
    item.size = data.len() as u64;
    if item.kind() == Kind::Photo {
        item.taken = exif(data).0.unwrap_or(item.taken);
        picture(s, item, images::small(data, THUMB));
    }
    Ok(())
}

fn picture(s: &Store, item: &mut Item, got: Option<images::Small>) {
    if let Some(p) = got {
        (item.wide, item.high) = (p.wide, p.high);
        item.thumb = s.write(&thumb(item.id), &p.data).is_ok();
    }
}

/// Copies files in, and what's in folders.
pub fn add(b: &mut Browser, paths: Vec<PathBuf>) {
    let Some(store) = b.locker.store.clone().filter(|_| !paths.is_empty()) else { return };
    if is_busy(b) {
        return tell(b, News::Say("One moment: the last ones are still going in."));
    }
    // (It mustn't take in itself.)
    let own = b.paths.data.clone();
    b.stash.adding = Some((0, 0));
    tell(b, News::Shelf);
    std::thread::spawn(move || {
        let all: Vec<PathBuf> = all_files(paths).into_iter().filter(|p| !p.starts_with(&own)).collect();
        let (total, mut wrong, mut good) = (all.len(), Vec::new(), Vec::new());
        for (i, path) in all.into_iter().enumerate() {
            let got = bring(&store, &path);
            match &got {
                Ok(_) => good.push(path),
                Err(e) => wrong.push(format!("“{}”: {e}", path.file_name().unwrap_or_default().to_string_lossy())),
            }
            let store = store.clone();
            on_main(move || with(move |b| {
                // Locked, or decrypted, meanwhile: it isn't waited for.
                if b.locker.store.is_none() {
                    if let Ok(i) = got {
                        store.remove(&file(i.id));
                        store.remove(&thumb(i.id));
                    }
                    return;
                }
                if let Ok(mut item) = got {
                    item.name = b.stash.shelf.free_name(&item.name);
                    b.stash.shelf.items.push(item);
                }
                b.stash.adding = Some((i + 1, total));
                // (Not each of thousands.)
                if i % 25 == 24 { save(b) } else { tell(b, News::Shelf) }
            }));
        }
        on_main(move || with(move |b| {
            b.stash.adding = None;
            if b.locker.store.is_none() {
                return;
            }
            // (With those from before, if nothing was said about them yet.)
            for p in good {
                if !b.stash.originals.contains(&p) {
                    b.stash.originals.push(p);
                }
            }
            save(b);
            if let Some(w) = wrong.first() {
                let more = if wrong.len() > 1 { format!(", and {} more", wrong.len() - 1) } else { String::new() };
                tell(b, News::Say(&format!("Couldn’t add {w}{more}")));
            } else if total > 0 {
                tell(b, News::Added(total));
            }
        }));
    });
}

/// Puts in something that isn't a file yet, such as what came with a message.
pub fn add_bytes(b: &mut Browser, name: &str, data: Vec<u8>) {
    let mut item = Item { name: b.stash.shelf.free_name(name), added: now(), taken: now(), ..Item::default() };
    locker::work(b, move |s| {
        item.id = new_id()?;
        put_bytes(s, &mut item, &data)?;
        Ok::<_, String>(item)
    }, |b, got| match got {
        Ok(item) => {
            let said = format!("“{}” is in the Vault", item.name);
            b.stash.shelf.items.push(item);
            save(b);
            tell(b, News::Say(&said));
        }
        Err(e) => tell(b, News::Say(&format!("It couldn’t be put in the Vault: {e}"))),
    });
}

/// The files that were just copied in go to the trash where they came from.
pub fn trash_originals(b: &mut Browser) {
    let all = std::mem::take(&mut b.stash.originals);
    let failed = all.iter().filter(|p| !system::trash(p)).count();
    tell(b, News::Say(&if failed == 0 { "The originals are in the Trash. Empty it to be rid of them.".to_string() } else { format!("{failed} of the originals couldn’t be moved to the Trash") }));
}

pub fn star(b: &mut Browser, ids: &[u64], on: bool) {
    for id in ids {
        if let Some(i) = b.stash.shelf.get_mut(*id) {
            i.starred = on;
        }
    }
    save(b);
}

pub fn rename(b: &mut Browser, id: u64, name: &str) {
    let name = name.trim();
    if name.is_empty() || b.stash.shelf.get(id).is_none_or(|i| i.name == name) {
        return;
    }
    // (Its own old name isn't in the way.)
    let old = b.stash.shelf.get_mut(id).map(|i| std::mem::take(&mut i.name)).unwrap_or_default();
    let mut name = b.stash.shelf.free_name(name);
    // Without its ending it would be something else.
    if let Some((_, end)) = old.rsplit_once('.').filter(|_| !name.contains('.')) {
        name = format!("{name}.{end}");
    }
    if let Some(i) = b.stash.shelf.get_mut(id) {
        i.name = name;
    }
    save(b);
}

/// Deletes files, for good.
pub fn remove(b: &mut Browser, ids: &[u64]) {
    b.stash.shelf.items.retain(|i| !ids.contains(&i.id));
    save(b);
    let ids = ids.to_vec();
    locker::work(b, move |s| ids.iter().for_each(|id| {
        s.remove(&file(*id));
        s.remove(&thumb(*id));
    }), |_, _| {});
}

/// Copies files out, to Downloads.
pub fn take_out(b: &mut Browser, ids: &[u64]) {
    let dir = b.paths.downloads.clone();
    let all: Vec<(u64, String)> = ids.iter().filter_map(|id| Some((*id, b.stash.shelf.get(*id)?.name.clone()))).collect();
    locker::work(b, move |s| {
        let mut out = Vec::new();
        for (id, name) in all {
            let at = files::unique_path(&dir, &files::safe_name(&name));
            let done = s.open(&file(id)).and_then(|mut r| {
                let mut f = File::create(&at)?;
                r.copy(crypto::get().map_err(std::io::Error::other)?, &mut f)
            });
            if let Err(e) = done {
                let _ = std::fs::remove_file(&at);
                return Err(e.to_string());
            }
            out.push(at);
        }
        Ok(out)
    }, |b, done| {
        let said = match done {
            Ok(all) if all.len() == 1 => format!("“{}” is in Downloads", all[0].file_name().unwrap_or_default().to_string_lossy()),
            Ok(all) => format!("{} files are in Downloads", all.len()),
            Err(e) => format!("It couldn’t be saved: {e}"),
        };
        tell(b, News::Say(&said));
    });
}

pub fn thumb_of(s: &Store, id: u64) -> Option<Vec<u8>> {
    s.read(&thumb(id)).ok()
}

pub fn bytes_of(s: &Store, id: u64) -> Option<Vec<u8>> {
    s.read(&file(id)).ok()
}

/// A page that plays one thing, by itself if it `starts`: the file comes whole,
/// and stays in memory.
#[cfg(target_os = "linux")]
pub fn player(b: &Browser, id: u64, starts: bool) -> String {
    let Some(i) = b.stash.shelf.get(id) else { return String::new() };
    let what = if i.kind() == Kind::Audio { "audio" } else { "video" };
    format!(
        "<!doctype html><meta charset=utf-8><meta name=color-scheme content='light dark'><style>html,body{{height:100%;margin:0;background:transparent;overflow:hidden;font:14px system-ui;color:#8b8b90}}body{{display:flex;align-items:center;justify-content:center}}video{{width:100%;height:100%;object-fit:contain}}audio{{width:min(90%,520px)}}</style><p id=p></p><script>fetch('volant://vault/file/{id}').then(r=>r.arrayBuffer()).then(d=>{{const v=document.createElement('{what}');v.controls=true;v.autoplay={};v.src=URL.createObjectURL(new Blob([d],{{type:'{}'}}));v.onerror=()=>{{v.remove();p.textContent='This can’t be played here. Save a copy to play it in another app.'}};document.body.append(v)}}).catch(()=>{{p.textContent='This can’t be read.'}})</script>",
        starts,
        volant_core::shelf::kind(&i.name).1,
    )
}

/// Part of a file, and how long all of it is.
#[cfg(target_os = "macos")]
pub fn part_of(s: &Store, id: u64, from: u64, most: usize) -> Option<(Vec<u8>, u64)> {
    s.part(&file(id), from, most).ok()
}

/// What the Vault page says, in words.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    let (first, rest) = value.split_once('\t').unwrap_or((value, ""));
    let ids: Vec<u64> = first.split(',').filter_map(|i| i.parse().ok()).collect();
    match cmd {
        "vaultAdd" => system::choose_files(b, add),
        "vaultStar" => star(b, &ids, rest == "1"),
        "vaultRename" => {
            if let Some(id) = ids.first() {
                rename(b, *id, rest);
            }
        }
        "vaultRemove" => remove(b, &ids),
        "vaultOut" => take_out(b, &ids),
        "vaultTrash" => trash_originals(b),
        // They stay where they were.
        "vaultKeep" => {
            b.stash.originals.clear();
            tell(b, News::Shelf);
        }
        _ => {}
    }
}
