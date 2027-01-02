//! What all programs of one HarmonyOS have in common: a file beside its root, mapped at the same place in each of them,
//! so that an address in it means the same to all.
//! shortcut: Android writes the file's changed pages to its storage now and then; memory without a file would not.
use crate::kernel::*;
use crate::me_mut;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use harker::path::Buf;
use harker::process::{identity_offset, Identity, PID_LIMIT};

pub const AT: u64 = 0x21_0000_0000;
/// Rooms for each kind of thing begin after the head, and after them what processes receive.
pub const ROOM: u64 = 64 << 20;
pub const KINDS: u64 = 7;
pub const DATA: u64 = ROOM * (1 + KINDS);
pub const PROCS: usize = 512;
/// How much one process can have received and not yet given back.
pub const BUFFER: u64 = 4 << 20;
// Each Linux PID gets its own slot beyond the existing Binder buffers. Only
// pages that ever hold a live process are touched in the sparse file.
const IDENTITIES: u64 = DATA + PROCS as u64 * BUFFER;
const SIZE: u64 = (IDENTITIES + (PID_LIMIT * size_of::<Identity>()) as u64).next_multiple_of(4096);

#[repr(C)]
pub struct Shared {
    /// The process that HarmonyOS knows as number 1, as Android numbers it.
    pub init: AtomicU32,
    /// Tells this start of HarmonyOS from others.
    pub mark: AtomicU64,
    pub lock: Lock,
    /// What is mounted for all.
    pub mounting: Lock,
    pub mounts: harker::mounts::Table,
    identities: Lock,
    /// Which refusals are written down already, and how many.
    pub told: [AtomicU64; 512],
    pub tells: AtomicU32,
    pub binder: crate::binder::Space,
}

static mut THERE: bool = false;

#[inline(always)]
pub fn get() -> Option<&'static Shared> { unsafe { THERE.then(|| &*(AT as *const Shared)) } }

/// `first`: HarmonyOS starts with this program, and finds nothing of the last time.
pub unsafe fn attach(root: &[u8], first: bool) {
    const { assert!(size_of::<Shared>() as u64 <= ROOM) }
    let mut b = Buf::new();
    if b.add(root).is_err() || b.add(b"/../shared").is_err() { return; }
    let path = b.zero() as u64;
    // A new file: programs left over from the last time keep the old one.
    if first { call(UNLINKAT, [AT_CWD, path, 0, 0, 0, 0]); }
    let fd = call(OPENAT, [AT_CWD, path, 0o2000002 | if first { 0o300 } else { 0 }, 0o600, 0, 0]);
    if fd < 0 { if first { die(b"harker: no memory for all", fd); } return; }
    if first {
        let result = call(FTRUNCATE, [fd as u64, SIZE, 0, 0, 0, 0]);
        if result < 0 { die(b"harker: cannot size the shared memory file", result); }
    }
    let r = map(AT, SIZE, READ | WRITE, SHARED | FIXED_NOREPLACE, fd, 0);
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
    match r {
        Ok(AT) => THERE = true,
        Ok(_) => die(b"harker: the place of the memory for all is taken", 0),
        Err(e) => die(b"harker: no memory for all", e),
    }
    let s = get().unwrap();
    let pid = own_pid();
    if first {
        let mut mark = 0u64;
        call(GETRANDOM, [&mut mark as *mut _ as u64, 8, 0, 0, 0, 0]);
        s.mark.store(mark | 1, Relaxed);
        s.init.store(pid, Relaxed);
        keeper(s);
        keep_watch(s, pid);
    } else if let Some(t) = task(pid) {
        let m = me_mut();
        (m.ids, m.token, m.first_token) = (t.ids, t.token, t.first_token);
    }
    note();
}

/// Opens the file again, to map a part of it elsewhere.
pub fn open() -> i64 {
    let mut b = Buf::new();
    if b.add(crate::me().root).is_err() || b.add(b"/../shared").is_err() { return -36; }
    call(OPENAT, [AT_CWD, b.zero() as u64, 0o2000002, 0, 0, 0])
}

/// This process' number. Kept in a page that is empty again in a child.
pub fn own_pid() -> u32 {
    static PAGE: AtomicU64 = AtomicU64::new(0);
    let mut at = PAGE.load(Acquire);
    if at == 0 {
        let Ok(new) = map(0, 4096, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0) else { return call(GETPID, [0; 6]) as u32 };
        call(233, [new, 4096, 18, 0, 0, 0]);
        at = match PAGE.compare_exchange(0, new, AcqRel, Acquire) { Ok(_) => new, Err(other) => { call(MUNMAP, [new, 4096, 0, 0, 0, 0]); other } };
    }
    let kept = unsafe { &*(at as *const AtomicU32) };
    match kept.load(Relaxed) { 0 => { let p = call(GETPID, [0; 6]) as u32; kept.store(p, Relaxed); p } p => p }
}

