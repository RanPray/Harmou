//! Binder between the programs of one HarmonyOS, without Linux' own, which an app may not use this way. What its driver
//! keeps lies in the memory they share; a message is copied once, by its sender, into what the receiver has mapped; a
//! thread sleeps on a word of that memory; open files travel over a socket.
//!
//! After Linux' public interface (include/uapi/linux/android/binder.h) and OpenHarmony's additions to it. How to do it
//! outside of a kernel was learned from Droidmony's runtime/binder.cc (AGPL-3.0).
//!
//! shortcut: one lock for all of it, as in Linux' first binder; give each process its own when calls are seen to wait.
use crate::kernel::*;
use crate::shared::{self, Lock, Shared, BUFFER, DATA, PROCS, ROOM};
use core::ptr::{addr_of, addr_of_mut, null_mut};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

// ---- lists ---- rings through the things themselves; a null `next` says "in none"
#[repr(C)]
struct Link { next: *mut Link, prev: *mut Link }
unsafe fn ring(l: *mut Link) { (*l).next = l; (*l).prev = l; }
unsafe fn is_empty(l: *mut Link) -> bool { (*l).next == l }
unsafe fn push(ring: *mut Link, l: *mut Link) {
    let last = (*ring).prev;
    ((*l).prev, (*l).next) = (last, ring);
    (*last).next = l;
    (*ring).prev = l;
}
unsafe fn take(l: *mut Link) {
    if (*l).next.is_null() { return; }
    (*(*l).next).prev = (*l).prev;
    (*(*l).prev).next = (*l).next;
    ((*l).next, (*l).prev) = (null_mut(), null_mut());
}

/// Something to be read by a thread or process. It stands first in what it is a part of.
#[repr(C)]
struct Work { link: Link, kind: u32 }
const CALL: u32 = 1;
const SENT: u32 = 2;
const COUNTS: u32 = 3;
const DEAD: u32 = 4;
const CLEARED: u32 = 5;

/// A part of a process' room for received messages; all of them in the order they lie in.
#[repr(C)]
struct Buffer { next: *mut Buffer, prev: *mut Buffer, at: u64, size: u64, data: u64, objects: u64, free: bool, one_way: bool, call: *mut Call, node: *mut Node }

/// The wish to hear of a node's end.
#[repr(C)]
struct Death { work: Work, cookie: u64, next: *mut Death, told: bool, given_up: bool, alone: bool }

/// A process' hold on a node of another.
#[repr(C)]
struct Ref { proc: *mut Proc, node: *mut Node, handle: u32, strong: i32, weak: i32, death: *mut Death, by_handle: *mut Ref, by_node: *mut Ref, of_node: *mut Ref }

/// An object that others can call. `proc` is null once its process has ended.
#[repr(C)]
struct Node {
    work: Work, proc: *mut Proc, ptr: u64, cookie: u64, strong: i32, weak: i32,
    /// What its process was told of holds on it, and whether its answer to that is still to come.
    told_strong: bool, told_weak: bool, due_strong: bool, due_weak: bool,
    label: bool, busy: bool, one_way: Link, refs: *mut Ref, next: *mut Node,
}

/// A message on its way, or a call that waits for its answer.
#[repr(C)]
struct Call { work: Work, from: *mut Thread, from_next: *mut Call, to: *mut Thread, to_next: *mut Call, proc: *mut Proc, buffer: *mut Buffer, node: *mut Node, code: u32, flags: u32, pid: u32, user: u32, token: u64, first_token: u64, files: u32, answer: bool, waits: bool, label: u64 }

#[repr(C)]
struct Thread {
    idle: Link, proc: *mut Proc, tls: u64, next: *mut Thread,
    event: AtomicU32, looper: u32, todo: Link, stack: *mut Call, sent: Work, more_sent: u32, error: u32,
    /// Of the caller that is served, and of this thread itself where it has set one.
    token: u64, first_token: u64, caller: u32, own_id: u32, own_token: u64, own_first: u64,
}
const REGISTERED: u32 = 1;
const ENTERED: u32 = 2;

#[repr(C)]
struct Proc {
    used: bool, dead: bool, context: u8, pid: u32, user: u32, at: u64, size: u64, todo: Link, idle: Link, idle_threads: i32,
    most: u32, forked: bool, started: u32, asked: u32, buffers: *mut Buffer, one_way_room: u64, threads: [*mut Thread; 32], next_handle: u32,
    /// Senders that copy into it just now.
    visitors: u32, told: *mut Death,
}

#[repr(C)]
struct Permissions { token: u32, bits: [u32; 64], next: *mut Permissions }

const NODES: usize = 4096;
const REFS: usize = 16384;
#[repr(C)]
pub struct Space {
    managers: [*mut Node; 3],
    /// Those that were named and that others do not know of yet: the thread that did it, and when.
    named: [(*mut Node, *mut Thread, u64); 3],
    free: [*mut u8; shared::KINDS as usize], used: [u64; shared::KINDS as usize],
    nodes: [*mut Node; NODES], handles: [*mut Ref; REFS], holds: [*mut Ref; REFS], allowed: [*mut Permissions; 1024],
    file: AtomicU32, procs: [Proc; PROCS],
}

trait Kind { const N: u64; }
impl Kind for Thread { const N: u64 = 0; }
impl Kind for Node { const N: u64 = 1; }
impl Kind for Ref { const N: u64 = 2; }
impl Kind for Call { const N: u64 = 3; }
impl Kind for Buffer { const N: u64 = 4; }
impl Kind for Death { const N: u64 = 5; }
impl Kind for Permissions { const N: u64 = 6; }

fn all() -> &'static Shared { shared::get().unwrap_or_else(|| die(b"harker: no memory for all", 0)) }
fn space() -> *mut Space { addr_of!(all().binder) as *mut Space }
fn lock() -> &'static Lock { let l = &all().lock; l.lock(); l }

// All below, up to "files", is called with the lock held.
unsafe fn new<T: Kind>() -> *mut T {
    let (s, k) = (space(), T::N as usize);
    let t = if (*s).free[k].is_null() {
        let at = (*s).used[k];
        if (at + 1) * size_of::<T>() as u64 > ROOM { die(b"harker: binder is full", T::N as i64 + 1); }
        (*s).used[k] += 1;
        (shared::AT + ROOM * (1 + T::N) + at * size_of::<T>() as u64) as *mut T
    } else {
        let t = (*s).free[k];
        (*s).free[k] = *(t as *mut *mut u8);
        t as *mut T
    };
    core::ptr::write_bytes(t, 0, 1);
    t
}
unsafe fn give_back<T: Kind>(t: *mut T) {
    let s = space();
    *(t as *mut *mut u8) = (*s).free[T::N as usize];
    (*s).free[T::N as usize] = t as *mut u8;
}

fn hash(a: u64, b: u64) -> usize { ((a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)) >> 40) as usize }

