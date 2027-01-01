//! What all programs of one HarmonyOS have in common: a file beside its root, mapped at the same place in each of them.
use crate::kernel::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use harker::path::Buf;

const AT: u64 = 0x21_0000_0000;
const SIZE: u64 = 1 << 16;

#[repr(C)]
pub struct Shared {
    /// The process that HarmonyOS knows as number 1, as Android numbers it.
    pub init: AtomicU32,
}

static mut THERE: bool = false;

pub fn get() -> Option<&'static Shared> { unsafe { THERE.then(|| &*(AT as *const Shared)) } }

/// `first`: HarmonyOS starts with this program, and finds nothing of the last time.
pub unsafe fn attach(root: &[u8], first: bool) {
    let mut b = Buf::new();
    if b.add(root).is_err() || b.add(b"/../shared").is_err() { return; }
    let path = b.zero() as u64;
    // A new file: programs left over from the last time keep the old one.
    if first { call(UNLINKAT, [AT_CWD, path, 0, 0, 0, 0]); }
    let fd = call(OPENAT, [AT_CWD, path, 0o2000002 | if first { 0o300 } else { 0 }, 0o600, 0, 0]);
    if fd < 0 { if first { die(b"harker: no memory for all", fd); } return; }
    if first { call(46, [fd as u64, SIZE, 0, 0, 0, 0]); }
    let r = map(AT, SIZE, READ | WRITE, SHARED | FIXED_NOREPLACE, fd, 0);
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
    match r {
        Ok(AT) => THERE = true,
        Ok(_) => die(b"harker: the place of the memory for all is taken", 0),
        Err(e) => die(b"harker: no memory for all", e),
    }
    if first { get().unwrap().init.store(call(GETPID, [0; 6]) as u32, Relaxed); }
}

/// A process' number as HarmonyOS knows it, and back.
pub fn seen(pid: i64) -> i64 { if pid > 0 && get().is_some_and(|s| s.init.load(Relaxed) as i64 == pid) { 1 } else { pid } }
pub fn real(pid: i64) -> i64 { match get() { Some(s) if pid == 1 => s.init.load(Relaxed) as i64, _ => pid } }
