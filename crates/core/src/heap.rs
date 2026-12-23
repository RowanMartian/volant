//! The memory allocator.
//!
//! A page's scripts make and drop small things by the million: values' boxes, argument
//! lists, short strings. The system's allocator does well by everybody, at 20 to 50 ns a
//! call; this one hands out blocks up to 1 KB from lists each thread keeps for itself, with
//! no lock and no search. Everything larger goes to the system.
//!
//! Blocks of a size are cut from 64 KB chunks and are all alike, so a block may be freed by
//! a thread other than the one it was made in: it joins that thread's list. Lists that get
//! long pass on in batches to a store all threads share, and a thread that ends leaves it
//! everything. When enough has collected there (a closed tab's worth), chunks with nothing
//! in use go back to the system.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, UnsafeCell};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub struct Heap;

const LARGEST: usize = 1024;
const CHUNK: usize = 64 * 1024;
/// Where a chunk's blocks begin, after its [`Head`].
const FIRST: usize = 64;
const CLASSES: usize = 24;

const SIZES: [usize; CLASSES] = {
    let mut s = [0; CLASSES];
    let mut i = 0;
    while i < 16 {
        s[i] = (i + 1) * 16;
        i += 1;
    }
    while i < 20 {
        s[i] = 256 + (i - 15) * 64;
        i += 1;
    }
    while i < CLASSES {
        s[i] = 512 + (i - 19) * 128;
        i += 1;
    }
    s
};

/// The class for a size, by sixteens rounded up.
const CLASS: [u8; LARGEST / 16 + 1] = {
    let mut t = [0; LARGEST / 16 + 1];
    let mut n = 1;
    let mut c = 0;
    while n < t.len() {
        while SIZES[c] < n * 16 {
            c += 1;
        }
        t[n] = c as u8;
        n += 1;
    }
    t
};

#[inline(always)]
fn class(size: usize) -> usize {
    CLASS[size.div_ceil(16)] as usize
}

/// How many blocks pass between a thread and the shared store at a time.
#[inline(always)]
fn batch(c: usize) -> u32 {
    (8192 / SIZES[c]) as u32
}

/// A free block.
struct Free {
    next: *mut Free,
    /// In the shared store: the next batch, on each batch's first block.
    batch: *mut Free,
}

/// At the start of a chunk.
struct Head {
    /// How far it's been cut into blocks (in bytes from its start). Only the thread that
    /// has it to cut from changes this.
    cut: AtomicUsize,
    /// A thread is cutting blocks from it.
    held: AtomicBool,
    /// While trimming: how many bytes of it are free.
    free: Cell<usize>,
    /// The next chunk that isn't all cut, in the shared store.
    next: Cell<*mut Head>,
}

#[derive(Clone, Copy)]
struct List {
    /// Being used, and how many.
    head: *mut Free,
    count: u32,
    /// A whole batch in reserve, or nothing.
    spare: *mut Free,
    /// The chunk to cut more from, and what's left of it.
    chunk: *mut Head,
    at: *mut u8,
    end: *mut u8,
}

struct Local {
    lists: UnsafeCell<[List; CLASSES]>,
    /// 0 at first, 1 once it'll be cleared up after, 2 when it has been.
    state: Cell<u8>,
}

thread_local! {
    static LOCAL: Local = const {
        Local { lists: UnsafeCell::new([List { head: null_mut(), count: 0, spare: null_mut(), chunk: null_mut(), at: null_mut(), end: null_mut() }; CLASSES]), state: Cell::new(0) }
    };
    /// Dropped when the thread ends.
    static END: End = const { End };
}

struct End;

impl Drop for End {
    fn drop(&mut self) {
        LOCAL.with(|l| {
            l.state.set(2);
            // SAFETY: this thread's, and nothing here allocates.
            let lists = unsafe { &mut *l.lists.get() };
            for (c, l) in lists.iter_mut().enumerate() {
                give_all(c, l);
            }
        });
        if SHARED.spare.load(Ordering::Relaxed) > SHARED.trim_at.load(Ordering::Relaxed) {
            trim();
        }
    }
}

struct Shared {
    locked: AtomicBool,
    /// Batches of free blocks, and chunks not all cut, by class.
    store: UnsafeCell<[(*mut Free, *mut Head); CLASSES]>,
    /// About how many bytes the batches have.
    spare: AtomicUsize,
    trim_at: AtomicUsize,
    trimming: AtomicBool,
}

// SAFETY: `store` is only used with `locked` held.
unsafe impl Sync for Shared {}

static SHARED: Shared = Shared {
    locked: AtomicBool::new(false),
    store: UnsafeCell::new([(null_mut(), null_mut()); CLASSES]),
    spare: AtomicUsize::new(0),
    trim_at: AtomicUsize::new(TRIM),
    trimming: AtomicBool::new(false),
};

