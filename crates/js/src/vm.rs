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
use crate::jsstr::JsStr;
use crate::interp::{num_to_string, string_at, to_i32, Callable, Interp, Kind, Obj, Object, Res, Slot, Value};
use crate::promise::{PState, SYM_ITERATOR};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A heap environment: the captured variables of a function or block.
pub struct Env {
    pub vars: RefCell<Vec<Value>>,
    pub parent: Option<Rc<Env>>,
}

impl Env {
    pub fn new(n: u32, parent: Option<Rc<Env>>) -> Self {
        Env { vars: RefCell::new(vec![Value::Undefined; n as usize]), parent }
    }
}

/// A function made from compiled code.
pub struct Closure {
    pub code: Rc<Code>,
    pub env: Option<Rc<Env>>,
    /// The parent class, for `super` in methods and constructors.
    pub sup: Option<Box<Value>>,
}

struct Handler {
    pc: u32,
    sp: usize,
    env: Option<Rc<Env>>,
}

pub struct Frame {
    code: Rc<Code>,
    pc: usize,
    /// Where the arguments start in the stack (this and the function are just below).
    bp: usize,
    argc: usize,
    /// Where the locals start (after the arguments).
    lp: usize,
    env: Option<Rc<Env>>,
    // `this` and the function itself are on the stack at bp - 2 and bp - 1.
    handlers: Vec<Handler>,
    /// A `new` call: an object it returns replaces `this`.
    construct: bool,
    /// `new.target` when it isn't the function itself (`Reflect.construct`, `super()`).
    new_target: Value,
}

/// A frame that's waiting: a generator between `next()`s, an async function
/// at an `await`, a module linked but not yet run.
pub struct Suspended {
    frame: Frame,
    stack: Vec<Value>,
}

pub struct GenState {
    susp: Option<Suspended>,
    started: bool,
    running: bool,
    is_async: bool,
}

impl GenState {
    pub fn is_async(&self) -> bool {
        self.is_async
    }
}

/// The VM's own iterators over built-in collections.
pub enum IterState {
    /// An array, live (it sees items added while it runs).
    Array(Obj, usize),
    /// A snapshot (string characters, Set and Map entries, `for in` keys).
    List(Vec<Value>, usize),
}

