//! Each process' view of HarmonyOS' "/": the mounts all share, in the shared memory, and the process' own once it has asked
//! for a room of its own. Children inherit that; a new program gets it as an open file.
use crate::kernel::*;
use crate::{me, shared};
use harker::mounts::Table;
use harker::path::{inside, Buf};

static mut OWN: *mut Table = core::ptr::null_mut();
fn own() -> Option<&'static mut Table> { unsafe { OWN.as_mut() } }
fn common() -> Option<&'static Table> { shared::get().map(|s| &s.mounts).filter(|t| !t.is_empty()) }

type Done = Result<(), i64>;
fn e(r: Result<(), i32>) -> Done { r.map_err(|e| -(e as i64)) }

pub fn any() -> bool { own().is_some() || common().is_some() }

/// A path without links, as this process knows it, in the place where it lies.
pub fn cover(host: &mut Buf) -> Done {
    let (own, common) = (own(), common());
    if own.is_none() && common.is_none() { return Ok(()); }
    let root = me().root;
    if inside(root, host.get()).is_none() { return Ok(()); }
    let (mut a, mut b) = (Buf::new(), Buf::new());
    e(key(host.get(), &mut a))?;
    if let Some(t) = own { e(t.cover(a.get(), &mut b))?; core::mem::swap(&mut a, &mut b); }
    if let Some(t) = common { e(t.cover(a.get(), &mut b))?; core::mem::swap(&mut a, &mut b); }
    host.cut(0);
    e(host.add(root).and_then(|_| host.add(a.get())))
}

/// How the tables name a path: from the "/" that the process had at first.
fn key(host: &[u8], out: &mut Buf) -> Result<(), i32> {
    let path = inside(me().root, host).unwrap_or(host);
    out.cut(0);
    match own() { Some(t) if !t.root().is_empty() => out.add(t.root()).and_then(|_| if path == b"/" { Ok(()) } else { out.add(path) }), _ => out.add(path) }
}

/// HarmonyOS' name, for this process, of something that lies in its folder. False: it lies elsewhere.
pub fn back(host: &[u8], out: &mut Buf) -> Result<bool, i64> {
    let Some(path) = inside(me().root, host) else { return Ok(false) };
    match own() { Some(t) => e(t.back(path, out, &mut Buf::new()))?, None => { out.cut(0); e(out.add(path))? } }
    Ok(true)
}

fn new_own() -> Result<&'static mut Table, i64> {
    unsafe {
        if OWN.is_null() {
            OWN = map(0, size_of::<Table>() as u64, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0)? as *mut Table;
            (*OWN).own = 1;
        }
        Ok(&mut *OWN)
    }
}

/// Changes the table that this process' mounts go into.
fn change(f: impl FnOnce(&mut Table) -> Done) -> Done {
    if let Some(t) = own() { return f(t); }
    let Some(s) = shared::get() else { return Ok(()) };
    s.mounting.lock();
    let r = f(unsafe { &mut *core::ptr::addr_of_mut!((*(shared::AT as *mut shared::Shared)).mounts) });
    s.mounting.unlock();
    r
}

/// `from` and `target`: host paths before `cover`.
pub fn mount(from: &[u8], target: &[u8], all: bool) -> Done {
    if inside(me().root, from).is_none() || inside(me().root, target).is_none() { return Ok(()); }
    let (mut a, mut b) = (Buf::new(), Buf::new());
    e(key(from, &mut a).and_then(|_| key(target, &mut b)))?;
    change(|t| e(t.mount(a.get(), b.get(), all, &mut Buf::new())))
}
pub fn unmount(target: &[u8]) -> Done {
    // Its "/" stays.
    if inside(me().root, target).is_none_or(|p| p == b"/") { return Ok(()); }
    let mut a = Buf::new();
    e(key(target, &mut a))?;
    change(|t| { t.unmount(a.get()); Ok(()) })
}
pub fn enter(root: &[u8]) -> Done {
    let mut a = Buf::new();
    e(key(root, &mut a))?;
    e(new_own()?.enter(a.get()))
}
pub fn unshare() -> Done { new_own().map(|_| ()) }

/// The process' view as a file, for a new program or to come back to. `stays`: also in the next program.
pub fn save(stays: bool) -> i64 {
    let fd = call(MEMFD, [c"harker-mounts".as_ptr() as u64, !stays as u64, 0, 0, 0, 0]);
    if fd < 0 { return fd; }
    // Nothing of its own: a table of zeroes says so.
    call(FTRUNCATE, [fd as u64, Table::HEAD as u64, 0, 0, 0, 0]);
    if let Some(t) = own() {
        let n = t.size() as u64;
        if call(68, [fd as u64, t as *const Table as u64, n, 0, 0, 0]) != n as i64 { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); return -28; }
    }
    fd
}
pub fn inherits() -> bool { own().is_some() }

/// Takes a saved view. Any other file changes nothing.
pub fn load(fd: u64) {
    let mut head = [0u64; 2];
    let mut name = [0u8; 32];
    let link = crate::sys::fd_name(fd as u32);
    let n = call(READLINKAT, [AT_CWD, link.as_ptr() as u64, name.as_mut_ptr() as u64, 32, 0, 0]);
    if n <= 0 || !name.starts_with(b"/memfd:harker-mounts") || call(PREAD, [fd, head.as_mut_ptr() as u64, 16, 0, 0, 0]) != 16 { return; }
    unsafe {
        let Ok(t) = new_own() else { return };
        if call(PREAD, [fd, t as *mut Table as u64, size_of::<Table>() as u64, 0, 0, 0]) < Table::HEAD as i64 || t.own == 0 {
            call(MUNMAP, [OWN as u64, size_of::<Table>() as u64, 0, 0, 0, 0]);
            OWN = core::ptr::null_mut();
        }
    }
}
