//! The bytecode VM: runs what [`crate::compile`] makes.
//!
//! A run keeps one operand stack. A call from JavaScript to JavaScript pushes
//! a frame onto that run's frame list instead of recursing in Rust, so deep
//! recursion costs heap, not native stack. Each frame's arguments and locals
//! live in the stack (`[this f args… locals… operands…]`); variables that
//! closures capture live in heap environments ([`Env`]).
//!
//! Generators and async functions suspend for real: `yield` and `await` hand
//! the frame and its stack back to whoever resumes it (the generator's
//! `next()`, or the promise reaction that the awaited value settles).

use crate::compile::{Code, Op};
use crate::env::{Env, Stack};
use crate::jsstr::JsStr;
use crate::interp::{num_to_string, string_at, to_i32, Callable, Interp, Kind, Native, Obj, Object, Res, Slot, Value};
use crate::object::{GlobalIc, Ic, Wrote};
use crate::promise::{PState, SYM_ITERATOR};
use std::cell::RefCell;
use std::rc::Rc;

/// A function made from compiled code.
pub struct Closure {
    pub code: Rc<Code>,
    pub env: Option<Env>,
    /// The parent class, for `super` in methods and constructors.
    pub sup: Option<Box<Value>>,
}

struct Handler {
    pc: u32,
    /// How many values were on the stack.
    sp: u32,
    env: Option<Env>,
}

/// A running function. `this` and the function itself are on the stack just below its
/// arguments, at `bp - 2` and `bp - 1`.
pub struct Frame {
    code: Rc<Code>,
    env: Option<Env>,
    pc: u32,
    /// Where the arguments start in the stack.
    bp: u32,
    /// Where its variables start: the arguments it names, then its locals. (That's `bp`,
    /// unless it wants its arguments kept as they were passed.)
    lp: u32,
    argc: u32,
    /// Its `try` regions are the run's handlers from here on.
    handlers: u32,
    /// A `new` call: an object it returns replaces `this`.
    construct: bool,
    /// `new.target` when it isn't the function itself (`Reflect.construct`, `super()`).
    new_target: Option<Box<Value>>,
}

/// What a run of the VM works in.
pub(crate) struct Run {
    stack: Stack,
    frames: Vec<Frame>,
    handlers: Vec<Handler>,
}

impl Run {
    fn new(cap: usize) -> Run {
        Run { stack: Stack::new(cap), frames: Vec::new(), handlers: Vec::new() }
    }

    fn parts(self) -> (Stack, Vec<Frame>, Vec<Handler>) {
        let r = std::mem::ManuallyDrop::new(self);
        // SAFETY: moved out of something that won't be dropped.
        unsafe { (r.stack, std::ptr::read(&r.frames), std::ptr::read(&r.handlers)) }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stack.free();
    }
}

/// A frame that's waiting: a generator between `next()`s, an async function
/// at an `await`, a module linked but not yet run.
pub struct Suspended {
    frame: Frame,
    run: Run,
}

pub struct GenState {
    susp: Option<Suspended>,
    started: bool,
    /// Its body is on the call stack, or (async) at an `await`.
    running: bool,
    is_async: bool,
    /// An async generator's calls not answered yet: `next`, `throw` or `return` (0, 1, 2),
    /// what was sent and the promise to settle.
    queue: std::collections::VecDeque<(u8, Value, Value)>,
}

impl GenState {
    pub fn is_async(&self) -> bool {
        self.is_async
    }
}

/// The VM's own iterators over built-in collections.
pub enum IterState {
    /// An array, live (it sees items added while it runs).
    Array(Obj, usize, Part),
    /// A Map or Set, live, and how far it has got.
    Table(Obj, Rc<std::cell::Cell<usize>>, Part),
    /// A snapshot (string characters, `for in` keys).
    List(Vec<Value>, usize),
}

/// What an iterator gives of each entry.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Keys,
    Values,
    Entries,
}

/// An iterator over a Map or Set.
pub fn table_iter(o: &Obj, part: Part) -> Option<IterState> {
    match &mut o.borrow_mut().kind {
        Kind::Map(t) | Kind::Set(t) => Some(IterState::Table(o.clone(), t.cursor(), part)),
        _ => None,
    }
}

/// What a generator gave.
enum Step {
    Yield(Value),
    Result(Value),
    Done(Value),
}

pub(crate) enum Exit {
    Return(Value),
    Yield(Value, Suspended),
    /// `yield*`: an inner iterator's result, passed on as it is.
    YieldResult(Value, Suspended),
    Await(Value, Suspended),
    InitDone(Suspended),
}

pub(crate) enum Input {
    Start,
    Next(Value),
    Throw(Value),
    /// Resuming a generator at a `yield`: the sent value, and whether it is a `return()`.
    Resume(Value, bool),
}

/// The hidden property holding a class's instance-field initialiser.
const FIELDS: &str = "\0fields";

#[inline]
fn cstr(code: &Code, i: u32) -> &Rc<str> {
    &code.names[i as usize]
}

/// A property's value if it's there to be copied: data, or a [`plain_getter`]'s.
#[inline(always)]
fn ready(s: &Slot) -> Option<Value> {
    match s {
        Slot::Data(v) => Some(v.clone()),
        Slot::Accessor(a) => plain_getter(a.get.as_ref()?),
    }
}

/// The value of a getter that does nothing but return an outer variable
/// (`get x() { return y }`, `() => y`), without calling it. Bundlers write
/// every imported name as one, so these are read constantly.
#[inline]
pub(crate) fn plain_getter(g: &Obj) -> Option<Value> {
    let Ok(g) = g.try_borrow() else { return None };
    let Kind::Function(Callable::Closure(c)) = &g.kind else { return None };
    let [Op::GetEnv(d, i), Op::Return, ..] = c.code.ops[..] else { return None };
    if c.code.has_env || c.code.is_async || c.code.is_gen {
        return None;
    }
    Some(env_up(&c.env, d)?.get(i))
}

fn env_up(env: &Option<Env>, depth: u32) -> Option<&Env> {
    let mut e = env.as_ref()?;
    for _ in 0..depth {
        e = e.parent()?;
    }
    Some(e)
}

#[inline(always)]
fn env_at(env: &Option<Env>, depth: u32) -> &Env {
    env_up(env, depth).expect("a variable's environment")
}

/// The element `k` of an array, if it's there to be copied.
#[inline(always)]
fn element(o: &Value, k: &Value) -> Option<Value> {
    let (Value::Obj(o), Value::Num(n)) = (o, k) else { return None };
    let i = *n as usize;
    if i as f64 != *n {
        return None;
    }
    let b = o.try_borrow().ok()?;
    match &b.kind {
        Kind::Array(a) if !b.live => a.get(i).cloned(),
        _ => None,
    }
}

