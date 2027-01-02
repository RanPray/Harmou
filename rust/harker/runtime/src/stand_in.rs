//! Files that HarmonyOS finds on its own machine and an Android app cannot have: each is made in memory when it is opened.
//! What they hold follows Droidmony's overlay/ and runtime/dev.cc (AGPL-3.0).
use crate::kernel::*;
use crate::shared;

/// For a start without `harmou::machine`, which writes one into the folder above HarmonyOS' "/".
const CMDLINE: &[u8] = b"ohos.boot.hardware=harmou ohos.boot.sn=0 ohos.boot.mode=normal ohos.boot.reboot_reason=AP_S_COLDBOOT ohos.boot.root_package=true ohos.boot.by=harker\n";

/// Services for what is not there: measuring, HUAWEI's statistics, the secure world, NearLink, and a watchdog that would end it all.
const NOT_HERE: [&[u8]; 15] = [b"CameraDaemon", b"iSulad", b"hianalytics", b"hiperf", b"hiprofiler_daemon", b"hiprofiler_plugins", b"hiprofilerd", b"hitrace", b"hiview_upload",
    b"hiviewcare_manager_service", b"nearlink_service", b"teecd", b"tlogcat", b"watchdog", b"xperf"];

/// An open file in memory that holds `parts`.
fn holding(parts: &[&[u8]]) -> i64 {
    let fd = call(MEMFD, [c"harker".as_ptr() as u64, 1, 0, 0, 0, 0]);
    if fd < 0 { return fd; }
    for p in parts { call(WRITE_, [fd as u64, p.as_ptr() as u64, p.len() as u64, 0, 0, 0]); }
    call(LSEEK, [fd as u64, 0, 0, 0, 0, 0]);
    fd
}

/// SELinux is there and refuses nothing.
fn selinux(name: &[u8], flags: u64) -> Option<i64> {
    Some(match name {
        b"enforce" | b"deny_unknown" | b"checkreqprot" => holding(&[b"0"]),
        b"mls" => holding(&[b"1"]),
        b"policyvers" => holding(&[b"33"]),
        // Version, sequence, enforcing, policy loaded, deny unknown.
        b"status" => {
            let fd = holding(&[&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]]);
            if fd >= 0 { call(FTRUNCATE, [fd as u64, 4096, 0, 0, 0, 0]); }
            fd
        }
        // The question is written over the blanks, and the answer read behind it: all is allowed.
        b"access" => holding(&[&[b' '; 2048], b"ffffffff ffffffff 0 ffffffff 1 0"]),
        b"context" | b"create" => holding(&[]),
        b"load" | b"null" => call(OPENAT, [AT_CWD, c"/dev/null".as_ptr() as u64, flags & 0o2000003, 0, 0, 0]),
        _ => return None,
    })
}

/// The label a process asks for or sets.
/// shortcut: all have init's, and what is set is forgotten; keep it with the process when a service goes by it.
fn label(path: &[u8], flags: u64) -> Option<i64> {
    let name = path.strip_prefix(b"/proc/")?;
    let at = name.windows(6).position(|w| w == b"/attr/")?;
    Some(holding(if flags & 3 == 0 && &name[at + 6..] == b"current" { &[b"u:r:init:s0\0"] } else { &[] }))
}

/// How a process was started, without Harker's own words before it: HarmonyOS' libraries go by the name they find there.
fn started(path: &[u8]) -> Option<i64> {
    path.strip_suffix(b"/cmdline").filter(|p| p.len() > 6)?;
    let mut name = harker::path::Buf::new();
    name.add(path).ok()?;
    let fd = call(OPENAT, [AT_CWD, name.zero() as u64, 0o2000000, 0, 0, 0]);
    if fd < 0 { return Some(fd); }
    let mut all = [0u8; 4096];
    let n = call(63, [fd as u64, all.as_mut_ptr() as u64, 4096, 0, 0, 0]).max(0) as usize;
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
    Some(holding(&[harker::own_words(&all[..n], crate::me().root)]))
}

