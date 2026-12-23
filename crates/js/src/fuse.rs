//! After a function is compiled: its instructions made fewer.
//!
//! Three passes. The first puts parameters where the call leaves the
//! arguments, so they aren't copied, and makes `&&` and `||` in conditions
//! jump straight to where they lead. The second replaces common runs of
//! instructions by one that does the same. The third works out how deep the
//! operand stack gets, so that the VM needn't check each push.

use crate::compile::Op;
use crate::interp::Value;
use std::rc::Rc;

/// What [`run`] made of a function.
pub(crate) struct Fused {
    pub ops: Vec<Op>,
    /// Arguments then locals.
    pub nslots: u32,
    /// How many of the slots are arguments.
    pub nargs: u32,
    /// It looks at its arguments as they were passed (`arguments`, a rest parameter).
    pub keeps_args: bool,
    pub max_stack: u32,
}

/// What [`Op::IsNull`] tests for.
pub(crate) const NULLISH: u8 = 0;
pub(crate) const NULL: u8 = 1;
pub(crate) const UNDEFINED: u8 = 2;

/// [`Op::TypeofIs`]'s types, by number.
pub(crate) const TYPES: [&str; 8] = ["undefined", "object", "boolean", "number", "string", "symbol", "bigint", "function"];

pub(crate) fn run(mut ops: Vec<Op>, consts: &[Value], names: &[Rc<str>], call_names: &mut [(u32, Rc<str>)], nlocals: u32) -> Fused {
    // `with`'s jumps say how far, not where to: all the same from here on.
    for (at, op) in ops.iter_mut().enumerate() {
        match op {
            Op::WithGet(_, to) | Op::WithSet(_, to) => *to += at as u32 + 1,
            _ => {}
        }
    }
    let (ops, nslots, nargs, keeps_args) = places(ops, nlocals);
    let ops = conditions(ops);
    let ops = merge(ops, consts, names, call_names);
    let max_stack = depth(&ops);
    Fused { ops, nslots, nargs, keeps_args, max_stack }
}

/// Where an instruction may jump to, if it may.
fn target(op: &Op) -> Option<usize> {
    Some(match *op {
        Op::Jump(t)
        | Op::JumpIfFalse(t)
        | Op::JumpIfTrue(t)
        | Op::JumpIfFalseKeep(t)
        | Op::JumpIfTrueKeep(t)
        | Op::JumpIfNotNullishKeep(t)
        | Op::JumpIfNullish(t)
        | Op::JumpIfNullishCall(t)
        | Op::TryStart(t)
        | Op::TryStartUnder(t)
        | Op::DelegateDone(t)
        | Op::IterNext(t)
        | Op::WithGet(_, t)
        | Op::IncLocalJump(_, _, t) => t as usize,
        Op::WithSet(_, flags) => (flags & 0x7fff_ffff) as usize,
        _ => return None,
    })
}

/// The same instruction, jumping to `t`.
fn retarget(op: Op, t: u32) -> Op {
    match op {
        Op::Jump(_) => Op::Jump(t),
        Op::JumpIfFalse(_) => Op::JumpIfFalse(t),
        Op::JumpIfTrue(_) => Op::JumpIfTrue(t),
        Op::JumpIfFalseKeep(_) => Op::JumpIfFalseKeep(t),
        Op::JumpIfTrueKeep(_) => Op::JumpIfTrueKeep(t),
        Op::JumpIfNotNullishKeep(_) => Op::JumpIfNotNullishKeep(t),
        Op::JumpIfNullish(_) => Op::JumpIfNullish(t),
        Op::JumpIfNullishCall(_) => Op::JumpIfNullishCall(t),
        Op::TryStart(_) => Op::TryStart(t),
        Op::TryStartUnder(_) => Op::TryStartUnder(t),
        Op::DelegateDone(_) => Op::DelegateDone(t),
        Op::IterNext(_) => Op::IterNext(t),
        Op::IncLocalJump(l, d, _) => Op::IncLocalJump(l, d, t),
        Op::WithGet(k, _) => Op::WithGet(k, t),
        Op::WithSet(k, flags) => Op::WithSet(k, t | (flags & 0x8000_0000)),
        other => other,
    }
}

