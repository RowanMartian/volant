//! test262, the ECMAScript conformance suite, on Volant's JavaScript engine.
//!
//! `test262 DIR OUT.tsv [--jobs N] [--only TEXT] [--baseline FILE [--write-baseline] [--tolerance N]]`
//! runs the tests of a checkout (`intl402` and `staging` apart) and writes one
//! `path PASS|FAIL|CRASH why` line each. Tests run in batches, each in a process of its
//! own (`test262-batch`), so one that crashes the engine is one line of the report.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use volant_js::Interp;

/// How many tests a process runs (what a script leaks, it leaks only this long).
const BATCH: usize = 200;
/// The longest a test may take in all: past it, its process ends (a built-in's
/// own loop can't be stopped, as a script's can).
const LIMIT: Duration = Duration::from_secs(6);

/// What a test says about itself, in its `/*--- … ---*/`.
#[derive(Default)]
struct Meta {
    flags: Vec<String>,
    includes: Vec<String>,
    /// The error it should end with, and whether that's a syntax error found before it runs.
    negative: Option<(String, bool)>,
}

fn meta(src: &str) -> Meta {
    let mut m = Meta::default();
    let Some(text) = src.split_once("/*---").and_then(|(_, r)| r.split_once("---*/")).map(|(t, _)| t) else { return m };
    let list = |v: &str| v.trim().trim_matches(['[', ']']).split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let mut key = "";
    for l in text.lines() {
        if let Some((k, v)) = l.split_once(':').filter(|_| !l.starts_with([' ', '\t', '-'])) {
            key = k.trim();
            match key {
                "flags" => m.flags = list(v),
                "includes" => m.includes = list(v),
                "negative" => m.negative = Some((String::new(), false)),
                _ => {}
            }
        } else if let Some(item) = l.trim().strip_prefix("- ") {
            match key {
                "flags" => m.flags.push(item.trim().into()),
                "includes" => m.includes.push(item.trim().into()),
                _ => {}
            }
        } else if let (Some(n), Some((k, v))) = (&mut m.negative, l.split_once(':')) {
            match (key, k.trim()) {
                ("negative", "type") => n.0 = v.trim().into(),
                ("negative", "phase") => n.1 = v.trim() != "runtime",
                _ => {}
            }
        }
    }
    m
}

/// Modules, from the test's folder.
struct Files;

impl volant_js::module::Loader for Files {
    fn resolve(&self, spec: &str, base: &str) -> String {
        let dir = Path::new(base).parent().unwrap_or(Path::new(""));
        dir.join(spec.trim_start_matches("./")).to_string_lossy().into_owned()
    }
    fn load(&self, url: &str) -> Result<String, String> {
        std::fs::read_to_string(url).map_err(|e| e.to_string())
    }
}

/// The host object tests may ask for (no other realms or agents).
const HOST: &str = "var print = function (s) { console.log(s) }; var $262 = { global: globalThis, gc: function () {}, evalScript: function (s) { return (0, eval)(s) }, agent: {} };\n";

