//! Memory the VM runs in: heap environments and the operand stack.

use crate::interp::Value;
use std::alloc::{alloc, dealloc, handle_alloc_error, realloc, Layout};
use std::cell::{Cell, UnsafeCell};
use std::ptr::NonNull;

/// A heap environment: the captured variables of a function or block, and the
/// environment around it. Shared (counted), and all in one piece of memory, as
/// one is made for every call of a function whose variables are captured.
pub struct Env(NonNull<Head>);

#[repr(C)]
struct Head {
    count: Cell<usize>,
    parent: Option<Env>,
    len: usize,
    vars: [UnsafeCell<Value>; 0],
}

fn layout(len: usize) -> Layout {
    let vars = Layout::array::<Value>(len).expect("an environment's size");
    Layout::new::<Head>().extend(vars).expect("an environment's size").0.pad_to_align()
}

impl Env {
    /// One of `n` variables, all undefined.
    pub fn new(n: u32, parent: Option<Env>) -> Env {
        Env::from_iter(n as usize, parent, std::iter::repeat_n(Value::Undefined, n as usize))
    }

    fn from_iter(n: usize, parent: Option<Env>, vars: impl Iterator<Item = Value>) -> Env {
        let l = layout(n);
        // SAFETY: the layout isn't empty; the head and all `n` variables are written before use.
        unsafe {
            let Some(p) = NonNull::new(alloc(l) as *mut Head) else { handle_alloc_error(l) };
            p.write(Head { count: Cell::new(1), parent, len: n, vars: [] });
            let at = (&raw mut (*p.as_ptr()).vars) as *mut Value;
            let mut made = 0;
            for v in vars.take(n) {
                at.add(made).write(v);
                made += 1;
            }
            assert_eq!(made, n);
            Env(p)
        }
    }

    /// Another with the same variables and parent (a loop's next round).
    pub fn copy(&self) -> Env {
        let h = self.head();
        Env::from_iter(h.len, h.parent.clone(), (0..h.len as u32).map(|i| self.get(i)))
    }

    #[inline(always)]
    fn head(&self) -> &Head {
        // SAFETY: alive while anything holds it.
        unsafe { self.0.as_ref() }
    }

    #[inline(always)]
    fn at(&self, i: u32) -> *mut Value {
        assert!((i as usize) < self.head().len);
        // SAFETY: one of its variables (from the whole piece's pointer, not the head's).
        unsafe { ((&raw mut (*self.0.as_ptr()).vars) as *mut Value).add(i as usize) }
    }

    #[inline(always)]
    pub fn get(&self, i: u32) -> Value {
        // SAFETY: nothing holds a reference into it: values go in and out whole.
        unsafe { (*self.at(i)).clone() }
    }

    #[inline(always)]
    pub fn set(&self, i: u32, v: Value) {
        // SAFETY: as above; the old value goes once the new one is in place.
        let old = unsafe { self.at(i).replace(v) };
        drop(old);
    }

    #[inline]
    pub fn parent(&self) -> Option<&Env> {
        self.head().parent.as_ref()
    }
}

impl Clone for Env {
    #[inline(always)]
    fn clone(&self) -> Env {
        let c = &self.head().count;
        c.set(c.get() + 1);
        Env(self.0)
    }
}

impl Drop for Env {
    #[inline]
    fn drop(&mut self) {
        let c = &self.head().count;
        c.set(c.get() - 1);
        if c.get() == 0 {
            // SAFETY: this was the last hold on it.
            unsafe { free(self.0) };
        }
    }
}

/// Frees an environment nothing holds, and those around it that only it held.
unsafe fn free(mut p: NonNull<Head>) {
    loop {
        let h = p.as_mut();
        let (parent, len) = (h.parent.take(), h.len);
        let vars = (&raw mut (*p.as_ptr()).vars) as *mut Value;
        for i in 0..len {
            std::ptr::drop_in_place(vars.add(i));
        }
        dealloc(p.as_ptr() as *mut u8, layout(len));
        // (Not by recursion: chains of them can be long.)
        let Some(up) = parent else { return };
        let up = std::mem::ManuallyDrop::new(up);
        let c = &up.0.as_ref().count;
        c.set(c.get() - 1);
        if c.get() != 0 {
            return;
        }
        p = up.0;
    }
}