fn tls() -> u64 { let t; unsafe { core::arch::asm!("mrs {}, tpidr_el0", out(reg) t, options(nomem, nostack)) } t }

unsafe fn thread(p: *mut Proc) -> *mut Thread {
    let id = tls();
    let first = addr_of_mut!((*p).threads[(id >> 12 ^ id >> 6) as usize & 31]);
    let mut t = *first;
    while !t.is_null() { if (*t).tls == id { return t; } t = (*t).next; }
    let t = new::<Thread>();
    ((*t).proc, (*t).tls, (*t).next) = (p, id, *first);
    ring(addr_of_mut!((*t).todo));
    (*t).sent.kind = SENT;
    *first = t;
    t
}

unsafe fn wake(t: *mut Thread) { (*t).event.fetch_add(1, Release); shared::wake(&(*t).event, 1); }
/// Work for any thread of the process: the one that came last, whose memory is warm.
unsafe fn wake_proc(p: *mut Proc) {
    if is_empty(addr_of_mut!((*p).idle)) { return; }
    let t = (*p).idle.next as *mut Thread;
    stop_idle(t);
    wake(t);
}
unsafe fn stop_idle(t: *mut Thread) { if !(*t).idle.next.is_null() { take(addr_of_mut!((*t).idle)); (*(*t).proc).idle_threads -= 1; } }

unsafe fn node(p: *mut Proc, ptr: u64, make: Option<(u64, u32)>) -> *mut Node {
    let first = addr_of_mut!((*space()).nodes[hash(p as u64, ptr) % NODES]);
    let mut n = *first;
    while !n.is_null() { if (*n).proc == p && (*n).ptr == ptr { return n; } n = (*n).next; }
    let Some((cookie, flags)) = make else { return null_mut() };
    let n = new::<Node>();
    ((*n).proc, (*n).ptr, (*n).cookie, (*n).label, (*n).work.kind, (*n).next) = (p, ptr, cookie, flags & 0x1000 != 0, COUNTS, *first);
    ring(addr_of_mut!((*n).one_way));
    *first = n;
    n
}
unsafe fn unlist_node(n: *mut Node) {
    let mut at = addr_of_mut!((*space()).nodes[hash((*n).proc as u64, (*n).ptr) % NODES]);
    while !(*at).is_null() && *at != n { at = addr_of_mut!((**at).next); }
    if !(*at).is_null() { *at = (*n).next; }
}

/// Whether the node's process has to keep the object, and whether it has to keep what counts the holds on it.
unsafe fn wanted(n: *mut Node) -> (bool, bool) {
    let strong = (*n).strong > 0 || (*n).due_strong;
    (strong, strong || !(*n).refs.is_null() || (*n).weak > 0 || (*n).due_weak)
}
/// The holds on a node have changed. Of the first one the thread that sent the object hears itself, before anything else:
/// until then only its own hold keeps the object.
unsafe fn counts_changed(n: *mut Node, sender: *mut Thread) {
    if (*n).proc.is_null() {
        if (*n).refs.is_null() && (*n).strong <= 0 { give_back(n); }
        return;
    }
    if (*(*n).proc).dead { return; }
    let (strong, weak) = wanted(n);
    let work = addr_of_mut!((*n).work.link);
    if !sender.is_null() && (strong && !(*n).told_strong || weak && !(*n).told_weak) {
        take(work);
        push(addr_of_mut!((*sender).todo), work);
    } else if (*work).next.is_null() && (strong != (*n).told_strong || weak != (*n).told_weak) {
        push(addr_of_mut!((*(*n).proc).todo), work);
        wake_proc((*n).proc);
    }
}

unsafe fn by_handle(p: *mut Proc, handle: u32) -> *mut Ref {
    let mut r = (*space()).handles[hash(p as u64, handle as u64) % REFS];
    while !r.is_null() && !((*r).proc == p && (*r).handle == handle) { r = (*r).by_handle; }
    r
}
unsafe fn hold(p: *mut Proc, n: *mut Node) -> *mut Ref {
    let s = space();
    let first = addr_of_mut!((*s).holds[hash(p as u64, n as u64) % REFS]);
    let mut r = *first;
    while !r.is_null() { if (*r).proc == p && (*r).node == n { return r; } r = (*r).by_node; }
    let r = new::<Ref>();
    ((*r).proc, (*r).node, (*r).by_node, (*r).of_node) = (p, n, *first, (*n).refs);
    (*first, (*n).refs) = (r, r);
    if n != (*s).managers[(*p).context as usize] {
        let mut h = (*p).next_handle.max(1);
        while !by_handle(p, h).is_null() { h += 1; }
        ((*r).handle, (*p).next_handle) = (h, h + 1);
    }
    let first = addr_of_mut!((*s).handles[hash(p as u64, (*r).handle as u64) % REFS]);
    (*r).by_handle = *first;
    *first = r;
    r
}
unsafe fn drop_ref(r: *mut Ref) {
    let (s, p, n) = (space(), (*r).proc, (*r).node);
    let mut at = addr_of_mut!((*s).holds[hash(p as u64, n as u64) % REFS]);
    while *at != r { at = addr_of_mut!((**at).by_node); }
    *at = (*r).by_node;
    let mut at = addr_of_mut!((*s).handles[hash(p as u64, (*r).handle as u64) % REFS]);
    while *at != r { at = addr_of_mut!((**at).by_handle); }
    *at = (*r).by_handle;
    let mut at = addr_of_mut!((*n).refs);
    while *at != r { at = addr_of_mut!((**at).of_node); }
    *at = (*r).of_node;
    if (*r).handle != 0 { (*p).next_handle = (*p).next_handle.min((*r).handle); }
    let d = (*r).death;
    if !d.is_null() {
        take(addr_of_mut!((*d).work.link));
        // One that was told is given back once the program has said that it knows.
        if (*d).told { (*d).alone = true; } else { give_back(d); }
    }
    give_back(r);
}
unsafe fn count(r: *mut Ref, strong: bool, sender: *mut Thread) {
    if strong { (*r).strong += 1; if (*r).strong == 1 { (*(*r).node).strong += 1; } } else { (*r).weak += 1; }
    counts_changed((*r).node, sender);
}
unsafe fn uncount(r: *mut Ref, strong: bool) {
    let n = (*r).node;
    if strong { if (*r).strong > 0 { (*r).strong -= 1; if (*r).strong == 0 { (*n).strong -= 1; } } } else if (*r).weak > 0 { (*r).weak -= 1; }
    if (*r).strong <= 0 && (*r).weak <= 0 { drop_ref(r); }
    counts_changed(n, null_mut());
}

/// Where a buffer lies for everybody; its own process may only read it, at `Proc::at`.
unsafe fn place(p: *mut Proc, b: *mut Buffer) -> u64 { shared::AT + DATA + p.offset_from(addr_of!((*space()).procs) as *const Proc) as u64 * BUFFER + (*b).at }