/// Runs one test: None if it passed, else why not.
fn one(root: &Path, file: &str, harness: &mut HashMap<String, String>) -> Option<String> {
    let path = root.join("test").join(file);
    let src = match std::fs::read(&path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => return Some(e.to_string()),
    };
    let m = meta(&src);
    let has = |f: &str| m.flags.iter().any(|x| x == f);
    let mut part = |name: &str| harness.entry(name.to_string()).or_insert_with(|| std::fs::read_to_string(root.join("harness").join(name)).unwrap_or_default()).clone();
    let mut before = String::new();
    if !has("raw") {
        before.push_str(HOST);
        for n in ["assert.js", "sta.js"] {
            before.push_str(&part(n));
        }
        if has("async") {
            before.push_str(&part("doneprintHandle.js"));
        }
        for n in &m.includes {
            before.push_str(&part(n));
        }
    }
    let mut i = Interp::new();
    i.max_depth = 2000;
    i.loader = Some(std::rc::Rc::new(Files));
    i.time_limit = Some(Duration::from_secs(3));
    i.reset_steps(2_000_000_000);
    if let Err(e) = i.run(&before) {
        return Some(format!("harness: {e}"));
    }
    let r = if has("module") {
        i.run_module(&src, &path.to_string_lossy())
    } else if has("onlyStrict") {
        i.run(&format!("\"use strict\";\n{src}")).map(|_| ())
    } else {
        i.run(&src).map(|_| ())
    };
    i.run_jobs(f64::INFINITY, 100_000);
    let error = r.err().or_else(|| i.errors.first().cloned());
    match (&m.negative, error) {
        (Some((want, _)), Some(e)) if e.contains(want.as_str()) => None,
        (Some((want, _)), e) => Some(format!("should be {want}, was {}", e.unwrap_or("no error".into()))),
        (None, Some(e)) => Some(e),
        (None, None) if has("async") => {
            let done = i.output.iter().find(|l| l.contains("Test262:Async"));
            match done {
                Some(l) if l.contains("AsyncTestComplete") => None,
                Some(l) => Some(l.clone()),
                None => Some("never finished".into()),
            }
        }
        (None, None) => None,
    }
}

/// Runs the tests named on standard input, saying `path` before each and `= why` after.
pub fn batch(root: &str) {
    let root = root.to_string();
    let names: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).collect();
    let since = std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let watched = since.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(250));
        if watched.lock().is_ok_and(|t| t.elapsed() > LIMIT) {
            std::process::exit(3);
        }
    });
    let run = move || {
        let mut harness = HashMap::new();
        std::panic::set_hook(Box::new(|_| {}));
        for n in names {
            println!("{n}");
            if let Ok(mut t) = since.lock() {
                *t = std::time::Instant::now();
            }
            let _ = std::io::stdout().flush();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(Path::new(&root), &n, &mut harness))).unwrap_or(Some("panicked".into()));
            println!("= {}", r.map(|e| e.replace(['\n', '\t'], " ").chars().take(200).collect::<String>()).unwrap_or_default());
        }
        let _ = std::io::stdout().flush();
        std::process::exit(0);
    };
    let _ = std::thread::Builder::new().stack_size(512 << 20).spawn(run).map(|h| h.join());
}

fn find(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let mut names: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    names.sort();
    for p in names {
        if p.is_dir() {
            find(&p, base, out);
        } else if p.extension().is_some_and(|e| e == "js") && !p.to_string_lossy().contains("_FIXTURE") {
            out.push(p.strip_prefix(base).unwrap_or(&p).to_string_lossy().into_owned());
        }
    }
}

/// Runs a batch in a process of its own, again from after any test it dies on.
fn supervise(root: &str, mut names: Vec<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    while !names.is_empty() {
        let Ok(exe) = std::env::current_exe() else { return out };
        let Ok(mut c) = Command::new(exe).args(["test262-batch", root]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return out };
        if let Some(mut i) = c.stdin.take() {
            let _ = i.write_all((names.join("\n") + "\n").as_bytes());
        }
        let mut text = String::new();
        if let Some(mut o) = c.stdout.take() {
            let mut b = Vec::new();
            let _ = o.read_to_end(&mut b);
            text = String::from_utf8_lossy(&b).into_owned();
        }
        let _ = c.wait();
        let mut at = None;
        let mut done = 0;
        for l in text.lines() {
            match (l.strip_prefix("= "), at.take()) {
                (Some(why), Some(n)) => {
                    out.push((n, why.to_string()));
                    done += 1;
                }
                (None, _) if l == "=" => {}
                (None, _) => at = Some(l.to_string()),
                _ => {}
            }
        }
        if let Some(n) = at.or_else(|| (done == 0).then(|| names[0].clone())) {
            out.push((n, "\u{1}crashed or never ended".into()));
            done += 1;
        }
        names.drain(..done.min(names.len()));
    }
    out
}