/// Gives locals their places in the frame: first one for each argument the function names,
/// where a parameter that's an ordinary local lives from the start, then the rest.
fn places(mut ops: Vec<Op>, nlocals: u32) -> (Vec<Op>, u32, u32, bool) {
    let mut nargs = 0;
    let mut keeps_args = false;
    for op in &ops {
        match *op {
            Op::ArgLocal(i, _) | Op::Arg(i) => nargs = nargs.max(i + 1),
            Op::Arguments | Op::ArgsRest(_) => keeps_args = true,
            _ => {}
        }
    }
    let mut place: Vec<Option<u32>> = vec![None; nlocals as usize];
    // (Of two parameters with one name, the later has it.)
    for op in ops.iter().rev() {
        if let Op::ArgLocal(i, l) = *op {
            place[l as usize].get_or_insert(i);
        }
    }
    let mut next = nargs;
    let mut place = |l: u32| -> u32 {
        *place[l as usize].get_or_insert_with(|| {
            next += 1;
            next - 1
        })
    };
    for op in &mut ops {
        *op = match *op {
            Op::ArgLocal(..) => Op::Nop,
            Op::Arg(i) => Op::GetLocal(i),
            Op::GetLocal(l) => Op::GetLocal(place(l)),
            Op::SetLocal(l) => Op::SetLocal(place(l)),
            Op::PutLocal(l) => Op::PutLocal(place(l)),
            Op::IncLocal(l, d) => Op::IncLocal(place(l), d),
            op => op,
        };
    }
    (ops, next, nargs, keeps_args)
}

/// `a && b` leaves a's value on the stack for what follows. Where that's only a test (or
/// nothing), the jump goes where the test leads, and the value isn't kept.
fn conditions(mut ops: Vec<Op>) -> Vec<Op> {
    for at in (0..ops.len()).rev() {
        // (Last to first, so what a jump leads to is already straightened out.)
        let (to, when) = match ops[at] {
            Op::JumpIfFalseKeep(t) => (t as usize, false),
            Op::JumpIfTrueKeep(t) => (t as usize, true),
            Op::Jump(t) => {
                if let Some(&Op::Jump(u)) = ops.get(t as usize).filter(|_| t as usize > at) {
                    ops[at] = Op::Jump(u);
                }
                continue;
            }
            _ => continue,
        };
        // Where it goes when the value (falsy or truthy, as `when` says) gets to `to`.
        let to = match ops.get(to) {
            Some(Op::JumpIfFalse(u)) => if when { to + 1 } else { *u as usize },
            Some(Op::JumpIfTrue(u)) => if when { *u as usize } else { to + 1 },
            Some(Op::Pop) => to + 1,
            Some(Op::JumpIfFalseKeep(u)) if !when => {
                ops[at] = Op::JumpIfFalseKeep(*u);
                continue;
            }
            Some(Op::JumpIfTrueKeep(u)) if when => {
                ops[at] = Op::JumpIfTrueKeep(*u);
                continue;
            }
            // `!(a && b)` in a test.
            Some(Op::Not) => match ops.get(to + 1) {
                Some(Op::JumpIfFalse(u)) => if when { *u as usize } else { to + 2 },
                Some(Op::JumpIfTrue(u)) => if when { to + 2 } else { *u as usize },
                _ => continue,
            },
            _ => continue,
        };
        ops[at] = if when { Op::JumpIfTrue(to as u32) } else { Op::JumpIfFalse(to as u32) };
    }
    ops
}

fn typeof_kind(c: &Value) -> Option<u8> {
    match c {
        Value::Str(s) => TYPES.iter().position(|t| *t == &**s).map(|k| k as u8),
        _ => None,
    }
}

/// Replaces runs of instructions, in one go through them.
fn merge(ops: Vec<Op>, consts: &[Value], names: &[Rc<str>], call_names: &mut [(u32, Rc<str>)]) -> Vec<Op> {
    let mut jumped_to = vec![false; ops.len() + 1];
    for op in &ops {
        if let Some(t) = target(op) {
            jumped_to[t] = true;
        }
    }
    let mut out: Vec<Op> = Vec::with_capacity(ops.len());
    // Where each old instruction starts among the new.
    let mut moved = vec![0u32; ops.len() + 1];
    // Nothing before this may be merged into what follows: something jumps here.
    let mut fence = 0;
    for (i, &op) in ops.iter().enumerate() {
        if jumped_to[i] {
            fence = out.len();
        }
        moved[i] = out.len() as u32;
        if op == Op::Nop {
            continue;
        }
        out.push(op);
        while let Some((n, m)) = shorter(&out[fence..], consts, names) {
            out.truncate(out.len() - n);
            out.extend(m.into_iter().flatten());
        }
    }
    moved[ops.len()] = out.len() as u32;
    // (Targets still say where things were; a merged jump kept its own.)
    for op in &mut out {
        if let Some(t) = target(op) {
            *op = retarget(*op, moved[t]);
        }
    }
    for (pc, _) in call_names {
        *pc = moved[*pc as usize];
    }
    out
}