/// The smallest free part that is large enough.
unsafe fn room(p: *mut Proc, size: u64, one_way: bool) -> *mut Buffer {
    let size = size.next_multiple_of(16).max(16);
    if one_way && (*p).one_way_room < size { return null_mut(); }
    let (mut best, mut b) = (null_mut::<Buffer>(), (*p).buffers);
    while !b.is_null() {
        if (*b).free && (*b).size >= size && (best.is_null() || (*b).size < (*best).size) { best = b; }
        b = (*b).next;
    }
    if best.is_null() { return best; }
    if (*best).size > size {
        let rest = new::<Buffer>();
        ((*rest).at, (*rest).size, (*rest).free, (*rest).prev, (*rest).next) = ((*best).at + size, (*best).size - size, true, best, (*best).next);
        if !(*rest).next.is_null() { (*(*rest).next).prev = rest; }
        ((*best).next, (*best).size) = (rest, size);
    }
    ((*best).free, (*best).one_way, (*best).call, (*best).node, (*best).data, (*best).objects) = (false, one_way, null_mut(), null_mut(), 0, 0);
    if one_way { (*p).one_way_room -= size; }
    best
}
unsafe fn free_room(p: *mut Proc, b: *mut Buffer) {
    if (*b).one_way { (*p).one_way_room += (*b).size; }
    (*b).free = true;
    // Joined with the one before it or behind it, where those are free.
    let mut b = b;
    if !(*b).prev.is_null() && (*(*b).prev).free { b = (*b).prev; }
    while !(*b).next.is_null() && (*(*b).next).free {
        let n = (*b).next;
        ((*b).size, (*b).next) = ((*b).size + (*n).size, (*n).next);
        if !(*b).next.is_null() { (*(*b).next).prev = b; }
        give_back(n);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Object { kind: u32, flags: u32, value: u64, cookie: u64 }
const BINDER: u32 = 0x7362_2a85;
const WEAK_BINDER: u32 = 0x7762_2a85;
const HANDLE: u32 = 0x7368_2a85;
const WEAK_HANDLE: u32 = 0x7768_2a85;
const FILE: u32 = 0x6664_2a85;

/// The objects of a message, as far as their places are good.
unsafe fn objects(at: u64, b: *mut Buffer) -> impl Iterator<Item = *mut Object> {
    let (data, list) = ((*b).data, at + (*b).data.next_multiple_of(8));
    (0..(*b).objects / 8).map_while(move |i| { let o = *((list + i * 8) as *const u64); (o & 3 == 0 && o.checked_add(24).is_some_and(|e| e <= data)).then(|| (at + o) as *mut Object) })
}

/// The receiver is done with a message: what its objects held is let go, and the next one-way message of its node may come.
unsafe fn done_with(p: *mut Proc, b: *mut Buffer) {
    if !(*b).call.is_null() { (*(*b).call).buffer = null_mut(); (*b).call = null_mut(); }
    for o in objects(place(p, b), b) {
        match (*o).kind {
            BINDER | WEAK_BINDER => {
                let n = node(p, (*o).value, None);
                if n.is_null() { continue; }
                if (*o).kind == BINDER { (*n).strong -= 1; } else { (*n).weak -= 1; }
                counts_changed(n, null_mut());
            }
            HANDLE | WEAK_HANDLE => { let r = by_handle(p, (*o).value as u32); if !r.is_null() { uncount(r, (*o).kind == HANDLE); } }
            _ => {}
        }
    }
    let n = (*b).node;
    if !n.is_null() {
        (*b).node = null_mut();
        if (*b).one_way && !(*n).proc.is_null() && !(*p).dead {
            let q = addr_of_mut!((*n).one_way);
            if is_empty(q) { (*n).busy = false; } else { let w = (*q).next; take(w); push(addr_of_mut!((*p).todo), w); wake_proc(p); }
        }
        (*n).strong -= 1;
        counts_changed(n, null_mut());
    }
    free_room(p, b);
}

/// "Sent" is told once for each message, though the next may go out before it is read.
unsafe fn tell_sent(t: *mut Thread) { if (*t).sent.link.next.is_null() { push(addr_of_mut!((*t).todo), addr_of_mut!((*t).sent.link)); } else { (*t).more_sent += 1; } }

/// A caller's wait ends with an error.
unsafe fn fail(c: *mut Call, error: u32) {
    let t = (*c).from;
    if !t.is_null() { ((*t).stack, (*t).error) = ((*c).from_next, error); wake(t); }
}
/// The call that `t` serves is over. Its buffer, which may be given back much later, has to forget it.
unsafe fn served(t: *mut Thread, c: *mut Call) {
    (*t).stack = (*c).to_next;
    if !(*c).buffer.is_null() { (*(*c).buffer).call = null_mut(); }
    give_back(c);
}
unsafe fn leave(p: *mut Proc) { (*p).visitors -= 1; if (*p).visitors == 0 && (*p).dead { bury(p); } }

// ---- this process ---- in a page that is empty again in a child, which then is a new user of binder
#[repr(C)]
struct Here { procs: [*mut Proc; 3], lock: Lock, socket: AtomicU32, came: [(u64, u32); 200] }
fn here() -> &'static mut Here {
    const { assert!(size_of::<Here>() <= 4096) }
    static PAGE: AtomicU64 = AtomicU64::new(0);
    let at = match PAGE.load(Acquire) {
        0 => {
            let new = map(0, 4096, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0).unwrap_or_else(|e| die(b"harker: no memory", e));
            call(MADVISE, [new, 4096, 18, 0, 0, 0]);
            match PAGE.compare_exchange(0, new, AcqRel, Acquire) { Ok(_) => new, Err(other) => { call(MUNMAP, [new, 4096, 0, 0, 0, 0]); other } }
        }
        at => at,
    };
    unsafe { &mut *(at as *mut Here) }
}

/// An open binder is a file of this odd size: its number alone may by now belong to something else.
const ODD: u64 = 0x6861_726b_6572;
fn context_of(fd: u64) -> Option<usize> {
    let mut st = [0u64; 16];
    if call(FSTAT, [fd, st.as_mut_ptr() as u64, 0, 0, 0, 0]) != 0 { return None; }
    st[6].checked_sub(ODD).filter(|c| *c < 3).map(|c| c as usize)
}

pub fn open(context: usize, flags: u64) -> i64 {
    if shared::get().is_none() { return -2; }
    let fd = call(MEMFD, [c"binder".as_ptr() as u64, (flags & 0o2000000 != 0) as u64, 0, 0, 0, 0]);
    if fd < 0 { return fd; }
    call(FTRUNCATE, [fd as u64, ODD + context as u64, 0, 0, 0, 0]);
    if !join(context) { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); return -12; }
    fd
}