/// The tests that don't pass, a line each, and one for a folder where none does.
fn failing(results: &BTreeMap<String, String>) -> String {
    let mut passing = std::collections::HashSet::new();
    for (n, _) in results.iter().filter(|(_, w)| w.is_empty()) {
        passing.extend(n.match_indices('/').map(|(k, _)| &n[..k + 1]));
    }
    let mut lines = Vec::new();
    for (n, _) in results.iter().filter(|(_, w)| !w.is_empty()) {
        let line = n.match_indices('/').map(|(k, _)| &n[..k + 1]).find(|d| !passing.contains(d)).unwrap_or(n);
        if lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines.join("\n") + "\n"
}

pub fn run(args: &[String]) -> Result<(), String> {
    let root = args.first().ok_or("test262 needs a checkout")?.clone();
    let out = args.get(1).ok_or("test262 needs an output file")?;
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let jobs: usize = flag("--jobs").and_then(|j| j.parse().ok()).unwrap_or(4);
    let only = flag("--only");
    let base = Path::new(&root).join("test");
    let mut names = Vec::new();
    for d in ["annexB", "built-ins", "language"] {
        find(&base.join(d), &base, &mut names);
    }
    names.retain(|n| only.as_ref().is_none_or(|o| n.contains(o.as_str())));
    let started = std::time::Instant::now();
    let queue = std::sync::Arc::new(std::sync::Mutex::new(names.chunks(BATCH).map(<[String]>::to_vec).collect::<Vec<_>>()));
    let (tx, rx) = std::sync::mpsc::channel();
    for _ in 0..jobs.max(1) {
        let (queue, tx, root) = (queue.clone(), tx.clone(), root.clone());
        std::thread::spawn(move || loop {
            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop();
            let Some(b) = next else { break };
            let _ = tx.send(supervise(&root, b));
        });
    }
    drop(tx);
    let results: BTreeMap<String, String> = rx.into_iter().flatten().collect();
    let pass = results.values().filter(|w| w.is_empty()).count();
    let text: String = results
        .iter()
        .map(|(n, w)| match w.strip_prefix('\u{1}') {
            Some(w) => format!("{n}\tCRASH\t{w}\n"),
            None if w.is_empty() => format!("{n}\tPASS\t\n"),
            None => format!("{n}\tFAIL\t{w}\n"),
        })
        .collect();
    std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
    println!("{pass} of {} test262 tests pass ({:.1}%), in {:.0} s.", results.len(), pass as f64 * 100.0 / results.len().max(1) as f64, started.elapsed().as_secs_f64());
    // The baseline lists the tests that don't pass, or a folder ("built-ins/Temporal/") when none in it does.
    if let Some(b) = flag("--baseline") {
        if args.iter().any(|a| a == "--write-baseline") {
            std::fs::write(&b, failing(&results)).map_err(|e| format!("{b}: {e}"))?;
            return Ok(());
        }
        let known = std::fs::read_to_string(&b).map_err(|e| format!("{b}: {e}"))?;
        let known: std::collections::HashSet<&str> = known.lines().collect();
        let listed = |n: &str| known.contains(n) || n.match_indices('/').any(|(k, _)| known.contains(&n[..k + 1]));
        let new: Vec<_> = results.iter().filter(|(n, w)| !w.is_empty() && !listed(n)).collect();
        println!("{} listed as failing pass now.", results.iter().filter(|(n, w)| w.is_empty() && listed(n)).count());
        for (n, w) in new.iter().take(80) {
            println!("lost: {n}: {w}");
        }
        let tolerance: usize = flag("--tolerance").and_then(|t| t.parse().ok()).unwrap_or(0);
        if new.len() > tolerance {
            return Err(format!("{} tests that passed don't any more", new.len()));
        }
    }
    Ok(())
}