/// The `length` of a string or an array.
#[inline(always)]
fn length(v: &Value) -> Option<usize> {
    match v {
        Value::Str(s) => Some(s.utf16_len()),
        Value::Obj(o) => {
            let b = o.try_borrow().ok()?;
            match &b.kind {
                Kind::Array(a) if !b.live => Some(a.len()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The getter, if it's a compiled one, that a cache says a read of `v`'s property goes to.
#[inline(always)]
fn getter(v: &Value, ic: &Ic, epoch: u32) -> Option<(Value, Rc<Code>, Option<Env>)> {
    let Value::Obj(o) = v else { return None };
    let Some(Slot::Accessor(a)) = ic.read(o, epoch) else { return None };
    let g = Value::Obj(a.get.clone()?);
    let (code, env) = compiled(&g)?;
    Some((g, code, env))
}

fn native_of(v: &Value) -> Option<Native> {
    match v {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Function(Callable::Native(n, _)) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The code of a compiled function that runs as it's called (no generator or async function).
#[inline(always)]
pub(crate) fn compiled(v: &Value) -> Option<(Rc<Code>, Option<Env>)> {
    match v {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Function(Callable::Closure(c)) if c.code.direct => Some((c.code.clone(), c.env.clone())),
            _ => None,
        },
        _ => None,
    }
}

#[inline]
fn modulo(x: f64, y: f64) -> f64 {
    // Integers (the usual case) skip the floating-point remainder.
    if x.fract() == 0.0 && y.fract() == 0.0 && x.abs() < 9.0e15 && y.abs() < 9.0e15 && y != 0.0 {
        let r = (x as i64 % y as i64) as f64;
        if r == 0.0 && x < 0.0 {
            -0.0
        } else {
            r
        }
    } else {
        x % y
    }
}

/// Names a function that hasn't got a name.
fn name_function(f: &Value, name: impl FnOnce() -> Value) {
    if let Value::Obj(o) = f {
        let named = matches!(o.borrow().get_own("name"), Some(Slot::Data(Value::Str(s))) if !s.is_empty());
        if !named {
            o.borrow_mut().set_hidden("name", name());
        }
    }
}

/// `name`, `length` and `prototype` of a compiled function, made when first read.
pub(crate) fn lazy_function_prop(i: &Interp, o: &Obj, k: &str) -> Option<Value> {
    if !matches!(k, "prototype" | "name" | "length") {
        return None;
    }
    let mut gen = None;
    let (name, nparams, wants_proto) = match &o.borrow().kind {
        Kind::Function(Callable::Closure(c)) => {
            if c.code.is_gen {
                gen = Some(if c.code.is_async { &i.async_generator_proto } else { &i.generator_proto });
            }
            (c.code.name.clone(), c.code.nparams, c.code.is_gen || (!c.code.arrow && !c.code.method && !c.code.is_async))
        }
        // Built-in functions: a length (their arity isn't recorded) and an empty name if they have none.
        Kind::Function(Callable::Native(..)) if k != "prototype" => (Some("".into()), 0, false),
        _ => return None,
    };
    let v = match k {
        "name" => Value::Str((name.unwrap_or_else(|| "".into())).into()),
        "length" => Value::Num(nparams as f64),
        // What a generator function makes inherits from its prototype, which has no constructor.
        _ if gen.is_some() => Value::Obj(Rc::new(RefCell::new(Object::new(gen.cloned(), Kind::Plain)))),
        _ if wants_proto => {
            let proto = Rc::new(RefCell::new(Object::new(Some(i.object_proto.clone()), Kind::Plain)));
            proto.borrow_mut().set_hidden("constructor", Value::Obj(o.clone()));
            Value::Obj(proto)
        }
        _ => return None,
    };
    o.borrow_mut().set_hidden(k, v.clone());
    Some(v)
}

fn result_obj(i: &Interp, value: Value, done: bool) -> Value {
    let r = i.obj(Kind::Plain);
    if let Value::Obj(o) = &r {
        let mut b = o.borrow_mut();
        b.set_own("value", value);
        b.set_own("done", Value::Bool(done));
    }
    r
}

fn set_sup(f: &Value, sup: Option<Value>) {
    if let Value::Obj(o) = f {
        if let Kind::Function(Callable::Closure(c)) = &mut o.borrow_mut().kind {
            c.sup = sup.map(Box::new);
        }
    }
}

fn sup_of(f: &Value) -> Option<Value> {
    match f {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Function(Callable::Closure(c)) => c.sup.as_deref().cloned(),
            _ => None,
        },
        _ => None,
    }
}

impl Interp {
    /// `super[k]`: found from `base` up its prototypes, getters run on `this`.
    fn super_get(&mut self, base: &Value, k: &str, this: &Value) -> Res<Value> {
        let mut cur = match base {
            Value::Obj(o) => Some(o.clone()),
            Value::Undefined | Value::Null => return self.throw("TypeError", &format!("can't read super.{k}")),
            _ => return self.get(base, k),
        };
        while let Some(o) = cur {
            if matches!(o.borrow().kind, Kind::Proxy(..)) {
                return self.get(&Value::Obj(o), k);
            }
            let slot = o.borrow().get_own(k).cloned();
            match slot {
                Some(Slot::Data(v)) => return Ok(v),
                Some(Slot::Accessor(a)) => {
                    return match &a.get {
                        Some(g) => self.call(&Value::Obj(g.clone()), this.clone(), vec![]),
                        None => Ok(Value::Undefined),
                    }
                }
                None => {}
            }
            let next = o.borrow().proto().clone();
            cur = next;
        }
        Ok(Value::Undefined)
    }

    /// `super[k] = v`: a setter found from `base` runs on `this`; otherwise
    /// the property is made or changed on `this` itself.
    fn super_set(&mut self, base: &Value, k: &str, v: Value, this: &Value) -> Res<()> {
        let mut cur = match base {
            Value::Obj(o) => Some(o.clone()),
            _ => None,
        };
        while let Some(o) = cur {
            if matches!(o.borrow().kind, Kind::Proxy(..)) {
                break;
            }
            let slot = o.borrow().get_own(k).cloned();
            match slot {
                Some(Slot::Accessor(a)) => {
                    if let Some(s) = &a.set {
                        self.call(&Value::Obj(s.clone()), this.clone(), vec![v])?;
                    }
                    return Ok(());
                }
                Some(Slot::Data(_)) => break,
                None => {}
            }
            let next = o.borrow().proto().clone();
            cur = next;
        }
        match this {
            Value::Obj(t) => {
                let own_accessor = matches!(t.borrow().get_own(k), Some(Slot::Accessor(..)));
                if own_accessor {
                    self.set(this, k, v)
                } else {
                    t.borrow_mut().set_own(k, v);
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }

    fn take_run(&mut self) -> Run {
        self.runs.pop().unwrap_or_else(|| Run::new(256))
    }

    /// Gives back what a finished run worked in, for the next to use.
    fn give_run(&mut self, mut stack: Stack, mut frames: Vec<Frame>, mut handlers: Vec<Handler>) {
        stack.truncate(0);
        frames.clear();
        handlers.clear();
        let run = Run { stack, frames, handlers };
        if self.runs.len() < 16 && run.stack.capacity() <= 1 << 16 {
            self.runs.push(run);
        }
    }

    #[inline(always)]
    fn enter(&mut self, code: &Code) {
        self.call_stack.push(code);
        // A function runs with the globals of the realm it was made in.
        let r = code.realm.get();
        if r != self.realm {
            self.switch_realm(r);
        }
    }

    #[inline(always)]
    fn leave(&mut self) {
        self.call_stack.pop();
        let r = match self.call_stack.last() {
            // SAFETY: see `Interp::call_stack`.
            Some(&c) => unsafe { &*c }.realm.get(),
            None => self.base_realm,
        };
        if r != self.realm {
            self.switch_realm(r);
        }
    }

    /// For a call of Function.prototype.call or .apply (at `fpos`, its function
    /// as `this` below it) whose function is compiled and plain, or built in: rewrites the stack
    /// to a direct call of that function and gives the new argument count. None
    /// (the stack untouched) for anything else.
    fn unwrap_call_apply(&self, stack: &mut Stack, fpos: usize, argc: usize) -> Option<usize> {
        // SAFETY: values on the stack, looked at one at a time.
        let at = |s: &Stack, i: usize| unsafe { &mut *s.at(i) };
        let Value::Obj(callee) = &*at(stack, fpos) else { return None };
        let apply = if self.fn_call.as_ref().is_some_and(|c| Rc::ptr_eq(c, callee)) {
            false
        } else if self.fn_apply.as_ref().is_some_and(|c| Rc::ptr_eq(c, callee)) {
            true
        } else {
            return None;
        };
        let plain = match &*at(stack, fpos - 1) {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Function(Callable::Closure(c)) => c.code.direct && !c.code.class_ctor,
                Kind::Function(Callable::Native(..)) => true,
                _ => false,
            },
            _ => false,
        };
        if !plain {
            return None;
        }
        if apply {
            let items = match argc {
                0 | 1 => Vec::new(),
                _ => match &*at(stack, fpos + 2) {
                    Value::Undefined | Value::Null => Vec::new(),
                    Value::Obj(o) => match &o.borrow().kind {
                        Kind::Array(a) if !o.borrow().live => a.clone(),
                        _ => return None,
                    },
                    _ => return None,
                },
            };
            let this = if argc >= 1 { at(stack, fpos + 1).clone() } else { Value::Undefined };
            stack.truncate(fpos + 1);
            let f = std::mem::replace(at(stack, fpos - 1), this);
            *at(stack, fpos) = f;
            let n = items.len();
            stack.room(n);
            for v in items {
                stack.push(v);
            }
            return Some(n);
        }
        // [f call this args…] → [this f args…]
        let this = if argc >= 1 {
            let this = std::mem::replace(at(stack, fpos + 1), Value::Undefined);
            for i in fpos + 1..fpos + argc {
                *at(stack, i) = std::mem::replace(at(stack, i + 1), Value::Undefined);
            }
            stack.pop();
            this
        } else {
            Value::Undefined
        };
        let f = std::mem::replace(at(stack, fpos - 1), this);
        *at(stack, fpos) = f;
        Some(argc.saturating_sub(1))
    }

    /// Lays out the variables of a function whose `argc` arguments are the top of the stack,
    /// and makes sure of room for all it does; where its variables start.
    #[inline(always)]
    fn lay_out(mut stack: Stack, code: &Code, argc: usize) -> (Stack, usize) {
        let (nslots, nargs) = (code.nlocals as usize, code.nargs as usize);
        // (Two more than its own, for a getter's `this` and itself.)
        stack.room(nslots + code.max_stack as usize + 2);
        let mut have = argc;
        let mut lp = stack.len() - argc;
        if code.keeps_args {
            // The variables start as copies.
            let bp = lp;
            lp += argc;
            have = argc.min(nargs);
            for i in 0..have {
                // SAFETY: one of the arguments.
                stack.push(unsafe { (*stack.at(bp + i)).clone() });
            }
        } else if argc > nargs {
            stack.truncate(lp + nargs);
            have = nargs;
        }
        for _ in have..nslots {
            stack.push(Value::Undefined);
        }
        (stack, lp)
    }

    /// The frame of a function called from Rust, whose `this`, function and arguments are on the stack.
    fn first_frame(&self, run: &mut Run, code: Rc<Code>, env: Option<Env>, argc: usize, construct: bool) -> Frame {
        let bp = run.stack.len() - argc;
        if code.sloppy_this {
            // SAFETY: `this` is just below the function.
            let this = unsafe { &mut *run.stack.at(bp - 2) };
            if matches!(this, Value::Undefined | Value::Null) {
                *this = self.global_this(&code);
            }
        }
        let (stack, lp) = Self::lay_out(run.stack, &code, argc);
        run.stack = stack;
        let env = if code.has_env { Some(Env::new(code.env_size, env)) } else { env };
        Frame { code, env, pc: 0, bp: bp as u32, lp: lp as u32, argc: argc as u32, handlers: 0, construct, new_target: None }
    }

    /// `this` of a sloppy function called without one.
    fn global_this(&self, code: &Code) -> Value {
        let r = code.realm.get();
        Value::Obj(if r == self.realm { self.global_obj.clone() } else { self.realms[r as usize].0.clone() })
    }

    /// A base class's instance fields, set up on `this` before its constructor runs.
    fn run_fields(&mut self, ctor: &Value, this: &Value) -> Res<()> {
        let init = match ctor {
            Value::Obj(o) => match o.borrow().get_own(FIELDS) {
                Some(Slot::Data(f)) => f.clone(),
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        self.call(&init, this.clone(), vec![])?;
        Ok(())
    }

    /// Runs a compiled script with `this`; its completion value.
    pub(crate) fn run_code(&mut self, code: Rc<Code>, this: Value) -> Res<Value> {
        let mut run = self.take_run();
        run.stack.room(2);
        run.stack.push(this);
        run.stack.push(Value::Undefined);
        let frame = self.first_frame(&mut run, code, None, 0, false);
        match self.execute(run, frame, Input::Start)? {
            Exit::Return(v) => Ok(v),
            _ => Ok(Value::Undefined),
        }
    }

    /// Calls a compiled function (from Rust: a native, a timer, an event).
    pub(crate) fn call_closure(&mut self, f: &Value, this: Value, args: Vec<Value>, construct: bool) -> Res<Value> {
        self.call_closure_as(f, this, args, construct, Value::Undefined)
    }

    /// Calls a compiled function that runs as it's called and isn't a class.
    pub(crate) fn call_plain<const N: usize>(&mut self, f: &Value, code: Rc<Code>, env: Option<Env>, this: Value, args: [Value; N]) -> Res<Value> {
        let mut run = self.take_run();
        run.stack.room(2 + N);
        run.stack.push(this);
        run.stack.push(f.clone());
        for a in args {
            run.stack.push(a);
        }
        let frame = self.first_frame(&mut run, code, env, N, false);
        match self.execute(run, frame, Input::Start)? {
            Exit::Return(v) => Ok(v),
            _ => Ok(Value::Undefined),
        }
    }

    /// `call_closure` with an explicit `new.target`.
    pub(crate) fn call_closure_as(&mut self, f: &Value, this: Value, args: Vec<Value>, construct: bool, new_target: Value) -> Res<Value> {
        let (code, env, base_class) = match f {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Function(Callable::Closure(c)) => (c.code.clone(), c.env.clone(), c.code.class_ctor && c.sup.is_none()),
                _ => return self.throw("TypeError", "not a function"),
            },
            _ => return self.throw("TypeError", "not a function"),
        };
        if code.class_ctor && !construct {
            return self.throw("TypeError", &format!("class constructor {} can't be called without 'new'", code.name.as_deref().unwrap_or("")));
        }
        if base_class {
            self.run_fields(f, &this)?;
        }
        let argc = args.len();
        // (What waits keeps its run, so it gets one that's just big enough.)
        let waits = code.is_gen || code.is_async;
        let mut run = if waits { Run::new(2 + argc + (code.nlocals + code.max_stack) as usize) } else { self.take_run() };
        run.stack.room(2 + argc);
        run.stack.push(this);
        run.stack.push(f.clone());
        for a in args {
            run.stack.push(a);
        }
        let mut frame = self.first_frame(&mut run, code.clone(), env, argc, construct);
        if !matches!(new_target, Value::Undefined) {
            frame.new_target = Some(Box::new(new_target));
        }
        if code.is_gen {
            let mut susp = Suspended { frame, run };
            if code.ready {
                if let Exit::InitDone(s) = self.execute(susp.run, susp.frame, Input::Start)? {
                    susp = s;
                } else {
                    return self.throw("SyntaxError", "a generator without a body");
                }
            }
            let st = GenState { susp: Some(susp), started: false, running: false, is_async: code.is_async, queue: Default::default() };
            let proto = match self.get(f, "prototype")? {
                Value::Obj(p) => p,
                _ if code.is_async => self.async_generator_proto.clone(),
                _ => self.generator_proto.clone(),
            };
            let g = self.obj(Kind::Generator(Rc::new(RefCell::new(st))));
            if let Value::Obj(o) = &g {
                o.borrow_mut().set_proto(Some(proto));
            }
            return Ok(g);
        }
        if code.is_async {
            let (p, _) = self.new_promise();
            self.drive_async(Suspended { frame, run }, Input::Start, p.clone());
            return Ok(p);
        }
        match self.execute(run, frame, Input::Start)? {
            Exit::Return(v) => Ok(v),
            _ => Ok(Value::Undefined),
        }
    }

    /// Runs (or resumes) an async function's frame; settles `p` when it ends.
    pub(crate) fn drive_async(&mut self, s: Suspended, input: Input, p: Value) {
        match self.execute(s.run, s.frame, input) {
            Ok(Exit::Return(v)) => self.resolve_promise(&p, v),
            Err(e) => self.reject_promise(&p, e),
            Ok(Exit::Await(v, s)) => self.when_settled(v, move |i, input| i.drive_async(s, input, p)),
            Ok(Exit::InitDone(s)) => self.drive_async(s, Input::Start, p),
            Ok(Exit::Yield(..) | Exit::YieldResult(..)) => self.resolve_promise(&p, Value::Undefined),
        }
    }

    /// Goes on with `f` once `v` (or the promise it is) has settled.
    fn when_settled(&mut self, v: Value, f: impl FnOnce(&mut Interp, Input) + 'static) {
        let awaited = self.promise_resolve(v);
        let cell = Rc::new(std::cell::Cell::new(Some(f)));
        let other = cell.clone();
        let on_ok = self.native(move |i, _t, a| {
            if let Some(f) = cell.take() {
                f(i, Input::Next(a.into_iter().next().unwrap_or(Value::Undefined)));
            }
            Ok(Value::Undefined)
        });
        let on_err = self.native(move |i, _t, a| {
            if let Some(f) = other.take() {
                f(i, Input::Throw(a.into_iter().next().unwrap_or(Value::Undefined)));
            }
            Ok(Value::Undefined)
        });
        self.then_promise(&awaited, on_ok, on_err);
    }

    /// Asks an async generator for its next step: the promise of its result. It takes
    /// one request at a time, in the order they were made.
    pub(crate) fn async_gen_call(&mut self, g: &Value, kind: u8, v: Value) -> Value {
        let (p, _) = self.new_promise();
        let st = match g {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Generator(st) if st.borrow().is_async => Some(st.clone()),
                _ => None,
            },
            _ => None,
        };
        match st {
            Some(st) => {
                st.borrow_mut().queue.push_back((kind, v, p.clone()));
                self.async_gen_go(st);
            }
            None => {
                let e = self.error("TypeError", "not an async generator");
                self.reject_promise(&p, e);
            }
        }
        p
    }

    /// Takes up its requests until it waits for something or has none left.
    fn async_gen_go(&mut self, st: Rc<RefCell<GenState>>) {
        loop {
            let (kind, v, susp) = {
                let mut b = st.borrow_mut();
                if b.running {
                    return;
                }
                let Some((kind, v, _)) = b.queue.front().cloned() else { return };
                if !b.started && kind != 0 {
                    // Finished before it began.
                    b.susp = None;
                }
                (kind, v, b.susp.take())
            };
            let started = std::mem::replace(&mut st.borrow_mut().started, true);
            let Some(s) = susp else {
                match kind {
                    0 => self.async_gen_answer(&st, Ok(Value::Undefined), true),
                    1 => self.async_gen_answer(&st, Err(v), true),
                    _ => {
                        st.borrow_mut().running = true;
                        self.when_settled(v, move |i, r| {
                            st.borrow_mut().running = false;
                            let r = match r {
                                Input::Throw(e) => Err(e),
                                Input::Next(v) => Ok(v),
                                _ => Ok(Value::Undefined),
                            };
                            i.async_gen_answer(&st, r, true);
                            i.async_gen_go(st);
                        });
                        return;
                    }
                }
                continue;
            };
            let input = match kind {
                1 => Input::Throw(v),
                2 => Input::Resume(v, true),
                _ if started => Input::Resume(v, false),
                _ => Input::Start,
            };
            st.borrow_mut().running = true;
            self.async_gen_run(&st, s, input);
        }
    }

    /// Runs its body to the next `yield`, `await` or its end.
    fn async_gen_run(&mut self, st: &Rc<RefCell<GenState>>, s: Suspended, input: Input) {
        let r = self.execute(s.run, s.frame, input);
        if let Ok(Exit::Await(v, s)) = r {
            let st = st.clone();
            return self.when_settled(v, move |i, input| {
                i.async_gen_run(&st, s, input);
                i.async_gen_go(st);
            });
        }
        st.borrow_mut().running = false;
        let (r, done) = match r {
            Ok(Exit::Yield(v, s) | Exit::YieldResult(v, s)) => {
                st.borrow_mut().susp = Some(s);
                (Ok(v), false)
            }
            Ok(Exit::Return(v)) => (Ok(v), true),
            Ok(_) => (Ok(Value::Undefined), true),
            Err(e) => (Err(e), true),
        };
        self.async_gen_answer(st, r, done);
    }

    /// Settles its oldest request's promise.
    fn async_gen_answer(&mut self, st: &Rc<RefCell<GenState>>, r: Res<Value>, done: bool) {
        let Some((_, _, p)) = st.borrow_mut().queue.pop_front() else { return };
        match r {
            Ok(v) => {
                let r = result_obj(self, v, done);
                self.resolve_promise(&p, r);
            }
            Err(e) => self.reject_promise(&p, e),
        }
    }

    /// `gen.next(v)` / `gen.throw(e)` / `gen.return(v)` (`kind` 0, 1, 2).
    pub(crate) fn gen_resume(&mut self, g: &Value, kind: u8, v: Value) -> Res<Value> {
        Ok(match self.gen_step(g, kind, v)? {
            Step::Yield(v) => result_obj(self, v, false),
            Step::Result(r) => r,
            Step::Done(v) => result_obj(self, v, true),
        })
    }

    /// The same, without an object around the value.
    fn gen_step(&mut self, g: &Value, kind: u8, v: Value) -> Res<Step> {
        let st = match g {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Generator(st) if !st.borrow().is_async => Some(st.clone()),
                _ => None,
            },
            _ => None,
        };
        let Some(st) = st else {
            return self.throw("TypeError", "not a generator");
        };
        if st.borrow().running {
            return self.throw("TypeError", "the generator is already running");
        }
        let susp = st.borrow_mut().susp.take();
        let Some(susp) = susp else {
            return match kind {
                1 => Err(v),
                2 => Ok(Step::Done(v)),
                _ => Ok(Step::Done(Value::Undefined)),
            };
        };
        let started = std::mem::replace(&mut st.borrow_mut().started, true);
        let input = match kind {
            // return() before the first next() finishes without running the body.
            2 if !started => return Ok(Step::Done(v)),
            2 => Input::Resume(v, true),
            1 => Input::Throw(v),
            _ if started => Input::Resume(v, false),
            _ => Input::Start,
        };
        st.borrow_mut().running = true;
        // The generator's frame runs on its own stack; it comes back on `yield`.
        let r = self.execute(susp.run, susp.frame, input);
        let mut b = st.borrow_mut();
        b.running = false;
        match r? {
            Exit::Yield(y, s) => {
                b.susp = Some(s);
                Ok(Step::Yield(y))
            }
            Exit::YieldResult(r, s) => {
                b.susp = Some(s);
                Ok(Step::Result(r))
            }
            Exit::Return(r) => Ok(Step::Done(r)),
            _ => Ok(Step::Done(Value::Undefined)),
        }
    }

    // ------------------------------------------------------------ modules

    /// A module's top-level frame, run up to its `InitDone` (functions hoisted).
    pub(crate) fn module_frame(&mut self, code: Rc<Code>) -> Res<(Suspended, Env)> {
        let mut run = Run::new(32);
        run.stack.push(Value::Undefined);
        run.stack.push(Value::Undefined);
        let frame = self.first_frame(&mut run, code, None, 0, false);
        let env = frame.env.clone().expect("a module environment");
        match self.execute(run, frame, Input::Start)? {
            Exit::InitDone(s) => Ok((s, env)),
            _ => self.throw("SyntaxError", "module without a body"),
        }
    }

    /// Runs a linked module's body; an error it throws before its first `await`.
    pub(crate) fn module_run(&mut self, s: Suspended) -> Res<()> {
        let (p, st) = self.new_promise();
        self.drive_async(s, Input::Start, p);
        let r = match &*st.borrow() {
            PState::Rejected(e) => Err(e.clone()),
            _ => Ok(()),
        };
        r
    }

    /// Every so often while a script runs: has it run too long? (And, when
    /// profiling, which function is running.)
    #[cold]
    #[inline(never)]
    fn look_up(&mut self) -> bool {
        if self.out_of_time() {
            return true;
        }
        if self.profile.is_some() {
            let who = self.callers().next().map_or((None, 0, None), |c| (c.name.clone(), c.line, c.url.clone()));
            let now = std::time::Instant::now();
            // Gaps longer than a second are time outside scripts (network, layout).
            let ns = self.profile_at.map(|t| now.duration_since(t).as_nanos() as u64).filter(|&ns| ns < 1_000_000_000).unwrap_or(0);
            self.profile_at = Some(now);
            if let Some(p) = &mut self.profile {
                *p.entry(who).or_insert(0) += ns;
            }
        }
        false
    }

    // ------------------------------------------------------------ the loop

    pub(crate) fn execute(&mut self, run: Run, mut f: Frame, input: Input) -> Res<Exit> {
        let (mut stack, mut frames, mut handlers) = run.parts();
        self.enter(&f.code);
        // A call from native code (a callback, a getter) counts against the budget too.
        // (Time is looked at here as well: a built-in may be what's looping.)
        self.steps += 1;
        if self.steps > self.max_steps || (self.steps & 1023 == 0 && self.out_of_time()) {
            self.leave();
            self.give_run(stack, frames, handlers);
            return Err(self.error("RangeError", "the script ran too long and was stopped"));
        }
        // SAFETY: this thread's, which outlives the call.
        let epoch = unsafe { &*crate::object::epoch_cell() };
        // SAFETY: `f` (or the frame it's in) holds the code for as long as it runs here;
        // `code` and what's in it change whenever `f` does.
        let mut code: &Code = unsafe { &*Rc::as_ptr(&f.code) };
        // The running function's instructions and caches, read without a bounds check: every
        // function ends in a Return, every jump lands inside it and every cache was counted.
        let mut ops: *const Op = code.ops.as_ptr();
        let mut ics: *const Ic = code.ics().as_ptr();
        let mut ip = unsafe { ops.add(f.pc as usize) };
        // Its variables. (Stale once the stack grows: only a call can make it.)
        let mut lp: *mut Value = stack.at(f.lp as usize);
        let mut pending = None;
        match input {
            Input::Start => {}
            Input::Next(v) => stack.push(v),
            // (A `yield*` passes it on to the iterator it's going through.)
            Input::Throw(e) if f.pc > 0 && matches!(code.ops[f.pc as usize - 1], Op::YieldFrom(_)) => {
                stack.push(e);
                stack.push(Value::Null);
            }
            Input::Throw(e) => pending = Some(e),
            Input::Resume(v, ret) => {
                stack.push(v);
                stack.push(Value::Bool(ret));
            }
        }
        let frame_limit = self.max_depth.saturating_mul(16).max(1000) as usize;
        // Takes up `f`, the frame now running, at its `pc`.
        macro_rules! resume {
            () => {
                // SAFETY: as above.
                unsafe {
                    code = &*Rc::as_ptr(&f.code);
                    ops = code.ops.as_ptr();
                    ics = code.ics().as_ptr();
                    ip = ops.add(f.pc as usize);
                    lp = stack.at(f.lp as usize);
                }
            };
        }
        'outer: loop {
            let err: Value = match pending.take() {
                Some(e) => e,
                None => 'inner: loop {
                    macro_rules! tri {
                        ($e:expr) => {
                            match $e {
                                Ok(v) => v,
                                Err(e) => break 'inner e,
                            }
                        };
                    }
                    // The i'th variable.
                    macro_rules! local {
                        ($i:expr) => {{
                            debug_assert!(($i as u32) < code.nlocals);
                            // SAFETY: one of the frame's variables, which are all set.
                            unsafe { &mut *lp.add($i as usize) }
                        }};
                    }
                    macro_rules! this {
                        () => {
                            // SAFETY: there for as long as the frame is.
                            unsafe { &mut *stack.at(f.bp as usize - 2) }
                        };
                    }
                    macro_rules! callee {
                        () => {
                            // SAFETY: there for as long as the frame is.
                            unsafe { &*stack.at(f.bp as usize - 1) }
                        };
                    }
                    macro_rules! cell {
                        ($ic:expr) => {{
                            debug_assert!($ic < code.nics);
                            // SAFETY: see `ics` above.
                            unsafe { &*ics.add($ic as usize) }
                        }};
                    }
                    // The two numbers on top of the stack, if they are numbers.
                    macro_rules! nums2 {
                        () => {
                            match (&*stack.top(1), &*stack.top(0)) {
                                (Value::Num(x), Value::Num(y)) => Some((*x, *y)),
                                _ => None,
                            }
                        };
                    }
                    // Replaces the two numbers on top (just checked by nums2!) with one value.
                    macro_rules! put2 {
                        ($v:expr) => {{
                            let v: Value = $v;
                            // SAFETY: both slots hold numbers, which need no drop.
                            unsafe {
                                stack.sp = stack.sp.sub(1);
                                stack.sp.sub(1).write(v);
                            }
                        }};
                    }
                    // Numbers take the fast path; anything else becomes a Number or a
                    // BigInt first (two BigInts use BigInt arithmetic).
                    macro_rules! num2 {
                        ($op:expr, $a:ident, $b:ident, $body:expr) => {{
                            if let Some(($a, $b)) = nums2!() {
                                put2!(Value::Num($body));
                                continue;
                            }
                            let rb = stack.pop();
                            let ra = stack.pop();
                            stack.push(match (tri!(self.to_numeric(&ra)), tri!(self.to_numeric(&rb))) {
                                (Value::Num($a), Value::Num($b)) => Value::Num($body),
                                (x, y) => tri!(self.big_op($op, &x, &y)),
                            });
                        }};
                    }
                    macro_rules! int2 {
                        ($op:expr, $a:ident, $b:ident, $body:expr) => {{
                            if let Some((x, y)) = nums2!() {
                                let ($a, $b) = (to_i32(x), to_i32(y));
                                put2!(Value::Num($body));
                                continue;
                            }
                            let rb = stack.pop();
                            let ra = stack.pop();
                            stack.push(match (tri!(self.to_numeric(&ra)), tri!(self.to_numeric(&rb))) {
                                (Value::Num(x), Value::Num(y)) => {
                                    let ($a, $b) = (to_i32(x), to_i32(y));
                                    Value::Num($body)
                                }
                                (x, y) => tri!(self.big_op($op, &x, &y)),
                            });
                        }};
                    }
                    // The budget is counted at each loop's backward jump and each call
                    // (not at every instruction), so straight-line code pays nothing.
                    macro_rules! tick {
                        () => {
                            self.steps += 1;
                            if self.steps & 127 == 0 && self.look_up() {
                                break 'inner self.error("RangeError", "the script ran too long and was stopped");
                            }
                        };
                    }
                    macro_rules! jump {
                        ($to:expr) => {{
                            debug_assert!(($to as usize) < code.ops.len());
                            // SAFETY: jumps land inside the function.
                            let to = unsafe { ops.add($to as usize) };
                            if to < ip {
                                tick!();
                            }
                            ip = to
                        }};
                    }
                    // A comparison and the conditional jump after it, taken together:
                    // the boolean never goes onto the stack.
                    macro_rules! branch {
                        ($b:expr) => {{
                            let b: bool = $b;
                            // SAFETY: a comparison is never a function's last instruction.
                            match unsafe { &*ip } {
                                Op::JumpIfFalse(to) => {
                                    if b {
                                        ip = unsafe { ip.add(1) };
                                    } else {
                                        jump!(*to)
                                    }
                                }
                                Op::JumpIfTrue(to) => {
                                    if b {
                                        jump!(*to)
                                    } else {
                                        ip = unsafe { ip.add(1) };
                                    }
                                }
                                _ => stack.push(Value::Bool(b)),
                            }
                        }};
                    }
                    macro_rules! cmp {
                        ($a:ident, $b:ident, $fast:expr, $test:expr) => {{
                            if let Some(($a, $b)) = nums2!() {
                                // SAFETY: both slots hold numbers, which need no drop.
                                unsafe { stack.sp = stack.sp.sub(2) };
                                branch!($fast);
                                continue;
                            }
                            let rb = stack.pop();
                            let ra = stack.pop();
                            let t: fn(std::cmp::Ordering) -> bool = $test;
                            let r = match (&ra, &rb) {
                                (Value::Str(x), Value::Str(y)) => Some(str_cmp(x, y)),
                                _ => tri!(self.compare(&ra, &rb)),
                            };
                            branch!(r.is_some_and(t));
                        }};
                    }
                    // Two variables compared, without going through the stack.
                    macro_rules! cmp_locals {
                        ($a:expr, $b:expr, $x:ident, $y:ident, $fast:expr, $test:expr) => {{
                            let (a, b) = (local!($a), local!($b));
                            if let (Value::Num($x), Value::Num($y)) = (&*a, &*b) {
                                branch!($fast);
                                continue;
                            }
                            let (a, b) = (a.clone(), b.clone());
                            let t: fn(std::cmp::Ordering) -> bool = $test;
                            branch!(tri!(self.compare(&a, &b)).is_some_and(t));
                        }};
                    }
                    // A property read: of a value that stays where it is.
                    macro_rules! prop {
                        ($v:expr, $k:expr, $ic:expr) => {{
                            let v: &Value = $v;
                            let cell = cell!($ic);
                            let fast = match v {
                                Value::Obj(o) => cell.read(o, epoch.get()).and_then(ready),
                                _ => None,
                            };
                            match fast {
                                Some(v) => v,
                                None => {
                                    let v = v.clone();
                                    tri!(self.get_missed(&v, cstr(code, $k), cell))
                                }
                            }
                        }};
                    }
                    macro_rules! length {
                        ($v:expr, $ic:expr) => {{
                            let v: &Value = $v;
                            match length(v) {
                                Some(n) => Value::Num(n as f64),
                                None => {
                                    let v = v.clone();
                                    let cell = cell!($ic);
                                    match &v {
                                        Value::Obj(o) => match cell.read(o, epoch.get()).and_then(ready) {
                                            Some(v) => v,
                                            None => tri!(self.get_hint(&v, "length", Some(cell))),
                                        },
                                        _ => tri!(self.get_hint(&v, "length", None)),
                                    }
                                }
                            }
                        }};
                    }
                    // Starts a compiled function, whose `this`, itself and `argc` arguments are
                    // the top of the stack: its frame is next to run.
                    macro_rules! begin {
                        ($code:expr, $env:expr, $argc:expr, $construct:expr) => {{
                            let (c2, env2, argc): (Rc<Code>, Option<Env>, usize) = ($code, $env, $argc);
                            tick!();
                            if self.call_stack.len() >= frame_limit {
                                break 'inner self.recursion_error();
                            }
                            let bp = stack.len() - argc;
                            if c2.sloppy_this {
                                // SAFETY: `this` is just below the function.
                                let this = unsafe { &mut *stack.at(bp - 2) };
                                if matches!(this, Value::Undefined | Value::Null) {
                                    *this = self.global_this(&c2);
                                }
                            }
                            let (s, at) = Self::lay_out(stack, &c2, argc);
                            stack = s;
                            // SAFETY: into the same function.
                            f.pc = unsafe { ip.offset_from(ops) } as u32;
                            let env = if c2.has_env { Some(Env::new(c2.env_size, env2)) } else { env2 };
                            let new = Frame { code: c2, env, pc: 0, bp: bp as u32, lp: at as u32, argc: argc as u32, handlers: handlers.len() as u32, construct: $construct, new_target: None };
                            frames.push(std::mem::replace(&mut f, new));
                            resume!();
                            self.enter(code);
                        }};
                    }
                    // Ends the running function with a value.
                    macro_rules! finish {
                        ($v:expr) => {{
                            let mut v: Value = $v;
                            if f.construct && !matches!(v, Value::Obj(_)) {
                                v = this!().clone();
                            }
                            if handlers.len() > f.handlers as usize {
                                handlers.truncate(f.handlers as usize);
                            }
                            self.leave();
                            match frames.pop() {
                                Some(prev) => {
                                    stack.truncate(f.bp as usize - 2);
                                    stack.push(v);
                                    f = prev;
                                    resume!();
                                }
                                None => {
                                    self.give_run(stack, frames, handlers);
                                    return Ok(Exit::Return(v));
                                }
                            }
                        }};
                    }
                    debug_assert!(ip < unsafe { ops.add(code.ops.len()) });
                    // SAFETY: see `ops` above.
                    let op = unsafe { &*ip };
                    ip = unsafe { ip.add(1) };
                    match *op {
                        Op::Nop | Op::ArgLocal(..) | Op::Arg(_) => {}
                        Op::Undef => stack.push(Value::Undefined),
                        Op::Null => stack.push(Value::Null),
                        Op::True => stack.push(Value::Bool(true)),
                        Op::False => stack.push(Value::Bool(false)),
                        Op::Int(n) => stack.push(Value::Num(n as f64)),
                        Op::Const(c) => stack.push(code.consts[c as usize].clone()),
                        Op::Pop => drop(stack.pop()),
                        Op::Dup => {
                            let v = stack.top(0).clone();
                            stack.push(v);
                        }
                        Op::Dup2 => {
                            let (a, b) = (stack.top(1).clone(), stack.top(0).clone());
                            stack.push(a);
                            stack.push(b);
                        }
                        Op::Swap => std::mem::swap(stack.top(0), stack.top(1)),
                        Op::Over => {
                            let v = stack.top(1).clone();
                            stack.push(v);
                        }
                        Op::Rot3 => {
                            // [a b c] → [b c a]
                            std::mem::swap(stack.top(2), stack.top(1));
                            std::mem::swap(stack.top(1), stack.top(0));
                        }
                        Op::Nip => {
                            let v = stack.pop();
                            *stack.top(0) = v;
                        }
                        Op::GetLocal(i) => {
                            let v = local!(i).clone();
                            stack.push(v);
                        }
                        Op::GetLocal2(a, b) => {
                            let v = local!(a).clone();
                            stack.push(v);
                            let v = local!(b).clone();
                            stack.push(v);
                        }
                        Op::UndefLocal(i) => {
                            stack.push(Value::Undefined);
                            let v = local!(i).clone();
                            stack.push(v);
                        }
                        Op::SetLocal(i) => *local!(i) = stack.top(0).clone(),
                        Op::PutLocal(i) => *local!(i) = stack.pop(),
                        Op::IncLocal(i, d) => match local!(i) {
                            Value::Num(n) => *n += d as f64,
                            v => {
                                let v = v.clone();
                                *local!(i) = tri!(self.step(&v, d));
                            }
                        },
                        Op::IncLocalJump(i, d, to) => {
                            match local!(i) {
                                Value::Num(n) => *n += d as f64,
                                v => {
                                    let v = v.clone();
                                    *local!(i) = tri!(self.step(&v, d as i32));
                                }
                            }
                            jump!(to);
                        }
                        Op::GetEnv(d, i) => {
                            let v = env_at(&f.env, d).get(i);
                            stack.push(v);
                        }
                        Op::UndefEnv(d, i) => {
                            stack.push(Value::Undefined);
                            let v = env_at(&f.env, d).get(i);
                            stack.push(v);
                        }
                        Op::SetEnv(d, i) => env_at(&f.env, d).set(i, stack.top(0).clone()),
                        Op::PutEnv(d, i) => env_at(&f.env, d).set(i, stack.pop()),
                        Op::GetGlobal(k, ic) => {
                            let ic = &code.global_ics()[ic as usize];
                            let v = match ic.read(&self.global_lex, &self.global_obj) {
                                Some(v) => v,
                                None => tri!(self.get_global(cstr(code, k), Some(ic))),
                            };
                            stack.push(v);
                        }
                        Op::SetGlobal(k, _) => {
                            let v = stack.top(0).clone();
                            tri!(self.set_global(cstr(code, k), v));
                        }
                        Op::PutGlobal(k, _) => {
                            let v = stack.pop();
                            tri!(self.set_global(cstr(code, k), v));
                        }
                        Op::TypeofGlobal(k) => {
                            let k = cstr(code, k);
                            let v = if self.global_lex.borrow().get_own(k).is_some() || self.has_property(&self.global_obj.clone(), k) { tri!(self.get_global(k, None)) } else { Value::Undefined };
                            stack.push(self.typeof_value(&v));
                        }
                        Op::DeclareLex(k, constant) => {
                            let v = stack.pop();
                            let k = cstr(code, k);
                            let mut lex = self.global_lex.borrow_mut();
                            lex.set_own_rc(k, v);
                            lex.set_readonly(k, constant);
                        }
                        Op::DeclareVar(k) => {
                            let k = cstr(code, k);
                            if self.global_lex.borrow().get_own(k).is_none() && self.global_obj.borrow().get_own(k).is_none() {
                                self.global_obj.borrow_mut().set_own_rc(k, Value::Undefined);
                            }
                        }
                        Op::ConstAssign(k) => break 'inner self.error("TypeError", &format!("assignment to constant '{}'", cstr(code, k))),
                        Op::PushEnv(n) => f.env = Some(Env::new(n, f.env.take())),
                        Op::PopEnv => f.env = f.env.take().and_then(|e| e.parent().cloned()),
                        Op::CloneEnv => f.env = f.env.as_ref().map(Env::copy),
                        Op::WithGet(k, to) => {
                            let w = stack.pop();
                            let k = cstr(code, k);
                            if tri!(self.has(&w, k)) {
                                let v = tri!(self.get(&w, k));
                                stack.push(v);
                                jump!(to);
                            }
                        }
                        Op::WithSet(k, flags) => {
                            let w = stack.pop();
                            let k = cstr(code, k);
                            if tri!(self.has(&w, k)) {
                                let v = stack.top(0).clone();
                                tri!(self.set(&w, k, v));
                                if flags & 0x8000_0000 != 0 {
                                    drop(stack.pop());
                                }
                                jump!(flags & 0x7fff_ffff);
                            }
                        }
                        Op::GetProp(k, ic) => {
                            if let Some((g, c2, env2)) = getter(stack.top(0), cell!(ic), epoch.get()) {
                                stack.push(g);
                                begin!(c2, env2, 0, false);
                                continue;
                            }
                            let v = prop!(stack.top(0), k, ic);
                            *stack.top(0) = v;
                        }
                        Op::GetMethod(k, ic) => {
                            if let Some((g, c2, env2)) = getter(stack.top(0), cell!(ic), epoch.get()) {
                                let this = stack.top(0).clone();
                                stack.push(this);
                                stack.push(g);
                                begin!(c2, env2, 0, false);
                                continue;
                            }
                            let v = prop!(stack.top(0), k, ic);
                            stack.push(v);
                        }
                        Op::GetLocalProp(l, k, ic) => {
                            if let Some((g, c2, env2)) = getter(local!(l), cell!(ic), epoch.get()) {
                                let this = local!(l).clone();
                                stack.push(this);
                                stack.push(g);
                                begin!(c2, env2, 0, false);
                                continue;
                            }
                            let v = prop!(local!(l), k, ic);
                            stack.push(v);
                        }
                        Op::ThisProp(k, ic) => {
                            if let Some((g, c2, env2)) = getter(this!(), cell!(ic), epoch.get()) {
                                let this = this!().clone();
                                stack.push(this);
                                stack.push(g);
                                begin!(c2, env2, 0, false);
                                continue;
                            }
                            let v = prop!(this!(), k, ic);
                            stack.push(v);
                        }
                        Op::GetEnvProp(d, i, k, ic) => {
                            let v = env_at(&f.env, d as u32).get(i as u32);
                            let v = prop!(&v, k, ic);
                            stack.push(v);
                        }
                        Op::Length(ic) => {
                            let v = length!(stack.top(0), ic);
                            *stack.top(0) = v;
                        }
                        Op::LocalLength(l, ic) => {
                            let v = length!(local!(l), ic);
                            stack.push(v);
                        }
                        Op::PutProp(k, ic) => {
                            let v = stack.pop();
                            let o = stack.pop();
                            let cell = cell!(ic);
                            let v = match &o {
                                Value::Obj(ob) => match cell.write(ob, v, epoch.get()) {
                                    Wrote::Done => continue,
                                    Wrote::Missed(v) => v,
                                },
                                _ => v,
                            };
                            self.set_refused = false;
                            tri!(self.set_named(&o, cstr(code, k), v, Some(cell)));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.read_only();
                                }
                            }
                        }
                        Op::SetProp(k, ic) => {
                            let v = stack.pop();
                            let o = stack.pop();
                            let cell = cell!(ic);
                            stack.push(v.clone());
                            let v = match &o {
                                Value::Obj(ob) => match cell.write(ob, v, epoch.get()) {
                                    Wrote::Done => continue,
                                    Wrote::Missed(v) => v,
                                },
                                _ => v,
                            };
                            self.set_refused = false;
                            tri!(self.set_named(&o, cstr(code, k), v, Some(cell)));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.read_only();
                                }
                            }
                        }
                        Op::GetElem => {
                            if let Some(v) = element(stack.top(1), stack.top(0)) {
                                stack.sp = unsafe { stack.sp.sub(1) }; // (the key was a number)
                                *stack.top(0) = v;
                                continue;
                            }
                            let k = stack.pop();
                            let o = stack.pop();
                            let v = tri!(self.get_elem(&o, &k));
                            stack.push(v);
                        }
                        Op::LocalElem(o, k) => {
                            let (o, k) = (local!(o), local!(k));
                            let v = match element(o, k) {
                                Some(v) => v,
                                None => {
                                    let (o, k) = (o.clone(), k.clone());
                                    tri!(self.get_elem(&o, &k))
                                }
                            };
                            stack.push(v);
                        }
                        Op::ElemLocal(k) => {
                            let k = local!(k);
                            let v = match element(stack.top(0), k) {
                                Some(v) => v,
                                None => {
                                    let (o, k) = (stack.top(0).clone(), k.clone());
                                    tri!(self.get_elem(&o, &k))
                                }
                            };
                            *stack.top(0) = v;
                        }
                        Op::ElemInt(k) => {
                            let k = Value::Num(k as f64);
                            let v = match element(stack.top(0), &k) {
                                Some(v) => v,
                                None => {
                                    let o = stack.top(0).clone();
                                    tri!(self.get_elem(&o, &k))
                                }
                            };
                            *stack.top(0) = v;
                        }
                        Op::GetElemMethod => {
                            let k = stack.pop();
                            let o = stack.top(0).clone();
                            let v = tri!(self.get_elem(&o, &k));
                            stack.push(v);
                        }
                        Op::PutElem | Op::SetElem => {
                            let v = stack.pop();
                            let k = stack.pop();
                            let o = stack.pop();
                            if matches!(op, Op::SetElem) {
                                stack.push(v.clone());
                            }
                            self.set_refused = false;
                            tri!(self.set_elem(&o, &k, v));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.read_only();
                                }
                            }
                        }
                        Op::DelProp(k) => {
                            let o = stack.pop();
                            let r = tri!(self.delete_property(&o, cstr(code, k)));
                            if !r && code.strict {
                                break 'inner self.error("TypeError", "can't delete a non-configurable property");
                            }
                            stack.push(Value::Bool(r));
                        }
                        Op::DelElem => {
                            let k = stack.pop();
                            let o = stack.pop();
                            let k = tri!(self.key(&k));
                            let r = tri!(self.delete_property(&o, &k));
                            if !r && code.strict {
                                break 'inner self.error("TypeError", "can't delete a non-configurable property");
                            }
                            stack.push(Value::Bool(r));
                        }
                        Op::DelGlobal(k) => {
                            self.global_obj.borrow_mut().delete(cstr(code, k));
                            stack.push(Value::Bool(true));
                        }
                        Op::In => {
                            let o = stack.pop();
                            let k = stack.pop();
                            if !matches!(o, Value::Obj(_)) {
                                break 'inner self.error("TypeError", "'in' needs an object");
                            }
                            let r = match &k {
                                Value::Str(s) => tri!(self.has(&o, s)),
                                k => {
                                    let k = tri!(self.key(k));
                                    tri!(self.has(&o, &k))
                                }
                            };
                            branch!(r);
                        }
                        Op::InstanceOf => {
                            let c = stack.pop();
                            let v = stack.pop();
                            let r = tri!(self.instance_of(&v, &c));
                            branch!(r);
                        }
                        Op::Add => {
                            if let Some((x, y)) = nums2!() {
                                put2!(Value::Num(x + y));
                                continue;
                            }
                            let b = stack.pop();
                            let a = stack.pop();
                            let r = match (&a, &b) {
                                (Value::Str(x), Value::Str(y)) => Value::Str(JsStr::concat(x, y)),
                                _ => tri!(self.add_slow(&a, &b)),
                            };
                            stack.push(r);
                        }
                        Op::Sub => num2!(Op::Sub, x, y, x - y),
                        Op::Mul => num2!(Op::Mul, x, y, x * y),
                        Op::Div => num2!(Op::Div, x, y, x / y),
                        Op::Mod => num2!(Op::Mod, x, y, modulo(x, y)),
                        Op::Exp => num2!(Op::Exp, x, y, x.powf(y)),
                        Op::BitAnd => int2!(Op::BitAnd, x, y, (x & y) as f64),
                        Op::BitOr => int2!(Op::BitOr, x, y, (x | y) as f64),
                        Op::BitXor => int2!(Op::BitXor, x, y, (x ^ y) as f64),
                        Op::Shl => int2!(Op::Shl, x, y, x.wrapping_shl(y as u32 & 31) as f64),
                        Op::Shr => int2!(Op::Shr, x, y, x.wrapping_shr(y as u32 & 31) as f64),
                        Op::UShr => int2!(Op::UShr, x, y, (x as u32).wrapping_shr(y as u32 & 31) as f64),
                        Op::Eq | Op::Ne => {
                            let b = stack.pop();
                            let a = stack.pop();
                            let r = match (&a, &b) {
                                (Value::Num(x), Value::Num(y)) => x == y,
                                (Value::Str(x), Value::Str(y)) => x == y,
                                _ => tri!(self.loose_eq(&a, &b)),
                            };
                            branch!(r == matches!(op, Op::Eq));
                        }
                        Op::StrictEq | Op::StrictNe => {
                            let b = stack.pop();
                            let a = stack.pop();
                            branch!(Interp::strict_eq(&a, &b) == matches!(op, Op::StrictEq));
                        }
                        Op::EqK(c, neg) => {
                            let v = stack.pop();
                            branch!(Interp::strict_eq(&v, &code.consts[c as usize]) != neg);
                        }
                        Op::TopEqK(c, neg) => branch!(Interp::strict_eq(stack.top(0), &code.consts[c as usize]) != neg),
                        Op::EqInt(c, neg) => {
                            let v = stack.pop();
                            branch!(matches!(v, Value::Num(n) if n == c as f64) != neg);
                        }
                        Op::TopEqInt(c, neg) => branch!(matches!(stack.top(0), Value::Num(n) if *n == c as f64) != neg),
                        Op::IsNull(what, neg) => {
                            let v = stack.pop();
                            let is = match v {
                                Value::Undefined => what != crate::fuse::NULL,
                                Value::Null => what != crate::fuse::UNDEFINED,
                                _ => false,
                            };
                            branch!(is != neg);
                        }
                        Op::TypeofIs(kind, neg) => {
                            let v = stack.pop();
                            branch!((Interp::typeof_(&v) == crate::fuse::TYPES[kind as usize]) != neg);
                        }
                        Op::Lt => cmp!(x, y, x < y, |o| o.is_lt()),
                        Op::Gt => cmp!(x, y, x > y, |o| o.is_gt()),
                        Op::Le => cmp!(x, y, x <= y, |o| o.is_le()),
                        Op::Ge => cmp!(x, y, x >= y, |o| o.is_ge()),
                        Op::LocalsLt(a, b) => cmp_locals!(a, b, x, y, x < y, |o| o.is_lt()),
                        Op::LocalsGt(a, b) => cmp_locals!(a, b, x, y, x > y, |o| o.is_gt()),
                        Op::Not => {
                            let t = stack.top(0);
                            *t = Value::Bool(!Interp::truthy(t));
                        }
                        Op::Neg => {
                            let v = stack.pop();
                            let r = match v {
                                Value::Num(n) => Value::Num(-n),
                                v => match tri!(self.to_numeric(&v)) {
                                    Value::BigInt(b) => Value::BigInt(Rc::new(b.neg())),
                                    v => Value::Num(-tri!(self.to_number(&v))),
                                },
                            };
                            stack.push(r);
                        }
                        Op::ToNum => {
                            if !matches!(stack.top(0), Value::Num(_)) {
                                let v = stack.pop();
                                let n = tri!(self.to_number(&v));
                                stack.push(Value::Num(n));
                            }
                        }
                        Op::ToNumeric => {
                            if !matches!(stack.top(0), Value::Num(_)) {
                                let v = stack.pop();
                                let n = tri!(self.to_numeric(&v));
                                stack.push(n);
                            }
                        }
                        Op::BitNot => {
                            let v = stack.pop();
                            match tri!(self.to_numeric(&v)) {
                                Value::BigInt(b) => stack.push(Value::BigInt(Rc::new(b.not()))),
                                v => {
                                    let n = tri!(self.to_number(&v));
                                    stack.push(Value::Num(!to_i32(n) as f64));
                                }
                            }
                        }
                        Op::Typeof => {
                            let v = stack.pop();
                            stack.push(self.typeof_value(&v));
                        }
                        Op::Inc | Op::Dec => match stack.top(0) {
                            Value::Num(n) => *n += if matches!(op, Op::Inc) { 1.0 } else { -1.0 },
                            Value::BigInt(b) => {
                                let one = crate::bigint::BigInt::from_i64(if matches!(op, Op::Inc) { 1 } else { -1 });
                                *b = Rc::new(b.add(&one).unwrap_or_default());
                            }
                            _ => {}
                        },
                        Op::Jump(to) => jump!(to),
                        Op::JumpIfFalse(to) => {
                            if !Interp::truthy(&stack.pop()) {
                                jump!(to);
                            }
                        }
                        Op::JumpIfTrue(to) => {
                            if Interp::truthy(&stack.pop()) {
                                jump!(to);
                            }
                        }
                        Op::JumpIfFalseKeep(to) => {
                            if !Interp::truthy(stack.top(0)) {
                                jump!(to);
                            } else {
                                drop(stack.pop());
                            }
                        }
                        Op::JumpIfTrueKeep(to) => {
                            if Interp::truthy(stack.top(0)) {
                                jump!(to);
                            } else {
                                drop(stack.pop());
                            }
                        }
                        Op::JumpIfNotNullishKeep(to) => {
                            if !matches!(stack.top(0), Value::Undefined | Value::Null) {
                                jump!(to);
                            } else {
                                drop(stack.pop());
                            }
                        }
                        Op::JumpIfNullish(to) => {
                            if matches!(stack.top(0), Value::Undefined | Value::Null) {
                                *stack.top(0) = Value::Undefined;
                                jump!(to);
                            }
                        }
                        Op::JumpIfNullishCall(to) => {
                            if matches!(stack.top(0), Value::Undefined | Value::Null) {
                                drop(stack.pop());
                                *stack.top(0) = Value::Undefined;
                                jump!(to);
                            }
                        }
                        Op::Return => finish!(stack.pop()),
                        Op::ReturnUndef => finish!(Value::Undefined),
                        // (Its variables go with the frame, so the value moves.)
                        Op::ReturnLocal(i) => finish!(std::mem::replace(local!(i), Value::Undefined)),
                        Op::Throw => break 'inner stack.pop(),
                        Op::TryStart(to) => handlers.push(Handler { pc: to, sp: stack.len() as u32, env: f.env.clone() }),
                        Op::TryStartUnder(to) => handlers.push(Handler { pc: to, sp: stack.len() as u32 - 1, env: f.env.clone() }),
                        Op::TryEnd => drop(handlers.pop()),
                        Op::TryLeave(_) => {
                            if let Some(h) = handlers.pop() {
                                stack.truncate(h.sp as usize);
                            }
                        }
                        Op::Call(argc) => {
                            let mut argc = argc as usize;
                            enum To {
                                Compiled(Rc<Code>, Option<Env>),
                                Quick(crate::quick::Quick),
                                Native(Native),
                                Other,
                            }
                            // (Around again when it turns out to be f.call(…) or f.apply(…).)
                            let native = loop {
                                let to = match stack.top(argc) {
                                    Value::Obj(o) => match &o.borrow().kind {
                                        Kind::Function(Callable::Closure(c)) if c.code.direct && !c.code.class_ctor => To::Compiled(c.code.clone(), c.env.clone()),
                                        Kind::Function(Callable::Native(_, Some(q))) => To::Quick(*q),
                                        Kind::Function(Callable::Native(n, None)) => To::Native(n.clone()),
                                        _ => To::Other,
                                    },
                                    _ => To::Other,
                                };
                                match to {
                                    To::Compiled(c2, env2) => {
                                        begin!(c2, env2, argc, false);
                                        continue 'inner;
                                    }
                                    To::Quick(q) => {
                                        // SAFETY: `this`, below the function, and the arguments, above it on
                                        // the stack, which the shortcut has no way to change.
                                        let (this, args) = unsafe { (&*stack.at(stack.len() - argc - 2), std::slice::from_raw_parts(stack.sp.sub(argc), argc)) };
                                        if let Some(v) = q(self, this, args) {
                                            stack.truncate(stack.len() - argc - 1);
                                            *stack.top(0) = v;
                                            continue 'inner;
                                        }
                                        break native_of(stack.top(argc));
                                    }
                                    To::Native(n) => {
                                        let fpos = stack.len() - argc - 1;
                                        match self.unwrap_call_apply(&mut stack, fpos, argc) {
                                            Some(k) => {
                                                // (The stack may have grown.)
                                                lp = stack.at(f.lp as usize);
                                                argc = k;
                                            }
                                            None => break Some(n),
                                        }
                                    }
                                    To::Other => break None,
                                }
                            };
                            if native.is_none() && !Interp::is_callable(stack.top(argc)) {
                                break 'inner self.not_callable(code, unsafe { ip.offset_from(ops) } as u32 - 1, false);
                            }
                            tick!();
                            let args = stack.take(argc);
                            let func = stack.pop();
                            let this = stack.pop();
                            let r = match native {
                                Some(n) => tri!(self.call_native(&n, this, args)),
                                None => tri!(self.call(&func, this, args)),
                            };
                            stack.push(r);
                        }
                        Op::CallSpread | Op::New(..) | Op::NewSpread => {
                            let is_new = !matches!(op, Op::CallSpread);
                            let mut argc = match *op {
                                Op::New(n, _) => n as usize,
                                _ => {
                                    // The arguments array (made just now by the spread) goes onto the stack.
                                    let list = stack.pop();
                                    let items = match &list {
                                        Value::Obj(o) => match &mut o.borrow_mut().kind {
                                            Kind::Array(a) => std::mem::take(a),
                                            _ => Vec::new(),
                                        },
                                        _ => Vec::new(),
                                    };
                                    let n = items.len();
                                    stack.room(n);
                                    lp = stack.at(f.lp as usize);
                                    for v in items {
                                        stack.push(v);
                                    }
                                    n
                                }
                            };
                            let mut to = compiled(stack.top(argc));
                            if to.is_none() && !is_new {
                                let fpos = stack.len() - argc - 1;
                                if let Some(n) = self.unwrap_call_apply(&mut stack, fpos, argc) {
                                    // (The stack may have grown.)
                                    lp = stack.at(f.lp as usize);
                                    argc = n;
                                    to = compiled(stack.top(argc));
                                }
                            }
                            if let Some((c2, env2)) = to.filter(|(c, _)| !(is_new && (c.arrow || (c.method && !c.class_ctor)))) {
                                if c2.class_ctor && !is_new {
                                    break 'inner self.error("TypeError", &format!("class constructor {} can't be called without 'new'", c2.name.as_deref().unwrap_or("")));
                                }
                                if is_new {
                                    let func = stack.top(argc).clone();
                                    let cell = match *op {
                                        Op::New(_, ic) => Some(cell!(ic)),
                                        _ => None,
                                    };
                                    let known = match (&func, cell) {
                                        (Value::Obj(o), Some(c)) => c.read(o, epoch.get()).and_then(ready),
                                        _ => None,
                                    };
                                    let proto = match known {
                                        Some(p) => p,
                                        None => tri!(self.get_hint(&func, "prototype", cell)),
                                    };
                                    let this = self.child_of(proto);
                                    if c2.class_ctor && sup_of(&func).is_none() {
                                        tri!(self.run_fields(&func, &this));
                                    }
                                    *stack.top(argc + 1) = this;
                                }
                                begin!(c2, env2, argc, is_new);
                                continue;
                            }
                            if !Interp::is_callable(stack.top(argc)) {
                                break 'inner self.not_callable(code, unsafe { ip.offset_from(ops) } as u32 - 1, is_new);
                            }
                            tick!();
                            let args = stack.take(argc);
                            let func = stack.pop();
                            let this = stack.pop();
                            let r = if is_new { tri!(self.construct(&func, args)) } else { tri!(self.call(&func, this, args)) };
                            stack.push(r);
                        }
                        Op::SuperCall(_) | Op::SuperCallSpread => {
                            let args: Vec<Value> = match *op {
                                Op::SuperCall(n) => stack.take(n as usize),
                                _ => {
                                    let list = stack.pop();
                                    tri!(self.iterate(&list))
                                }
                            };
                            let parent = sup_of(callee!()).unwrap_or(Value::Undefined);
                            let this = this!().clone();
                            let native = matches!(&parent, Value::Obj(o) if matches!(o.borrow().kind, Kind::Function(Callable::Native(..))));
                            if native {
                                // A built-in parent (Promise, Map, Error...): what it makes
                                // becomes `this`, with the subclass's prototype, so it keeps
                                // its internal slots.
                                let made = tri!(self.construct(&parent, args));
                                if let (Value::Obj(src), Value::Obj(dst)) = (&made, &this) {
                                    if !Rc::ptr_eq(src, dst) {
                                        let proto = dst.borrow().proto().clone();
                                        src.borrow_mut().set_proto(proto);
                                        *this!() = made.clone();
                                    }
                                }
                            } else if Interp::is_callable(&parent) {
                                if matches!(&parent, Value::Obj(o) if matches!(o.borrow().kind, Kind::Proxy(..))) {
                                    tri!(self.call(&parent, this.clone(), args));
                                } else {
                                    let nt = match &f.new_target {
                                        Some(nt) => (**nt).clone(),
                                        None => callee!().clone(),
                                    };
                                    let made = tri!(self.call_closure_as(&parent, this.clone(), args, true, nt));
                                    // A parent constructor that returns an object makes it `this`.
                                    if let (Value::Obj(m), Value::Obj(t)) = (&made, &this) {
                                        if !Rc::ptr_eq(m, t) {
                                            *this!() = made.clone();
                                        }
                                    }
                                }
                            } else {
                                break 'inner self.error("TypeError", "super() outside a derived class");
                            }
                            let ctor = callee!().clone();
                            let this = this!().clone();
                            tri!(self.run_fields(&ctor, &this));
                            stack.push(Value::Undefined);
                        }
                        Op::Closure(i) => {
                            let c = code.funcs[i as usize].clone();
                            let proto = match (c.is_async, c.is_gen) {
                                (false, false) => &self.function_proto,
                                (true, false) => &self.waiting_protos[0],
                                (a, true) => &self.waiting_protos[1 + a as usize],
                            };
                            let fo = Object::new(Some(proto.clone()), Kind::Function(Callable::Closure(Closure { code: c, env: f.env.clone(), sup: None })));
                            stack.push(Value::Obj(Rc::new(RefCell::new(fo))));
                        }
                        Op::This => {
                            let v = this!().clone();
                            stack.push(v);
                        }
                        Op::NewTarget => stack.push(match (f.construct, &f.new_target) {
                            (false, _) => Value::Undefined,
                            (true, None) => callee!().clone(),
                            (true, Some(nt)) => (**nt).clone(),
                        }),
                        Op::Callee => {
                            let v = callee!().clone();
                            stack.push(v);
                        }
                        Op::Arguments => {
                            // SAFETY: the arguments as they were passed, kept below the variables.
                            let a = unsafe { std::slice::from_raw_parts(stack.at(f.bp as usize), f.argc as usize) }.to_vec();
                            let args = self.array(a);
                            if let Value::Obj(o) = &args {
                                // An ordinary object to scripts, iterable like an array.
                                let values = match self.array_proto.borrow().get_own("values") {
                                    Some(Slot::Data(v)) => Some(v.clone()),
                                    _ => None,
                                };
                                let mut o = o.borrow_mut();
                                o.arguments = true;
                                o.set_proto(Some(self.object_proto.clone()));
                                if let Some(v) = values {
                                    o.set_hidden("\0@iterator", v);
                                }
                                // Sloppy-mode `arguments.callee`: the function running.
                                o.set_hidden("callee", callee!().clone());
                            }
                            stack.push(args);
                        }
                        Op::ArgsRest(i) => {
                            // SAFETY: as above.
                            let a = unsafe { std::slice::from_raw_parts(stack.at(f.bp as usize), f.argc as usize) };
                            let rest = a.get(i as usize..).unwrap_or_default().to_vec();
                            stack.push(self.array(rest));
                        }
                        Op::LoadSuper => stack.push(sup_of(callee!()).unwrap_or(Value::Undefined)),
                        Op::SuperGet => {
                            let k = stack.pop();
                            let base = stack.pop();
                            let this = stack.pop();
                            let k = tri!(self.key(&k));
                            let v = tri!(self.super_get(&base, &k, &this));
                            stack.push(v);
                        }
                        Op::SetHome(depth) => {
                            // `super` in an object literal's method: the object's
                            // prototype at the time of each use.
                            let (fv, home) = (stack.top(0).clone(), stack.top(depth as usize).clone());
                            let base = self.obj(Kind::Plain);
                            let getter = self.native(move |_i, _t, _a| {
                                Ok(match &home {
                                    Value::Obj(h) => h.borrow().proto().clone().map(Value::Obj).unwrap_or(Value::Null),
                                    _ => Value::Undefined,
                                })
                            });
                            if let Value::Obj(b) = &base {
                                b.borrow_mut().set_slot("prototype", Slot::accessor(Some(getter), None));
                            }
                            set_sup(&fv, Some(base));
                        }
                        Op::SuperSet => {
                            let v = stack.pop();
                            let k = stack.pop();
                            let base = stack.pop();
                            let this = stack.pop();
                            let k = tri!(self.key(&k));
                            tri!(self.super_set(&base, &k, v.clone(), &this));
                            stack.push(v);
                        }
                        Op::NewObject(n) => {
                            let mut o = Object::new(Some(self.object_proto.clone()), Kind::Plain);
                            o.expect(n as usize);
                            stack.push(Value::Obj(Rc::new(RefCell::new(o))));
                        }
                        Op::NewArray(n) => {
                            let items = stack.take(n as usize);
                            stack.push(self.array(items));
                        }
                        Op::ArrayPush => {
                            let v = stack.pop();
                            if let Value::Obj(o) = stack.top(0) {
                                if let Kind::Array(a) = &mut o.borrow_mut().kind {
                                    a.push(v);
                                }
                            }
                        }
                        Op::ArraySpread => {
                            let it = stack.pop();
                            let items = tri!(self.iterate(&it));
                            if let Value::Obj(o) = stack.top(0) {
                                if let Kind::Array(a) = &mut o.borrow_mut().kind {
                                    a.extend(items);
                                }
                            }
                        }
                        Op::AddProp(k, ic) => {
                            let v = stack.pop();
                            if let Value::Obj(o) = stack.top(0) {
                                cell!(ic).append(o, cstr(code, k), v);
                            }
                        }
                        Op::InitProp(k) => {
                            let v = stack.pop();
                            if let Value::Obj(o) = stack.top(0) {
                                o.borrow_mut().set_own_rc(cstr(code, k), v);
                            }
                        }
                        Op::InitElem => {
                            let v = stack.pop();
                            let k = stack.pop();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = stack.top(0) {
                                o.borrow_mut().set_own_rc(&k, v);
                            }
                        }
                        Op::InitAccessor(k, getter) => {
                            let fv = stack.pop();
                            if let Value::Obj(o) = stack.top(0) {
                                define_accessor(o, cstr(code, k), fv, getter, true);
                            }
                        }
                        Op::InitAccessorElem(getter) => {
                            let fv = stack.pop();
                            let k = stack.pop();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = stack.top(0) {
                                define_accessor(o, &k, fv, getter, true);
                            }
                        }
                        Op::ObjSpread => {
                            let src = stack.pop();
                            let dst = stack.top(0).clone();
                            tri!(self.copy_props(&dst, &src, &[]));
                        }
                        Op::InitProto => {
                            let p = stack.pop();
                            if let Value::Obj(o) = stack.top(0) {
                                match p {
                                    Value::Obj(p) => o.borrow_mut().set_proto(Some(p)),
                                    Value::Null => o.borrow_mut().set_proto(None),
                                    _ => {}
                                }
                            }
                        }
                        Op::MakeClass(has_sup) => {
                            let ctor = stack.pop();
                            let sup = if has_sup { Some(stack.pop()) } else { None };
                            let proto = tri!(self.get(&ctor, "prototype"));
                            if let Some(s) = &sup {
                                match s {
                                    Value::Null => {
                                        if let Value::Obj(p) = &proto {
                                            p.borrow_mut().set_proto(None);
                                        }
                                    }
                                    s if Interp::is_callable(s) => {
                                        let pp = tri!(self.get(s, "prototype"));
                                        if let (Value::Obj(p), Value::Obj(pp)) = (&proto, &pp) {
                                            p.borrow_mut().set_proto(Some(pp.clone()));
                                        }
                                        if let (Value::Obj(c), Value::Obj(so)) = (&ctor, s) {
                                            c.borrow_mut().set_proto(Some(so.clone()));
                                        }
                                        set_sup(&ctor, Some(s.clone()));
                                    }
                                    other => break 'inner self.error("TypeError", &format!("class extends {other:?}, which isn't a constructor")),
                                }
                            }
                            stack.push(ctor);
                            stack.push(proto);
                        }
                        Op::DefMethod(_, flags) | Op::DefMethodElem(flags) => {
                            let fv = stack.pop();
                            let key = match *op {
                                Op::DefMethod(k, _) => cstr(code, k).clone(),
                                _ => {
                                    let k = stack.pop();
                                    tri!(self.key(&k))
                                }
                            };
                            let (ctor, proto) = (stack.top(1).clone(), stack.top(0).clone());
                            set_sup(&fv, sup_of(&ctor));
                            let target = if flags & 1 != 0 { ctor } else { proto };
                            if let Value::Obj(t) = &target {
                                if flags & 6 != 0 {
                                    define_accessor(t, &key, fv, flags & 2 != 0, false);
                                } else {
                                    t.borrow_mut().set_hidden(&key, fv);
                                }
                            }
                        }
                        Op::SetFields => {
                            let fv = stack.pop();
                            let ctor = stack.top(1).clone();
                            set_sup(&fv, sup_of(&ctor));
                            if let Value::Obj(c) = &ctor {
                                c.borrow_mut().set_hidden(FIELDS, fv);
                            }
                        }
                        Op::RunStatic => {
                            let fv = stack.pop();
                            let ctor = stack.top(1).clone();
                            set_sup(&fv, sup_of(&ctor));
                            tri!(self.call(&fv, ctor, vec![]));
                        }
                        Op::GetIter => {
                            let v = stack.pop();
                            let it = tri!(self.get_iter(v));
                            stack.push(it);
                        }
                        Op::GetAsyncIter => {
                            let v = stack.pop();
                            let it = tri!(self.async_iter(v));
                            stack.push(it);
                        }
                        Op::IterNext(exit) => {
                            let it = stack.top(0).clone();
                            match self.iter_next(&it) {
                                Ok(Some(v)) => stack.push(v),
                                Ok(None) => jump!(exit),
                                // (An iterator that fails isn't closed as well.)
                                Err(e) => {
                                    *stack.top(0) = Value::Undefined;
                                    break 'inner e;
                                }
                            }
                        }
                        Op::IterValue => {
                            let it = stack.top(0).clone();
                            let r = self.iter_next(&it);
                            if !matches!(r, Ok(Some(_))) {
                                // Done with: nothing to close later.
                                *stack.top(0) = Value::Undefined;
                            }
                            stack.push(tri!(r).unwrap_or(Value::Undefined));
                        }
                        Op::IterRest => {
                            let it = stack.top(0).clone();
                            *stack.top(0) = Value::Undefined;
                            let mut out = Vec::new();
                            while let Some(v) = tri!(self.iter_next(&it)) {
                                out.push(v);
                            }
                            stack.push(self.array(out));
                        }
                        Op::IterClose => {
                            let it = stack.pop();
                            tri!(self.iter_close(&it));
                        }
                        Op::IterCloseThrow => {
                            let e = stack.pop();
                            let it = stack.pop();
                            let _ = self.iter_close(&it);
                            break 'inner e;
                        }
                        Op::AsyncIterClose => {
                            // (It stays on the stack for a handler that counts on it.)
                            let it = stack.top(0).clone();
                            let ret = tri!(self.get(&it, "return"));
                            let r = match ret {
                                Value::Undefined | Value::Null => self.obj(Kind::Plain),
                                f => tri!(self.call(&f, it, vec![])),
                            };
                            *stack.top(0) = r;
                        }
                        Op::NeedObject => {
                            if !matches!(stack.top(0), Value::Obj(_)) {
                                break 'inner self.error("TypeError", "the iterator's result isn't an object");
                            }
                        }
                        Op::ForInKeys => {
                            let v = stack.pop();
                            let keys = tri!(self.for_in_keys(&v));
                            stack.push(self.obj(Kind::Iter(IterState::List(keys, 0))));
                        }
                        Op::ObjRest(c) => {
                            let src = stack.top(0).clone();
                            let names: Vec<&str> = match &code.consts[c as usize] {
                                Value::Str(s) if !s.is_empty() => s.split('\0').collect(),
                                _ => Vec::new(),
                            };
                            let rest = self.obj(Kind::Plain);
                            tri!(self.copy_props(&rest, &src, &names));
                            stack.push(rest);
                        }
                        Op::RequireObject => {
                            if matches!(stack.top(0), Value::Undefined | Value::Null) {
                                let what = if matches!(stack.top(0), Value::Null) { "null" } else { "undefined" };
                                break 'inner self.error("TypeError", &format!("can't destructure {what}"));
                            }
                        }
                        Op::Template(n) => {
                            let parts = stack.take(n as usize);
                            stack.push(tri!(self.template(&parts)));
                        }
                        Op::Regex(c) => {
                            let r = tri!(self.regexp(cstr(code, c), cstr(code, c + 1)));
                            stack.push(r);
                        }
                        Op::Yield | Op::YieldFrom(_) => {
                            let from = unsafe { *ip.sub(1) };
                            let v = stack.pop();
                            if !frames.is_empty() || !code.is_gen {
                                break 'inner self.error("SyntaxError", "yield outside a generator");
                            }
                            f.pc = unsafe { ip.offset_from(ops) } as u32;
                            self.leave();
                            let s = Suspended { frame: f, run: Run { stack, frames, handlers } };
                            return Ok(if matches!(from, Op::YieldFrom(true)) { Exit::YieldResult(v, s) } else { Exit::Yield(v, s) });
                        }
                        Op::DelegateCall => {
                            let mode = stack.pop();
                            let v = stack.pop();
                            let it = stack.top(0).clone();
                            let (mode, r) = tri!(self.delegate(&it, mode, v));
                            stack.push(mode);
                            stack.push(r);
                        }
                        Op::DelegateDone(exit) => {
                            let r = stack.pop();
                            let mode = stack.pop();
                            if matches!(mode, Value::Num(_)) {
                                // It had no return(): that's what was asked, then.
                                *stack.top(0) = r;
                                stack.push(Value::Bool(true));
                                jump!(exit);
                            } else {
                                if !matches!(r, Value::Obj(_)) {
                                    break 'inner self.error("TypeError", "the iterator's result isn't an object");
                                }
                                let done = Interp::truthy(&tri!(self.get(&r, "done")));
                                if done {
                                    let v = tri!(self.get(&r, "value"));
                                    *stack.top(0) = v;
                                    stack.push(Value::Bool(matches!(mode, Value::Bool(true))));
                                    jump!(exit);
                                } else if code.is_async {
                                    let v = tri!(self.get(&r, "value"));
                                    stack.push(v);
                                } else {
                                    stack.push(r);
                                }
                            }
                        }
                        Op::Await => {
                            let v = stack.pop();
                            if frames.is_empty() && code.is_async {
                                f.pc = unsafe { ip.offset_from(ops) } as u32;
                                self.leave();
                                return Ok(Exit::Await(v, Suspended { frame: f, run: Run { stack, frames, handlers } }));
                            }
                            // Not suspendable here: run the event loop until it settles.
                            let r = tri!(self.await_value(v));
                            stack.push(r);
                        }
                        Op::InitDone => {
                            if frames.is_empty() {
                                f.pc = unsafe { ip.offset_from(ops) } as u32;
                                self.leave();
                                return Ok(Exit::InitDone(Suspended { frame: f, run: Run { stack, frames, handlers } }));
                            }
                        }
                        Op::Import => {
                            let spec = stack.pop();
                            let spec = tri!(self.to_str(&spec));
                            let base = code.url.clone().unwrap_or_else(|| self.base_url.clone());
                            let p = self.dynamic_import(&spec, &base);
                            stack.push(p);
                        }
                        Op::ImportMeta => {
                            let base = code.url.clone().unwrap_or_else(|| self.base_url.clone());
                            stack.push(self.import_meta(base));
                        }
                        Op::DefField => {
                            let v = stack.pop();
                            let k = stack.pop();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = stack.top(0) {
                                let o = o.clone();
                                tri!(self.define_field(&o, &k, v));
                            }
                        }
                        Op::ToKey => {
                            let k = stack.pop();
                            let k = tri!(self.key(&k));
                            stack.push(Value::Str(k.into()));
                        }
                        Op::SetNameDyn(prefix) => {
                            let k = tri!(self.key(&stack.top(1).clone()));
                            let base = match crate::promise::symbol_description(&k) {
                                Some(d) if d.is_empty() && !k.starts_with("\0@for:") => String::new(),
                                Some(d) => format!("[{d}]"),
                                None => k.to_string(),
                            };
                            let name = match prefix {
                                1 => format!("get {base}"),
                                2 => format!("set {base}"),
                                _ => base,
                            };
                            *stack.top(1) = Value::Str(k.into());
                            name_function(stack.top(0), || Value::Str(name.into()));
                        }
                        Op::SetName(c) => name_function(stack.top(0), || code.consts[c as usize].clone()),
                    }
                },
            };
            // An exception: to the innermost handler, out through the frames.
            // The step budget can't be caught.
            let uncatchable = self.steps > self.max_steps;
            loop {
                if handlers.len() > f.handlers as usize {
                    if uncatchable {
                        handlers.truncate(f.handlers as usize);
                    } else if let Some(h) = handlers.pop() {
                        stack.truncate(h.sp as usize);
                        f.env = h.env;
                        stack.push(err);
                        f.pc = h.pc;
                        resume!();
                        continue 'outer;
                    }
                }
                self.leave();
                match frames.pop() {
                    Some(prev) => {
                        stack.truncate((f.bp as usize).saturating_sub(2));
                        f = prev;
                    }
                    None => {
                        self.give_run(stack, frames, handlers);
                        return Err(err);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ helpers

    /// A property a cache hadn't: found the long way (and remembered).
    #[inline(never)]
    fn get_missed(&mut self, v: &Value, k: &Rc<str>, ic: &Ic) -> Res<Value> {
        if let Value::Str(s) = v {
            // A string's methods. (A cache filled from the prototype isn't for an index.)
            let proto = if s.starts_with("\0@") { &self.symbol_proto } else { &self.string_proto };
            let known = ic.read(proto, crate::object::epoch());
            if let Some(v) = known.and_then(ready) {
                return Ok(v);
            }
        }
        self.get_hint(v, k, Some(ic))
    }

    #[cold]
    fn read_only(&self) -> Value {
        self.error("TypeError", "can't assign to a read-only property or a frozen object")
    }

    /// The error of calling something at `at` that can't be.
    #[cold]
    fn not_callable(&self, code: &Code, at: u32, is_new: bool) -> Value {
        let what = code.call_names.iter().find(|(p, _)| *p == at).map(|(_, d)| d.to_string()).unwrap_or_else(|| "expression".into());
        self.error("TypeError", &format!("{what} is not a {}", if is_new { "constructor" } else { "function" }))
    }

    /// `v++` or `v--` of something that isn't a number.
    #[cold]
    fn step(&mut self, v: &Value, d: i32) -> Res<Value> {
        Ok(match self.to_numeric(v)? {
            Value::BigInt(b) => Value::BigInt(Rc::new(b.add(&crate::bigint::BigInt::from_i64(d as i64)).unwrap_or_default())),
            n => Value::Num(self.to_number(&n)? + d as f64),
        })
    }

    /// `typeof v`, as a string.
    fn typeof_value(&self, v: &Value) -> Value {
        let t = Self::typeof_(v);
        let k = crate::fuse::TYPES.iter().position(|x| *x == t).expect("a type");
        Value::Str(self.type_names[k].clone())
    }

    /// The parts of a template string, joined.
    fn template(&mut self, parts: &[Value]) -> Res<Value> {
        // Short parts are copied together; a long string part is joined
        // on without copying (`html = `${html}<li>…</li>`` in a loop).
        let mut done: Option<JsStr> = None;
        let mut s = String::new();
        let flush = |done: &mut Option<JsStr>, s: &mut String| {
            if !s.is_empty() {
                let piece = JsStr::from(std::mem::take(s));
                *done = Some(match done.take() {
                    Some(d) => JsStr::concat(&d, &piece),
                    None => piece,
                });
            }
        };
        for p in parts {
            match p {
                Value::Str(x) if x.len() >= 256 => {
                    flush(&mut done, &mut s);
                    done = Some(match done.take() {
                        Some(d) => JsStr::concat(&d, x),
                        None => x.clone(),
                    });
                }
                Value::Str(x) => s.push_str(x),
                Value::Num(x) => s.push_str(&num_to_string(*x)),
                p => s.push_str(&self.to_str(p)?),
            }
        }
        flush(&mut done, &mut s);
        Ok(Value::Str(done.unwrap_or_default()))
    }

    /// A class field: an own data property of `o`.
    fn define_field(&mut self, o: &Obj, k: &Rc<str>, v: Value) -> Res<()> {
        let plain = {
            let b = o.borrow();
            b.lock == 0 && !matches!(b.kind, Kind::Proxy(..)) && b.is_configurable(k)
        };
        if plain {
            o.borrow_mut().set_own_rc(k, v);
            return Ok(());
        }
        // A non-extensible object, a fixed property or a proxy: the full definition.
        let d = self.obj(Kind::Plain);
        if let Value::Obj(dob) = &d {
            let mut b = dob.borrow_mut();
            b.set_own("value", v);
            for f in ["writable", "enumerable", "configurable"] {
                b.set_own(f, Value::Bool(true));
            }
        }
        if !crate::builtins::define_own(self, o, k, &d)? {
            return self.throw("TypeError", &format!("can't define the field \"{}\"", crate::promise::symbol_description(k).unwrap_or_else(|| k.to_string())));
        }
        Ok(())
    }

    /// A global variable the cache didn't have (`typeof` asks without one).
    fn get_global(&mut self, k: &Rc<str>, ic: Option<&GlobalIc>) -> Res<Value> {
        if let Some(v) = ic.and_then(|ic| ic.read(&self.global_lex, &self.global_obj)) {
            return Ok(v);
        }
        {
            let lex = self.global_lex.borrow();
            if let Some(i) = lex.find(k) {
                if let Some(ic) = ic {
                    ic.fill_lex(&lex, i);
                }
                if let Slot::Data(v) = lex.slot_at(i) {
                    return Ok(v.clone());
                }
            }
            let g = self.global_obj.borrow();
            if let Some(i) = g.find(k) {
                if let Some(ic) = ic {
                    ic.fill_global(&lex, &g, i);
                }
                if let Slot::Data(v) = g.slot_at(i) {
                    return Ok(v.clone());
                }
            }
        }
        let g = Value::Obj(self.global_obj.clone());
        if self.has_property(&self.global_obj.clone(), k) {
            return self.get(&g, k);
        }
        if let Some(f) = self.global_fallback.clone() {
            if let Some(v) = f(self, k) {
                return Ok(v);
            }
        }
        self.throw("ReferenceError", &format!("{k} is not defined"))
    }

    fn set_global(&mut self, k: &Rc<str>, v: Value) -> Res<()> {
        {
            let mut lex = self.global_lex.borrow_mut();
            if let Some(i) = lex.find(k) {
                if lex.readonly_at(i) {
                    drop(lex);
                    return self.throw("TypeError", &format!("assignment to constant '{k}'"));
                }
                let old = std::mem::replace(lex.slot_at_mut(i), Slot::Data(v));
                drop(lex);
                drop(old);
                return Ok(());
            }
        }
        let g = Value::Obj(self.global_obj.clone());
        self.set_named(&g, k, v, None)
    }

    fn get_elem(&mut self, o: &Value, k: &Value) -> Res<Value> {
        if let Value::Num(n) = k {
            let i = *n as usize;
            if i as f64 == *n {
                self.freshen(o);
                match o {
                    Value::Obj(ob) => match &ob.borrow().kind {
                        Kind::Array(a) => {
                            if let Some(v) = a.get(i) {
                                return Ok(v.clone());
                            }
                        }
                        Kind::Typed(t) if !t.data_view => return Ok(t.get_value(i).unwrap_or(Value::Undefined)),
                        _ => {}
                    },
                    Value::Str(s) => {
                        return Ok(match s.ascii() {
                            Some(s) => s.as_bytes().get(i).map_or(Value::Undefined, |&b| crate::quick::letter(self, b)),
                            None => string_at(&s.as_rc(), i),
                        })
                    }
                    _ => {}
                }
            }
        }
        let key = match k {
            Value::Str(s) => s.clone(),
            k => self.key(k)?.into(),
        };
        self.get(o, &key)
    }

    fn set_elem(&mut self, o: &Value, k: &Value, v: Value) -> Res<()> {
        if let (Value::Num(n), Value::Obj(ob)) = (k, o) {
            let i = *n as usize;
            if i as f64 == *n {
                if let (Kind::Typed(t), Value::Num(x)) = (&ob.borrow().kind, &v) {
                    if !t.data_view && !t.elem.is_big() {
                        t.put(i, *x);
                        return Ok(());
                    }
                }
                let mut b = ob.borrow_mut();
                let (unlocked, fixed) = (b.lock == 0, b.fixed_len);
                if let (Kind::Array(a), true) = (&mut b.kind, unlocked) {
                    if i < a.len() {
                        a[i] = v;
                        return Ok(());
                    }
                    if i == a.len() && !fixed {
                        a.push(v);
                        return Ok(());
                    }
                }
            }
        }
        let key = match k {
            Value::Str(s) => s.clone(),
            k => self.key(k)?.into(),
        };
        self.set(o, &key, v)
    }

    fn add_slow(&mut self, a: &Value, b: &Value) -> Res<Value> {
        let (pa, pb) = (self.to_primitive_default(a)?, self.to_primitive_default(b)?);
        if matches!(pa, Value::Str(_)) || matches!(pb, Value::Str(_)) {
            // Strings stay as they are (a long one isn't put together just to be added to).
            let x: JsStr = match pa {
                Value::Str(s) => s,
                p => self.to_str(&p)?.into(),
            };
            let y: JsStr = match pb {
                Value::Str(s) => s,
                p => self.to_str(&p)?.into(),
            };
            Ok(Value::Str(JsStr::concat(&x, &y)))
        } else {
            match (self.to_numeric(&pa)?, self.to_numeric(&pb)?) {
                (Value::Num(x), Value::Num(y)) => Ok(Value::Num(x + y)),
                (x, y) => self.big_op(Op::Add, &x, &y),
            }
        }
    }

    /// An arithmetic or bitwise operator on two numerics, at least one a BigInt:
    /// BigInt arithmetic when both are, else a TypeError (no implicit mixing).
    fn big_op(&mut self, op: Op, a: &Value, b: &Value) -> Res<Value> {
        let (Value::BigInt(x), Value::BigInt(y)) = (a, b) else {
            return self.throw("TypeError", "can't mix BigInt and other types, use explicit conversions");
        };
        let r = match op {
            Op::Add => x.add(y),
            Op::Sub => x.sub(y),
            Op::Mul => x.mul(y),
            Op::Div | Op::Mod => match x.divrem(y) {
                Some((q, r)) => Ok(if matches!(op, Op::Div) { q } else { r }),
                None => return self.throw("RangeError", "BigInt division by zero"),
            },
            Op::Exp => {
                if y.is_negative() {
                    return self.throw("RangeError", "BigInt negative exponent");
                }
                x.pow(y)
            }
            Op::BitAnd => Ok(x.and(y)),
            Op::BitOr => Ok(x.or(y)),
            Op::BitXor => Ok(x.xor(y)),
            Op::Shl => x.shl(y),
            Op::Shr => x.shr(y),
            Op::UShr => return self.throw("TypeError", "BigInts have no unsigned right shift, use >> instead"),
            _ => return self.throw("TypeError", "bad BigInt operation"),
        };
        match r {
            Ok(v) => Ok(Value::BigInt(Rc::new(v))),
            Err(e) => self.throw("RangeError", e),
        }
    }

    fn compare(&mut self, a: &Value, b: &Value) -> Res<Option<std::cmp::Ordering>> {
        let (pa, pb) = (self.to_primitive(a, true)?, self.to_primitive(b, true)?);
        use crate::bigint::BigInt;
        Ok(match (&pa, &pb) {
            (Value::Str(x), Value::Str(y)) => Some(str_cmp(x, y)),
            // A string compared with a BigInt is read as one (not a number: undefined).
            (Value::BigInt(x), Value::Str(s)) => BigInt::parse(s).map(|y| x.cmp_big(&y)),
            (Value::Str(s), Value::BigInt(y)) => BigInt::parse(s).map(|x| x.cmp_big(y)),
            _ => match (self.to_numeric(&pa)?, self.to_numeric(&pb)?) {
                (Value::BigInt(x), Value::BigInt(y)) => Some(x.cmp_big(&y)),
                (Value::BigInt(x), Value::Num(y)) => x.cmp_f64(y),
                (Value::Num(x), Value::BigInt(y)) => y.cmp_f64(x).map(|o| o.reverse()),
                (x, y) => {
                    let (x, y) = (self.to_number(&x)?, self.to_number(&y)?);
                    x.partial_cmp(&y)
                }
            },
        })
    }

    /// Copies `src`'s own enumerable properties onto `dst` (spreads and rests).
    fn copy_props(&mut self, dst: &Value, src: &Value, except: &[&str]) -> Res<()> {
        let Value::Obj(d) = dst else { return Ok(()) };
        match src {
            Value::Obj(so) => {
                if !Rc::ptr_eq(so, d) && d.borrow_mut().copy_from(&so.borrow(), except) {
                    return Ok(());
                }
                for k in self.enumerable_keys_of(src)? {
                    if except.contains(&&*k) {
                        continue;
                    }
                    let v = self.get(src, &k)?;
                    d.borrow_mut().set_own(&k, v);
                }
                // Symbol-keyed properties come along too.
                if let Value::Obj(s) = src {
                    let syms: Vec<(Rc<str>, Value)> = s
                        .borrow()
                        .entries()
                        .filter(|(k, s, e)| *e && k.starts_with("\0@") && matches!(s, Slot::Data(_)))
                        .map(|(k, s, _)| (k.clone(), if let Slot::Data(v) = s { v.clone() } else { Value::Undefined }))
                        .collect();
                    for (k, v) in syms {
                        d.borrow_mut().set_own(&k, v);
                    }
                }
            }
            Value::Str(s) => {
                for (i, c) in s.chars().enumerate() {
                    d.borrow_mut().set_own(&i.to_string(), Value::Str(c.to_string().into()));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// What `for await` steps through: `v[Symbol.asyncIterator]()`, or an
    /// object over its sync iterator whose `next` gives `{value, done}`.
    fn async_iter(&mut self, v: Value) -> Res<Value> {
        if !matches!(v, Value::Undefined | Value::Null) {
            let f = self.get(&v, "\0@asyncIterator")?;
            if Interp::is_callable(&f) {
                let it = self.call(&f, v, vec![])?;
                if !matches!(it, Value::Obj(_)) {
                    return self.throw("TypeError", "Symbol.asyncIterator didn't return an object");
                }
                return Ok(it);
            }
        }
        let sync = self.get_iter(v)?;
        // Its values are awaited on the way. (`kind` 0, 1, 2: next, throw, return.)
        let step = |i: &mut Interp, it: &Value, kind: u8, a: Vec<Value>| -> Res<Value> {
            let r = match kind {
                0 if matches!(it, Value::Obj(o) if matches!(o.borrow().kind, Kind::Iter(_))) => {
                    let v = i.iter_next(it)?;
                    let done = v.is_none();
                    (v.unwrap_or(Value::Undefined), done)
                }
                _ => {
                    let f = i.get(it, ["next", "throw", "return"][kind as usize])?;
                    let r = if kind != 0 && matches!(f, Value::Undefined | Value::Null) {
                        if kind == 1 {
                            i.iter_close(it)?;
                            return i.throw("TypeError", "the iterator has no throw method");
                        }
                        result_obj(i, a.into_iter().next().unwrap_or(Value::Undefined), true)
                    } else {
                        i.call(&f, it.clone(), a)?
                    };
                    if !matches!(r, Value::Obj(_)) {
                        return i.throw("TypeError", "the iterator's result isn't an object");
                    }
                    let done = Interp::truthy(&i.get(&r, "done")?);
                    (i.get(&r, "value")?, done)
                }
            };
            let (v, done) = r;
            let (p, _) = i.new_promise();
            let (p1, it) = (p.clone(), it.clone());
            i.when_settled(v, move |i, r| match r {
                Input::Throw(e) => {
                    if !done && kind != 2 {
                        let _ = i.iter_close(&it);
                    }
                    i.reject_promise(&p1, e)
                }
                Input::Next(v) => {
                    let r = result_obj(i, v, done);
                    i.resolve_promise(&p1, r)
                }
                _ => {}
            });
            Ok(p)
        };
        let w = self.obj(Kind::Plain);
        for (kind, name) in ["next", "throw", "return"].into_iter().enumerate() {
            let it = sync.clone();
            let f = self.native(move |i, _t, a| {
                let r = step(i, &it, kind as u8, a);
                r.or_else(|e| {
                    let (p, _) = i.new_promise();
                    i.reject_promise(&p, e);
                    Ok(p)
                })
            });
            if let Value::Obj(o) = &w {
                o.borrow_mut().set_own(name, f);
            }
        }
        Ok(w)
    }

    /// One step of `yield*`: passes on what the generator was sent (`mode` false: next,
    /// true: return, null: throw) to the iterator it goes through. The result, and the
    /// mode again (3 when the iterator has no `return`).
    fn delegate(&mut self, it: &Value, mode: Value, v: Value) -> Res<(Value, Value)> {
        if let Value::Obj(o) = it {
            if matches!(mode, Value::Bool(false)) {
                if matches!(o.borrow().kind, Kind::Iter(_)) {
                    let v = self.iter_next(it)?;
                    let done = v.is_none();
                    return Ok((mode, result_obj(self, v.unwrap_or(Value::Undefined), done)));
                }
                if matches!(&o.borrow().kind, Kind::Generator(st) if !st.borrow().is_async) {
                    let r = self.gen_resume(it, 0, v)?;
                    return Ok((mode, r));
                }
            }
        }
        let ours = matches!(it, Value::Obj(o) if matches!(o.borrow().kind, Kind::Iter(_)));
        let name = match mode {
            Value::Null => "throw",
            Value::Bool(true) => "return",
            _ => "next",
        };
        let f = if ours { Value::Undefined } else { self.get(it, name)? };
        if matches!(f, Value::Undefined | Value::Null) {
            if name == "return" {
                return Ok((Value::Num(3.0), v));
            }
            if name == "throw" {
                self.iter_close(it)?;
                return self.throw("TypeError", "the iterator has no throw method");
            }
        }
        let r = self.call(&f, it.clone(), vec![v])?;
        Ok((mode, r))
    }

    fn get_iter(&mut self, v: Value) -> Res<Value> {
        let list = match &v {
            Value::Str(s) => Some(s.chars().map(|c| Value::Str(c.to_string().into())).collect()),
            Value::Obj(o) => {
                // (A subclass can bring its own iterator: those are asked below.)
                let plain = |p: &Obj| o.borrow().proto().as_ref().is_some_and(|q| Rc::ptr_eq(p, q));
                match &o.borrow().kind {
                    Kind::Array(_) if plain(&self.array_proto) => return Ok(self.obj(Kind::Iter(IterState::Array(o.clone(), 0, Part::Values)))),
                    Kind::Typed(t) if !t.data_view => Some(t.value_list()),
                    // One of our own iterators.
                    Kind::Iter(_) => return Ok(v.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(l) = list {
            return Ok(self.obj(Kind::Iter(IterState::List(l, 0))));
        }
        if matches!(v, Value::Undefined | Value::Null) {
            return self.throw("TypeError", &format!("{v:?} is not iterable"));
        }
        if let Value::Obj(o) = &v {
            let part = match &o.borrow().kind {
                Kind::Set(_) if o.borrow().proto().as_ref().is_some_and(|p| Rc::ptr_eq(p, &self.set_proto)) => Some(Part::Values),
                Kind::Map(_) if o.borrow().proto().as_ref().is_some_and(|p| Rc::ptr_eq(p, &self.map_proto)) => Some(Part::Entries),
                _ => None,
            };
            if let Some(state) = part.and_then(|p| table_iter(o, p)) {
                return Ok(self.obj(Kind::Iter(state)));
            }
        }
        let f = self.get(&v, SYM_ITERATOR)?;
        if !Interp::is_callable(&f) {
            // An iterator itself, or an array-like.
            if Interp::is_callable(&self.get(&v, "next")?) {
                return Ok(v);
            }
            let items = self.iterate(&v)?;
            return Ok(self.obj(Kind::Iter(IterState::List(items, 0))));
        }
        let it = self.call(&f, v, vec![])?;
        if !matches!(it, Value::Obj(_)) {
            return self.throw("TypeError", "the iterator isn't an object");
        }
        Ok(it)
    }

    /// The iterator's next value, or None when it's done.
    pub(crate) fn iter_next(&mut self, it: &Value) -> Res<Option<Value>> {
        let Value::Obj(o) = it else { return Ok(None) };
        let list = match &o.borrow().kind {
            Kind::Iter(IterState::Array(a, ..)) if a.borrow().live => Some(Value::Obj(a.clone())),
            _ => None,
        };
        if let Some(l) = list {
            self.freshen(&l);
        }
        let pair = {
            let mut b = o.borrow_mut();
            match &mut b.kind {
                Kind::Iter(IterState::Array(a, i, part)) => {
                    let v = match &a.borrow().kind {
                        Kind::Array(items) => items.get(*i).cloned(),
                        _ => None,
                    };
                    let Some(v) = v else {
                        // (Once done, done for good.)
                        *i = usize::MAX;
                        return Ok(None);
                    };
                    let at = Value::Num(*i as f64);
                    *i += 1;
                    match part {
                        Part::Values => return Ok(Some(v)),
                        Part::Keys => return Ok(Some(at)),
                        Part::Entries => Some((at, v)),
                    }
                }
                Kind::Iter(IterState::Table(t, at, part)) => {
                    let e = match &t.borrow().kind {
                        Kind::Map(t) => t.next(at).cloned(),
                        Kind::Set(t) => t.next(at).map(|e| (e.0.clone(), e.0.clone())),
                        _ => None,
                    };
                    let Some((k, v)) = e else { return Ok(None) };
                    match part {
                        Part::Values => return Ok(Some(v)),
                        Part::Keys => return Ok(Some(k)),
                        Part::Entries => Some((k, v)),
                    }
                }
                Kind::Iter(IterState::List(l, i)) => {
                    let v = l.get(*i).cloned();
                    if v.is_some() {
                        *i += 1;
                    }
                    return Ok(v);
                }
                _ => None,
            }
        };
        if let Some((k, v)) = pair {
            return Ok(Some(self.array(vec![k, v])));
        }
        let is_gen = matches!(&o.borrow().kind, Kind::Generator(st) if !st.borrow().is_async);
        let r = if is_gen {
            match self.gen_step(it, 0, Value::Undefined)? {
                Step::Yield(v) => return Ok(Some(v)),
                Step::Done(_) => return Ok(None),
                Step::Result(r) => r,
            }
        } else {
            let next = self.get(it, "next")?;
            self.call(&next, it.clone(), vec![])?
        };
        if !matches!(r, Value::Obj(_)) {
            return self.throw("TypeError", "the iterator's result isn't an object");
        }
        if Interp::truthy(&self.get(&r, "done")?) {
            return Ok(None);
        }
        Ok(Some(self.get(&r, "value")?))
    }

    fn iter_close(&mut self, it: &Value) -> Res<()> {
        let Value::Obj(o) = it else { return Ok(()) };
        if matches!(o.borrow().kind, Kind::Iter(_)) {
            return Ok(());
        }
        let ret = self.get(it, "return")?;
        if matches!(ret, Value::Undefined | Value::Null) {
            return Ok(());
        }
        match self.call(&ret, it.clone(), vec![])? {
            Value::Obj(_) => Ok(()),
            _ => self.throw("TypeError", "the iterator's result isn't an object"),
        }
    }

    /// `for (k in v)`: own enumerable keys, then inherited ones (not the built-in prototypes').
    fn for_in_keys(&mut self, v: &Value) -> Res<Vec<Value>> {
        Ok(match v {
            Value::Obj(_) if Interp::proxy_parts(v).is_some() => self.enumerable_keys_of(v)?.into_iter().map(|s| Value::Str(s.into())).collect(),
            Value::Obj(o) => {
                let base = |p: &Obj| [&self.object_proto, &self.array_proto, &self.function_proto].iter().any(|b| Rc::ptr_eq(b, p));
                if o.borrow().proto().as_ref().is_none_or(base) {
                    return Ok(o.borrow().key_values());
                }
                let mut keys = o.borrow().own_keys();
                let mut cur = o.borrow().proto().clone();
                while let Some(p) = cur {
                    if base(&p) {
                        break;
                    }
                    for k in p.borrow().own_keys() {
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                    cur = p.borrow().proto().clone();
                }
                keys.into_iter().map(|s| Value::Str(s.into())).collect()
            }
            Value::Str(s) => (0..s.chars().count()).map(|i| Value::Str(i.to_string().into())).collect(),
            _ => Vec::new(),
        })
    }
}

/// Adds a getter or setter to `o`'s accessor property `k`.
fn define_accessor(o: &Obj, k: &str, f: Value, getter: bool, enumerable: bool) {
    let old = o.borrow().get_own(k).cloned();
    let (mut g, mut s) = match old {
        Some(Slot::Accessor(a)) => (a.get.clone().map(Value::Obj), a.set.clone().map(Value::Obj)),
        _ => (None, None),
    };
    if getter {
        g = Some(f);
    } else {
        s = Some(f);
    }
    let mut b = o.borrow_mut();
    b.set_slot(k, Slot::accessor(g, s));
    if !enumerable {
        b.set_enumerable(k, false);
    }
}

/// Compares strings by UTF-16 code units, as JavaScript does.
pub fn str_cmp(x: &str, y: &str) -> std::cmp::Ordering {
    // UTF-8 order matches code-point order, which only differs from UTF-16
    // order between astral characters and U+E000..U+FFFF.
    let astral = |s: &str| s.bytes().any(|b| b >= 0xF0);
    if astral(x) || astral(y) {
        x.encode_utf16().cmp(y.encode_utf16())
    } else {
        x.cmp(y)
    }
}