/// Makes this process a user of binder, if it is none yet.
fn join(context: usize) -> bool {
    let Some(s) = shared::get() else { return false };
    let h = here();
    if h.procs[context].is_null() {
        shared::note();
        let pid = shared::own_pid();
        let l = lock();
        unsafe {
            let first = addr_of_mut!((*space()).procs) as *mut Proc;
            if let Some(p) = (0..PROCS).map(|i| first.add(i)).find(|p| !(**p).used) {
                core::ptr::write_bytes(p, 0, 1);
                ((*p).used, (*p).pid, (*p).context, (*p).user, (*p).next_handle) = (true, pid, context as u8, crate::me().ids[1], 1);
                ring(addr_of_mut!((*p).todo));
                ring(addr_of_mut!((*p).idle));
                h.procs[context] = p;
            }
        }
        l.unlock();
        if h.procs[context].is_null() { return false; }
        shared::keep_watch(s, pid);
    }
    true
}

/// What a process has told an open binder, for a child that goes on with the same one: where its room lies, how large, and how
/// many threads it may have. appspawn opens binder and then forks HarmonyOS' apps.
static SAID: [[AtomicU64; 3]; 3] = [const { [const { AtomicU64::new(0) }; 3] }; 3];
fn child(context: usize, fd: u64) -> *mut Proc {
    if !join(context) { return core::ptr::null_mut(); }
    let [at, size, most] = [0, 1, 2].map(|i| SAID[context][i].load(Acquire));
    // In the place of its parent's.
    if at != 0 && mmap([at, size, READ, PRIVATE | FIXED, fd, 0]).is_none_or(|r| r < 0) { return core::ptr::null_mut(); }
    let p = here().procs[context];
    unsafe { ((*p).most, (*p).forked) = (most as u32, true); }
    p
}

/// The room where a process receives. None: not a binder.
pub fn mmap(a: [u64; 6]) -> Option<i64> {
    shared::get()?;
    let context = context_of(a[4])?;
    let p = here().procs[context];
    if p.is_null() { return None; }
    // Files for this process may come as soon as others see its room.
    if own_socket() == 0 { return Some(-12); }
    let fd = shared::open();
    if fd < 0 { return Some(fd); }
    let size = a[1].min(BUFFER);
    let index = unsafe { p.offset_from(addr_of!((*space()).procs) as *const Proc) } as u64;
    let r = map(a[0], size, READ, SHARED | a[3] & (FIXED | FIXED_NOREPLACE), fd, DATA + index * BUFFER);
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
    let at = match r { Ok(at) => at, Err(e) => return Some(e) };
    let l = lock();
    unsafe {
        if (*p).buffers.is_null() {
            let b = new::<Buffer>();
            ((*b).size, (*b).free) = (size, true);
            ((*p).buffers, (*p).size, (*p).one_way_room) = (b, size, size / 2);
        }
        (*p).at = at;
    }
    SAID[context][0].store(at, Release);
    SAID[context][1].store(a[1], Release);
    l.unlock();
    Some(at as i64)
}

// ---- files ---- each goes with a number of its own, as they may come in another order than they are read
fn own_socket() -> u32 {
    let h = here();
    if h.socket.load(Acquire) != 0 { return h.socket.load(Acquire); }
    h.lock.lock();
    if h.socket.load(Acquire) == 0 {
        let fd = call(SOCKET, [1, 0o2000002, 0, 0, 0, 0]);
        let (name, len) = shared::socket_name(all(), b'f', shared::own_pid());
        if fd > 0 {
            // High up, where programs that close all they know of do not look.
            let high = call(25, [fd as u64, 1030, 900, 0, 0, 0]);
            let fd = if high > 0 { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); high } else { fd };
            if call(BIND, [fd as u64, name.as_ptr() as u64, len, 0, 0, 0]) == 0 { h.socket.store(fd as u32, Release); } else { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); }
        }
    }
    h.lock.unlock();
    h.socket.load(Acquire)
}

#[repr(C)]
struct Message { name: u64, name_len: u64, parts: *const [u64; 2], count: u64, control: *mut Control, control_len: u64, flags: u64 }
#[repr(C)]
struct Control { len: u64, level: u32, kind: u32, fd: u32, _pad: u32 }

fn send_file(pid: u32, number: u64, fd: u32) -> bool {
    let socket = own_socket();
    let (name, len) = shared::socket_name(all(), b'f', pid);
    let part = [&number as *const _ as u64, 8];
    let mut c = Control { len: 20, level: 1, kind: 1, fd, _pad: 0 };
    let m = Message { name: name.as_ptr() as u64, name_len: len, parts: &part, count: 1, control: &mut c, control_len: size_of::<Control>() as u64, flags: 0 };
    loop {
        match call(SENDMSG, [socket as u64, &m as *const _ as u64, 0, 0, 0, 0]) { 8 => return true, -4 => {} _ => return false }
    }
}
fn take_file(number: u64) -> i64 {
    let h = here();
    h.lock.lock();
    let mut got = -9;
    if let Some(e) = h.came.iter_mut().find(|e| e.0 == number) { got = e.1 as i64; *e = (0, 0); }
    while got < 0 {
        let mut n = 0u64;
        let part = [&mut n as *mut _ as u64, 8];
        let mut c = Control { len: 0, level: 0, kind: 0, fd: 0, _pad: 0 };
        let mut m = Message { name: 0, name_len: 0, parts: &part, count: 1, control: &mut c, control_len: size_of::<Control>() as u64, flags: 0 };
        // Without waiting: what belongs to a message was sent before it.
        match call(RECVMSG, [h.socket.load(Relaxed) as u64, &mut m as *mut _ as u64, 0x4000_0040, 0, 0, 0]) { 8 if c.len >= 20 => {} -4 => continue, _ => break }
        if n == number { got = c.fd as i64; } else if let Some(e) = h.came.iter_mut().find(|e| e.0 == 0) { *e = (n, c.fd); } else { call(CLOSE, [c.fd as u64, 0, 0, 0, 0, 0]); }
    }
    h.lock.unlock();
    got
}

// ---- what programs say and hear ----
const fn code(dir: u32, kind: u8, n: u32, size: u32) -> u32 { dir << 30 | size << 16 | (kind as u32) << 8 | n }
const fn hear(n: u32, size: u32) -> u32 { code(if size > 0 { 2 } else { 0 }, b'r', n, size) }
const fn tell(n: u32, size: u32) -> u32 { code(if size > 0 { 1 } else { 0 }, b'c', n, size) }
const R_OK: u32 = hear(6, 0);
const R_DEAD: u32 = hear(5, 0);
const R_FAILED: u32 = hear(17, 0);
const R_NOOP: u32 = hear(12, 0);
const R_SPAWN: u32 = hear(13, 0);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Data { target: u64, cookie: u64, code: u32, flags: u32, pid: u32, user: u32, size: u64, objects_size: u64, at: u64, objects: u64 }
#[repr(C)]
struct WriteRead { write: u64, written: u64, from: u64, read: u64, was_read: u64, to: u64 }

unsafe fn bytes(from: u64, to: u64, n: u64) { core::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, n as usize); }

