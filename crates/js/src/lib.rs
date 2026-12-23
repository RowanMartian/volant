//! volant-js: Volant's own JavaScript engine, written from scratch in Rust and
//! built up chunk by chunk, like its web engine.
//!
//! * [`parse`]: the lexer (with automatic semicolon insertion) and parser.
//! * [`compile`]: the compiler from syntax trees to bytecode, resolving every
//!   variable to a frame slot or a captured environment slot once.
//! * [`vm`]: the bytecode VM: frames without native recursion, inline caches
//!   for property lookups, exceptions, and generators and async functions
//!   that really suspend.
//! * [`interp`]: values, objects with prototypes, conversions, property
//!   access and calls, shared by the VM and the built-ins.
//! * [`builtins`]: Object, Function, Array, String, Number, Boolean, Math,
//!   JSON, the Error types, Map, Set, Date, console and timers.
//!
//! * [`regex`] and [`regexp`]: regular expressions and the methods using them.
//! * [`typed`]: ArrayBuffer, the typed arrays and DataView.
//! * [`promise`]: the event loop, Promises, async/await, timers, generators,
//!   iterators and Symbols.
//!
//! The DOM lives with the web engine (volant-engine's `script` module).

pub mod builtins;
pub mod collate;
pub mod compile;
pub mod env;
pub(crate) mod fuse;
mod quick;
mod json;
pub mod interp;
pub mod jsstr;
pub mod module;
pub mod bigint;
pub mod normalize;
pub mod props;
pub mod object;
pub mod parse;
pub mod promise;
pub mod proxy;
pub mod regex;
pub mod regexp;
pub mod serial;
pub mod table;
pub mod typed;
pub mod tz;
pub mod vm;

pub use interp::{Interp, Value};

/// Runs a script. Returns what it printed with console.log, and how it ended:
/// `Err` holds an uncaught exception or a syntax error.
///
/// It runs on its own thread with a large stack, so deep (but bounded) JS
/// recursion can't overflow the caller's stack.
pub fn run(src: &str) -> (Vec<String>, Result<(), String>) {
    let src = src.to_string();
    let spawned = std::thread::Builder::new().stack_size(256 << 20).spawn(move || {
        let mut i = Interp::new();
        i.max_depth = 4000;
        // A standalone script (a benchmark, a test) may run for a long time.
        i.reset_steps(2_000_000_000);
        let r = i.run(&src).map(|_| ());
        // Then the event loop: timers in order of their (virtual) due times.
        i.run_jobs(f64::INFINITY, 100_000);
        let r = r.and_then(|_| match i.errors.first() {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        });
        (std::mem::take(&mut i.output), r)
    });
    match spawned {
        Ok(h) => h.join().unwrap_or_else(|_| (Vec::new(), Err("the script crashed the interpreter".into()))),
        Err(e) => (Vec::new(), Err(e.to_string())),
    }
}

/// Parses and compiles a script without running it: (parse, compile) times in ms.
pub fn compile_only(src: &str) -> Result<(f64, f64), String> {
    let t = std::time::Instant::now();
    let prog = parse::parse(src).map_err(|e| format!("SyntaxError: {e}"))?;
    let p = t.elapsed().as_secs_f64() * 1000.0;
    let t = std::time::Instant::now();
    let code = compile::Compiler::script(&prog).map_err(|e| format!("SyntaxError: {e}"))?;
    drop((code, prog));
    Ok((p, t.elapsed().as_secs_f64() * 1000.0))
}

/// The bytecode a script compiles to, function by function (for profiling the VM).
pub fn disassemble(src: &str) -> Result<String, String> {
    fn dump(c: &compile::Code, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        out.push_str(&format!("{pad}== {} (locals {}, env {})\n", c.name.as_deref().unwrap_or("<script>"), c.nlocals, c.env_size));
        for (k, op) in c.ops.iter().enumerate() {
            out.push_str(&format!("{pad}{k:4} {op:?}\n"));
        }
        for f in &c.funcs {
            dump(f, depth + 1, out);
        }
    }
    let prog = parse::parse(src).map_err(|e| format!("SyntaxError: {e}"))?;
    let code = compile::Compiler::script(&prog).map_err(|e| format!("SyntaxError: {e}"))?;
    let mut out = String::new();
    dump(&code, 0, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests;