/// Trimming is worth it once this much is spare.
const TRIM: usize = 8 << 20;

/// Runs `f` on the shared store. (The standard Mutex may allocate, so this is a flag; what's
/// done with it held is a few instructions.)
fn shared<R>(f: impl FnOnce(&mut [(*mut Free, *mut Head); CLASSES]) -> R) -> R {
    let mut spins = 0;
    while SHARED.locked.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        spins += 1;
        if spins > 64 {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
    }
    // SAFETY: the lock is held.
    let r = f(unsafe { &mut *SHARED.store.get() });
    SHARED.locked.store(false, Ordering::Release);
    r
}

/// Passes a batch on to the shared store.
fn give(c: usize, first: *mut Free) {
    SHARED.spare.fetch_add(batch(c) as usize * SIZES[c], Ordering::Relaxed);
    shared(|s| {
        // SAFETY: a free block.
        unsafe { (*first).batch = s[c].0 };
        s[c].0 = first;
    });
}

fn give_all(c: usize, l: &mut List) {
    for first in [std::mem::replace(&mut l.head, null_mut()), std::mem::replace(&mut l.spare, null_mut())] {
        if !first.is_null() {
            give(c, first);
        }
    }
    l.count = 0;
    if !l.chunk.is_null() {
        let h = std::mem::replace(&mut l.chunk, null_mut());
        // SAFETY: a chunk this thread had to cut from.
        unsafe { (*h).cut.store(l.at as usize - h as usize, Ordering::Relaxed) };
        let more = l.at != l.end;
        shared(|s| unsafe {
            if more {
                (*h).next.set(s[c].1);
                s[c].1 = h;
            }
            (*h).held.store(false, Ordering::Release);
        });
        (l.at, l.end) = (null_mut(), null_mut());
    }
}

#[cold]
#[inline(never)]
fn refill(local: &Local, c: usize) -> *mut u8 {
    if local.state.get() == 0 {
        // (Set first: arranging this may itself allocate.)
        local.state.set(1);
        _ = END.try_with(|_| ());
    }
    // SAFETY: this thread's, and nothing from here on allocates by way of it.
    let l = unsafe { &mut (*local.lists.get())[c] };
    // (The last batch may have been a short one.)
    l.count = 0;
    if !l.spare.is_null() {
        l.head = std::mem::replace(&mut l.spare, null_mut());
        l.count = batch(c);
        return pop(l);
    }
    if l.at == l.end {
        let mut chunk = null_mut();
        let found = shared(|s| {
            let first = s[c].0;
            if !first.is_null() {
                // SAFETY: the first block of a batch.
                s[c].0 = unsafe { (*first).batch };
                return first;
            }
            chunk = s[c].1;
            if !chunk.is_null() {
                // SAFETY: a chunk in the store.
                unsafe {
                    s[c].1 = (*chunk).next.get();
                    (*chunk).held.store(true, Ordering::Relaxed);
                }
            }
            null_mut()
        });
        if !found.is_null() {
            let bytes = batch(c) as usize * SIZES[c];
            _ = SHARED.spare.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| Some(n.saturating_sub(bytes)));
            l.head = found;
            l.count = batch(c);
            return pop(l);
        }
        if chunk.is_null() {
            // SAFETY: a size that isn't zero.
            chunk = unsafe { take(Layout::from_size_align_unchecked(CHUNK, CHUNK), false) }.cast::<Head>();
            if chunk.is_null() {
                return null_mut();
            }
            // SAFETY: a new chunk, with room for this at its start.
            unsafe { chunk.write(Head { cut: AtomicUsize::new(FIRST), held: AtomicBool::new(true), free: Cell::new(0), next: Cell::new(null_mut()) }) };
        }
        // SAFETY: within the chunk.
        unsafe {
            if !l.chunk.is_null() {
                // (All cut.)
                (*l.chunk).cut.store(l.end as usize - l.chunk as usize, Ordering::Relaxed);
                (*l.chunk).held.store(false, Ordering::Release);
            }
            l.chunk = chunk;
            l.at = chunk.cast::<u8>().add((*chunk).cut.load(Ordering::Relaxed));
            l.end = chunk.cast::<u8>().add(FIRST + (CHUNK - FIRST) / SIZES[c] * SIZES[c]);
        }
    }
    let p = l.at;
    // SAFETY: still within the chunk: its end is a whole number of blocks away.
    l.at = unsafe { p.add(SIZES[c]) };
    p
}

#[inline(always)]
fn pop(l: &mut List) -> *mut u8 {
    let p = l.head;
    // SAFETY: a free block, checked by the caller.
    l.head = unsafe { (*p).next };
    l.count = l.count.saturating_sub(1);
    p.cast()
}