/// Sends a call, a one-way message or an answer. The error is what the sender hears.
unsafe fn send(p: *mut Proc, t: *mut Thread, d: Data, answer: bool) -> Result<(), u32> {
    let one_way = !answer && d.flags & 1 != 0;
    let l = lock();
    // To whom.
    let (mut node_, mut thread_, mut served_) = (null_mut::<Node>(), null_mut::<Thread>(), null_mut::<Call>());
    let to = if answer {
        served_ = (*t).stack;
        if served_.is_null() || (*served_).to != t { l.unlock(); return Err(R_FAILED); }
        thread_ = (*served_).from;
        if thread_.is_null() || (*(*thread_).proc).dead { served(t, served_); l.unlock(); return Err(R_DEAD); }
        (*thread_).proc
    } else {
        node_ = if d.target as u32 == 0 { (*space()).managers[(*p).context as usize] } else {
            let r = by_handle(p, d.target as u32);
            if r.is_null() || (*r).strong <= 0 { l.unlock(); return Err(R_FAILED); }
            (*r).node
        };
        if node_.is_null() || (*node_).proc.is_null() || (*(*node_).proc).dead { l.unlock(); return Err(R_DEAD); }
        let to = (*node_).proc;
        // A process that waits for us is called in the very thread that waits.
        let mut c = (*t).stack;
        while !one_way && !c.is_null() {
            if (*c).to == t {
                if !(*c).from.is_null() && (*(*c).from).proc == to { thread_ = (*c).from; break; }
                c = (*c).to_next;
            } else { c = (*c).from_next; }
        }
        to
    };
    if (*to).at == 0 || d.size > BUFFER || d.objects_size > BUFFER { let dead = (*to).at == 0; l.unlock(); return Err(if dead { R_DEAD } else { R_FAILED }); }
    let (size, list) = (d.size.next_multiple_of(8), d.objects_size & !7);
    const LABEL: &[u8] = b"u:r:init:s0\0\0\0\0\0";
    let label = !answer && (*node_).label;
    let b = room(to, size + list + if label { LABEL.len() as u64 } else { 0 }, one_way);
    if b.is_null() { l.unlock(); say(b"harker: binder: a receiver has no room\n"); return Err(R_FAILED); }
    (*to).visitors += 1;
    let c = new::<Call>();
    if !node_.is_null() { (*node_).strong += 1; }
    l.unlock();

    let at = place(to, b);
    bytes(d.at, at, d.size);
    bytes(d.objects, at + size, list);
    if label { bytes(LABEL.as_ptr() as u64, at + size + list, LABEL.len() as u64); }

    // What its objects are for the receiver. `objects` counts those that are changed, for the way back.
    let l = lock();
    ((*b).data, (*b).objects, (*b).call, (*b).node) = (d.size, list, c, node_);
    let (mut good, mut files) = (0, 0);
    for o in objects(at, b) {
        let strong = matches!((*o).kind, BINDER | HANDLE);
        match (*o).kind {
            BINDER | WEAK_BINDER => {
                let r = hold(to, node(p, (*o).value, Some(((*o).cookie, (*o).flags))));
                count(r, strong, t);
                ((*o).kind, (*o).value, (*o).cookie) = (if strong { HANDLE } else { WEAK_HANDLE }, (*r).handle as u64, 0);
            }
            HANDLE | WEAK_HANDLE => {
                let n = if (*o).value as u32 == 0 { (*space()).managers[(*p).context as usize] } else {
                    let r = by_handle(p, (*o).value as u32);
                    if r.is_null() || strong && (*r).strong <= 0 { null_mut() } else { (*r).node }
                };
                if n.is_null() { break; }
                if (*n).proc == to {
                    ((*o).kind, (*o).value, (*o).cookie) = (if strong { BINDER } else { WEAK_BINDER }, (*n).ptr, (*n).cookie);
                    if strong { (*n).strong += 1; } else { (*n).weak += 1; }
                    counts_changed(n, null_mut());
                } else {
                    let r = hold(to, n);
                    count(r, strong, null_mut());
                    ((*o).value, (*o).cookie) = ((*r).handle as u64, 0);
                }
            }
            FILE => { files += 1; (*o).cookie = (shared::own_pid() as u64) << 32 | (*space()).file.fetch_add(1, Relaxed) as u64; }
            _ => { say(b"harker: binder: an object of an unknown kind\n"); break; }
        }
        good += 8;
    }
    let mut error = if good == list { 0 } else { R_FAILED };
    (*b).objects = good;
    l.unlock();
    if files > 0 && error == 0 && objects(at, b).any(|o| (*o).kind == FILE && !send_file((*to).pid, (*o).cookie, (*o).value as u32)) { error = R_FAILED; }

    let l = lock();
    if error == 0 && ((*to).dead || !node_.is_null() && (*node_).proc.is_null()) { error = R_DEAD; }
    if error != 0 {
        // It was none of the node's one-way messages yet.
        if (*b).one_way { (*to).one_way_room += (*b).size; (*b).one_way = false; }
        done_with(to, b);
        give_back(c);
        if answer { if error == R_FAILED { fail(served_, R_FAILED); } served(t, served_); }
        leave(to);
        l.unlock();
        return Err(error);
    }
    leave(to);
    let m = crate::me();
    if (*t).own_id != 0 && (*t).own_id != call(GETTID, [0; 6]) as u32 { ((*t).own_id, (*t).own_token, (*t).own_first) = (0, 0, 0); }
    (*c).work.kind = CALL;
    ((*c).proc, (*c).buffer, (*c).node, (*c).code, (*c).flags, (*c).pid, (*c).user) = (to, b, node_, d.code, d.flags, (*p).pid, m.ids[1]);
    ((*c).token, (*c).first_token) = (if (*t).own_token != 0 { (*t).own_token } else { m.token }, if (*t).own_first != 0 { (*t).own_first } else { m.first_token });
    ((*c).files, (*c).answer, (*c).label) = (files, answer, if label { (*b).at + size + list } else { u64::MAX });
    let work = addr_of_mut!((*c).work.link);
    if answer {
        (*thread_).stack = (*served_).from_next;
        served(t, served_);
        push(addr_of_mut!((*thread_).todo), work);
        tell_sent(t);
        wake(thread_);
    } else if one_way {
        tell_sent(t);
        // One after the other for each node.
        if (*node_).busy { push(addr_of_mut!((*node_).one_way), work); } else { (*node_).busy = true; push(addr_of_mut!((*to).todo), work); wake_proc(to); }
    } else {
        ((*c).waits, (*c).from, (*c).from_next) = (true, t, (*t).stack);
        (*t).stack = c;
        if thread_.is_null() { push(addr_of_mut!((*to).todo), work); wake_proc(to); } else { push(addr_of_mut!((*thread_).todo), work); wake(thread_); }
        // "Sent" comes together with the answer, so that the caller wakes once.
        tell_sent(t);
    }
    l.unlock();
    Ok(())
}