/// What to put in place of the last few instructions, and how many of them.
#[allow(clippy::type_complexity)]
fn shorter(ops: &[Op], consts: &[Value], names: &[Rc<str>]) -> Option<(usize, [Option<Op>; 2])> {
    let one = |n: usize, op: Op| Some((n, [Some(op), None]));
    let small = |l: u32| u16::try_from(l).ok();
    let n = ops.len();
    let last = *ops.last()?;
    // Alone.
    if let Op::GetProp(k, ic) = last {
        if &*names[k as usize] == "length" {
            return one(1, Op::Length(ic));
        }
    }
    let prev = *ops.get(n.wrapping_sub(2))?;
    // `void 0 === x`: that wasn't a call after all.
    if let (Op::StrictEq | Op::StrictNe | Op::Eq | Op::Ne, Op::UndefLocal(_) | Op::UndefEnv(..)) = (last, prev) {
        let what = if matches!(last, Op::StrictEq | Op::StrictNe) { UNDEFINED } else { NULLISH };
        let get = match prev {
            Op::UndefLocal(l) => Op::GetLocal(l),
            Op::UndefEnv(d, l) => Op::GetEnv(d, l),
            _ => unreachable!(),
        };
        return Some((2, [Some(get), Some(Op::IsNull(what, matches!(last, Op::StrictNe | Op::Ne)))]));
    }
    // A constant compared with something that pushes one value: the constant isn't needed on the stack.
    let single = |op: &Op| matches!(op, Op::GetLocal(_) | Op::GetEnv(..) | Op::GetLocalProp(..) | Op::GetEnvProp(..) | Op::This | Op::GetGlobal(..));
    if let (Op::StrictEq | Op::StrictNe | Op::Eq | Op::Ne, Some(&first)) = (last, ops.get(n.wrapping_sub(3))) {
        let (strict, neg) = (matches!(last, Op::StrictEq | Op::StrictNe), matches!(last, Op::StrictNe | Op::Ne));
        // `null != x`, `void 0 === x`, `"k" === x`, `5 === x`
        if single(&prev) {
            let test = match first {
                Op::Null | Op::Undef if !strict => Some(Op::IsNull(NULLISH, neg)),
                Op::Null => Some(Op::IsNull(NULL, neg)),
                Op::Undef => Some(Op::IsNull(UNDEFINED, neg)),
                Op::Const(c) if strict => Some(Op::EqK(c, neg)),
                Op::Int(c) if strict => Some(Op::EqInt(c, neg)),
                _ => None,
            };
            if let Some(t) = test {
                return Some((3, [Some(prev), Some(t)]));
            }
        }
        // `"function" == typeof x`
        if let (Op::Typeof, Some(&Op::Const(c))) = (prev, ops.get(n.wrapping_sub(4))) {
            if let Some(kind) = typeof_kind(&consts[c as usize]).filter(|_| single(&first)) {
                return Some((4, [Some(first), Some(Op::TypeofIs(kind, neg))]));
            }
        }
        // `typeof x === "function"`
        if let (Op::Const(c), Op::Typeof) = (prev, first) {
            if let Some(kind) = typeof_kind(&consts[c as usize]) {
                return one(3, Op::TypeofIs(kind, neg));
            }
        }
    }
    let m = match (prev, last) {
        (Op::Null | Op::Undef, Op::Eq | Op::Ne) => Op::IsNull(NULLISH, last == Op::Ne),
        (Op::Null, Op::StrictEq | Op::StrictNe) => Op::IsNull(NULL, last == Op::StrictNe),
        (Op::Undef, Op::StrictEq | Op::StrictNe) => Op::IsNull(UNDEFINED, last == Op::StrictNe),
        (Op::Const(c), Op::StrictEq | Op::StrictNe) => Op::EqK(c, last == Op::StrictNe),
        (Op::Int(c), Op::StrictEq | Op::StrictNe) => Op::EqInt(c, last == Op::StrictNe),
        // A `switch`'s cases.
        (Op::Dup, Op::EqK(c, neg)) => Op::TopEqK(c, neg),
        (Op::Dup, Op::EqInt(c, neg)) => Op::TopEqInt(c, neg),
        (Op::Not, Op::JumpIfFalse(t)) => Op::JumpIfTrue(t),
        (Op::Not, Op::JumpIfTrue(t)) => Op::JumpIfFalse(t),
        (Op::TypeofIs(k, neg), Op::Not) => Op::TypeofIs(k, !neg),
        (Op::IsNull(k, neg), Op::Not) => Op::IsNull(k, !neg),
        (Op::EqK(k, neg), Op::Not) => Op::EqK(k, !neg),
        (Op::EqInt(k, neg), Op::Not) => Op::EqInt(k, !neg),
        (Op::SetLocal(l), Op::Pop) => Op::PutLocal(l),
        (Op::SetEnv(d, l), Op::Pop) => Op::PutEnv(d, l),
        (Op::PutLocal(a), Op::GetLocal(b)) if a == b => Op::SetLocal(a),
        (Op::PutEnv(d, a), Op::GetEnv(e, b)) if (d, a) == (e, b) => Op::SetEnv(d, a),
        (Op::GetLocal(l), Op::GetProp(k, ic)) if small(l).is_some() => Op::GetLocalProp(l as u16, k, ic),
        (Op::GetEnv(d, l), Op::GetProp(k, ic)) if d < 256 && small(l).is_some() => Op::GetEnvProp(d as u8, l as u16, k, ic),
        (Op::This, Op::GetProp(k, ic)) => Op::ThisProp(k, ic),
        (Op::GetLocal(l), Op::Length(ic)) if small(l).is_some() => Op::LocalLength(l as u16, ic),
        (Op::Undef, Op::GetEnv(d, l)) => Op::UndefEnv(d, l),
        (Op::Undef, Op::GetLocal(l)) => Op::UndefLocal(l),
        (Op::Undef, Op::Return) => Op::ReturnUndef,
        (Op::GetLocal(l), Op::Return) => Op::ReturnLocal(l),
        (Op::GetLocal(a), Op::GetLocal(b)) if small(a).is_some() && small(b).is_some() => Op::GetLocal2(a as u16, b as u16),
        (Op::GetLocal2(a, b), Op::GetElem) => Op::LocalElem(a, b),
        // (The second of a pair goes with what follows it, if it can.)
        (Op::GetLocal2(a, b), Op::GetProp(k, ic)) => return Some((2, [Some(Op::GetLocal(a as u32)), Some(Op::GetLocalProp(b, k, ic))])),
        (Op::GetLocal2(a, b), Op::Length(ic)) => return Some((2, [Some(Op::GetLocal(a as u32)), Some(Op::LocalLength(b, ic))])),
        (Op::GetLocal2(a, b), Op::Lt | Op::Gt | Op::Le | Op::Ge) => match last {
            Op::Lt => Op::LocalsLt(a, b),
            Op::Gt => Op::LocalsGt(a, b),
            _ => return None,
        },
        (Op::UndefLocal(l), Op::GetProp(k, ic)) if small(l).is_some() => return Some((2, [Some(Op::Undef), Some(Op::GetLocalProp(l as u16, k, ic))])),
        (Op::UndefEnv(d, l), Op::GetProp(k, ic)) if d < 256 && small(l).is_some() => return Some((2, [Some(Op::Undef), Some(Op::GetEnvProp(d as u8, l as u16, k, ic))])),
        (Op::GetLocal(l), Op::GetElem) => Op::ElemLocal(l),
        (Op::Int(c), Op::GetElem) if c >= 0 => Op::ElemInt(c as u32),
        (Op::IncLocal(l, d), Op::Jump(t)) if small(l).is_some() => Op::IncLocalJump(l as u16, d as i8, t),
        _ => return None,
    };
    one(2, m)
}