/// Tells the others who this process is.
pub fn note() {
    let Some(s) = get() else { return };
    let pid = own_pid();
    let Some(offset) = identity_offset(pid) else { return };
    let m = crate::me();
    let slot = (AT + IDENTITIES + offset as u64) as *mut Identity;
    s.identities.lock();
    unsafe { slot.write(Identity { pid, ids: m.ids, token: m.token, first_token: m.first_token }); }
    s.identities.unlock();
}

/// Read a coherent snapshot. A new child may not have published an identity yet.
pub fn task(pid: u32) -> Option<Identity> {
    let s = get()?;
    let offset = identity_offset(pid)?;
    let slot = (AT + IDENTITIES + offset as u64) as *const Identity;
    s.identities.lock();
    let identity = unsafe { slot.read() };
    s.identities.unlock();
    (identity.pid == pid).then_some(identity)
}

/// A process' number as HarmonyOS knows it, and back.
pub fn seen(pid: i64) -> i64 { if pid > 0 && get().is_some_and(|s| s.init.load(Relaxed) as i64 == pid) { 1 } else { pid } }
pub fn real(pid: i64) -> i64 { match get() { Some(s) if pid == 1 => s.init.load(Relaxed) as i64, _ => pid } }

/// Held by a process, whose number is in it; the top bit says that others sleep.
/// shortcut: a signal's handler that comes while it is held and wants it too waits for itself; hold signals back if that is seen.
#[repr(C)]
pub struct Lock(AtomicU32);
const SLEEPERS: u32 = 1 << 31;

pub fn wait(word: &AtomicU32, while_it_is: u32, nanos: Option<u64>) -> i64 {
    let time = nanos.map(|n| [n / 1_000_000_000, n % 1_000_000_000]);
    call(FUTEX, [word as *const _ as u64, 0, while_it_is as u64, time.as_ref().map_or(0, |t| t.as_ptr() as u64), 0, 0])
}
pub fn wake(word: &AtomicU32, how_many: u32) { call(FUTEX, [word as *const _ as u64, 1, how_many as u64, 0, 0, 0]); }

impl Lock {
    pub fn lock(&self) {
        let mut mine = own_pid();
        let mut tries = 0;
        loop {
            let Err(now) = self.0.compare_exchange_weak(0, mine, Acquire, Relaxed) else { return };
            tries += 1;
            if tries < 100 || now == 0 { core::hint::spin_loop(); continue; }
            if now & SLEEPERS == 0 && self.0.compare_exchange(now, now | SLEEPERS, Relaxed, Relaxed).is_err() { continue; }
            // Who has slept wakes the next, as only one is woken.
            mine |= SLEEPERS;
            let held = now | SLEEPERS;
            if wait(&self.0, held, Some(20_000_000)) == -110 && call(KILL, [(now & !SLEEPERS) as u64, 0, 0, 0, 0, 0]) == -3
                // Its holder was killed.
                && self.0.compare_exchange(held, mine, Acquire, Relaxed).is_ok() { return; }
        }
    }
    pub fn unlock(&self) { if self.0.swap(0, Release) & SLEEPERS != 0 { wake(&self.0, 1); } }
}

/// The name of a socket without a file, which only programs of this start know.
pub fn socket_name(s: &Shared, what: u8, of: u32) -> ([u8; 32], u64) {
    let mut n = [0u8; 32];
    n[0] = 1;
    n[3..11].copy_from_slice(b"harker-\0");
    n[10] = what;
    let v = s.mark.load(Relaxed);
    for (i, c) in n[11..27].iter_mut().enumerate() { *c = b"0123456789abcdef"[(v >> (60 - 4 * i)) as usize & 15]; }
    n[27..31].copy_from_slice(&of.to_ne_bytes());
    (n, 31)
}

/// Asks the keeper to tell when this process ends.
pub fn keep_watch(s: &Shared, pid: u32) {
    let fd = call(SOCKET, [1, 0o2000002, 0, 0, 0, 0]);
    if fd < 0 { return; }
    let (name, len) = socket_name(s, b'k', 0);
    if call(SENDTO, [fd as u64, &pid as *const _ as u64, 4, 0, name.as_ptr() as u64, len]) != 4 { say(b"harker: the keeper does not answer\n"); }
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
}