unsafe fn write(p: *mut Proc, t: *mut Thread, w: &mut WriteRead) -> i64 {
    let end = w.from + w.write;
    let mut at = w.from + w.written;
    let get = |at: u64| core::ptr::read_unaligned(at as *const u64);
    while at + 4 <= end && (*t).error == 0 {
        let what = core::ptr::read_unaligned(at as *const u32);
        let (a, size) = (at + 4, (what >> 16 & 0x3fff) as u64);
        at = a + size;
        if at > end { return -22; }
        match what {
            _ if what == tell(0, 64) || what == tell(1, 64) || what == tell(17, 72) || what == tell(18, 72) => {
                let answer = matches!(what & 255, 1 | 18);
                if let Err(e) = send(p, t, core::ptr::read_unaligned(a as *const Data), answer) {
                    // Who answers hears nothing of a caller that is gone.
                    (*t).error = if answer { R_OK } else { e };
                }
            }
            _ if what == tell(3, 8) => {
                let l = lock();
                let (v, mut b) = (get(a), (*p).buffers);
                while !b.is_null() && ((*b).free || (*p).at + (*b).at != v) { b = (*b).next; }
                if !b.is_null() { done_with(p, b); }
                l.unlock();
            }
            _ if size == 4 && matches!(what & 255, 4..=7) => {
                let (h, strong) = (core::ptr::read_unaligned(a as *const u32), matches!(what & 255, 5 | 6));
                let l = lock();
                let mut r = by_handle(p, h);
                if matches!(what & 255, 4 | 5) {
                    let manager = (*space()).managers[(*p).context as usize];
                    if r.is_null() && h == 0 && !manager.is_null() && (*manager).proc != p { r = hold(p, manager); }
                    // One that nobody holds any more cannot be brought back, only sent again by its owner.
                    if !r.is_null() && !(strong && (*r).strong <= 0 && (*(*r).node).strong <= 0 && (*r).node != manager) { count(r, strong, null_mut()); }
                } else if !r.is_null() { uncount(r, strong); }
                l.unlock();
            }
            _ if size == 16 && matches!(what & 255, 8 | 9) => {
                let l = lock();
                let n = node(p, get(a), None);
                if !n.is_null() { if what & 255 == 9 { (*n).due_strong = false; } else { (*n).due_weak = false; } counts_changed(n, null_mut()); }
                l.unlock();
            }
            _ if size == 0 && matches!(what & 255, 11..=13) => {
                let l = lock();
                match what & 255 {
                    11 => { (*t).looper |= REGISTERED; if (*p).asked > 0 { (*p).asked -= 1; (*p).started += 1; } }
                    12 => (*t).looper |= ENTERED,
                    _ => (*t).looper = 0,
                }
                l.unlock();
            }
            _ if size == 12 && matches!(what & 255, 14 | 15) => {
                let (h, cookie) = (core::ptr::read_unaligned(a as *const u32), get(a + 4));
                let l = lock();
                let r = by_handle(p, h);
                if !r.is_null() && what & 255 == 14 && (*r).death.is_null() {
                    let d = new::<Death>();
                    ((*d).cookie, (*d).work.kind, (*r).death) = (cookie, DEAD, d);
                    let owner = (*(*r).node).proc;
                    if owner.is_null() || (*owner).dead { push(addr_of_mut!((*p).todo), addr_of_mut!((*d).work.link)); wake_proc(p); }
                } else if !r.is_null() && what & 255 == 15 && !(*r).death.is_null() {
                    let d = (*r).death;
                    (*r).death = null_mut();
                    // While the program still works on the news, it may not hear that the wish is gone.
                    if (*d).told { (*d).given_up = true; } else { take(addr_of_mut!((*d).work.link)); cleared(p, t, d); }
                }
                l.unlock();
            }
            _ if what == tell(16, 8) => {
                let l = lock();
                let (v, mut at) = (get(a), addr_of_mut!((*p).told));
                while !(*at).is_null() && (**at).cookie != v { at = addr_of_mut!((**at).next); }
                let d = *at;
                if !d.is_null() {
                    *at = (*d).next;
                    (*d).told = false;
                    if (*d).given_up { cleared(p, t, d); } else if (*d).alone { give_back(d); }
                }
                l.unlock();
            }
            _ => { say(b"harker: binder: an unknown command\n"); return -22; }
        }
        w.written = at - w.from;
    }
    0
}
unsafe fn cleared(p: *mut Proc, t: *mut Thread, d: *mut Death) {
    (*d).work.kind = CLEARED;
    if (*t).looper != 0 { push(addr_of_mut!((*t).todo), addr_of_mut!((*d).work.link)); } else { push(addr_of_mut!((*p).todo), addr_of_mut!((*d).work.link)); wake_proc(p); }
}

