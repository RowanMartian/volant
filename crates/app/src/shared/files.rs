//! Names for downloaded files, and files that are no longer wanted.

use std::path::{Path, PathBuf};

/// A name a site suggested, made safe to save as.
pub fn safe_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c == '/' || c == ':' || c.is_control() { '-' } else { c }).collect();
    let n = n.trim().trim_start_matches('.').to_string();
    if n.is_empty() {
        "download".into()
    } else {
        n
    }
}

/// `name.zip`, or `name 2.zip` if that's taken, like Safari.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..10_000).map(|i| dir.join(format!("{stem} {i}{ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

/// Until December 2026 Volant on the Mac had an engine of its own, which kept
/// cookies and sites' storage in files here. Nothing reads them now, nor would
/// Clear Data clear them, so old sign-ins don't get to stay on the disk.
#[cfg(any(target_os = "macos", test))]
pub fn forget_old_engine(data: &Path) {
    for file in ["cookies.txt", "sites.txt"] {
        let _ = std::fs::remove_file(data.join(file));
    }
    let _ = std::fs::remove_dir_all(data.join("site-data"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_old_engines_files_go() {
        let dir = std::env::temp_dir().join(format!("volant-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("site-data")).unwrap();
        std::fs::create_dir_all(dir.join("ublock")).unwrap();
        for f in ["cookies.txt", "sites.txt", "site-data/ab", "settings.txt", "history.log", "ublock/sites.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        forget_old_engine(&dir);
        forget_old_engine(&dir);
        let left = |f: &str| dir.join(f).exists();
        assert!(!left("cookies.txt") && !left("sites.txt") && !left("site-data"));
        assert!(left("settings.txt") && left("history.log") && left("ublock/sites.txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