/// A process beside init that does what Linux does for its own binder: it notices when a process ends.
unsafe fn keeper(s: &'static Shared) {
    let socket = call(SOCKET, [1, 0o2000002, 0, 0, 0, 0]);
    let (name, len) = socket_name(s, b'k', 0);
    let e = call(BIND, [socket as u64, name.as_ptr() as u64, len, 0, 0, 0]);
    if e != 0 { die(b"harker: no keeper", e); }
    // Twice, so that it is no child of init's.
    let child = call(CLONE, [17, 0, 0, 0, 0, 0]);
    if child != 0 { call(260, [child as u64, 0, 0, 0, 0, 0]); call(CLOSE, [socket as u64, 0, 0, 0, 0, 0]); return; }
    if call(CLONE, [17, 0, 0, 0, 0, 0]) != 0 { exit(0); }
    call(PRCTL, [15, c"harker-keeper".as_ptr() as u64, 0, 0, 0, 0]);
    let init = s.init.load(Relaxed);
    let epoll = call(20, [0o2000000, 0, 0, 0, 0, 0]) as u64;
    let add = |fd: i64, what: u64| { let e = [1u64, what]; call(21, [epoll, 1, fd as u64, e.as_ptr() as u64, 0, 0]) };
    add(socket, 0);
    // Without pidfd (before Linux 5.3) the processes are asked in turn.
    let mut asked = [0u32; PROCS];
    let mut any = false;
    loop {
        let mut events = [[0u64; 2]; 16];
        let n = call(22, [epoll, events.as_mut_ptr() as u64, 16, if any { 300 } else { u64::MAX }, 0, 8]);
        for e in &events[..n.max(0) as usize] {
            if e[1] == 0 {
                let mut pid = 0u32;
                if call(RECVFROM, [socket as u64, &mut pid as *mut _ as u64, 4, 0, 0, 0]) != 4 || pid == 0 { continue; }
                match call(434, [pid as u64, 0, 0, 0, 0, 0]) {
                    -38 | EPERM => if let Some(a) = asked.iter_mut().find(|a| **a == 0) { *a = pid; any = true; },
                    fd if fd < 0 => crate::binder::ended(s, pid),
                    fd => { add(fd, (pid as u64) << 32 | fd as u64); }
                }
            } else {
                call(CLOSE, [e[1] & 0xffff_ffff, 0, 0, 0, 0, 0]);
                let pid = (e[1] >> 32) as u32;
                if pid == init { end_all(); exit(0); }
                crate::binder::ended(s, pid);
            }
        }
        if any { for a in asked.iter_mut().filter(|a| **a != 0) { if call(KILL, [*a as u64, 0, 0, 0, 0, 0]) == -3 { crate::binder::ended(s, *a); *a = 0; } } }
    }
}

/// Without init there is no HarmonyOS: whatever still runs of it ends, and nothing else, as only Harker's processes are meant.
fn end_all() {
    let own = &crate::me().own;
    let own = &own[..own.iter().position(|c| *c == 0).unwrap_or(own.len())];
    // Twice, for those that were being started.
    for _ in 0..2 {
        let proc = call(OPENAT, [AT_CWD, c"/proc".as_ptr() as u64, 0o2040000, 0, 0, 0]);
        if proc < 0 { return; }
        #[repr(align(8))]
        struct Room([u8; 4096]);
        let mut room = Room([0; 4096]);
        loop {
            let n = call(61, [proc as u64, room.0.as_mut_ptr() as u64, 4096, 0, 0, 0]);
            if n <= 0 { break; }
            let mut at = 0;
            while at < n as usize {
                let entry = &room.0[at..];
                at += u16::from_ne_bytes([entry[16], entry[17]]) as usize;
                let name = &entry[19..];
                let digits = name.iter().take_while(|c| c.is_ascii_digit()).count();
                let pid = name[..digits].iter().fold(0u32, |n, c| n.wrapping_mul(10).wrapping_add((c - b'0') as u32));
                if digits == 0 || pid == own_pid() { continue; }
                let mut path = [0u8; 16];
                path[..digits].copy_from_slice(&name[..digits]);
                path[digits..digits + 4].copy_from_slice(b"/exe");
                let mut exe = [0u8; 512];
                let len = call(READLINKAT, [proc as u64, path.as_ptr() as u64, exe.as_mut_ptr() as u64, 512, 0, 0]);
                if len > 0 && exe[..len as usize] == *own { call(KILL, [pid as u64, 9, 0, 0, 0, 0]); }
            }
        }
        call(CLOSE, [proc as u64, 0, 0, 0, 0, 0]);
    }
}
