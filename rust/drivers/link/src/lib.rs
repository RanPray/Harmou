//! What HarmonyOS' drivers and the Android app say to each other, over one socket of packets that files travel with, and
//! the few types of HarmonyOS that the drivers meet. The app's side is `android/src/screen.rs`.
//! The order of messages and the layout of HarmonyOS' types follow Droidmony's drivers/ and protocol/ (AGPL-3.0).
use std::ffi::{c_char, c_int, c_void};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

pub const SOCKET: &str = "/dev/unix/socket/harmou_screen";

pub mod what {
    /// A picture's memory -> HELLO with its file, or without one.
    pub const ALLOCATE: u32 = 1;
    pub const FREE: u32 = 2;
    /// This connection is the display's -> HELLO with its size.
    pub const DISPLAY: u32 = 3;
    pub const SHOW: u32 = 4;
    pub const HELLO: u32 = 5;
    /// The panel begins a new picture, at `number` nanoseconds.
    pub const BEAT: u32 = 6;
    /// Picture `number` is on the screen, and all before it are free.
    pub const SHOWN: u32 = 7;
    pub const POWER: u32 = 8;
    pub const LIGHT: u32 = 9;
}

pub const LAYERS: usize = 12;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Layer {
    /// The inode of its memory, which names it in every process.
    pub memory: u64,
    pub to: Rect,
    pub from: Rect,
    pub alpha: f32,
    pub format: u32,
    /// 1: a plain color, 2: opaque; 4 and 8: quarter turns clockwise.
    pub flags: u32,
    pub color: u32,
    /// Which of the message's files says when it is drawn, or -1.
    pub fence: i32,
    pub rest: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Head {
    pub what: u32,
    /// Layers, or a plain value.
    pub n: u32,
    pub number: u64,
    pub w: i32,
    pub h: i32,
    pub hz: i32,
    pub dpi: i32,
    pub format: u32,
    pub stride: u32,
    pub usage: u64,
    pub size: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Message { pub head: Head, pub layers: [Layer; LAYERS] }

extern "C" {
    fn sendmsg(s: c_int, m: *const Header, flags: c_int) -> isize;
    fn recvmsg(s: c_int, m: *mut Header, flags: c_int) -> isize;
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn connect(s: c_int, to: *const c_void, len: u32) -> c_int;
}
#[repr(C)]
struct Header { name: *mut c_void, name_len: u32, parts: *mut [usize; 2], part_count: usize, files: *mut c_void, files_len: usize, flags: c_int }
#[repr(C, align(8))]
struct Files { len: usize, level: c_int, kind: c_int, fds: [RawFd; LAYERS + 2] }

impl Message {
    pub fn new(what: u32) -> Self { Message { head: Head { what, ..Default::default() }, ..Default::default() } }

    /// False: the other side is gone.
    pub fn send(&self, to: &impl AsRawFd, fds: &[RawFd]) -> bool {
        self.send_with_flags(to, fds, 0).is_ok()
    }

    /// Vsync is replaceable. When a peer is busy, leave space for release acknowledgements.
    pub fn send_tick(&self, to: &impl AsRawFd) -> io::Result<()> {
        const DONTWAIT: c_int = 0x40;
        match self.send_with_flags(to, &[], DONTWAIT) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(()),
            result => result,
        }
    }

    fn send_with_flags(&self, to: &impl AsRawFd, fds: &[RawFd], flags: c_int) -> io::Result<()> {
        let layers = if self.head.what == what::SHOW { self.head.n as usize } else { 0 };
        let len = size_of::<Head>() + layers * size_of::<Layer>();
        let mut part = [self as *const _ as usize, len];
        let mut files = Files { len: 16 + 4 * fds.len(), level: 1, kind: 1, fds: [0; LAYERS + 2] };
        files.fds[..fds.len()].copy_from_slice(fds);
        let h = Header { name: std::ptr::null_mut(), name_len: 0, parts: &mut part, part_count: 1,
            files: if fds.is_empty() { std::ptr::null_mut() } else { &mut files as *mut _ as *mut c_void },
            files_len: if fds.is_empty() { 0 } else { (16 + 4 * fds.len()).next_multiple_of(8) }, flags: 0 };
        loop {
            let r = unsafe { sendmsg(to.as_raw_fd(), &h, 0x4000 | flags) };
            if r < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted { continue; }
                return Err(err);
            }
            return if r == len as isize { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) };
        }
    }

    pub fn receive(from: &impl AsRawFd) -> Option<(Message, Vec<OwnedFd>)> {
        let mut m = Message::default();
        let mut part = [&mut m as *mut _ as usize, size_of::<Message>()];
        let mut files = Files { len: 0, level: 0, kind: 0, fds: [0; LAYERS + 2] };
        let mut h = Header { name: std::ptr::null_mut(), name_len: 0, parts: &mut part, part_count: 1, files: &mut files as *mut _ as *mut c_void, files_len: size_of::<Files>(), flags: 0 };
        loop {
            let r = unsafe { recvmsg(from.as_raw_fd(), &mut h, 0x4000_0000) };
            if r < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue; }
            let count = if h.files_len >= 16 && files.kind == 1 { (files.len.min(size_of::<Files>()) - 16) / 4 } else { 0 };
            let fds = files.fds[..count].iter().map(|f| unsafe { OwnedFd::from_raw_fd(*f) }).collect();
            if r < size_of::<Head>() as isize { return None; }
            // What did not come with it is not there.
            m.head.n = if m.head.what == what::SHOW { m.head.n.min(((r as usize - size_of::<Head>()) / size_of::<Layer>()) as u32) } else { m.head.n };
            return Some((m, fds));
        }
    }
}

