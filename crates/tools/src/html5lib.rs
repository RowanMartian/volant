//! `volant-tools html5lib <dir> [failures.txt] [filter] [--min N]`: runs the html5lib
//! tree-construction tests (the `.dat` files in a web-platform-tests checkout's
//! `html/syntax/parsing/resources`, or html5lib-tests' `tree-construction`)
//! against Canard's HTML parser, comparing its tree with each test's.
//! With `--min N` it fails when fewer than N tests pass (for CI).

use volant_core::html5::{self, Options, MATHML_NS, SVG_NS};

struct Case {
    data: String,
    fragment: Option<String>,
    scripting: bool,
    document: String,
}

/// The tests in one `.dat` file.
fn cases(text: &str) -> Vec<Case> {
    // A file may start with a `#description` of its first test.
    let text = match text.strip_prefix("#data\n") {
        Some(rest) => rest,
        None => text.split_once("\n#data\n").map_or("", |(_, rest)| rest),
    };
    let mut out = Vec::new();
    for chunk in text.split("\n#data\n") {
        let mut data = String::new();
        let mut fragment = None;
        let mut scripting = true;
        let mut document = String::new();
        let mut section = "data";
        for line in chunk.split_inclusive('\n') {
            let bare = line.trim_end_matches('\n');
            // The data ends at `#errors`; the document is last, and every
            // section between starts with a `#` line.
            let switch = match section {
                "data" => bare == "#errors",
                "document" => bare == "#description",
                _ => bare.starts_with('#'),
            };
            if switch {
                section = &bare[1..];
                match section {
                    "script-off" => scripting = false,
                    "script-on" => scripting = true,
                    _ => {}
                }
                continue;
            }
            match section {
                "data" => data.push_str(line),
                "document-fragment" => fragment = Some(bare.to_string()),
                "document" => document.push_str(line),
                _ => {}
            }
        }
        if data.ends_with('\n') {
            data.pop();
        }
        while document.ends_with("\n\n") {
            document.pop();
        }
        if !document.ends_with('\n') && !document.is_empty() {
            document.push('\n');
        }
        out.push(Case { data, fragment, scripting, document });
    }
    out
}

fn run_case(c: &Case) -> String {
    let opts = Options { scripting: c.scripting, keep_all: true };
    let dom = match &c.fragment {
        Some(f) => {
            let (ns, name) = match f.split_once(' ') {
                Some(("svg", n)) => (Some(SVG_NS), n),
                Some(("math", n)) => (Some(MATHML_NS), n),
                _ => (None, f.as_str()),
            };
            html5::parse_fragment(&c.data, name, ns, opts)
        }
        None => html5::parse(&c.data, opts),
    };
    html5::tree_dump(&dom)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let min: Option<usize> = args.iter().position(|a| a == "--min").and_then(|i| args.get(i + 1)?.parse().ok());
    let args: Vec<&String> = args.iter().enumerate().filter(|(i, a)| *a != "--min" && !(*i > 0 && args[i - 1] == "--min")).map(|(_, a)| a).collect();
    let dir = *args.first().ok_or("usage: html5lib <dir> [failures.txt] [filter] [--min N]")?;
    let report = args.get(1);
    let filter = args.get(2).map(|s| s.as_str()).unwrap_or("");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{dir}: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "dat") && p.to_string_lossy().contains(filter))
        .collect();
    files.sort();
    let (mut pass, mut total) = (0, 0);
    let mut failures = String::new();
    for path in files {
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let (mut p, mut t) = (0, 0);
        for (n, c) in cases(&text).iter().enumerate() {
            t += 1;
            let got = std::panic::catch_unwind(|| run_case(c)).unwrap_or_else(|_| "PANIC\n".into());
            if got == c.document {
                p += 1;
            } else {
                failures.push_str(&format!(
                    "=== {name} #{n}{}{}\n--- data\n{}\n--- want\n{}--- got\n{}\n",
                    c.fragment.as_ref().map(|f| format!(" (fragment {f})")).unwrap_or_default(),
                    if c.scripting { "" } else { " (script-off)" },
                    c.data,
                    c.document,
                    got
                ));
            }
        }
        println!("{p:4}/{t:<4} {name}");
        pass += p;
        total += t;
    }
    println!("{pass}/{total} pass ({:.1}%)", 100.0 * pass as f64 / total.max(1) as f64);
    if let Some(r) = report {
        std::fs::write(r, failures).map_err(|e| format!("{r}: {e}"))?;
    }
    match min {
        Some(m) if pass < m => Err(format!("{pass} html5lib tests pass, fewer than the {m} expected")),
        _ => Ok(()),
    }
}