#[cold]
#[inline(never)]
fn overflow(local: &Local, c: usize, l: &mut List) {
    if local.state.get() == 2 {
        // The thread is ending, and has been cleared up after.
        return give_all(c, l);
    }
    let full = std::mem::replace(&mut l.head, null_mut());
    l.count = 0;
    let old = std::mem::replace(&mut l.spare, full);
    if !old.is_null() {
        give(c, old);
    }
}

/// Gives chunks nobody uses any part of back to the system.
pub fn trim() {
    if SHARED.trimming.swap(true, Ordering::Acquire) {
        return;
    }
    let mut kept = 0;
    for c in 0..CLASSES {
        kept += trim_class(c);
    }
    SHARED.spare.store(kept, Ordering::Relaxed);
    SHARED.trim_at.store(kept + kept / 2 + TRIM, Ordering::Relaxed);
    SHARED.trimming.store(false, Ordering::Release);
}

/// The same for blocks of one size; how many bytes the shared store still has of them.
fn trim_class(c: usize) -> usize {
    const GONE: usize = usize::MAX;
    /// Calls `f` for every block of a list of batches.
    unsafe fn each(mut b: *mut Free, mut f: impl FnMut(*mut Free, *mut Head)) {
        while !b.is_null() {
            let after = (*b).batch;
            let mut p = b;
            while !p.is_null() {
                let next = (*p).next;
                f(p, p.map_addr(|a| a & !(CHUNK - 1)).cast());
                p = next;
            }
            b = after;
        }
    }
    let (batches, mut partial) = shared(|s| std::mem::replace(&mut s[c], (null_mut(), null_mut())));
    let full = FIRST + (CHUNK - FIRST) / SIZES[c] * SIZES[c];
    let mut kept = 0;
    // SAFETY: the blocks and chunks taken from the store are nobody else's until they go back.
    // A chunk is given up only if every block ever cut from it is among them and no thread can
    // cut more: it was itself in the store, or is all cut.
    unsafe {
        each(batches, |_, h| (*h).free.set(0));
        each(batches, |_, h| (*h).free.set((*h).free.get() + SIZES[c]));
        let mut gone: *mut Head = null_mut();
        let mut keep: *mut Head = null_mut();
        while !partial.is_null() {
            let h = partial;
            partial = (*h).next.get();
            let cut = (*h).cut.load(Ordering::Relaxed);
            let all = cut == FIRST || (*h).free.get() == cut - FIRST;
            let list = if all { &mut gone } else { &mut keep };
            if all {
                (*h).free.set(GONE);
            }
            (*h).next.set(*list);
            *list = h;
        }
        let (mut out, mut run, mut n): (*mut Free, *mut Free, u32) = (null_mut(), null_mut(), 0);
        each(batches, |p, h| {
            if (*h).free.get() == GONE {
                return;
            }
            if (*h).free.get() == full - FIRST && !(*h).held.load(Ordering::Acquire) {
                (*h).free.set(GONE);
                (*h).next.set(gone);
                gone = h;
                return;
            }
            // What stays is batched again.
            kept += SIZES[c];
            (*p).next = run;
            run = p;
            n += 1;
            if n == batch(c) {
                (*run).batch = out;
                out = run;
                (run, n) = (null_mut(), 0);
            }
        });
        if !run.is_null() {
            (*run).batch = out;
            out = run;
        }
        shared(|s| {
            while !out.is_null() {
                let next = (*out).batch;
                (*out).batch = s[c].0;
                s[c].0 = out;
                out = next;
            }
            while !keep.is_null() {
                let next = (*keep).next.get();
                (*keep).next.set(s[c].1);
                s[c].1 = keep;
                keep = next;
            }
        });
        while !gone.is_null() {
            let next = (*gone).next.get();
            hand_back(gone.cast(), Layout::from_size_align_unchecked(CHUNK, CHUNK));
            gone = next;
        }
    }
    kept
}

// SAFETY: blocks are at least as large as asked for, aligned to 16 (more goes to the system),
// and in one place at a time: with whoever allocated them, or in one list.
/// Bytes taken from the system: chunks, and blocks too large for them.
static TAKEN: AtomicUsize = AtomicUsize::new(0);

/// About how much memory the program has in use (nothing, if [`Heap`] isn't its allocator).
pub fn in_use() -> usize {
    TAKEN.load(Ordering::Relaxed)
}

/// # Safety
/// As for [`GlobalAlloc::alloc`].
unsafe fn take(layout: Layout, zeroed: bool) -> *mut u8 {
    let p = if zeroed { System.alloc_zeroed(layout) } else { System.alloc(layout) };
    if !p.is_null() {
        TAKEN.fetch_add(layout.size(), Ordering::Relaxed);
    }
    p
}