unsafe fn read(p: *mut Proc, t: *mut Thread, w: &mut WriteRead) -> i64 {
    let (start, end) = (w.to, w.to + w.read);
    let mut at = start + w.was_read;
    macro_rules! put { ($($v:expr),*) => { $( { let v = $v; core::ptr::write_unaligned(at as *mut _, v); at += size_of_val(&v) as u64; } )* } }
    let whole = at == start;
    if whole { put!(R_NOOP); }
    let mut any = false;
    // Whether this read may take what any thread of the process can do is decided once: one that only fetches its "sent"
    // must not get a stranger's call on top, as it may hold what that call needs.
    let mut open = None;
    loop {
        let l = lock();
        let seen = (*t).event.load(Acquire);
        if (*t).error != 0 { put!((*t).error); (*t).error = 0; l.unlock(); break; }
        let (own, procs) = (addr_of_mut!((*t).todo), addr_of_mut!((*p).todo));
        let open_ = *open.get_or_insert((*t).stack.is_null() && is_empty(own) && (*t).looper != 0);
        let next = if !is_empty(own) { (*own).next } else if open_ && !is_empty(procs) { (*procs).next } else { null_mut() };
        if next.is_null() {
            if any { l.unlock(); break; }
            if open_ && (*t).idle.next.is_null() {
                // At the front: the one that worked last is the first to work again.
                push((*p).idle.next, addr_of_mut!((*t).idle));
                (*p).idle_threads += 1;
            }
            l.unlock();
            let mut r = 0;
            for _ in 0..60 { if (*t).event.load(Acquire) != seen { break; } core::hint::spin_loop(); }
            if (*t).event.load(Acquire) == seen { r = shared::wait(&(*t).event, seen, None); }
            if !(*t).idle.next.is_null() { let l = lock(); stop_idle(t); l.unlock(); }
            if r == -4 && (*t).event.load(Acquire) == seen { w.was_read = at - start; return -4; }
            open = None;
            continue;
        }
        if end - at < 80 { l.unlock(); break; }
        let kind = (*(next as *mut Work)).kind;
        // A caller waits for the answer; its "sent" alone is no news.
        if kind == SENT && !any && (*own).prev == next && !(*t).stack.is_null() && (*(*t).stack).from == t && w.read > 0 && (*t).more_sent == 0 {
            l.unlock();
            let r = if (*t).event.load(Acquire) == seen { shared::wait(&(*t).event, seen, None) } else { 0 };
            if r != -4 || (*t).event.load(Acquire) != seen { continue; }
            let l = lock();
            take(next);
            l.unlock();
            put!(R_OK);
            break;
        }
        take(next);
        match kind {
            COUNTS => {
                let n = next as *mut Node;
                let (strong, weak) = wanted(n);
                let (ptr, cookie) = ((*n).ptr, (*n).cookie);
                if weak && !(*n).told_weak { ((*n).told_weak, (*n).due_weak) = (true, true); put!(hear(7, 16), ptr, cookie); any = true; }
                if strong && !(*n).told_strong { ((*n).told_strong, (*n).due_strong) = (true, true); put!(hear(8, 16), ptr, cookie); any = true; }
                if !strong && (*n).told_strong { (*n).told_strong = false; put!(hear(9, 16), ptr, cookie); any = true; }
                if !weak {
                    if (*n).told_weak { put!(hear(10, 16), ptr, cookie); any = true; }
                    unlist_node(n);
                    give_back(n);
                }
                l.unlock();
            }
            SENT => {
                if (*t).more_sent > 0 { (*t).more_sent -= 1; push(own, next); }
                l.unlock();
                put!(R_OK);
                any = true;
            }
            DEAD => {
                let d = next as *mut Death;
                ((*d).told, (*d).next, (*p).told) = (true, (*p).told, d);
                put!(hear(15, 8), (*d).cookie);
                l.unlock();
                break;
            }
            CLEARED => {
                let d = next as *mut Death;
                put!(hear(16, 8), (*d).cookie);
                give_back(d);
                l.unlock();
                any = true;
            }
            _ => {
                let c = next as *mut Call;
                let b = (*c).buffer;
                let mut d = Data { code: (*c).code, flags: (*c).flags, pid: shared::seen((*c).pid as i64) as u32, user: (*c).user, size: (*b).data, objects_size: (*b).objects, at: (*p).at + (*b).at, ..Default::default() };
                d.objects = d.at + d.size.next_multiple_of(8);
                if !(*c).node.is_null() { (d.target, d.cookie) = ((*(*c).node).ptr, (*(*c).node).cookie); }
                let (answer, files, label) = ((*c).answer, (*c).files, (*c).label);
                if !answer { ((*t).caller, (*t).token, (*t).first_token) = (d.pid, (*c).token, (*c).first_token); }
                if (*c).waits { ((*c).to, (*c).to_next, (*t).stack) = (t, (*t).stack, c); } else { (*b).call = null_mut(); give_back(c); }
                // The library in a child still counts its parent's threads, and would wait for them to answer calls.
                let alone = (*p).forked && (*p).started == 0;
                let more = whole && (!answer || alone) && (*p).asked == 0 && (*p).idle_threads == 0 && (*p).started < (*p).most && ((*t).looper != 0 || alone);
                if more { (*p).asked += 1; }
                l.unlock();
                if files > 0 { for o in objects(place(p, b), b).filter(|o| (**o).kind == FILE) { ((*o).value, (*o).cookie) = (take_file((*o).cookie) as u32 as u64, 0); } }
                if more { core::ptr::write_unaligned(start as *mut u32, R_SPAWN); }
                if label != u64::MAX { put!(hear(2, 72), d, (*p).at + label); } else { put!(hear(if answer { 3 } else { 2 }, 64), d); }
                break;
            }
        }
    }
    w.was_read = at - start;
    0
}

/// What is left of a process that has ended, once nobody copies into it any more.
unsafe fn bury(p: *mut Proc) {
    let mut b = (*p).buffers;
    while !b.is_null() { if !(*b).free { (*b).one_way = false; done_with(p, b); b = (*p).buffers; } else { b = (*b).next; } }
    if !(*p).buffers.is_null() { give_back((*p).buffers); (*p).buffers = null_mut(); }
    for i in 0..REFS {
        let mut r = (*space()).handles[i];
        while !r.is_null() {
            let next = (*r).by_handle;
            if (*r).proc == p { let n = (*r).node; if (*r).strong > 0 { (*n).strong -= 1; } drop_ref(r); counts_changed(n, null_mut()); }
            r = next;
        }
    }
    while !(*p).told.is_null() { let d = (*p).told; (*p).told = (*d).next; give_back(d); }
    (*p).used = false;
}

/// A message that nobody will read.
unsafe fn lose(w: *mut Link) {
    take(w);
    if (*(w as *mut Work)).kind != CALL { return; }
    let c = w as *mut Call;
    if (*c).waits { fail(c, R_DEAD); }
    if !(*c).buffer.is_null() { (*(*c).buffer).call = null_mut(); }
    give_back(c);
}

/// The keeper has seen a process end: its callers hear of it, and those that wished to.
pub fn ended(s: &Shared, pid: u32) {
    s.lock.lock();
    unsafe {
        let first = addr_of_mut!((*space()).procs) as *mut Proc;
        for p in (0..PROCS).map(|i| first.add(i)) {
            if !(*p).used || (*p).dead || (*p).pid != pid { continue; }
            (*p).dead = true;
            for i in 0..NODES {
                let mut n = (*space()).nodes[i];
                while !n.is_null() {
                    let next = (*n).next;
                    if (*n).proc == p {
                        take(addr_of_mut!((*n).work.link));
                        while !is_empty(addr_of_mut!((*n).one_way)) { lose((*n).one_way.next); }
                        let mut r = (*n).refs;
                        while !r.is_null() {
                            let d = (*r).death;
                            if !d.is_null() && !(*d).told && (*d).work.link.next.is_null() { push(addr_of_mut!((*(*r).proc).todo), addr_of_mut!((*d).work.link)); wake_proc((*r).proc); }
                            r = (*r).of_node;
                        }
                        let m = &mut (*space()).managers[(*p).context as usize];
                        // Its own hold as the manager ends too.
                        if *m == n { *m = null_mut(); (*n).strong -= 1; }
                        let named = &mut (*space()).named[(*p).context as usize];
                        if named.0 == n { named.0 = null_mut(); (*n).strong -= 1; }
                        unlist_node(n);
                        (*n).proc = null_mut();
                        counts_changed(n, null_mut());
                    }
                    n = next;
                }
            }
            while !is_empty(addr_of_mut!((*p).todo)) { lose((*p).todo.next); }
            for i in 0..(*p).threads.len() {
                let mut t = (*p).threads[i];
                while !t.is_null() {
                    while !is_empty(addr_of_mut!((*t).todo)) { lose((*t).todo.next); }
                    let mut c = (*t).stack;
                    while !c.is_null() {
                        if (*c).to == t {
                            let next = (*c).to_next;
                            fail(c, R_DEAD);
                            if !(*c).buffer.is_null() { (*(*c).buffer).call = null_mut(); }
                            give_back(c);
                            c = next;
                        } else { (*c).from = null_mut(); c = (*c).from_next; }
                    }
                    let next = (*t).next;
                    give_back(t);
                    t = next;
                }
                (*p).threads[i] = null_mut();
            }
            if (*p).visitors == 0 { bury(p); }
        }
    }
    s.lock.unlock();
}