/// `path`: as HarmonyOS knows it.
pub fn open(path: &[u8], flags: u64) -> Option<i64> {
    if path.starts_with(b"/proc/") {
        if path == b"/proc/cmdline" {
            let mut b = harker::path::Buf::new();
            let made = if b.add(crate::me().root).and_then(|_| b.add(b"/../cmdline")).is_ok() { call(OPENAT, [AT_CWD, b.zero() as u64, 0o2000000, 0, 0, 0]) } else { -1 };
            return Some(if made >= 0 { made } else { holding(&[CMDLINE]) });
        }
        if path == b"/proc/self/ns/mnt" { return Some(crate::mounted::save(flags & 0o2000000 == 0)); }
        return label(path, flags).or_else(|| started(path));
    }
    if let Some(name) = path.strip_prefix(b"/sys/fs/selinux/") { return selinux(name, flags); }
    if let Some(name) = path.strip_prefix(b"/system/etc/init/").or_else(|| path.strip_prefix(b"/chip_prod/etc/init/")).and_then(|n| n.strip_suffix(b".cfg")) {
        return NOT_HERE.contains(&name).then(|| holding(&[b"{\"jobs\":[],\"services\":[]}\n"]));
    }
    match path {
        // All of HarmonyOS' parts lie in its folder already.
        b"/vendor/etc/fstab.harmou" => Some(holding(&[b"/dev/harmou/misc /misc none none nofail\n"])),
        // With seals, as its users may forbid further writing.
        b"/dev/ashmem" => Some(call(MEMFD, [c"ashmem".as_ptr() as u64, 2 | flags >> 19 & 1, 0, 0, 0, 0])),
        b"/dev/code_sign" => Some(call(MEMFD, [c"code_sign".as_ptr() as u64, flags >> 19 & 1, 0, 0, 0, 0])),
        b"/dev/access_token_id" => Some(holding(&[])),
        _ => None,
    }
}

/// Whether an open file is the one in memory that stands in for a device.
fn is(fd: u64, name: &[u8]) -> bool {
    let mut link = [0u8; 32];
    call(READLINKAT, [AT_CWD, crate::sys::fd_name(fd as u32).as_ptr() as u64, link.as_mut_ptr() as u64, 32, 0, 0]) > 0 && link.strip_prefix(b"/memfd:").is_some_and(|l| l.starts_with(name))
}

/// HarmonyOS asks whether /dev/ashmem is a device. `st`: what fstat told.
pub unsafe fn looks_like(fd: u64, st: *mut u32) {
    // A file without a name, as each in memory is.
    if *st.add(4) & 0o170000 != 0o100000 || *st.add(5) != 0 || !is(fd, b"ashmem") { return; }
    *st.add(4) = 0o020000 | *st.add(4) & 0o7777;
    *(st.add(8) as *mut u64) = 10 << 8 | 58;
}

/// Files that the kernel would seal when they are installed (fs-verity), and the devices that are files in memory here.
pub unsafe fn ioctl(fd: u64, what: u32, arg: u64) -> Option<i64> {
    const MARK: &core::ffi::CStr = c"user.harker.sealed";
    match what {
        // To seal one, in Linux' way and in HarmonyOS'. Android lets no app do it: it is marked, and the app's folder guards it.
        0x4080_6685 | 0x4080_66c8 => {
            let mut st = [0u32; 32];
            if call(FSTAT, [fd, st.as_mut_ptr() as u64, 0, 0, 0, 0]) != 0 { return None; }
            let rights = st[4] as u64 & 0o7777;
            // An attribute needs the right to write.
            if rights & 0o200 == 0 { call(FCHMOD, [fd, rights | 0o200, 0, 0, 0, 0]); }
            call(7, [fd, MARK.as_ptr() as u64, c"1".as_ptr() as u64, 1, 0, 0]);
            if rights & 0o200 == 0 { call(FCHMOD, [fd, rights, 0, 0, 0, 0]); }
            return Some(0);
        }
        // What is noted about a file, whether it is sealed among it.
        0x8008_6601 => {
            let mut flags = 0u64;
            call(IOCTL, [fd, what as u64, &mut flags as *mut _ as u64, 0, 0, 0]);
            let mut mark = 0u8;
            if call(10, [fd, MARK.as_ptr() as u64, &mut mark as *mut _ as u64, 1, 0, 0]) == 1 { flags |= 0x10_0000; }
            *(arg as *mut u32) = flags as u32;
            return Some(0);
        }
        // Which project a file's size counts for. Android lets no app ask or say it, and HarmonyOS makes no user without.
        // shortcut: nothing is kept, so each file is of project 0; upgrade when HarmonyOS' own limits on size matter.
        0x801c_581f => { core::ptr::write_bytes(arg as *mut u8, 0, 28); return Some(0); }
        0x401c_5820 => return Some(0),
        _ => {}
    }
    if what >> 8 & 0xff == b'E' as u32 { return input(fd, what, arg); }
    if what >> 8 & 0xff == b'k' as u32 { return is(fd, b"code_sign").then_some(0); }
    if what >> 8 & 0xff != 0x77 { return None; }
    const SEAL: u64 = 1033;
    const SEALS: u64 = 1034;
    Some(match what & 0xff {
        // Its name, and how it is pinned: not kept.
        1 | 2 | 7 | 8 | 9 | 10 => 0,
        3 => call(FTRUNCATE, [fd, arg, 0, 0, 0, 0]),
        4 => { let mut s = [0u64; 16]; match call(FSTAT, [fd, s.as_mut_ptr() as u64, 0, 0, 0, 0]) { 0 => s[6] as i64, e => e } }
        // Only reading from now on: no new mapping can write.
        5 => if arg & 2 == 0 { match call(FCNTL, [fd, SEAL, 0x10, 0, 0, 0]) { -22 | EPERM => 0, r => r } } else { 0 },
        6 => if call(FCNTL, [fd, SEALS, 0, 0, 0, 0]) & 0x10 != 0 { 5 } else { 7 },
        _ => -25,
    })
}

