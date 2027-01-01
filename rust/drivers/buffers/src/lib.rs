//! Memory for pictures, in the place of the vendor's libdisplay_buffer_vdi_impl. HarmonyOS' programs, the GPU and Android's
//! screen use the same memory, and nothing is copied. Each program allocates for itself.
use link::{format, is_plain, is_shown, log, what, Handle, List, Message};
use std::ffi::{c_int, c_void};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd, RawFd};
use std::sync::Mutex;

const OK: i32 = 0;
const FAILED: i32 = -1;
const BAD: i32 = -3;
const UNSUPPORTED: i32 = -5;
const NO_MEMORY: i32 = -6;

#[repr(C)]
pub struct Wanted { w: u32, h: u32, usage: u64, format: u32, at_least: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Plane { at: u32, step: u32, row: u32, rest: u32 }
#[repr(C)]
pub struct Planes { format: u32, planes: List<Plane> }

extern "C" {
    fn ioctl(fd: c_int, what: c_int, ...) -> c_int;
    fn mmap(at: *mut c_void, len: usize, rights: c_int, flags: c_int, fd: c_int, from: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> c_int;
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> c_int;
    fn ftruncate(fd: c_int, len: i64) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

/// Bytes of a row, and of all.
fn measure(a: &Wanted) -> Option<(u32, u64)> {
    // Bytes come as one row of millions of them.
    if a.w == 0 || a.h == 0 || a.format != format::BYTES && (a.w > 65536 || a.h > 65536) { return None; }
    let rows = a.h.next_multiple_of(2) as u64;
    let step = format::step(a.format);
    let (row, size) = match a.format {
        // Brightness, then colors at half or full height.
        24 | 25 | 28 | 29 => { let r = a.w.next_multiple_of(256); (r, r as u64 * rows * 3 / 2) }
        35 | 36 => { let r = (a.w * 2).next_multiple_of(256); (r, r as u64 * rows * 3 / 2) }
        22 | 23 | 26 | 27 => { let r = a.w.next_multiple_of(256); (r, r as u64 * rows * 2) }
        format::BYTES => (a.w, a.w as u64 * a.h as u64),
        _ => {
            let r = (a.w * step).next_multiple_of(match (is_plain(a.usage), step) { (true, 8) => 128, (true, _) => 64, (_, 8) => 512, _ => 256 });
            // Android makes rows of a multiple of 2048 bytes much longer, and could not show one of ours.
            let r = if !is_plain(a.usage) && r % 2048 == 0 { r + if step == 8 { 512 } else { 256 } } else { r };
            (r, r as u64 * a.h as u64)
        }
    };
    let size = size.max(a.at_least as u64);
    (size < 1 << 31).then_some((row, size))
}

static APP: Mutex<Option<OwnedFd>> = Mutex::new(None);

fn ask(m: &Message) -> Option<OwnedFd> {
    let mut app = APP.lock().unwrap();
    if app.is_none() { *app = link::connect_app(); }
    let fds = m.send(app.as_ref()?, &[]).then(|| Message::receive(app.as_ref()?)).flatten();
    // Gone: the next ask tries again.
    let Some((_, fds)) = fds else { *app = None; return None };
    fds.into_iter().next()
}

/// Memory that the kernel shares between devices, or that any two programs can share where there is none (tests without Android).
fn memory(size: u64) -> RawFd {
    static HEAP: Mutex<Option<std::fs::File>> = Mutex::new(None);
    let mut heap = HEAP.lock().unwrap();
    if heap.is_none() { *heap = std::fs::File::open("/dev/dma_heap/system").ok(); }
    if let Some(h) = heap.as_ref() {
        #[repr(C)]
        struct Ask { len: u64, fd: u32, fd_flags: u32, flags: u64 }
        let mut a = Ask { len: size, fd: 0, fd_flags: 0o2000002, flags: 0 };
        return if unsafe { ioctl(h.as_raw_fd(), 0xc018_4800u32 as c_int, &mut a) } == 0 { a.fd as RawFd } else { -1 };
    }
    drop(heap);
    let mut m = Message::new(what::ALLOCATE);
    m.head.size = size;
    if let Some(fd) = ask(&m) { return fd.into_raw_fd(); }
    unsafe {
        let fd = memfd_create(c"picture".as_ptr(), 1);
        if fd >= 0 && ftruncate(fd, size as i64) != 0 { close(fd); return -1; }
        fd
    }
}

/// What is noted about a picture (colors, brightness) lies behind it in its memory, for every program that has it.
/// Only whole words are read and written, each in one step: some phones' memory for pictures is not cached and cannot do more.
/// shortcut: mapped for each question; keep the latest few mapped if that shows up in a measurement.
mod notes {
    use super::*;
    pub const ROOM: u64 = 8192;
    const WORDS: usize = 126;
    const MOST: usize = 15;
    /// Odd while somebody writes, then the notes: key + 1, length, words.
    struct Page(*mut u32);
    impl Page {
        fn of(h: &Handle) -> Option<Page> {
            let at = unsafe { mmap(std::ptr::null_mut(), ROOM as usize, 3, 1, h.fd, (h.size as i64 + 4095) & !4095) };
            (at as isize != -1).then_some(Page(at.cast()))
        }
        fn read(&self, i: usize) -> u32 { unsafe { self.0.add(i).read_volatile() } }
        fn write(&self, i: usize, v: u32) { unsafe { self.0.add(i).write_volatile(v) } }
        fn entry(i: usize) -> usize { 2 + i * (WORDS + 2) }
        fn find(&self, key: u32) -> Option<usize> { (0..MOST).find(|i| self.read(Self::entry(*i)) == key.wrapping_add(1)) }
        /// Again when somebody wrote meanwhile; a writer that died in the middle is not waited for.
        fn steady<T>(&self, f: impl Fn(&Page) -> T) -> T {
            for _ in 0..1000 {
                let turn = self.read(0);
                if turn & 1 != 0 { std::thread::yield_now(); continue; }
                fence();
                let v = f(self);
                fence();
                if self.read(0) == turn { return v; }
            }
            f(self)
        }
        fn change(&self, f: impl FnOnce(&Page)) {
            let turn = self.read(0) | 1;
            self.write(0, turn);
            fence();
            f(self);
            fence();
            self.write(0, turn.wrapping_add(1));
        }
    }
    impl Drop for Page { fn drop(&mut self) { unsafe { munmap(self.0.cast(), ROOM as usize); } } }
    fn fence() { std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst); }
    static WRITER: Mutex<()> = Mutex::new(());

    pub fn empty(h: &Handle) { if let Some(p) = Page::of(h) { for i in 0..ROOM as usize / 4 { p.write(i, 0); } } }
    pub fn set(h: &Handle, key: u32, v: &[u8]) -> i32 {
        if v.len() > WORDS * 4 { return BAD; }
        let Some(p) = Page::of(h) else { return FAILED };
        let _one = WRITER.lock().unwrap();
        let Some(i) = p.find(key).or_else(|| (0..MOST).find(|i| p.read(Page::entry(*i)) == 0)) else { return NO_MEMORY };
        let at = Page::entry(i);
        p.change(|p| {
            p.write(at, 0);
            p.write(at + 1, v.len() as u32);
            for (k, c) in v.chunks(4).enumerate() { let mut w = [0; 4]; w[..c.len()].copy_from_slice(c); p.write(at + 2 + k, u32::from_ne_bytes(w)); }
            p.write(at, key.wrapping_add(1));
        });
        OK
    }
    pub fn get(h: &Handle, key: u32) -> Result<Vec<u8>, i32> {
        let p = Page::of(h).ok_or(FAILED)?;
        p.steady(|p| p.find(key).map(|i| {
            let at = Page::entry(i);
            let len = (p.read(at + 1) as usize).min(WORDS * 4);
            (0..len.div_ceil(4)).flat_map(|k| p.read(at + 2 + k).to_ne_bytes()).take(len).collect()
        })).ok_or(UNSUPPORTED)
    }
    pub fn keys(h: &Handle) -> Result<Vec<u32>, i32> {
        let p = Page::of(h).ok_or(FAILED)?;
        Ok(p.steady(|p| (0..MOST).map(|i| p.read(Page::entry(i))).filter(|k| *k != 0).map(|k| k - 1).collect()))
    }
    pub fn erase(h: &Handle, key: u32) -> i32 {
        let Some(p) = Page::of(h) else { return FAILED };
        let _one = WRITER.lock().unwrap();
        if let Some(i) = p.find(key) { p.change(|p| p.write(Page::entry(i), 0)); }
        OK
    }
}

type This = *const c_void;
unsafe extern "C" fn allocate(_: This, a: &Wanted, out: &mut *mut Handle) -> i32 {
    *out = std::ptr::null_mut();
    let Some((row, size)) = measure(a) else { return BAD };
    let mut fd = -1;
    if is_shown(a.format, a.usage) {
        let mut m = Message::new(what::ALLOCATE);
        (m.head.w, m.head.h, m.head.format, m.head.usage, m.head.stride, m.head.size) = (a.w as i32, a.h as i32, a.format, a.usage, row, size);
        if let Some(f) = ask(&m) { fd = f.into_raw_fd(); }
    }
    if fd < 0 { fd = memory(size.next_multiple_of(4096) + notes::ROOM); }
    if fd < 0 { log(true, &format!("no memory for a picture of {}x{}, format {}: {}", a.w, a.h, a.format, std::io::Error::last_os_error())); return NO_MEMORY; }
    let h = calloc(1, size_of::<Handle>()) as *mut Handle;
    if h.is_null() { close(fd); return NO_MEMORY; }
    ((*h).fd, (*h).width, (*h).height, (*h).stride, (*h).size, (*h).format, (*h).usage) = (fd, a.w as i32, a.h as i32, row as i32, size as i32, a.format as i32, a.usage);
    notes::empty(&*h);
    *out = h;
    OK
}
unsafe extern "C" fn unmap(_: This, h: &mut Handle) -> i32 {
    if !h.address.is_null() { munmap(h.address, h.size as usize); h.address = std::ptr::null_mut(); }
    OK
}
unsafe extern "C" fn give_back(this: This, h: *mut Handle) {
    unmap(this, &mut *h);
    if (*h).fd >= 0 {
        if is_shown((*h).format as u32, (*h).usage) {
            if let (Some(app), Ok(f)) = (APP.lock().unwrap().as_ref(), std::fs::metadata(format!("/proc/self/fd/{}", (*h).fd))) {
                let mut m = Message::new(what::FREE);
                m.head.number = std::os::unix::fs::MetadataExt::ino(&f);
                m.send(app, &[]);
            }
        }
        close((*h).fd);
    }
    // The files that came with it lie behind the handle.
    for i in 0..(*h).more_fds as usize { let fd = *(h.add(1) as *const c_int).add(i); if fd >= 0 { close(fd); } }
    free(h.cast());
}
unsafe extern "C" fn map(_: This, h: &mut Handle) -> *mut c_void {
    if h.address.is_null() {
        let at = mmap(std::ptr::null_mut(), h.size as usize, 3, 1, h.fd, 0);
        if at as isize == -1 { log(true, &format!("mmap of {} bytes: {}", h.size, std::io::Error::last_os_error())); return std::ptr::null_mut(); }
        h.address = at;
    }
    h.address
}
/// Tells the kernel that the CPU begins with the memory, or is done. Memory of no device says ENOTTY, and needs none of it.
fn sync(h: &Handle, done: bool) -> i32 { let flags = 3u64 | if done { 4 } else { 0 }; unsafe { ioctl(h.fd, 0x4008_6200, &flags); } OK }
extern "C" fn flush(_: This, h: &Handle) -> i32 { sync(h, true) }
extern "C" fn refresh(_: This, h: &Handle) -> i32 { sync(h, false) }
extern "C" fn no2(_: This, _: This, _: This) -> i32 { UNSUPPORTED }
extern "C" fn yes(_: This, _: This) -> i32 { OK }
extern "C" fn set_note(_: This, h: &Handle, key: u32, v: &List<u8>) -> i32 { notes::set(h, key, v.get()) }
extern "C" fn get_note(_: This, h: &Handle, key: u32, v: &mut List<u8>) -> i32 { match notes::get(h, key) { Ok(n) => { v.set(&n); OK } Err(e) => e } }
extern "C" fn all_notes(_: This, h: &Handle, v: &mut List<u32>) -> i32 { match notes::keys(h) { Ok(n) => { v.set(&n); OK } Err(e) => e } }
extern "C" fn erase_note(_: This, h: &Handle, key: u32) -> i32 { notes::erase(h, key) }
extern "C" fn planes(_: This, h: &Handle, out: &mut Planes) -> i32 {
    let row = h.stride as u32;
    let colors = row * (h.height as u32).next_multiple_of(2);
    let plane = |at, step| Plane { at, step, row, rest: 0 };
    out.format = h.format as u32;
    match h.format {
        24 => out.planes.set(&[plane(0, 1), plane(colors, 2), plane(colors + 1, 2)]),
        25 => out.planes.set(&[plane(0, 1), plane(colors + 1, 2), plane(colors, 2)]),
        35 => out.planes.set(&[plane(0, 2), plane(colors, 4), plane(colors + 2, 4)]),
        36 => out.planes.set(&[plane(0, 2), plane(colors + 2, 4), plane(colors, 4)]),
        f => out.planes.set(&[plane(0, format::step(f as u32))]),
    }
    OK
}
unsafe extern "C" fn allocate_again(this: This, a: &Wanted, _: This, out: &mut *mut Handle) -> i32 { allocate(this, a, out) }
extern "C" fn nothing(_: This) {}

/// The order of IDisplayBufferVdi's functions.
#[repr(C)]
struct Functions(
    extern "C" fn(This), extern "C" fn(This),
    unsafe extern "C" fn(This, &Wanted, &mut *mut Handle) -> i32,
    unsafe extern "C" fn(This, *mut Handle),
    unsafe extern "C" fn(This, &mut Handle) -> *mut c_void,
    unsafe extern "C" fn(This, &mut Handle) -> i32,
    extern "C" fn(This, &Handle) -> i32, extern "C" fn(This, &Handle) -> i32,
    extern "C" fn(This, This, This) -> i32,
    extern "C" fn(This, This) -> i32,
    extern "C" fn(This, &Handle, u32, &List<u8>) -> i32, extern "C" fn(This, &Handle, u32, &mut List<u8>) -> i32,
    extern "C" fn(This, &Handle, &mut List<u32>) -> i32, extern "C" fn(This, &Handle, u32) -> i32,
    extern "C" fn(This, &Handle, &mut Planes) -> i32,
    extern "C" fn(This, This) -> i32,
    unsafe extern "C" fn(This, &Wanted, This, &mut *mut Handle) -> i32,
    extern "C" fn(This, This, This) -> i32,
);
#[repr(C)]
struct Object(&'static Functions);
static FUNCTIONS: Functions = Functions(nothing, nothing, allocate, give_back, map, unmap, flush, refresh, no2, yes, set_note, get_note, all_notes, erase_note, planes, yes, allocate_again, no2);
static OBJECT: Object = Object(&FUNCTIONS);

#[no_mangle]
extern "C" fn CreateDisplayBufferVdi() -> This { &OBJECT as *const _ as This }
#[no_mangle]
extern "C" fn DestroyDisplayBufferVdi(_: This) {}
