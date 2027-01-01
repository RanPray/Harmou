//! Maps a program or its loader out of HarmonyOS' folder.
use crate::kernel::*;
use crate::sys;
use harker::path::Buf;

const PAGE: u64 = 4096;

#[repr(C)]
#[derive(Clone, Copy)]
struct Header { id: [u8; 16], kind: u16, machine: u16, version: u32, entry: u64, headers: u64, sections: u64, flags: u32, own: u16, size: u16, count: u16, rest: [u16; 3] }

#[repr(C)]
#[derive(Clone, Copy)]
struct Segment { kind: u32, flags: u32, from: u64, at: u64, physical: u64, in_file: u64, in_memory: u64, align: u64 }

pub struct Loaded { pub base: u64, pub entry: u64, pub headers: u64, pub count: u64, loader: [u8; 256], loader_len: usize }

impl Loaded {
    pub fn loader(&self) -> Option<&[u8]> { (self.loader_len > 0).then(|| &self.loader[..self.loader_len]) }
}

/// Opens a file of HarmonyOS for reading.
pub fn open(path: &[u8]) -> Result<u64, i64> {
    let (mut out, mut rest) = (Buf::new(), Buf::new());
    sys::place(AT_CWD, path, true, &mut out, &mut rest)?;
    match call(OPENAT, [AT_CWD, out.zero() as u64, 0o2000000, 0, 0, 0]) { e if e < 0 => Err(e), fd => Ok(fd as u64) }
}

fn read<T>(fd: u64, to: *mut T, len: usize, from: u64) -> Result<(), i64> {
    if call(PREAD, [fd, to as u64, len as u64, from, 0, 0]) == len as i64 { Ok(()) } else { Err(ENOEXEC) }
}

pub fn load(path: &[u8]) -> Result<Loaded, i64> {
    let fd = open(path)?;
    let r = unsafe { load_open(fd) };
    call(CLOSE, [fd, 0, 0, 0, 0, 0]);
    r
}

unsafe fn load_open(fd: u64) -> Result<Loaded, i64> {
    let mut h: Header = core::mem::zeroed();
    read(fd, &mut h, 64, 0)?;
    if h.id[..5] != *b"\x7fELF\x02" || h.machine != 183 || !matches!(h.kind, 2 | 3) || h.size != 56 || h.count == 0 || h.count > 32 { return Err(ENOEXEC); }
    let mut all: [Segment; 32] = core::mem::zeroed();
    read(fd, &mut all, h.count as usize * 56, h.headers)?;
    let all = &all[..h.count as usize];
    let mut r = Loaded { base: 0, entry: 0, headers: 0, count: h.count as u64, loader: [0; 256], loader_len: 0 };
    let (mut low, mut high) = (u64::MAX, 0);
    for s in all {
        if s.kind == 3 {
            if s.in_file < 2 || s.in_file > 256 { return Err(ENOEXEC); }
            read(fd, &mut r.loader, s.in_file as usize, s.from)?;
            r.loader_len = s.in_file as usize - 1;
        }
        if s.kind != 1 { continue; }
        if s.in_file > s.in_memory || s.at % PAGE != s.from % PAGE || s.at > 1 << 47 || s.in_memory > 1 << 40 { return Err(ENOEXEC); }
        low = low.min(s.at & !(PAGE - 1));
        high = high.max((s.at + s.in_memory).next_multiple_of(PAGE));
    }
    if low >= high { return Err(ENOEXEC); }
    // The whole span at once, so that nothing else lands between its parts.
    let start = map(if h.kind == 2 { low } else { 0 }, high - low, 0, PRIVATE | ANONYMOUS | if h.kind == 2 { FIXED_NOREPLACE } else { 0 }, -1, 0)?;
    if h.kind == 2 && start != low { return Err(ENOEXEC); }
    r.base = start.wrapping_sub(low);
    r.entry = r.base.wrapping_add(h.entry);
    for s in all.iter().filter(|s| s.kind == 1) {
        let allow = if s.flags & 4 != 0 { READ } else { 0 } | if s.flags & 2 != 0 { WRITE } else { 0 } | if s.flags & 1 != 0 { EXEC } else { 0 };
        let at = r.base.wrapping_add(s.at);
        let (page, file_end, end) = (at & !(PAGE - 1), at + s.in_file, (at + s.in_memory).next_multiple_of(PAGE));
        let file_pages = if s.in_file > 0 { file_end.next_multiple_of(PAGE) } else { page };
        if s.in_file > 0 { map(page, file_end - page, allow, PRIVATE | FIXED, fd as i64, s.from & !(PAGE - 1))?; }
        if end > file_pages { map(file_pages, end - file_pages, allow, PRIVATE | FIXED | ANONYMOUS, -1, 0)?; }
        if s.in_memory > s.in_file && allow & WRITE != 0 && s.in_file > 0 { core::ptr::write_bytes(file_end as *mut u8, 0, (file_pages - file_end) as usize); }
        if h.headers >= s.from && h.headers < s.from + s.in_file { r.headers = at + h.headers - s.from; }
    }
    Ok(r)
}

/// What a script names as its program after "#!", and the one argument it may add: where each ends in `line`.
pub fn script(fd: u64, line: &mut [u8; 256]) -> Option<(core::ops::Range<usize>, core::ops::Range<usize>)> {
    let n = call(PREAD, [fd, line.as_mut_ptr() as u64, 255, 0, 0, 0]).max(0) as usize;
    if !line[..n].starts_with(b"#!") { return None; }
    let end = line[..n].iter().position(|c| *c == b'\n')?;
    let blank = |c: &u8| matches!(c, b' ' | b'\t' | b'\r');
    let skip = |from: usize| from + line[from..end].iter().take_while(|c| blank(c)).count();
    let a = skip(2);
    let b = a + line[a..end].iter().take_while(|c| !blank(c)).count();
    let c = skip(b);
    let d = end - line[c..end].iter().rev().take_while(|c| blank(c)).count();
    (b > a).then_some((a..b, c..d))
}

pub fn is_program(fd: u64) -> bool {
    let mut id = [0u8; 4];
    read(fd, &mut id, 4, 0).is_ok() && id == *b"\x7fELF"
}