/// The operand stack of a run of the VM: pointers into memory it owns, plain
/// to copy so that the interpreter's loop can keep them in registers. Pushes
/// and pops aren't checked: the compiler works out how deep each function's
/// stack gets ([`crate::fuse`]), and a call makes sure of that much room.
#[derive(Clone, Copy)]
pub(crate) struct Stack {
    base: *mut Value,
    /// Where the next value goes.
    pub(crate) sp: *mut Value,
    end: *mut Value,
}

impl Stack {
    pub(crate) fn new(cap: usize) -> Stack {
        let l = Layout::array::<Value>(cap.max(1)).expect("a stack's size");
        // SAFETY: the layout isn't empty.
        let base = unsafe { alloc(l) as *mut Value };
        if base.is_null() {
            handle_alloc_error(l);
        }
        // SAFETY: one past its memory.
        Stack { base, sp: base, end: unsafe { base.add(cap.max(1)) } }
    }

    pub(crate) fn capacity(&self) -> usize {
        // SAFETY: both into the same memory.
        unsafe { self.end.offset_from(self.base) as usize }
    }

    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        // SAFETY: both into the same memory.
        unsafe { self.sp.offset_from(self.base) as usize }
    }

    /// Makes sure `n` more values fit. The memory may move.
    #[inline(always)]
    pub(crate) fn room(&mut self, n: usize) {
        // SAFETY: both into the same memory.
        if (unsafe { self.end.offset_from(self.sp) } as usize) < n {
            *self = self.grown(n);
        }
    }

    #[cold]
    #[inline(never)]
    fn grown(self, n: usize) -> Stack {
        let (len, cap) = (self.len(), self.capacity());
        let new = (len + n).max(cap * 2);
        let l = Layout::array::<Value>(cap).expect("a stack's size");
        let nl = Layout::array::<Value>(new).expect("a stack's size");
        // SAFETY: allocated with this layout; the values move bitwise.
        unsafe {
            let base = realloc(self.base as *mut u8, l, nl.size()) as *mut Value;
            if base.is_null() {
                handle_alloc_error(nl);
            }
            Stack { base, sp: base.add(len), end: base.add(new) }
        }
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, v: Value) {
        debug_assert!(self.sp < self.end);
        // SAFETY: there's room (see the type's notes).
        unsafe {
            self.sp.write(v);
            self.sp = self.sp.add(1);
        }
    }

    #[inline(always)]
    pub(crate) fn pop(&mut self) -> Value {
        debug_assert!(self.sp > self.base);
        // SAFETY: there's a value (see the type's notes).
        unsafe {
            self.sp = self.sp.sub(1);
            self.sp.read()
        }
    }

    /// The value at `i` from the bottom.
    #[inline(always)]
    pub(crate) fn at(&self, i: usize) -> *mut Value {
        debug_assert!(i <= self.len());
        // SAFETY: into (or one past) its values.
        unsafe { self.base.add(i) }
    }

    /// The value `i` below the top (0 is the top one).
    #[inline(always)]
    #[allow(clippy::mut_from_ref)]
    pub(crate) fn top(&self, i: usize) -> &mut Value {
        debug_assert!(i < self.len());
        // SAFETY: one of its values, borrowed for less than an instruction.
        unsafe { &mut *self.sp.sub(i + 1) }
    }

    /// Drops the values above `n` of them.
    #[inline(always)]
    pub(crate) fn truncate(&mut self, n: usize) {
        let to = self.at(n);
        while self.sp > to {
            drop(self.pop());
        }
    }

    /// Takes the top `n` values off.
    #[inline]
    pub(crate) fn take(&mut self, n: usize) -> Vec<Value> {
        if n == 0 {
            return Vec::new();
        }
        debug_assert!(n <= self.len());
        let mut out = Vec::with_capacity(n);
        // SAFETY: moves them out, bitwise.
        unsafe {
            self.sp = self.sp.sub(n);
            std::ptr::copy_nonoverlapping(self.sp, out.as_mut_ptr(), n);
            out.set_len(n);
        }
        out
    }

    /// Drops its values and gives back its memory.
    pub(crate) fn free(mut self) {
        self.truncate(0);
        // SAFETY: allocated with this layout, and `self` was the last user.
        unsafe { dealloc(self.base as *mut u8, Layout::array::<Value>(self.capacity()).expect("a stack's size")) }
    }
}