/// The steady clock in milliseconds.
unsafe fn moment() -> u64 {
    let mut t = [0u64; 2];
    call(113, [1, t.as_mut_ptr() as u64, 0, 0, 0, 0]);
    t[0] * 1000 + t[1] / 1_000_000
}

/// An ioctl that may be binder's or the access tokens'. None: neither.
pub unsafe fn ioctl(fd: u64, what: u32, a: u64) -> Option<i64> {
    shared::get()?;
    if what >> 8 & 255 == b'A' as u32 { return tokens(what & 255, a); }
    // dma-buf has the same letter.
    let c = context_of(fd)?;
    let mut p = here().procs[c];
    if p.is_null() { p = child(c, fd); }
    if p.is_null() { return Some(-12); }
    let l = lock();
    let t = thread(p);
    let named = addr_of_mut!((*space()).named[c]);
    if !(*named).0.is_null() && ((*named).1 == t || moment() > (*named).2 + 50) { ((*space()).managers[c], (*named).0) = ((*named).0, null_mut()); }
    l.unlock();
    Some(match what & 255 {
        1 => {
            let w = &mut *(a as *mut WriteRead);
            if w.write > w.written { let r = write(p, t, w); if r != 0 { w.was_read = 0; return Some(r); } }
            if w.read > w.was_read { read(p, t, w) } else { 0 }
        }
        5 => { (*p).most = *(a as *const u32); SAID[c][2].store((*p).most as u64, Release); 0 }
        n @ (7 | 13) => {
            let o = if n == 13 { *(a as *const Object) } else { Object { kind: 0, flags: 0, value: 0, cookie: 0 } };
            let l = lock();
            let m = addr_of_mut!((*space()).managers[c]);
            let r = if !(*m).is_null() || !(*named).0.is_null() { -16 } else {
                let n = node(p, o.value, Some((o.cookie, o.flags)));
                // Others hear of it at this thread's next call or a moment later: HarmonyOS' library notes its object only after
                // this one, and whoever had asked in between would end samgr. samgr may wait for init before that next call, and
                // init for a service that waits for samgr, so the moment must pass by itself.
                ((*n).strong, (*n).told_strong, (*n).told_weak, *named) = ((*n).strong + 1, true, true, (n, t, moment()));
                0
            };
            l.unlock();
            r
        }
        8 => {
            let l = lock();
            if (*t).stack.is_null() && is_empty(addr_of_mut!((*t).todo)) {
                let mut at = addr_of_mut!((*p).threads[((*t).tls >> 12 ^ (*t).tls >> 6) as usize & 31]);
                while *at != t { at = addr_of_mut!((**at).next); }
                *at = (*t).next;
                give_back(t);
            }
            l.unlock();
            0
        }
        9 => { *(a as *mut u32) = 8; 0 }
        // What OpenHarmony's has more: tokens, and who sent.
        30 => { *(a as *mut u64) = 5; 0 }
        n @ (31 | 32) => {
            let o = a as *mut u64;
            (*o, *o.add(1), *o.add(2), *o.add(3)) = ((*t).token, (*t).first_token, 0, 0);
            if n == 32 { *o.add(4) = (*t).caller as u64; }
            0
        }
        3 | 6 | 14 | 16 | 33 => 0,
        _ => { static TOLD: AtomicBool = AtomicBool::new(false); if !TOLD.swap(true, Relaxed) { say(b"harker: binder: an unknown request\n"); } -22 }
    })
}

/// /dev/access_token_id: who asks, in HarmonyOS' own terms, and what each may do.
unsafe fn tokens(what: u32, a: u64) -> Option<i64> {
    if !(1..=8).contains(&what) { return None; }
    let p = here().procs[0];
    let id = call(GETTID, [0; 6]) as u32;
    let main = id == shared::own_pid();
    let t = if p.is_null() { null_mut() } else { let l = lock(); let t = thread(p); l.unlock(); t };
    if !t.is_null() && (*t).own_id != 0 && (*t).own_id != id { ((*t).own_id, (*t).own_token, (*t).own_first) = (0, 0, 0); }
    let m = crate::me_mut();
    let v = a as *mut u64;
    let allowed = |token: u32| addr_of_mut!((*space()).allowed[token.wrapping_mul(2_654_435_761) as usize >> 22]);
    Some(match what {
        1 => { *v = if !t.is_null() && (*t).own_token != 0 { (*t).own_token } else { m.token }; 0 }
        2 => { if main || t.is_null() { m.token = *v; shared::note(); if !t.is_null() { (*t).own_token = 0; } } else { ((*t).own_token, (*t).own_id) = (*v, id); } 0 }
        3 => { *v = if !t.is_null() && (*t).own_first != 0 { (*t).own_first } else { m.first_token }; 0 }
        4 => { if main || t.is_null() { m.first_token = *v; shared::note(); } else { ((*t).own_first, (*t).own_id) = (*v, id); } 0 }
        5 => {
            let q = a as *const u32;
            let l = lock();
            let first = allowed(*q);
            let mut e = *first;
            while !e.is_null() && (*e).token != *q { e = (*e).next; }
            if e.is_null() { e = new::<Permissions>(); ((*e).token, (*e).next) = (*q, *first); *first = e; }
            (*e).bits.copy_from_slice(core::slice::from_raw_parts(q.add(1), 64));
            l.unlock();
            0
        }
        6 => {
            let q = *(a as *const u32);
            let l = lock();
            let mut at = allowed(q);
            while !(*at).is_null() && (**at).token != q { at = addr_of_mut!((**at).next); }
            if !(*at).is_null() { let e = *at; *at = (*e).next; give_back(e); }
            l.unlock();
            0
        }
        _ => {
            // token, number of the permission, and whether it is given
            let q = a as *const u32;
            let (token, n, yes) = (*q, *q.add(1), *(q.add(2) as *const u8) != 0);
            if n >= 2048 { return Some(-22); }
            let l = lock();
            let mut e = *allowed(token);
            while !e.is_null() && (*e).token != token { e = (*e).next; }
            let r = if e.is_null() { if what == 8 { -61 } else { 0 } } else {
                let bits = &mut (*e).bits[n as usize / 32];
                if what == 7 { (*bits >> (n % 32) & 1) as i64 } else { if yes { *bits |= 1 << (n % 32); } else { *bits &= !(1 << (n % 32)); } 0 }
            };
            l.unlock();
            r
        }
    })
}