/// How many values an instruction needs and leaves, on its way to the next (None: it
/// doesn't get there) and to where it jumps.
fn effect(op: &Op) -> (Option<i32>, i32) {
    use Op::*;
    let next = |n: i32| (Some(n), 0);
    match *op {
        Undef | Null | True | False | Int(_) | Const(_) | Dup | Over | GetLocal(_) | GetEnv(..) | GetGlobal(..) | TypeofGlobal(_) | GetLocalProp(..) | GetEnvProp(..) | ThisProp(..) | LocalLength(..) | LocalElem(..) | LocalsLt(..) | LocalsGt(..) | TopEqK(..) | TopEqInt(..) | This
        | NewTarget | Callee | Arguments | LoadSuper | Arg(_) | ArgsRest(_) | NewObject(_) | Closure(_) | Regex(_) | ImportMeta | GetMethod(..) | DelGlobal(_) | IterValue | IterRest | ObjRest(_) | Yield | YieldFrom(_) => next(1),
        Dup2 | GetLocal2(..) | UndefEnv(..) | UndefLocal(_) => next(2),
        Pop | Nip | PutLocal(_) | PutEnv(..) | PutGlobal(..) | DeclareLex(..) | IterClose | SetProp(..) | GetElem | DelElem | In | InstanceOf | Add | Sub | Mul | Div | Mod | Exp | BitAnd | BitOr | BitXor | Shl | Shr | UShr | Eq | Ne | StrictEq | StrictNe | Lt | Gt | Le
        | Ge | ArrayPush | ArraySpread | InitProp(_) | AddProp(..) | InitAccessor(..) | ObjSpread | InitProto | DefMethod(..) | SetFields | RunStatic => next(-1),
        PutProp(..) | SetElem | CallSpread | NewSpread | SuperGet | InitElem | InitAccessorElem(_) | DefMethodElem(_) | DefField => next(-2),
        PutElem | SuperSet => next(-3),
        Swap | Rot3 | IncLocal(..) | DeclareVar(_) | SetLocal(_) | SetEnv(..) | SetGlobal(..) | PushEnv(_) | PopEnv | CloneEnv | GetProp(..) | Length(_) | ElemLocal(_) | ElemInt(_) | EqK(..) | EqInt(..) | IsNull(..) | TypeofIs(..) | GetElemMethod | DelProp(_) | Not | Neg
        | ToNum | ToNumeric | BitNot | Typeof | Inc | Dec | TryEnd | SetHome(_) | ArgLocal(..) | SuperCallSpread | GetIter | GetAsyncIter | ForInKeys | RequireObject | Await | AsyncIterClose | NeedObject | DelegateCall | InitDone | Import | SetName(_) | SetNameDyn(_) | ToKey | Nop => next(0),
        IterCloseThrow => (None, 0),
        DelegateDone(_) => (Some(-1), -1),
        TryLeave(n) => next(-(n as i32)),
        ConstAssign(_) | Return | Throw | ReturnUndef | ReturnLocal(_) => (None, 0),
        Jump(_) | IncLocalJump(..) => (None, 0),
        JumpIfFalse(_) | JumpIfTrue(_) => (Some(-1), -1),
        JumpIfFalseKeep(_) | JumpIfTrueKeep(_) | JumpIfNotNullishKeep(_) => (Some(-1), 0),
        JumpIfNullish(_) => (Some(0), 0),
        JumpIfNullishCall(_) => (Some(0), -1),
        // The handler gets the exception.
        TryStart(_) => (Some(0), 1),
        TryStartUnder(_) => (Some(0), 0),
        IterNext(_) => (Some(1), 0),
        WithGet(..) => (Some(-1), 0),
        WithSet(_, flags) => (Some(-1), if flags & 0x8000_0000 != 0 { -2 } else { -1 }),
        Call(n) | New(n, _) => next(-(n as i32) - 1),

        SuperCall(n) | NewArray(n) | Template(n) => next(1 - n as i32),
        MakeClass(sup) => next(if sup { 0 } else { 1 }),
    }
}

/// The most values the operand stack holds at once.
fn depth(ops: &[Op]) -> u32 {
    let mut at: Vec<i32> = vec![-1; ops.len()];
    let mut todo = vec![(0usize, 0i32)];
    let mut most = 0;
    while let Some((mut pc, mut d)) = todo.pop() {
        while pc < ops.len() {
            if at[pc] >= 0 {
                assert_eq!(at[pc], d, "two ways to {pc} with different stacks: {ops:?}");
                break;
            }
            at[pc] = d;
            most = most.max(d);
            let op = &ops[pc];
            let (next, jump) = effect(op);
            if let Some(t) = target(op) {
                todo.push((t, d + jump));
            }
            let Some(n) = next else { break };
            d += n;
            assert!(d >= 0, "nothing on the stack for {op:?} at {pc}: {ops:?}");
            pc += 1;
        }
    }
    // (A value more for what `new` and generators put in on the way.)
    most as u32 + 4
}