/// # Safety
/// As for [`GlobalAlloc::dealloc`].
unsafe fn hand_back(p: *mut u8, layout: Layout) {
    TAKEN.fetch_sub(layout.size(), Ordering::Relaxed);
    System.dealloc(p, layout);
}

/// # Safety
/// As for [`GlobalAlloc::realloc`].
unsafe fn resize(p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
    let q = System.realloc(p, layout, size);
    if !q.is_null() {
        TAKEN.fetch_add(size, Ordering::Relaxed);
        TAKEN.fetch_sub(layout.size(), Ordering::Relaxed);
    }
    q
}

unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() > LARGEST || layout.align() > 16 {
            return take(layout, false);
        }
        let c = class(layout.size());
        LOCAL.with(|local| {
            let l = &mut (*local.lists.get())[c];
            if l.head.is_null() {
                return refill(local, c);
            }
            pop(l)
        })
    }

    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if layout.size() > LARGEST || layout.align() > 16 {
            return hand_back(p, layout);
        }
        let c = class(layout.size());
        LOCAL.with(|local| {
            let l = &mut (*local.lists.get())[c];
            let p = p.cast::<Free>();
            (*p).next = l.head;
            l.head = p;
            l.count += 1;
            if l.count >= batch(c) {
                overflow(local, c, l);
            }
        })
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() > LARGEST || layout.align() > 16 {
            return take(layout, true);
        }
        let p = self.alloc(layout);
        if !p.is_null() {
            p.write_bytes(0, layout.size());
        }
        p
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        if layout.align() <= 16 {
            match (layout.size() > LARGEST, size > LARGEST) {
                (true, true) => return resize(p, layout, size),
                (false, false) if class(size) == class(layout.size()) => return p,
                _ => {}
            }
        } else {
            return resize(p, layout, size);
        }
        let q = self.alloc(new);
        if !q.is_null() {
            std::ptr::copy_nonoverlapping(p, q, layout.size().min(size));
            self.dealloc(p, layout);
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_fit() {
        for size in 1..=LARGEST {
            assert!(SIZES[class(size)] >= size, "{size}");
            assert!(class(size) == 0 || SIZES[class(size) - 1] < size, "{size}");
        }
    }

    /// Blocks stay apart and keep what's in them, across threads that end and a trim.
    #[test]
    fn blocks_are_whole() {
        let mut held: Vec<(usize, Layout, u8)> = Vec::new();
        for round in 0..6u8 {
            let made: Vec<(usize, Layout, u8)> = std::thread::scope(|s| {
                let threads: Vec<_> = (0..4u8)
                    .map(|t| {
                        s.spawn(move || {
                            let mut x = 12345u32 + t as u32 * 77 + round as u32;
                            let mut mine: Vec<(usize, Layout, u8)> = Vec::new();
                            for k in 0..40_000u32 {
                                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                let layout = Layout::from_size_align(1 + (x >> 8) as usize % 1200, 1 << (x % 5)).unwrap();
                                // SAFETY: allocated and freed with the same layout.
                                unsafe {
                                    let p = Heap.alloc(layout);
                                    assert_eq!(p as usize % layout.align(), 0);
                                    let mark = (k ^ t as u32) as u8;
                                    p.write_bytes(mark, layout.size());
                                    mine.push((p as usize, layout, mark));
                                    if x & 0x3000 != 0 {
                                        let (p, l, mark) = mine.swap_remove(x as usize % mine.len());
                                        let p = p as *mut u8;
                                        assert!((0..l.size()).all(|i| *p.add(i) == mark));
                                        let p = Heap.realloc(p, l, l.size() / 2 + 1);
                                        assert!((0..l.size() / 2 + 1).all(|i| *p.add(i) == mark));
                                        Heap.dealloc(p, Layout::from_size_align(l.size() / 2 + 1, l.align()).unwrap());
                                    }
                                }
                            }
                            mine
                        })
                    })
                    .collect();
                threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
            });
            // Those of the round before are freed here, on another thread.
            for (p, l, mark) in std::mem::replace(&mut held, made) {
                // SAFETY: as above.
                unsafe {
                    assert!((0..l.size()).all(|i| *(p as *mut u8).add(i) == mark));
                    Heap.dealloc(p as *mut u8, l);
                }
            }
            trim();
        }
        for (p, l, mark) in held {
            // SAFETY: as above.
            unsafe {
                assert!((0..l.size()).all(|i| *(p as *mut u8).add(i) == mark));
                Heap.dealloc(p as *mut u8, l);
            }
        }
    }
}