/// The questions about an input device. /dev/input/event0 is the touch screen and event1 the keys: pipes that the app writes
/// the kernel's events into (`harmou::machine`).
pub unsafe fn input(fd: u64, what: u32, arg: u64) -> Option<i64> {
    let mut path = [0u8; 1024];
    let n = call(READLINKAT, [AT_CWD, crate::sys::fd_name(fd as u32).as_ptr() as u64, path.as_mut_ptr() as u64, 1024, 0, 0]);
    let touch = match path.get(..n.max(0) as usize)?.strip_prefix(crate::me().root)? { b"/dev/input/event0" => true, b"/dev/input/event1" => false, _ => return None };
    let (n, room) = (what & 0xff, (what >> 16 & 0x3fff) as usize);
    let mut b = [0u64; 96];
    let size = room.min(size_of_val(&b));
    let words = b.as_mut_ptr() as *mut u32;
    let bits = |all: &[u32]| for k in all { *(words as *mut u64).add(*k as usize / 64) |= 1 << (k % 64); };
    let mut answer = size;
    let mut name = |s: &[u8]| { core::ptr::copy_nonoverlapping(s.as_ptr(), words as *mut u8, s.len()); answer = s.len().min(size); };
    match n {
        1 => *words = 0x10001,
        2 => { let ids = words as *mut u16; for (i, v) in [6, 1, 1, 1].iter().enumerate() { *ids.add(i) = *v; } }
        6 => name(if touch { b"harmou touch screen\0" } else { b"harmou keys\0" }),
        7 => name(if touch { b"harmou/input0\0" } else { b"harmou/input1\0" }),
        8 => return Some(-2),
        // A screen that is touched itself.
        9 => if touch { bits(&[1]) },
        // For each finger one value: no finger has a number yet.
        0x0a => {
            let asked = *(arg as *const u32);
            *words = asked;
            if asked == 0x39 { for i in 1..size / 4 { *words.add(i) = u32::MAX; } }
        }
        0x18..=0x1b => {}
        0x20 => bits(if touch { &[0, 1, 3] } else { &[0, 1] }),
        0x21 => bits(if touch { &[0x14a] } else { &[113, 114, 115, 116, 143, 158] }),
        0x23 => if touch { bits(&[0, 1, 0x2f, 0x35, 0x36, 0x39]) },
        0x22 | 0x24..=0x3f => {}
        0x40..=0x7f if touch => {
            let most = match n - 0x40 { 0 | 0x35 => points(0) - 1, 1 | 0x36 => points(1) - 1, 0x2f => 9, 0x39 => 65535, _ => return Some(-22) };
            *words.add(2) = most;
            // Points for each millimetre, of which HarmonyOS makes the size of the glass.
            if matches!(n - 0x40, 0 | 1 | 0x35 | 0x36) { *words.add(5) = 16; }
        }
        // To have it alone, and the clock of its events, which is the steady one.
        0x90 | 0xa0 => return Some(0),
        3 => return Some(-38),
        _ => return Some(-22),
    }
    core::ptr::copy_nonoverlapping(words as *const u8, arg as *mut u8, size);
    Some(answer as i64)
}

/// The screen's width or height, which the app has written down.
fn points(which: usize) -> u32 {
    let mut b = harker::path::Buf::new();
    if b.add(crate::me().root).and_then(|_| b.add(b"/sys/devices/virtual/input/input0/size")).is_err() { return 1; }
    let fd = call(OPENAT, [AT_CWD, b.zero() as u64, 0o2000000, 0, 0, 0]);
    let mut t = [0u8; 32];
    let n = call(PREAD, [fd as u64, t.as_mut_ptr() as u64, 32, 0, 0, 0]);
    if fd >= 0 { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); }
    t[..n.max(0) as usize].split(|c| *c == b' ').nth(which).map_or(1, |w| w.iter().filter(|c| c.is_ascii_digit()).fold(0, |n, c| n * 10 + (c - b'0') as u32)).max(1)
}

/// Who is at the other end of a socket, as the kernel tells it: HarmonyOS' number and user in the place of Android's.
pub unsafe fn who(at: u64) {
    let c = &mut *(at as *mut [u32; 3]);
    if c[1] != call(GETUID, [0; 6]) as u32 { return; }
    let (user, group) = shared::task(c[0]).map_or((0, 0), |t| (t.ids[1], t.ids[4]));
    *c = [shared::seen(c[0] as i64) as u32, user, group];
}