pub(crate) enum Exit {
    Return(Value),
    Yield(Value),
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
/// A global variable's inline cache marks a `let`/`const` binding's position with this bit.
const IC_LEX: u32 = 1 << 31;

#[inline]
fn cstr(code: &Code, i: u32) -> &Rc<str> {
    match &code.consts[i as usize] {
        Value::Str(s) => s.as_rc(),
        _ => unreachable!("a name constant"),
    }
}

/// The own data property `k` of a plain object (or its prototype), using the cache.
#[inline]
fn fast_get(o: &Obj, k: &str, ic: &Cell<u32>) -> Option<Value> {
    let b = o.borrow();
    match &b.kind {
        Kind::Plain | Kind::Error | Kind::Function(_) => {}
        // An array's length, and its methods (index keys take the slow path).
        Kind::Array(_) if b.live => return None,
        Kind::Array(a) => {
            if k == "length" {
                return Some(Value::Num(a.len() as f64));
            }
            if k.as_bytes().first().is_none_or(|c| c.is_ascii_digit()) {
                return None;
            }
        }
        _ => return None,
    }
    if let Some(i) = b.find(k, ic.get()) {
        ic.set(i as u32);
        return match b.slot_at(i) {
            Slot::Data(v) => Some(v.clone()),
            Slot::Accessor(Some(g), _) => plain_getter(g),
            _ => None,
        };
    }
    if matches!(b.kind, Kind::Function(_)) {
        return None;
    }
    let p = b.proto.as_ref()?.borrow();
    let i = p.find(k, ic.get())?;
    ic.set(i as u32);
    match p.slot_at(i) {
        Slot::Data(v) => Some(v.clone()),
        _ => None,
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
    let v = env_at(&c.env, d)?.vars.try_borrow().ok()?.get(i as usize)?.clone();
    Some(v)
}

fn env_at(env: &Option<Rc<Env>>, depth: u32) -> Option<&Rc<Env>> {
    let mut e = env.as_ref()?;
    for _ in 0..depth {
        e = e.parent.as_ref()?;
    }
    Some(e)
}

/// `name`, `length` and `prototype` of a compiled function, made when first read.
pub(crate) fn lazy_function_prop(i: &Interp, o: &Obj, k: &str) -> Option<Value> {
    if !matches!(k, "prototype" | "name" | "length") {
        return None;
    }
    let (name, nparams, wants_proto) = match &o.borrow().kind {
        Kind::Function(Callable::Closure(c)) => (c.code.name.clone(), c.code.nparams, !c.code.arrow && !c.code.method),
        // Built-in functions: a length (their arity isn't recorded) and an empty name if they have none.
        Kind::Function(Callable::Native(_)) if k != "prototype" => (Some("".into()), 0, false),
        _ => return None,
    };
    let v = match k {
        "name" => Value::Str((name.unwrap_or_else(|| "".into())).into()),
        "length" => Value::Num(nparams as f64),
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
                Some(Slot::Accessor(Some(g), _)) => return self.call(&Value::Obj(g), this.clone(), vec![]),
                Some(Slot::Accessor(None, _)) => return Ok(Value::Undefined),
                None => {}
            }
            let next = o.borrow().proto.clone();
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
                Some(Slot::Accessor(Some(_), Some(s))) | Some(Slot::Accessor(None, Some(s))) => {
                    self.call(&Value::Obj(s), this.clone(), vec![v])?;
                    return Ok(());
                }
                Some(Slot::Accessor(_, None)) => return Ok(()),
                Some(Slot::Data(_)) => break,
                None => {}
            }
            let next = o.borrow().proto.clone();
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

    fn take_stack(&mut self) -> Vec<Value> {
        self.stack_pool.pop().unwrap_or_else(|| Vec::with_capacity(64))
    }

    fn give_stack(&mut self, mut s: Vec<Value>) {
        if self.stack_pool.len() < 16 && s.capacity() <= 1 << 16 {
            s.clear();
            self.stack_pool.push(s);
        }
    }

    #[inline]
    fn enter(&mut self, code: &Code) {
        self.frames += 1;
        self.call_stack.push(code);
        // A function runs with the globals of the realm it was made in.
        let r = code.realm.get();
        if r != self.realm {
            self.switch_realm(r);
        }
    }

    #[inline]
    fn leave(&mut self) {
        self.frames = self.frames.saturating_sub(1);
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
    /// as `this` below it) whose function is compiled and plain: rewrites the stack
    /// to a direct call of that function and gives the new argument count. None
    /// (the stack untouched) for anything else.
    fn unwrap_call_apply(&self, stack: &mut Vec<Value>, fpos: usize, argc: usize) -> Option<usize> {
        let Value::Obj(callee) = &stack[fpos] else { return None };
        let apply = if self.fn_call.as_ref().is_some_and(|c| Rc::ptr_eq(c, callee)) {
            false
        } else if self.fn_apply.as_ref().is_some_and(|c| Rc::ptr_eq(c, callee)) {
            true
        } else {
            return None;
        };
        let plain = match &stack[fpos - 1] {
            Value::Obj(o) => matches!(&o.borrow().kind, Kind::Function(Callable::Closure(c)) if !c.code.is_gen && !c.code.is_async && !c.code.class_ctor),
            _ => false,
        };
        if !plain {
            return None;
        }
        if apply {
            let items = match stack.get(fpos + 2).filter(|_| argc >= 2) {
                None | Some(Value::Undefined | Value::Null) => Vec::new(),
                Some(Value::Obj(o)) if Interp::proxy_parts(&stack[fpos + 2]).is_none() => match &o.borrow().kind {
                    Kind::Array(a) => a.clone(),
                    _ => return None,
                },
                _ => return None,
            };
            let this = if argc >= 1 { stack[fpos + 1].clone() } else { Value::Undefined };
            stack.truncate(fpos + 1);
            stack.swap(fpos - 1, fpos);
            stack[fpos - 1] = this;
            let n = items.len();
            stack.extend(items);
            return Some(n);
        }
        let this = if argc >= 1 { stack.remove(fpos + 1) } else { Value::Undefined };
        stack.swap(fpos - 1, fpos);
        stack[fpos - 1] = this;
        Some(argc.saturating_sub(1))
    }

    /// A frame for `code` whose arguments are already on the stack at `bp`.
    #[allow(clippy::too_many_arguments)]
    /// `nullish_this`: `this` (at bp - 2) is undefined or null.
    fn make_frame(&self, stack: &mut Vec<Value>, code: Rc<Code>, env: Option<Rc<Env>>, nullish_this: bool, bp: usize, argc: usize, construct: bool) -> Frame {
        if nullish_this && !code.strict && !code.arrow {
            let r = code.realm.get();
            let g = if r == self.realm { self.global_obj.clone() } else { self.realms[r as usize].0.clone() };
            stack[bp - 2] = Value::Obj(g);
        }
        let lp = bp + argc;
        let need = lp + code.nlocals as usize;
        if stack.len() <= need {
            stack.reserve(need - stack.len());
            while stack.len() < need {
                stack.push(Value::Undefined);
            }
        } else {
            stack.truncate(need);
        }
        let env = if code.has_env { Some(Rc::new(Env::new(code.env_size, env))) } else { env };
        Frame { code, pc: 0, bp, argc, lp, env, handlers: Vec::new(), construct, new_target: Value::Undefined }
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
        let mut stack = self.take_stack();
        stack.push(this.clone());
        stack.push(Value::Undefined);
        let frame = self.make_frame(&mut stack, code, None, matches!(this, Value::Undefined | Value::Null), 2, 0, false);
        match self.execute(stack, frame, Input::Start)? {
            Exit::Return(v) => Ok(v),
            _ => Ok(Value::Undefined),
        }
    }

    /// Calls a compiled function (from Rust: a native, a timer, an event).
    pub(crate) fn call_closure(&mut self, f: &Value, this: Value, args: Vec<Value>, construct: bool) -> Res<Value> {
        self.call_closure_as(f, this, args, construct, Value::Undefined)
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
        let mut stack = if code.is_gen || code.is_async { Vec::with_capacity(16) } else { self.take_stack() };
        stack.push(this.clone());
        stack.push(f.clone());
        let argc = args.len();
        stack.extend(args);
        let mut frame = self.make_frame(&mut stack, code.clone(), env, matches!(this, Value::Undefined | Value::Null), 2, argc, construct);
        frame.new_target = new_target;
        if code.is_gen {
            let st = GenState { susp: Some(Suspended { frame, stack }), started: false, running: false, is_async: code.is_async };
            let g = self.obj(Kind::Generator(Rc::new(RefCell::new(st))));
            if let Value::Obj(o) = &g {
                o.borrow_mut().proto = Some(self.generator_proto.clone());
            }
            return Ok(g);
        }
        if code.is_async {
            let (p, _) = self.new_promise();
            let _ = &code;
            self.drive_async(Suspended { frame, stack }, Input::Start, p.clone());
            return Ok(p);
        }
        match self.execute(stack, frame, Input::Start)? {
            Exit::Return(v) => Ok(v),
            _ => Ok(Value::Undefined),
        }
    }

    /// Runs (or resumes) an async function's frame; settles `p` when it ends.
    pub(crate) fn drive_async(&mut self, s: Suspended, input: Input, p: Value) {
        match self.execute(s.stack, s.frame, input) {
            Ok(Exit::Return(v)) => self.resolve_promise(&p, v),
            Err(e) => self.reject_promise(&p, e),
            Ok(Exit::Await(v, s)) => {
                let awaited = self.promise_resolve(v);
                let cell = Rc::new(RefCell::new(Some(s)));
                let (c1, p1) = (cell.clone(), p.clone());
                let on_ok = self.native(move |i, _t, a| {
                    if let Some(s) = c1.borrow_mut().take() {
                        i.drive_async(s, Input::Next(a.into_iter().next().unwrap_or(Value::Undefined)), p1.clone());
                    }
                    Ok(Value::Undefined)
                });
                let on_err = self.native(move |i, _t, a| {
                    if let Some(s) = cell.borrow_mut().take() {
                        i.drive_async(s, Input::Throw(a.into_iter().next().unwrap_or(Value::Undefined)), p.clone());
                    }
                    Ok(Value::Undefined)
                });
                self.then_promise(&awaited, on_ok, on_err);
            }
            Ok(Exit::InitDone(s)) => self.drive_async(s, Input::Start, p),
            Ok(Exit::Yield(_)) => self.resolve_promise(&p, Value::Undefined),
        }
    }

    /// `gen.next(v)` / `gen.throw(e)` / `gen.return(v)` (`kind` 0, 1, 2).
    pub(crate) fn gen_resume(&mut self, g: &Value, kind: u8, v: Value) -> Res<Value> {
        let Value::Obj(o) = g else {
            return self.throw("TypeError", "not a generator");
        };
        let st = match &o.borrow().kind {
            Kind::Generator(st) => st.clone(),
            _ => return self.throw("TypeError", "not a generator"),
        };
        if st.borrow().running {
            return self.throw("TypeError", "the generator is already running");
        }
        let susp = st.borrow_mut().susp.take();
        let Some(mut susp) = susp else {
            return match kind {
                1 => Err(v),
                2 => Ok(result_obj(self, v, true)),
                _ => Ok(result_obj(self, Value::Undefined, true)),
            };
        };
        let started = std::mem::replace(&mut st.borrow_mut().started, true);
        let input = match kind {
            // return() before the first next() finishes without running the body.
            2 if !started => return Ok(result_obj(self, v, true)),
            2 => Input::Resume(v, true),
            1 => Input::Throw(v),
            _ if started => Input::Resume(v, false),
            _ => Input::Start,
        };
        st.borrow_mut().running = true;
        // The generator's frame runs on its own stack; it comes back on `yield`.
        let stack = std::mem::take(&mut susp.stack);
        let r = self.execute_gen(stack, susp.frame, input);
        let mut b = st.borrow_mut();
        b.running = false;
        match r {
            Ok((Exit::Yield(y), s)) => {
                b.susp = s;
                drop(b);
                Ok(result_obj(self, y, false))
            }
            Ok((Exit::Return(r), _)) => {
                drop(b);
                Ok(result_obj(self, r, true))
            }
            Ok(_) => {
                drop(b);
                Ok(result_obj(self, Value::Undefined, true))
            }
            Err(e) => Err(e),
        }
    }

    /// Like [`execute`](Self::execute), keeping the frame when it yields.
    fn execute_gen(&mut self, stack: Vec<Value>, frame: Frame, input: Input) -> Res<(Exit, Option<Suspended>)> {
        self.yielded = None;
        let r = self.execute(stack, frame, input)?;
        Ok((r, self.yielded.take()))
    }

    // ------------------------------------------------------------ modules

    /// A module's top-level frame, run up to its `InitDone` (functions hoisted).
    pub(crate) fn module_frame(&mut self, code: Rc<Code>) -> Res<(Suspended, Rc<Env>)> {
        let mut stack = Vec::with_capacity(32);
        stack.push(Value::Undefined);
        stack.push(Value::Undefined);
        let frame = self.make_frame(&mut stack, code, None, true, 2, 0, false);
        let env = frame.env.clone().expect("a module environment");
        match self.execute(stack, frame, Input::Start)? {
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

    pub(crate) fn execute(&mut self, mut stack: Vec<Value>, mut f: Frame, input: Input) -> Res<Exit> {
        let mut frames: Vec<Frame> = Vec::new();
        self.enter(&f.code);
        // A call from native code (a callback, a getter) counts against the budget too.
        self.steps += 1;
        if self.steps > self.max_steps {
            self.leave();
            return Err(self.error("RangeError", "the script ran too long and was stopped"));
        }
        // SAFETY: `f` (or the frame it's in) holds the code for as long as it runs here;
        // `code` changes whenever `f` does.
        let mut code: &Code = unsafe { &*Rc::as_ptr(&f.code) };
        // The running function's instructions, read without a bounds check: every
        // function ends in a Return and every jump lands inside it.
        let mut ops: *const Op = code.ops.as_ptr();
        let mut pc = f.pc;
        let mut pending = None;
        match input {
            Input::Start => {}
            Input::Next(v) => stack.push(v),
            Input::Throw(e) => pending = Some(e),
            Input::Resume(v, ret) => {
                stack.push(v);
                stack.push(Value::Bool(ret));
            }
        }
        let frame_limit = self.max_depth.saturating_mul(16).max(1000);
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
                    macro_rules! pop {
                        () => {
                            stack.pop().unwrap_or(Value::Undefined)
                        };
                    }
                    macro_rules! top {
                        () => {
                            stack.last_mut().expect("an operand")
                        };
                    }
                    // Numbers take the fast path; anything else becomes a Number or a
                    // BigInt first (two BigInts use BigInt arithmetic).
                    // The two numbers on top of the stack, if they are numbers.
                    macro_rules! nums2 {
                        () => {{
                            let n = stack.len();
                            match (stack.get(n.wrapping_sub(2)), stack.get(n.wrapping_sub(1))) {
                                (Some(Value::Num(x)), Some(Value::Num(y))) => Some((*x, *y)),
                                _ => None,
                            }
                        }};
                    }
                    // Replaces the two numbers on top (just checked by nums2!) with one value.
                    macro_rules! put2 {
                        ($v:expr) => {{
                            let v: Value = $v;
                            let n = stack.len();
                            // SAFETY: both slots hold numbers, which need no drop.
                            unsafe {
                                stack.set_len(n - 1);
                                std::ptr::write(stack.as_mut_ptr().add(n - 2), v);
                            }
                        }};
                    }
                    macro_rules! num2 {
                        ($op:expr, $a:ident, $b:ident, $body:expr) => {{
                            if let Some(($a, $b)) = nums2!() {
                                put2!(Value::Num($body));
                                continue;
                            }
                            let rb = pop!();
                            let ra = pop!();
                            let r = match (&ra, &rb) {
                                (Value::Num(x), Value::Num(y)) => {
                                    let ($a, $b) = (*x, *y);
                                    Value::Num($body)
                                }
                                _ => match (tri!(self.to_numeric(&ra)), tri!(self.to_numeric(&rb))) {
                                    (Value::Num($a), Value::Num($b)) => Value::Num($body),
                                    (x, y) => tri!(self.big_op($op, &x, &y)),
                                },
                            };
                            stack.push(r);
                        }};
                    }
                    macro_rules! int2 {
                        ($op:expr, $a:ident, $b:ident, $body:expr) => {{
                            if let Some((x, y)) = nums2!() {
                                let ($a, $b) = (to_i32(x), to_i32(y));
                                put2!(Value::Num($body));
                                continue;
                            }
                            let rb = pop!();
                            let ra = pop!();
                            let r = match (&ra, &rb) {
                                (Value::Num(x), Value::Num(y)) => {
                                    let ($a, $b) = (to_i32(*x), to_i32(*y));
                                    Value::Num($body)
                                }
                                _ => match (tri!(self.to_numeric(&ra)), tri!(self.to_numeric(&rb))) {
                                    (Value::Num(x), Value::Num(y)) => {
                                        let ($a, $b) = (to_i32(x), to_i32(y));
                                        Value::Num($body)
                                    }
                                    (x, y) => tri!(self.big_op($op, &x, &y)),
                                },
                            };
                            stack.push(r);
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
                            let to = $to as usize;
                            if to < pc {
                                tick!();
                            }
                            pc = to
                        }};
                    }
                    // A comparison and the conditional jump after it, taken together:
                    // the boolean never goes onto the stack.
                    macro_rules! branch {
                        ($b:expr) => {{
                            let b: bool = $b;
                            debug_assert!(pc < code.ops.len());
                            // SAFETY: a comparison is never a function's last instruction.
                            match Some(unsafe { &*ops.add(pc) }) {
                                Some(Op::JumpIfFalse(to)) => {
                                    if b {
                                        pc += 1
                                    } else {
                                        jump!(*to)
                                    }
                                }
                                Some(Op::JumpIfTrue(to)) => {
                                    if b {
                                        jump!(*to)
                                    } else {
                                        pc += 1
                                    }
                                }
                                _ => stack.push(Value::Bool(b)),
                            }
                        }};
                    }
                    macro_rules! cmp {
                        ($test:expr) => {{
                            let t: fn(std::cmp::Ordering) -> bool = $test;
                            if let Some((x, y)) = nums2!() {
                                let n = stack.len();
                                // SAFETY: both slots hold numbers, which need no drop.
                                unsafe { stack.set_len(n - 2) };
                                branch!(x.partial_cmp(&y).map(t).unwrap_or(false));
                                continue;
                            }
                            let rb = pop!();
                            let ra = pop!();
                            let r = match (&ra, &rb) {
                                (Value::Num(x), Value::Num(y)) => x.partial_cmp(y),
                                (Value::Str(x), Value::Str(y)) => Some(str_cmp(x, y)),
                                _ => tri!(self.compare(&ra, &rb)),
                            };
                            branch!(r.map(t).unwrap_or(false));
                        }};
                    }
                    debug_assert!(pc < code.ops.len());
                    // SAFETY: see `ops` above.
                    let op = unsafe { *ops.add(pc) };
                    pc += 1;
                    match op {
                        Op::Nop => {}
                        Op::Undef => stack.push(Value::Undefined),
                        Op::Null => stack.push(Value::Null),
                        Op::True => stack.push(Value::Bool(true)),
                        Op::False => stack.push(Value::Bool(false)),
                        Op::Int(n) => stack.push(Value::Num(n as f64)),
                        Op::Const(c) => stack.push(code.consts[c as usize].clone()),
                        Op::Pop => {
                            stack.pop();
                        }
                        Op::Dup => {
                            let v = top!().clone();
                            stack.push(v);
                        }
                        Op::Dup2 => {
                            let n = stack.len();
                            let (a, b) = (stack[n - 2].clone(), stack[n - 1].clone());
                            stack.push(a);
                            stack.push(b);
                        }
                        Op::Swap => {
                            let n = stack.len();
                            stack.swap(n - 1, n - 2);
                        }
                        Op::Over => {
                            let v = stack[stack.len() - 2].clone();
                            stack.push(v);
                        }
                        Op::Rot3 => {
                            let n = stack.len();
                            stack[n - 3..].rotate_left(1);
                        }
                        Op::Nip => {
                            let v = pop!();
                            *top!() = v;
                        }
                        Op::IncLocal(i, d) => {
                            let slot = f.lp + i as usize;
                            match &mut stack[slot] {
                                Value::Num(n) => *n += d as f64,
                                v => {
                                    let v = v.clone();
                                    stack[slot] = match tri!(self.to_numeric(&v)) {
                                        Value::BigInt(b) => Value::BigInt(Rc::new(b.add(&crate::bigint::BigInt::from_i64(d as i64)).unwrap_or_default())),
                                        n => Value::Num(tri!(self.to_number(&n)) + d as f64),
                                    };
                                }
                            }
                        }
                        Op::GetLocal(i) => stack.push(stack[f.lp + i as usize].clone()),
                        Op::SetLocal(i) => {
                            let v = top!().clone();
                            stack[f.lp + i as usize] = v;
                        }
                        Op::PutLocal(i) => {
                            let v = pop!();
                            stack[f.lp + i as usize] = v;
                        }
                        Op::GetEnv(d, i) => {
                            let v = match env_at(&f.env, d) {
                                Some(e) => e.vars.borrow()[i as usize].clone(),
                                None => break 'inner self.error("ReferenceError", "a variable's environment is missing"),
                            };
                            stack.push(v);
                        }
                        Op::SetEnv(d, i) | Op::PutEnv(d, i) => {
                            let v = if matches!(op, Op::PutEnv(..)) { pop!() } else { top!().clone() };
                            match env_at(&f.env, d) {
                                Some(e) => e.vars.borrow_mut()[i as usize] = v,
                                None => break 'inner self.error("ReferenceError", "a variable's environment is missing"),
                            }
                        }
                        Op::GetGlobal(k, ic) => {
                            let v = tri!(self.get_global(cstr(code, k), &code.ics[ic as usize..ic as usize + 2]));
                            stack.push(v);
                        }
                        Op::SetGlobal(k, ic) => {
                            let v = top!().clone();
                            tri!(self.set_global(cstr(code, k), v, &code.ics[ic as usize..ic as usize + 2]));
                        }
                        Op::PutGlobal(k, ic) => {
                            let v = pop!();
                            tri!(self.set_global(cstr(code, k), v, &code.ics[ic as usize..ic as usize + 2]));
                        }
                        Op::TypeofGlobal(k) => {
                            let k = cstr(code, k);
                            let v = if self.global_lex.borrow().get_own(k).is_some() || self.has_property(&self.global_obj.clone(), k) {
                                let v = tri!(self.get_global(k, &[Cell::new(0), Cell::new(u32::MAX)]));
                                Interp::typeof_(&v)
                            } else {
                                "undefined"
                            };
                            stack.push(Value::Str(v.into()));
                        }
                        Op::DeclareLex(k, constant) => {
                            let v = pop!();
                            let k = cstr(code, k);
                            let mut lex = self.global_lex.borrow_mut();
                            lex.set_own_rc(k, v, 0);
                            lex.set_readonly(k, constant);
                        }
                        Op::DeclareVar(k) => {
                            let k = cstr(code, k);
                            if self.global_lex.borrow().get_own(k).is_none() && self.global_obj.borrow().get_own(k).is_none() {
                                self.global_obj.borrow_mut().set_own_rc(k, Value::Undefined, 0);
                            }
                        }
                        Op::ConstAssign(k) => break 'inner self.error("TypeError", &format!("assignment to constant '{}'", cstr(code, k))),
                        Op::PushEnv(n) => f.env = Some(Rc::new(Env::new(n, f.env.take()))),
                        Op::PopEnv => f.env = f.env.take().and_then(|e| e.parent.clone()),
                        Op::CloneEnv => {
                            if let Some(e) = &f.env {
                                let copy = Env { vars: RefCell::new(e.vars.borrow().clone()), parent: e.parent.clone() };
                                f.env = Some(Rc::new(copy));
                            }
                        }
                        Op::WithGet(k, skip) => {
                            let w = pop!();
                            let k = cstr(code, k);
                            if tri!(self.has(&w, k)) {
                                let v = tri!(self.get(&w, k));
                                stack.push(v);
                                pc += skip as usize;
                            }
                        }
                        Op::WithSet(k, flags) => {
                            let w = pop!();
                            let k = cstr(code, k);
                            if tri!(self.has(&w, k)) {
                                let v = top!().clone();
                                tri!(self.set(&w, k, v));
                                if flags & 0x8000_0000 != 0 {
                                    stack.pop();
                                }
                                pc += (flags & 0x7fff_ffff) as usize;
                            }
                        }
                        Op::GetProp(k, ic) => {
                            let key = cstr(code, k);
                            let cell = &code.ics[ic as usize];
                            let fast = match stack.last() {
                                Some(Value::Obj(o)) => fast_get(o, key, cell),
                                Some(Value::Str(s)) if &**key == "length" => Some(Value::Num(s.utf16_len() as f64)),
                                _ => None,
                            };
                            let v = match fast {
                                Some(v) => v,
                                None => {
                                    let o = pop!();
                                    let v = tri!(self.get_hint(&o, key, Some(cell)));
                                    stack.push(v);
                                    continue;
                                }
                            };
                            *top!() = v;
                        }
                        Op::GetMethod(k, ic) => {
                            let key = cstr(code, k);
                            let cell = &code.ics[ic as usize];
                            let fast = match stack.last() {
                                Some(Value::Obj(o)) => fast_get(o, key, cell),
                                _ => None,
                            };
                            let v = match fast {
                                Some(v) => v,
                                None => {
                                    let o = top!().clone();
                                    tri!(self.get_hint(&o, key, Some(cell)))
                                }
                            };
                            stack.push(v);
                        }
                        Op::PutProp(k, ic) => {
                            let v = pop!();
                            let o = pop!();
                            self.set_refused = false;
                            tri!(self.set_hint(&o, cstr(code, k), v, Some(&code.ics[ic as usize])));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.error("TypeError", "can't assign to a read-only property or a frozen object");
                                }
                            }
                        }
                        Op::GetLocalProp(l, k, ic) => {
                            let key = cstr(code, k);
                            let cell = &code.ics[ic as usize];
                            let slot = f.lp + l as usize;
                            let fast = match &stack[slot] {
                                Value::Obj(o) => fast_get(o, key, cell),
                                _ => None,
                            };
                            let v = match fast {
                                Some(v) => v,
                                None => {
                                    let o = stack[slot].clone();
                                    tri!(self.get_hint(&o, key, Some(cell)))
                                }
                            };
                            stack.push(v);
                        }
                        Op::SetProp(k, ic) => {
                            let v = pop!();
                            let o = pop!();
                            self.set_refused = false;
                            tri!(self.set_hint(&o, cstr(code, k), v.clone(), Some(&code.ics[ic as usize])));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.error("TypeError", "can't assign to a read-only property or a frozen object");
                                }
                            }
                            stack.push(v);
                        }
                        Op::GetElem => {
                            let k = pop!();
                            let o = pop!();
                            let v = tri!(self.get_elem(&o, &k));
                            stack.push(v);
                        }
                        Op::GetElemMethod => {
                            let k = pop!();
                            let o = top!().clone();
                            let v = tri!(self.get_elem(&o, &k));
                            stack.push(v);
                        }
                        Op::PutElem => {
                            let v = pop!();
                            let k = pop!();
                            let o = pop!();
                            self.set_refused = false;
                            tri!(self.set_elem(&o, &k, v));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.error("TypeError", "can't assign to a read-only property or a frozen object");
                                }
                            }
                        }
                        Op::SetElem => {
                            let v = pop!();
                            let k = pop!();
                            let o = pop!();
                            self.set_refused = false;
                            tri!(self.set_elem(&o, &k, v.clone()));
                            if self.set_refused {
                                self.set_refused = false;
                                if code.strict {
                                    break 'inner self.error("TypeError", "can't assign to a read-only property or a frozen object");
                                }
                            }
                            stack.push(v);
                        }
                        Op::DelProp(k) => {
                            let o = pop!();
                            let r = tri!(self.delete_property(&o, cstr(code, k)));
                            if !r && code.strict {
                                break 'inner self.error("TypeError", "can't delete a non-configurable property");
                            }
                            stack.push(Value::Bool(r));
                        }
                        Op::DelElem => {
                            let k = pop!();
                            let o = pop!();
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
                            let o = pop!();
                            let k = pop!();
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
                            stack.push(Value::Bool(r));
                        }
                        Op::InstanceOf => {
                            let c = pop!();
                            let v = pop!();
                            let r = tri!(self.instance_of(&v, &c));
                            stack.push(Value::Bool(r));
                        }
                        Op::Add => {
                            if let Some((x, y)) = nums2!() {
                                put2!(Value::Num(x + y));
                                continue;
                            }
                            let b = pop!();
                            let a = pop!();
                            let r = match (&a, &b) {
                                (Value::Num(x), Value::Num(y)) => Value::Num(x + y),
                                (Value::Str(x), Value::Str(y)) => Value::Str(JsStr::concat(x, y)),
                                _ => tri!(self.add_slow(&a, &b)),
                            };
                            stack.push(r);
                        }
                        Op::Sub => num2!(Op::Sub, x, y, x - y),
                        Op::Mul => num2!(Op::Mul, x, y, x * y),
                        Op::Div => num2!(Op::Div, x, y, x / y),
                        Op::Mod => num2!(Op::Mod, x, y, {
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
                        }),
                        Op::Exp => num2!(Op::Exp, x, y, x.powf(y)),
                        Op::BitAnd => int2!(Op::BitAnd, x, y, (x & y) as f64),
                        Op::BitOr => int2!(Op::BitOr, x, y, (x | y) as f64),
                        Op::BitXor => int2!(Op::BitXor, x, y, (x ^ y) as f64),
                        Op::Shl => int2!(Op::Shl, x, y, x.wrapping_shl(y as u32 & 31) as f64),
                        Op::Shr => int2!(Op::Shr, x, y, x.wrapping_shr(y as u32 & 31) as f64),
                        Op::UShr => int2!(Op::UShr, x, y, (x as u32).wrapping_shr(y as u32 & 31) as f64),
                        Op::Eq | Op::Ne => {
                            let b = pop!();
                            let a = pop!();
                            let r = match (&a, &b) {
                                (Value::Num(x), Value::Num(y)) => x == y,
                                (Value::Str(x), Value::Str(y)) => x == y,
                                _ => tri!(self.loose_eq(&a, &b)),
                            };
                            stack.push(Value::Bool(r == matches!(op, Op::Eq)));
                        }
                        Op::StrictEq | Op::StrictNe => {
                            let b = pop!();
                            let a = pop!();
                            let r = Interp::strict_eq(&a, &b);
                            branch!(r == matches!(op, Op::StrictEq));
                        }
                        Op::Lt => cmp!(|o| o.is_lt()),
                        Op::Gt => cmp!(|o| o.is_gt()),
                        Op::Le => cmp!(|o| o.is_le()),
                        Op::Ge => cmp!(|o| o.is_ge()),
                        Op::Not => {
                            let t = top!();
                            *t = Value::Bool(!Interp::truthy(t));
                        }
                        Op::Neg => {
                            let v = pop!();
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
                            if !matches!(stack.last(), Some(Value::Num(_))) {
                                let v = pop!();
                                let n = tri!(self.to_number(&v));
                                stack.push(Value::Num(n));
                            }
                        }
                        Op::ToNumeric => {
                            if !matches!(stack.last(), Some(Value::Num(_))) {
                                let v = pop!();
                                let n = tri!(self.to_numeric(&v));
                                stack.push(n);
                            }
                        }
                        Op::BitNot => {
                            let v = pop!();
                            match tri!(self.to_numeric(&v)) {
                                Value::BigInt(b) => stack.push(Value::BigInt(Rc::new(b.not()))),
                                v => {
                                    let n = tri!(self.to_number(&v));
                                    stack.push(Value::Num(!to_i32(n) as f64));
                                }
                            }
                        }
                        Op::Typeof => {
                            let v = pop!();
                            stack.push(Value::Str(Interp::typeof_(&v).into()));
                        }
                        Op::Inc | Op::Dec => match stack.last_mut() {
                            Some(Value::Num(n)) => *n += if matches!(op, Op::Inc) { 1.0 } else { -1.0 },
                            Some(Value::BigInt(b)) => {
                                let one = crate::bigint::BigInt::from_i64(if matches!(op, Op::Inc) { 1 } else { -1 });
                                *b = Rc::new(b.add(&one).unwrap_or_default());
                            }
                            _ => {}
                        },
                        Op::Jump(to) => jump!(to),
                        Op::JumpIfFalse(to) => {
                            if !Interp::truthy(&pop!()) {
                                jump!(to);
                            }
                        }
                        Op::JumpIfTrue(to) => {
                            if Interp::truthy(&pop!()) {
                                jump!(to);
                            }
                        }
                        Op::JumpIfFalseKeep(to) => {
                            if !Interp::truthy(top!()) {
                                jump!(to);
                            } else {
                                stack.pop();
                            }
                        }
                        Op::JumpIfTrueKeep(to) => {
                            if Interp::truthy(top!()) {
                                jump!(to);
                            } else {
                                stack.pop();
                            }
                        }
                        Op::JumpIfNotNullishKeep(to) => {
                            if !matches!(top!(), Value::Undefined | Value::Null) {
                                jump!(to);
                            } else {
                                stack.pop();
                            }
                        }
                        Op::JumpIfNullish(to) => {
                            if matches!(top!(), Value::Undefined | Value::Null) {
                                *top!() = Value::Undefined;
                                jump!(to);
                            }
                        }
                        Op::JumpIfNullishCall(to) => {
                            if matches!(top!(), Value::Undefined | Value::Null) {
                                stack.pop();
                                *top!() = Value::Undefined;
                                jump!(to);
                            }
                        }
                        Op::Return => {
                            let mut v = pop!();
                            if f.construct && !matches!(v, Value::Obj(_)) {
                                v = stack[f.bp - 2].clone();
                            }
                            self.leave();
                            match frames.pop() {
                                Some(prev) => {
                                    stack.truncate(f.bp - 2);
                                    stack.push(v);
                                    f = prev;
                                    code = unsafe { &*Rc::as_ptr(&f.code) };
                                    ops = code.ops.as_ptr();
                                    pc = f.pc;
                                }
                                None => {
                                    self.give_stack(stack);
                                    return Ok(Exit::Return(v));
                                }
                            }
                        }
                        Op::Throw => break 'inner pop!(),
                        Op::TryStart(to) => f.handlers.push(Handler { pc: to, sp: stack.len(), env: f.env.clone() }),
                        Op::TryEnd => {
                            f.handlers.pop();
                        }
                        Op::Call(_) | Op::CallSpread | Op::New(_) | Op::NewSpread => {
                            let is_new = matches!(op, Op::New(_) | Op::NewSpread);
                            let argc = match op {
                                Op::Call(n) | Op::New(n) => n as usize,
                                _ => {
                                    // The arguments array (made just now by the spread) goes onto the stack.
                                    let list = pop!();
                                    let items = match &list {
                                        Value::Obj(o) => match &mut o.borrow_mut().kind {
                                            Kind::Array(a) => std::mem::take(a),
                                            _ => Vec::new(),
                                        },
                                        _ => Vec::new(),
                                    };
                                    let n = items.len();
                                    stack.extend(items);
                                    n
                                }
                            };
                            let mut argc = argc;
                            let mut fpos = stack.len() - argc - 1;
                            // f.call(t, ...) and f.apply(t, list) to a compiled function:
                            // the stack becomes what f(...) with `this` t would have, so f
                            // runs as an ordinary frame instead of through the built-in.
            let plain = |v: &Value| match v {
                                Value::Obj(o) => match &o.borrow().kind {
                                    Kind::Function(Callable::Closure(c)) if !c.code.is_gen && !c.code.is_async && !(is_new && c.code.arrow) => {
                                        Some((c.code.clone(), c.env.clone(), c.code.class_ctor && c.sup.is_none()))
                                    }
                                    _ => None,
                                },
                                _ => None,
                            };
                            let mut inline = plain(&stack[fpos]);
                            if inline.is_none() && !is_new {
                                if let Some(n) = self.unwrap_call_apply(&mut stack, fpos, argc) {
                                    argc = n;
                                    fpos = stack.len() - argc - 1;
                                    inline = plain(&stack[fpos]);
                                }
                            }
                            tick!();
                            if let Some((c2, env2, base_class)) = inline {
                                if self.frames >= frame_limit {
                                    break 'inner self.recursion_error();
                                }
                                if c2.class_ctor && !is_new {
                                    break 'inner self.error("TypeError", &format!("class constructor {} can't be called without 'new'", c2.name.as_deref().unwrap_or("")));
                                }
                                let bp = if is_new || base_class {
                                    let func = stack[fpos].clone();
                                    let (this, bp) = if is_new {
                                        let this = tri!(self.new_this(&func));
                                        stack.insert(fpos, this.clone());
                                        (this, fpos + 2)
                                    } else {
                                        (stack[fpos - 1].clone(), fpos + 1)
                                    };
                                    if base_class {
                                        tri!(self.run_fields(&func, &this));
                                    }
                                    bp
                                } else {
                                    fpos + 1
                                };
                                f.pc = pc;
                                let sloppy = matches!(stack[bp - 2], Value::Undefined | Value::Null);
                                let nf = self.make_frame(&mut stack, c2, env2, sloppy, bp, argc, is_new);
                                frames.push(std::mem::replace(&mut f, nf));
                                code = unsafe { &*Rc::as_ptr(&f.code) };
                                    ops = code.ops.as_ptr();
                                pc = 0;
                                self.enter(code);
                                continue;
                            }
                            if !Interp::is_callable(&stack[fpos]) {
                                let at = (pc - 1) as u32;
                                let what = code.call_names.iter().find(|(p, _)| *p == at).map(|(_, d)| d.to_string()).unwrap_or_else(|| "expression".into());
                                break 'inner self.error("TypeError", &format!("{what} is not a {}", if is_new { "constructor" } else { "function" }));
                            }
                            let args: Vec<Value> = stack.drain(fpos + 1..).collect();
                            let func = pop!();
                            let r = if is_new {
                                tri!(self.construct(&func, args))
                            } else {
                                let this = pop!();
                                tri!(self.call(&func, this, args))
                            };
                            stack.push(r);
                        }
                        Op::SuperCall(_) | Op::SuperCallSpread => {
                            let args: Vec<Value> = match op {
                                Op::SuperCall(n) => stack.drain(stack.len() - n as usize..).collect(),
                                _ => {
                                    let list = pop!();
                                    tri!(self.iterate(&list))
                                }
                            };
                            let parent = sup_of(&stack[f.bp - 1]).unwrap_or(Value::Undefined);
                            let this = stack[f.bp - 2].clone();
                            let native = matches!(&parent, Value::Obj(o) if matches!(o.borrow().kind, Kind::Function(Callable::Native(_))));
                            if native {
                                // A built-in parent (Promise, Map, Error...): what it makes
                                // becomes `this`, with the subclass's prototype, so it keeps
                                // its internal slots.
                                let made = tri!(self.construct(&parent, args));
                                if let (Value::Obj(src), Value::Obj(dst)) = (&made, &this) {
                                    if !Rc::ptr_eq(src, dst) {
                                        let proto = dst.borrow().proto.clone();
                                        src.borrow_mut().proto = proto;
                                        stack[f.bp - 2] = made.clone();
                                    }
                                }
                            } else if Interp::is_callable(&parent) {
                                if matches!(&parent, Value::Obj(o) if matches!(o.borrow().kind, Kind::Proxy(..))) {
                                    tri!(self.call(&parent, this.clone(), args));
                                } else {
                                    let nt = if matches!(f.new_target, Value::Undefined) { stack[f.bp - 1].clone() } else { f.new_target.clone() };
                                    let made = tri!(self.call_closure_as(&parent, this.clone(), args, true, nt));
                                    // A parent constructor that returns an object makes it `this`.
                                    if let (Value::Obj(m), Value::Obj(t)) = (&made, &this) {
                                        if !Rc::ptr_eq(m, t) {
                                            stack[f.bp - 2] = made.clone();
                                        }
                                    }
                                }
                            } else {
                                break 'inner self.error("TypeError", "super() outside a derived class");
                            }
                            let ctor = stack[f.bp - 1].clone();
                            let this = stack[f.bp - 2].clone();
                            tri!(self.run_fields(&ctor, &this));
                            stack.push(Value::Undefined);
                        }
                        Op::Closure(i) => {
                            let c = code.funcs[i as usize].clone();
                            let fo = Object::new(Some(self.function_proto.clone()), Kind::Function(Callable::Closure(Closure { code: c, env: f.env.clone(), sup: None })));
                            stack.push(Value::Obj(Rc::new(RefCell::new(fo))));
                        }
                        Op::This => stack.push(stack[f.bp - 2].clone()),
                        Op::NewTarget => stack.push(match (f.construct, &f.new_target) {
                            (false, _) => Value::Undefined,
                            (true, Value::Undefined) => stack[f.bp - 1].clone(),
                            (true, nt) => nt.clone(),
                        }),
                        Op::Callee => stack.push(stack[f.bp - 1].clone()),
                        Op::Arguments => {
                            let a = stack[f.bp..f.bp + f.argc].to_vec();
                            let args = self.array(a);
                            if let Value::Obj(o) = &args {
                                // An ordinary object to scripts, iterable like an array.
                                let values = match self.array_proto.borrow().get_own("values") {
                                    Some(Slot::Data(v)) => Some(v.clone()),
                                    _ => None,
                                };
                                let mut o = o.borrow_mut();
                                o.arguments = true;
                                o.proto = Some(self.object_proto.clone());
                                if let Some(v) = values {
                                    o.set_hidden("\0@iterator", v);
                                }
                                // Sloppy-mode `arguments.callee`: the function running.
                                o.set_hidden("callee", stack[f.bp - 1].clone());
                            }
                            stack.push(args);
                        }
                        Op::LoadSuper => stack.push(sup_of(&stack[f.bp - 1]).unwrap_or(Value::Undefined)),
                        Op::SuperGet => {
                            let k = pop!();
                            let base = pop!();
                            let this = pop!();
                            let k = tri!(self.key(&k));
                            let v = tri!(self.super_get(&base, &k, &this));
                            stack.push(v);
                        }
                        Op::SetHome(depth) => {
                            // `super` in an object literal's method: the object's
                            // prototype at the time of each use.
                            let n = stack.len();
                            let (fv, home) = (stack[n - 1].clone(), stack[n - 1 - depth as usize].clone());
                            let base = self.obj(Kind::Plain);
                            let getter = self.native(move |_i, _t, _a| {
                                Ok(match &home {
                                    Value::Obj(h) => h.borrow().proto.clone().map(Value::Obj).unwrap_or(Value::Null),
                                    _ => Value::Undefined,
                                })
                            });
                            if let Value::Obj(b) = &base {
                                b.borrow_mut().set_slot("prototype", Slot::accessor(Some(getter), None));
                            }
                            set_sup(&fv, Some(base));
                        }
                        Op::SuperSet => {
                            let v = pop!();
                            let k = pop!();
                            let base = pop!();
                            let this = pop!();
                            let k = tri!(self.key(&k));
                            tri!(self.super_set(&base, &k, v.clone(), &this));
                            stack.push(v);
                        }
                        Op::ArgLocal(i, l) => {
                            let v = if (i as usize) < f.argc { stack[f.bp + i as usize].clone() } else { Value::Undefined };
                            stack[f.lp + l as usize] = v;
                        }
                        Op::Arg(i) => {
                            let v = if (i as usize) < f.argc { stack[f.bp + i as usize].clone() } else { Value::Undefined };
                            stack.push(v);
                        }
                        Op::ArgsRest(i) => {
                            let from = (f.bp + i as usize).min(f.bp + f.argc);
                            let a = stack[from..f.bp + f.argc].to_vec();
                            stack.push(self.array(a));
                        }
                        Op::NewObject => stack.push(self.obj(Kind::Plain)),
                        Op::NewArray(n) => {
                            let items: Vec<Value> = stack.drain(stack.len() - n as usize..).collect();
                            stack.push(self.array(items));
                        }
                        Op::ArrayPush => {
                            let v = pop!();
                            if let Value::Obj(o) = top!() {
                                if let Kind::Array(a) = &mut o.borrow_mut().kind {
                                    a.push(v);
                                }
                            }
                        }
                        Op::ArraySpread => {
                            let it = pop!();
                            let items = tri!(self.iterate(&it));
                            if let Value::Obj(o) = top!() {
                                if let Kind::Array(a) = &mut o.borrow_mut().kind {
                                    a.extend(items);
                                }
                            }
                        }
                        Op::AddProp(k) => {
                            let v = pop!();
                            if let Value::Obj(o) = top!() {
                                o.borrow_mut().append(cstr(code, k).clone(), v);
                            }
                        }
                        Op::InitProp(k) => {
                            let v = pop!();
                            if let Value::Obj(o) = top!() {
                                o.borrow_mut().set_own_rc(cstr(code, k), v, 0);
                            }
                        }
                        Op::InitElem => {
                            let v = pop!();
                            let k = pop!();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = top!() {
                                o.borrow_mut().set_own(&k, v);
                            }
                        }
                        Op::InitAccessor(k, getter) => {
                            let fv = pop!();
                            if let Value::Obj(o) = top!() {
                                define_accessor(o, cstr(code, k), fv, getter, true);
                            }
                        }
                        Op::InitAccessorElem(getter) => {
                            let fv = pop!();
                            let k = pop!();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = top!() {
                                define_accessor(o, &k, fv, getter, true);
                            }
                        }
                        Op::ObjSpread => {
                            let src = pop!();
                            let dst = top!().clone();
                            tri!(self.copy_props(&dst, &src, &[]));
                        }
                        Op::InitProto => {
                            let p = pop!();
                            if let Value::Obj(o) = top!() {
                                match p {
                                    Value::Obj(p) => o.borrow_mut().proto = Some(p),
                                    Value::Null => o.borrow_mut().proto = None,
                                    _ => {}
                                }
                            }
                        }
                        Op::MakeClass(has_sup) => {
                            let ctor = pop!();
                            let sup = if has_sup { Some(pop!()) } else { None };
                            let proto = tri!(self.get(&ctor, "prototype"));
                            if let Some(s) = &sup {
                                match s {
                                    Value::Null => {
                                        if let Value::Obj(p) = &proto {
                                            p.borrow_mut().proto = None;
                                        }
                                    }
                                    s if Interp::is_callable(s) => {
                                        let pp = tri!(self.get(s, "prototype"));
                                        if let (Value::Obj(p), Value::Obj(pp)) = (&proto, &pp) {
                                            p.borrow_mut().proto = Some(pp.clone());
                                        }
                                        if let (Value::Obj(c), Value::Obj(so)) = (&ctor, s) {
                                            c.borrow_mut().proto = Some(so.clone());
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
                            let fv = pop!();
                            let key = match op {
                                Op::DefMethod(k, _) => cstr(code, k).clone(),
                                _ => {
                                    let k = pop!();
                                    tri!(self.key(&k))
                                }
                            };
                            let n = stack.len();
                            let (ctor, proto) = (stack[n - 2].clone(), stack[n - 1].clone());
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
                            let fv = pop!();
                            let ctor = stack[stack.len() - 2].clone();
                            set_sup(&fv, sup_of(&ctor));
                            if let Value::Obj(c) = &ctor {
                                c.borrow_mut().set_hidden(FIELDS, fv);
                            }
                        }
                        Op::RunStatic => {
                            let fv = pop!();
                            let ctor = stack[stack.len() - 2].clone();
                            set_sup(&fv, sup_of(&ctor));
                            tri!(self.call(&fv, ctor, vec![]));
                        }
                        Op::GetIter => {
                            let v = pop!();
                            let it = tri!(self.get_iter(v));
                            stack.push(it);
                        }
                        Op::GetAsyncIter => {
                            let v = pop!();
                            let it = tri!(self.async_iter(v));
                            stack.push(it);
                        }
                        Op::IterNext(exit) => {
                            let it = top!().clone();
                            match tri!(self.iter_next(&it)) {
                                Some(v) => stack.push(v),
                                None => jump!(exit),
                            }
                        }
                        Op::IterValue => {
                            let it = top!().clone();
                            let v = tri!(self.iter_next(&it)).unwrap_or(Value::Undefined);
                            stack.push(v);
                        }
                        Op::IterRest => {
                            let it = top!().clone();
                            let mut out = Vec::new();
                            while let Some(v) = tri!(self.iter_next(&it)) {
                                out.push(v);
                            }
                            stack.push(self.array(out));
                        }
                        Op::IterClose => {
                            let it = pop!();
                            tri!(self.iter_close(&it));
                        }
                        Op::ForInKeys => {
                            let v = pop!();
                            let keys = tri!(self.for_in_keys(&v));
                            stack.push(self.obj(Kind::Iter(IterState::List(keys, 0))));
                        }
                        Op::ObjRest(c) => {
                            let src = top!().clone();
                            let names: Vec<&str> = match &code.consts[c as usize] {
                                Value::Str(s) if !s.is_empty() => s.split('\0').collect(),
                                _ => Vec::new(),
                            };
                            let rest = self.obj(Kind::Plain);
                            tri!(self.copy_props(&rest, &src, &names));
                            stack.push(rest);
                        }
                        Op::RequireObject => {
                            if matches!(top!(), Value::Undefined | Value::Null) {
                                let what = if matches!(top!(), Value::Null) { "null" } else { "undefined" };
                                break 'inner self.error("TypeError", &format!("can't destructure {what}"));
                            }
                        }
                        Op::Template(n) => {
                            let parts: Vec<Value> = stack.drain(stack.len() - n as usize..).collect();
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
                            for p in &parts {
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
                                    p => s.push_str(&tri!(self.to_str(p))),
                                }
                            }
                            flush(&mut done, &mut s);
                            stack.push(Value::Str(done.unwrap_or_default()));
                        }
                        Op::Regex(c) => {
                            let (Value::Str(body), Value::Str(flags)) = (code.consts[c as usize].clone(), code.consts[c as usize + 1].clone()) else { unreachable!() };
                            let r = tri!(self.regexp(body.as_rc(), flags.as_rc()));
                            stack.push(r);
                        }
                        Op::Yield => {
                            let v = pop!();
                            if !frames.is_empty() || !code.is_gen {
                                break 'inner self.error("SyntaxError", "yield outside a generator");
                            }
                            f.pc = pc;
                            self.leave();
                            self.yielded = Some(Suspended { frame: f, stack });
                            return Ok(Exit::Yield(v));
                        }
                        Op::Await => {
                            let v = pop!();
                            if frames.is_empty() && code.is_async && !code.is_gen {
                                f.pc = pc;
                                self.leave();
                                return Ok(Exit::Await(v, Suspended { frame: f, stack }));
                            }
                            // Not suspendable here: run the event loop until it settles.
                            let r = tri!(self.await_value(v));
                            stack.push(r);
                        }
                        Op::InitDone => {
                            if frames.is_empty() {
                                f.pc = pc;
                                self.leave();
                                return Ok(Exit::InitDone(Suspended { frame: f, stack }));
                            }
                        }
                        Op::Import => {
                            let spec = pop!();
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
                            let v = pop!();
                            let k = pop!();
                            let k = tri!(self.key(&k));
                            if let Value::Obj(o) = top!() {
                                let o = o.clone();
                                let plain = { let b = o.borrow(); b.lock == 0 && !matches!(b.kind, Kind::Proxy(..)) && b.is_configurable(&k) };
                                if plain {
                                    o.borrow_mut().set_own(&k, v);
                                } else {
                                    // A non-extensible object, a fixed property or a proxy: the full definition.
                                    let d = self.obj(Kind::Plain);
                                    if let Value::Obj(dob) = &d {
                                        let mut b = dob.borrow_mut();
                                        b.set_own("value", v);
                                        for f in ["writable", "enumerable", "configurable"] {
                                            b.set_own(f, Value::Bool(true));
                                        }
                                    }
                                    if !tri!(crate::builtins::define_own(self, &o, &k, &d)) {
                                        break 'inner self.error("TypeError", &format!("can't define the field \"{}\"", crate::promise::symbol_description(&k).unwrap_or_else(|| k.to_string())));
                                    }
                                }
                            }
                        }
                        Op::ToKey => {
                            let k = pop!();
                            let k = tri!(self.key(&k));
                            stack.push(Value::Str(k.into()));
                        }
                        Op::SetNameDyn(prefix) => {
                            let n = stack.len();
                            let k = tri!(self.key(&stack[n - 2]));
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
                            stack[n - 2] = Value::Str(k.into());
                            if let Value::Obj(o) = &stack[n - 1] {
                                let named = matches!(o.borrow().get_own("name"), Some(Slot::Data(Value::Str(s))) if !s.is_empty());
                                if !named {
                                    o.borrow_mut().set_hidden("name", Value::Str(name.into()));
                                }
                            }
                        }
                        Op::SetName(c) => {
                            if let Some(Value::Obj(o)) = stack.last() {
                                let named = matches!(o.borrow().get_own("name"), Some(Slot::Data(Value::Str(s))) if !s.is_empty());
                                if !named {
                                    o.borrow_mut().set_hidden("name", code.consts[c as usize].clone());
                                }
                            }
                        }
                    }
                },
            };
            // An exception: to the innermost handler, out through the frames.
            // The step budget can't be caught.
            let uncatchable = self.steps > self.max_steps;
            loop {
                if !uncatchable {
                    if let Some(h) = f.handlers.pop() {
                        stack.truncate(h.sp);
                        f.env = h.env;
                        stack.push(err);
                        pc = h.pc as usize;
                        continue 'outer;
                    }
                }
                self.leave();
                match frames.pop() {
                    Some(prev) => {
                        stack.truncate(f.bp.saturating_sub(2));
                        f = prev;
                        code = unsafe { &*Rc::as_ptr(&f.code) };
                                    ops = code.ops.as_ptr();
                    }
                    None => {
                        self.give_stack(stack);
                        return Err(err);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ helpers

    /// `ics` is two cells: the slot last found, and (for a global-object slot) how many
    /// lexical globals there were then: while that is unchanged none can shadow it.
    fn get_global(&mut self, k: &Rc<str>, ics: &[Cell<u32>]) -> Res<Value> {
        let (ic, ep) = (&ics[0], &ics[1]);
        let c = ic.get();
        {
            let lex = self.global_lex.borrow();
            let n = lex.len() as u32;
            if c & IC_LEX == 0 && ep.get() == n {
                if let Some(v) = self.global_obj.borrow().data_at(k, c) {
                    return Ok(v.clone());
                }
            }
            if n != 0 {
                if let Some(i) = lex.find(k, if c & IC_LEX != 0 { c & !IC_LEX } else { u32::MAX }) {
                    ic.set(i as u32 | IC_LEX);
                    if let Slot::Data(v) = lex.slot_at(i) {
                        return Ok(v.clone());
                    }
                }
            }
            let g = self.global_obj.borrow();
            if let Some(i) = g.find(k, if c & IC_LEX == 0 { c } else { 0 }) {
                ic.set(i as u32);
                ep.set(n);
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

    fn set_global(&mut self, k: &Rc<str>, v: Value, ics: &[Cell<u32>]) -> Res<()> {
        let (ic, ep) = (&ics[0], &ics[1]);
        let c = ic.get();
        let n = self.global_lex.borrow().len() as u32;
        if c & IC_LEX == 0 && ep.get() == n {
            if let Some(d) = self.global_obj.borrow_mut().data_at_mut(k, c) {
                *d = v;
                return Ok(());
            }
        }
        {
            let mut lex = self.global_lex.borrow_mut();
            if n != 0 {
                if let Some(i) = lex.find(k, if c & IC_LEX != 0 { c & !IC_LEX } else { u32::MAX }) {
                    if lex.readonly_at(i) {
                        drop(lex);
                        return self.throw("TypeError", &format!("assignment to constant '{k}'"));
                    }
                    ic.set(i as u32 | IC_LEX);
                    *lex.slot_at_mut(i) = Slot::Data(v);
                    return Ok(());
                }
            }
        }
        {
            let mut g = self.global_obj.borrow_mut();
            if let Some(i) = g.find(k, if c & IC_LEX == 0 { c } else { 0 }) {
                ic.set(i as u32);
                if !g.readonly_at(i) {
                    ep.set(n);
                }
                if let Slot::Data(d) = g.slot_at_mut(i) {
                    *d = v;
                    return Ok(());
                }
            }
        }
        let g = Value::Obj(self.global_obj.clone());
        self.set(&g, k, v)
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
                    Value::Str(s) => return Ok(string_at(s.as_rc(), i)),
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
            Value::Obj(_) => {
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
        let step = |i: &mut Interp, v: Option<Value>| {
            let r = i.obj(Kind::Plain);
            if let Value::Obj(o) = &r {
                let mut b = o.borrow_mut();
                b.set_own("value", v.clone().unwrap_or(Value::Undefined));
                b.set_own("done", Value::Bool(v.is_none()));
            }
            r
        };
        let s1 = sync.clone();
        let next = self.native(move |i, _t, _a| {
            let v = i.iter_next(&s1)?;
            Ok(step(i, v))
        });
        let s2 = sync;
        let ret = self.native(move |i, _t, _a| {
            i.iter_close(&s2)?;
            Ok(step(i, None))
        });
        let w = self.obj(Kind::Plain);
        if let Value::Obj(o) = &w {
            let mut b = o.borrow_mut();
            b.set_own("next", next);
            b.set_own("return", ret);
        }
        Ok(w)
    }

    fn get_iter(&mut self, v: Value) -> Res<Value> {
        let list = match &v {
            Value::Str(s) => Some(s.chars().map(|c| Value::Str(c.to_string().into())).collect()),
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Array(_) => return Ok(self.obj(Kind::Iter(IterState::Array(o.clone(), 0)))),
                Kind::Typed(t) if !t.data_view => Some(t.value_list()),
                Kind::Set(s) => Some(s.keys().cloned().collect()),
                Kind::Map(m) => Some(m.iter().map(|(k, v)| self.array(vec![k.clone(), v.clone()])).collect()),
                _ => None,
            },
            _ => None,
        };
        if let Some(l) = list {
            return Ok(self.obj(Kind::Iter(IterState::List(l, 0))));
        }
        if matches!(v, Value::Undefined | Value::Null) {
            return self.throw("TypeError", &format!("{v:?} is not iterable"));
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
            Kind::Iter(IterState::Array(a, _)) if a.borrow().live => Some(Value::Obj(a.clone())),
            _ => None,
        };
        if let Some(l) = list {
            self.freshen(&l);
        }
        {
            let mut b = o.borrow_mut();
            match &mut b.kind {
                Kind::Iter(IterState::Array(a, i)) => {
                    let v = match &a.borrow().kind {
                        Kind::Array(items) => items.get(*i).cloned(),
                        _ => None,
                    };
                    if v.is_some() {
                        *i += 1;
                    }
                    return Ok(v);
                }
                Kind::Iter(IterState::List(l, i)) => {
                    let v = l.get(*i).cloned();
                    if v.is_some() {
                        *i += 1;
                    }
                    return Ok(v);
                }
                _ => {}
            }
        }
        let is_gen = matches!(o.borrow().kind, Kind::Generator(_));
        let r = if is_gen {
            self.gen_resume(it, 0, Value::Undefined)?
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
        if Interp::is_callable(&ret) {
            self.call(&ret, it.clone(), vec![])?;
        }
        Ok(())
    }

    /// `for (k in v)`: own enumerable keys, then inherited ones (not the built-in prototypes').
    fn for_in_keys(&mut self, v: &Value) -> Res<Vec<Value>> {
        Ok(match v {
            Value::Obj(_) if Interp::proxy_parts(v).is_some() => self.enumerable_keys_of(v)?.into_iter().map(|s| Value::Str(s.into())).collect(),
            Value::Obj(o) => {
                let mut keys = o.borrow().own_keys();
                let mut cur = o.borrow().proto.clone();
                while let Some(p) = cur {
                    if [&self.object_proto, &self.array_proto, &self.function_proto].iter().any(|b| Rc::ptr_eq(b, &p)) {
                        break;
                    }
                    for k in p.borrow().own_keys() {
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                    cur = p.borrow().proto.clone();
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
        Some(Slot::Accessor(g, s)) => (g.map(Value::Obj), s.map(Value::Obj)),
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
