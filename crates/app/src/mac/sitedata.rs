//! What sites keep in Volant's own engine: `localStorage` and IndexedDB
//! (volant-core's `sitedata`), one file per site in `site-data/` in Volant's
//! data folder, and each tab's `sessionStorage`, kept in memory only.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use volant_core::sitedata::SiteData;
use volant_core::tabs::TabId;
use volant_engine::script::Site;

#[derive(Default)]
struct Kept {
    dir: PathBuf,
    sites: HashMap<String, Site>,
    /// By tab and site.
    sessions: HashMap<(TabId, String), Site>,
}

static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
/// One save at a time.
static SAVING: Mutex<()> = Mutex::new(());

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init(data: &std::path::Path) {
    kept().dir = data.join("site-data");
}

/// A site's file: named by a hash of its origin, which is also its first line.
fn file(dir: &std::path::Path, origin: &str) -> PathBuf {
    dir.join(volant_core::hash::hex(&volant_core::hash::sha256(origin.as_bytes())[..16]))
}

/// What the site at `origin` keeps, for good (read from disk the first time) or in this tab.
pub fn site(origin: &str, tab: TabId, session: bool) -> Site {
    let mut k = kept();
    if session {
        return k.sessions.entry((tab, origin.to_string())).or_default().clone();
    }
    if let Some(s) = k.sites.get(origin) {
        return s.clone();
    }
    let data = std::fs::read(file(&k.dir, origin)).ok().and_then(|b| {
        let nl = b.iter().position(|&c| c == b'\n')?;
        (&b[..nl] == origin.as_bytes()).then(|| SiteData::load(&b[nl + 1..])).flatten()
    });
    let s: Site = Arc::new(Mutex::new(data.unwrap_or_default()));
    k.sites.insert(origin.to_string(), s.clone());
    s
}

/// The tab closed: its `sessionStorage` goes.
pub fn forget_tab(tab: TabId) {
    kept().sessions.retain(|(t, _), _| *t != tab);
}

/// Writes out the sites that changed, on a thread of its own.
pub fn save_soon() {
    let changed = kept().sites.values().any(|s| s.try_lock().is_ok_and(|d| d.dirty));
    if changed {
        let _ = std::thread::Builder::new().name("volant-store".into()).spawn(save);
    }
}

/// Writes out the sites that changed (each atomically, readable only by the person).
pub fn save() {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let (dir, sites) = {
        let k = kept();
        (k.dir.clone(), k.sites.iter().map(|(o, s)| (o.clone(), s.clone())).collect::<Vec<_>>())
    };
    if dir.as_os_str().is_empty() {
        return;
    }
    for (origin, site) in sites {
        let bytes = {
            let mut d = site.lock().unwrap_or_else(|e| e.into_inner());
            if !std::mem::take(&mut d.dirty) {
                continue;
            }
            (!d.is_empty()).then(|| d.save())
        };
        let path = file(&dir, &origin);
        let Some(bytes) = bytes else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
        let tmp = path.with_extension("tmp");
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(origin.as_bytes()).and_then(|_| f.write_all(b"\n")).and_then(|_| f.write_all(&bytes)));
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        } else {
            // (A full disk: tried again next time.)
            site.lock().unwrap_or_else(|e| e.into_inner()).dirty = true;
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// Forgets everything every site keeps, in open pages too.
pub fn clear() {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = kept();
    for s in k.sites.values().chain(k.sessions.values()) {
        *s.lock().unwrap_or_else(|e| e.into_inner()) = SiteData::default();
    }
    k.sessions.clear();
    if let Ok(files) = std::fs::read_dir(&k.dir) {
        for f in files.flatten() {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