/// A connection to the app.
pub fn connect_app() -> Option<OwnedFd> {
    let fd = unsafe { socket(1, 5 | 0o2000000, 0) };
    if fd < 0 { return None; }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut name = [0u8; 110];
    name[0] = 1;
    name[2..2 + SOCKET.len()].copy_from_slice(SOCKET.as_bytes());
    (unsafe { connect(fd.as_raw_fd(), name.as_ptr().cast(), 3 + SOCKET.len() as u32) } == 0).then_some(fd)
}

pub mod format {
    pub const RGB_565: u32 = 3;
    pub const RGBX: u32 = 11;
    pub const RGBA: u32 = 12;
    pub const RGBA_1010102: u32 = 34;
    pub const RGBA_F16: u32 = 39;
    /// Plain bytes, as many as it is wide.
    pub const BYTES: u32 = 38;

    /// Bytes for each point.
    pub fn step(f: u32) -> u32 {
        match f { 0 | 40 => 1, 3..=10 | 14..=18 | 21 | 30..=33 | 41 => 2, 13 => 3, RGBA_F16 => 8, _ => 4 }
    }
    /// Android's name of it, if Android shows it.
    pub fn android(f: u32) -> Option<u32> {
        Some(match f { RGB_565 => 4, RGBX => 2, RGBA => 1, RGBA_1010102 => 0x2b, RGBA_F16 => 0x16, _ => return None })
    }
}

/// The CPU reads it and it is not put on the screen: HarmonyOS takes its rows to lie close together.
pub fn is_plain(usage: u64) -> bool { usage & 1 << 10 == 0 && (usage & 3 == 3 || usage & 1 != 0 && usage & 1 << 8 != 0 && usage & 1 << 6 == 0) }
/// Memory for the screen, for putting pictures together, or that the GPU draws into.
pub fn is_shown(format: u32, usage: u64) -> bool { self::format::android(format).is_some() && !is_plain(usage) && usage & (1 << 6 | 1 << 10 | 1 << 8) != 0 }

/// HarmonyOS' handle of a buffer.
#[repr(C)]
pub struct Handle {
    pub fd: c_int, pub width: c_int, pub stride: c_int, pub height: c_int, pub size: c_int, pub format: c_int, pub usage: u64,
    pub address: *mut c_void, pub physical: u64, pub more_fds: u32, pub more_ints: u32,
}

extern "C" {
    fn malloc(n: usize) -> *mut c_void;
    fn free(p: *mut c_void);
    fn HiLogPrint(kind: c_int, level: c_int, domain: u32, tag: *const c_char, format: *const c_char, ...) -> c_int;
}

/// C++'s std::vector of plain things. Its memory belongs to C++, whose `new` is malloc in HarmonyOS.
#[repr(C)]
pub struct List<T: Copy> { start: *mut T, end: *mut T, room: *mut T }
impl<T: Copy> List<T> {
    pub fn get(&self) -> &[T] { if self.start.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(self.start, self.end.offset_from(self.start) as usize) } } }
    pub fn set(&mut self, v: &[T]) {
        unsafe {
            let room = if self.start.is_null() { 0 } else { self.room.offset_from(self.start) as usize };
            if room < v.len() {
                free(self.start.cast());
                self.start = malloc(size_of_val(v)).cast();
                if self.start.is_null() { self.end = self.start; self.room = self.start; return; }
                self.room = self.start.add(v.len());
            }
            if !v.is_empty() { std::ptr::copy_nonoverlapping(v.as_ptr(), self.start, v.len()); }
            self.end = self.start.add(v.len());
        }
    }
}

pub fn log(error: bool, text: &str) {
    let text = std::ffi::CString::new(text).unwrap_or_default();
    unsafe { HiLogPrint(3, if error { 6 } else { 4 }, 0xD001400, c"Harmou".as_ptr(), c"%{public}s".as_ptr(), text.as_ptr()); }
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    #[test]
    fn busy_peer_does_not_block_or_disconnect_a_vsync_sender() -> io::Result<()> {
        extern "C" { fn socketpair(domain: c_int, kind: c_int, protocol: c_int, fds: *mut c_int) -> c_int; }
        let mut fds = [-1; 2];
        if unsafe { socketpair(1, 5, 0, fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let [tx, rx] = fds.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        let tick = Message::new(what::BEAT);
        loop {
            if let Err(err) = tick.send_with_flags(&tx, &[], 0x40) {
                assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
                break;
            }
        }
        tick.send_tick(&tx)?;
        let (message, _) = Message::receive(&rx).unwrap();
        assert_eq!(message.head.what, what::BEAT);
        drop(rx);
        assert!(tick.send_tick(&tx).is_err());
        Ok(())
    }
}
