//! Files that HarmonyOS finds on its own machine and an Android app cannot have: each is made in memory when it is opened.
//! What they hold follows Droidmony's overlay/ and runtime/dev.cc (AGPL-3.0).
use crate::kernel::*;
use crate::shared;

/// shortcut: one machine for all; the model, the country and a serial number belong here before HarmonyOS is set up.
const CMDLINE: &[u8] = b"ohos.boot.hardware=harmou ohos.boot.sn=0 ohos.boot.mode=normal ohos.boot.reboot_reason=AP_S_COLDBOOT ohos.boot.root_package=true ohos.boot.by=harker\n";

/// Services for what is not there: measuring, HUAWEI's statistics, the secure world, NearLink, and a watchdog that would end it all.
const NOT_HERE: [&[u8]; 13] = [b"hianalytics", b"hiperf", b"hiprofiler_daemon", b"hiprofiler_plugins", b"hiprofilerd", b"hitrace", b"hiview_upload",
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

/// `path`: as HarmonyOS knows it.
pub fn open(path: &[u8], flags: u64) -> Option<i64> {
    if path.starts_with(b"/proc/") {
        if path == b"/proc/cmdline" { return Some(holding(&[CMDLINE])); }
        if path == b"/proc/self/ns/mnt" { return Some(crate::mounted::save(flags & 0o2000000 == 0)); }
        return label(path, flags);
    }
    if let Some(name) = path.strip_prefix(b"/sys/fs/selinux/") { return selinux(name, flags); }
    if let Some(name) = path.strip_prefix(b"/system/etc/init/").and_then(|n| n.strip_suffix(b".cfg")) {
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
        _ => {}
    }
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

/// Who is at the other end of a socket, as the kernel tells it: HarmonyOS' number and user in the place of Android's.
pub unsafe fn who(at: u64) {
    let c = &mut *(at as *mut [u32; 3]);
    if c[1] != call(GETUID, [0; 6]) as u32 { return; }
    let (user, group) = shared::task(c[0]).map_or((0, 0), |t| (t.ids[1], t.ids[4]));
    *c = [shared::seen(c[0] as i64) as u32, user, group];
}
