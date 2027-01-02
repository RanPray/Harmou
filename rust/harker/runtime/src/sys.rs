//! The calls that Harker answers in the place of Android's kernel: those with a path, those about who the process is,
//! the start of another program, and those that could switch off the signal all of this arrives by.
use crate::{binder, elf, mounted, shared, stand_in};
use crate::kernel::*;
use crate::{me, me_mut, BASE, SPAN};
use harker::path::{inside, resolve, Buf, MAX};

const SIGSYS: u64 = 31;
const SIGSYS_BIT: u64 = 1 << (SIGSYS - 1);

/// Sorted, for the filter.
const OURS: [u64; 82] = [
    GETCWD, MKNODAT, MKDIRAT, UNLINKAT, SYMLINKAT, LINKAT, RENAMEAT, STATFS, TRUNCATE, FACCESSAT, CHDIR, FCHMODAT, FCHOWNAT, FCHOWN, OPENAT,
    READLINKAT, NEWFSTATAT, UTIMENSAT, SIGACTION, SIGPROCMASK,
    143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 158, 159, 174, 175, 176, 177, SOCKET, BIND, CONNECT, SENDTO, SETSOCKOPT, GETSOCKOPT, RECVMSG, EXECVE, RENAMEAT2, STATX, OPENAT2, FACCESSAT2,
    // news of a folder (inotify_add_watch), and extended attributes
    27, 5, 6, 7, 8, 9, 10, 11, 12,
    // mounts, roots and rooms of its own; capabilities; the clock, the machine's names and its end
    39, 40, 41, 51, 97, 268, 90, 91, 112, 161, 162, 170, REBOOT,
    // who goes first
    119, 140, 274,
    GETPID, GETPPID, KILL, 130, TGKILL, SET_TID_ADDRESS,
    SECCOMP, TIMERFD_CREATE, FSTAT,
];
/// What prctl is asked that an app may not: the set of capabilities, the bits about them, its memory's borders, and filters.
const RIGHTS: [u64; 8] = [8, 22, 23, 24, 27, 28, 35, 47];

#[repr(C)]
struct Step { code: u16, yes: u8, no: u8, value: u32 }
/// The ioctls answered here: of binder, the access tokens, ashmem, files that are sealed, the signing of code, input,
/// and of file systems.
const LETTERS: [u8; 8] = [b'b', b'A', 0x77, b'f', b'k', b'E', b'X', 0xf5];
/// The rooms of its own that clone can give a child: for mounts, groups, names, memory, users, processes and the network.
const ROOMS: u64 = 0x7e02_0000;
/// Private, and without room set aside.
const BINDER_MAP: u32 = 0x4002;

/// From now on, and in every program started from here, `OURS` raise SIGSYS unless Harker itself makes them.
pub fn filter() -> i64 {
    const LOAD: u16 = 0x20;
    const EQUAL: u16 = 0x15;
    const AT_LEAST: u16 = 0x35;
    const ANSWER: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const TRAP: u32 = 0x0003_0000;
    const AND: u16 = 0x54;
    const N: usize = OURS.len();
    let mut f: [Step; N + 30 + LETTERS.len() + RIGHTS.len()] = core::array::from_fn(|_| Step { code: ANSWER, yes: 0, no: 0, value: ALLOW });
    let mut at = 0;
    let mut step = |code: u16, value: u32, to: usize| { f[at] = Step { code, yes: if to > 0 { (to - at - 1) as u8 } else { 0 }, no: 0, value }; at += 1; };
    // Where the parts begin: these are looked at further, and this finds out where a call comes from.
    const IOCTLS: usize = N + 7;
    const MAPS: usize = IOCTLS + 3 + LETTERS.len();
    const ASKS: usize = MAPS + 3;
    const ADVICE: usize = ASKS + 2 + RIGHTS.len();
    const CLONES: usize = ADVICE + 4;
    const ORIGIN: usize = CLONES + 3;
    step(LOAD, 0, 0);
    for n in OURS { step(EQUAL, n as u32, ORIGIN); }
    step(EQUAL, IOCTL as u32, IOCTLS);
    step(EQUAL, MMAP as u32, MAPS);
    step(EQUAL, PRCTL as u32, ASKS);
    step(EQUAL, CLONE as u32, CLONES);
    step(EQUAL, MADVISE as u32, ADVICE);
    step(ANSWER, ALLOW, 0);
    // Only some letters, so that the GPU's requests cost nothing.
    step(LOAD, 24, 0);
    step(AND, 0xff00, 0);
    for letter in LETTERS { step(EQUAL, (letter as u32) << 8, ORIGIN); }
    step(ANSWER, ALLOW, 0);
    // Only the way in which binder's users map it.
    step(LOAD, 40, 0);
    step(EQUAL, BINDER_MAP, ORIGIN);
    step(ANSWER, ALLOW, 0);
    step(LOAD, 16, 0);
    for what in RIGHTS { step(EQUAL, what as u32, ORIGIN); }
    step(ANSWER, ALLOW, 0);
    // Only MADV_DONTNEED and the same for locked memory, see `NOWHERE`.
    step(LOAD, 32, 0);
    step(EQUAL, 4, ORIGIN);
    step(EQUAL, 24, ORIGIN);
    step(ANSWER, ALLOW, 0);
    // Only where the child is to have rooms of its own.
    step(LOAD, 16, 0);
    step(AND, ROOMS as u32, 0);
    step(EQUAL, 0, ORIGIN + 5);
    step(LOAD, 12, 0);
    step(EQUAL, (BASE >> 32) as u32, ORIGIN + 3);
    step(ANSWER, TRAP, 0);
    step(LOAD, 8, 0);
    step(AT_LEAST, SPAN as u32, ORIGIN + 1 + 5);
    step(ANSWER, ALLOW, 0);
    step(ANSWER, TRAP, 0);
    #[repr(C)]
    struct Program { len: u16, steps: *const Step }
    let p = Program { len: f.len() as u16, steps: f.as_ptr() };
    match call(PRCTL, [38, 1, 0, 0, 0, 0]) { 0 => call(PRCTL, [22, 2, &p as *const _ as u64, 0, 0, 0]), e => e }
}

/// What the kernel takes for sigaction.
#[repr(C)]
#[derive(Clone, Copy)]
struct Action { handler: u64, flags: u64, restorer: u64, mask: u64 }

/// The part of a signal's frame that is needed here.
#[repr(C)]
struct Context { flags: u64, link: u64, stack: [u64; 3], mask: u64, _rest: [u8; 120], _pad: u64, fault: u64, x: [u64; 31], sp: u64, pc: u64, state: u64 }

/// "mov x8, #233; svc #0; ret" on a page that belongs to no file. Android kernels from before autumn 2025 that pretend larger
/// pages look up which file MADV_DONTNEED for the end of a library is called from, in room for 64 letters: a longer path, as
/// Harker's own is, and the whole phone starts anew. Found by Droidmony (runtime/sys.cc, AGPL-3.0).
#[repr(C, align(16384))]
struct Page([u32; 4096]);
static mut NOWHERE: Page = Page([0; 4096]);

pub fn answer_signals() {
    unsafe {
        let page = &raw mut NOWHERE.0;
        for (i, word) in [0xd280_1d28u32, 0xd400_0001, 0xd65f_03c0].into_iter().enumerate() { (page as *mut u32).add(i).write_volatile(word); }
        core::arch::asm!("dc cvau, {0}", "dsb ish", "ic ivau, {0}", "dsb ish", "isb", in(reg) page);
        let e = call(MPROTECT, [page as u64, 16384, 5, 0, 0, 0]);
        if e != 0 { die(b"harker: no page of its own", e); }
    }
    extern "C" { fn back(); }
    // With details, again while one is handled, and calls it broke off go on. Not on the program's signal stack: that has
    // room for the program's own handlers, and overflowed when one of them came while a call was answered.
    let a = Action { handler: on_call as *const () as u64, flags: 0x4 | 0x4000_0000 | 0x1000_0000 | 0x0400_0000, restorer: back as *const () as u64, mask: 0 };
    let e = call(SIGACTION, [SIGSYS, &a as *const _ as u64, 0, 8, 0, 0]);
    if e != 0 { die(b"harker: no signals", e); }
    call(SIGPROCMASK, [1, &SIGSYS_BIT as *const _ as u64, 0, 8, 0, 0]);
}

unsafe fn give_up(at: u64, len: u64, how: u64) -> i64 {
    let f: extern "C" fn(u64, u64, u64) -> i64 = core::mem::transmute(&raw const NOWHERE);
    f(at, len, how)
}

unsafe extern "C" fn on_call(_: i32, info: *const i32, c: &mut Context) {
    // Only from a filter, not from another process.
    if *info.add(2) != 1 { return; }
    if c.pc.wrapping_sub(BASE) < SPAN {
        // Android's own filter refused a call that Harker passed on.
        c.x[0] = ENOSYS as u64;
        return;
    }
    if c.x[8] == CLONE {
        // An app may make none of them, so the same call is made again without. shortcut: a child that begins on another
        // stack shares the mounts until it asks for its own, as appspawn's do; upgrade when a program mounts before that.
        let flags = c.x[0];
        c.x[0] &= !ROOMS;
        if c.x[1] != 0 { c.pc -= 4; return; }
        c.x[0] = call(CLONE, [c.x[0], 0, c.x[2], c.x[3], c.x[4], 0]) as u64;
        if c.x[0] == 0 && flags & 0x2_0000 != 0 { let _ = mounted::unshare(); }
        return;
    }
    let a = [c.x[0], c.x[1], c.x[2], c.x[3], c.x[4], c.x[5]];
    c.x[0] = if c.x[8] == SIGPROCMASK { mask(&mut c.mask, a) } else if c.x[8] == MADVISE { give_up(a[0], a[1], a[2]) } else {
        let r = answer(c.x[8], a);
        if matches!(r, EPERM | EACCES | ENOSYS) { refused(c.x[8], a, r); }
        r
    } as u64;
}

/// Writes down what Android or Linux refuses, each kind once: the same start on a computer shows which of it is the phone's doing.
#[cold]
unsafe fn refused(n: u64, a: [u64; 6], r: i64) {
    let Some(s) = shared::get() else { return };
    let at = match n { CHDIR | TRUNCATE => a[0], MKNODAT | MKDIRAT | UNLINKAT | RENAMEAT | RENAMEAT2 | LINKAT | FACCESSAT | FACCESSAT2 | FCHMODAT | FCHOWNAT | OPENAT | NEWFSTATAT | STATX | UTIMENSAT => a[1], _ => 0 };
    let path = given(at).unwrap_or(b"");
    // Numbers differ from start to start.
    let all = me().program.iter().chain(path).filter(|c| !c.is_ascii_digit()).copied().chain([n as u8, (n >> 8) as u8, r as u8]);
    let all = if n == IOCTL { hash(hash(0xcbf2_9ce4_8422_2325, all), (a[1] as u32).to_le_bytes().into_iter()) } else { hash(0xcbf2_9ce4_8422_2325, all) };
    use core::sync::atomic::Ordering::Relaxed;
    let (word, bit) = (all as usize / 64 % s.told.len(), 1 << (all % 64));
    if s.told[word].fetch_or(bit, Relaxed) & bit != 0 || s.tells.fetch_add(1, Relaxed) > 3000 { return; }
    let mut b = Buf::new();
    if b.add(me().root).and_then(|_| b.add(b"/../refused.log")).is_err() { return; }
    let fd = call(OPENAT, [AT_CWD, b.zero() as u64, 0o2002101, 0o600, 0, 0]);
    if fd < 0 { return; }
    b.cut(0);
    let _ = b.add(&me().program[..me().program.len().min(200)]);
    for v in [n, (-r) as u64, if n == IOCTL { a[1] as u32 as u64 } else { 0 }] {
        let mut t = [b' '; 21];
        let (mut v, mut i) = (v, 20);
        loop { t[i] = b'0' + (v % 10) as u8; v /= 10; if v == 0 { break; } i -= 1; }
        let _ = b.add(&t[i - 1..]);
    }
    let _ = b.add(b" ").and_then(|_| b.add(&path[..path.len().min(300)])).and_then(|_| b.add(b"\n"));
    call(64, [fd as u64, b.get().as_ptr() as u64, b.get().len() as u64, 0, 0, 0]);
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
}
fn hash(from: u64, b: impl Iterator<Item = u8>) -> u64 { b.fold(from, |h, c| (h ^ c as u64).wrapping_mul(0x100_0000_01b3)) }

/// The mask that holds after this signal is the one in its frame. SIGSYS stays out of it: blocked, it would end the process.
unsafe fn mask(now: &mut u64, a @ [how, new, old, size, ..]: [u64; 6]) -> i64 {
    // So a program asks whether memory can be read: the kernel knows.
    if size != 8 || new != 0 && how > 2 { return call(SIGPROCMASK, a); }
    let was = *now;
    if new != 0 {
        let mut set = 0u64;
        if !copy_in(new, &mut set) { return EFAULT; }
        *now = match how { 0 => was | set, 1 => was & !set, _ => set } & !SIGSYS_BIT;
    }
    if old != 0 && !copy_out(old, &was) { return EFAULT; }
    0
}

/// Memory of the program. Bad addresses of the first page are told as such; any other bad one ends the program here,
/// where Linux would answer EFAULT: asking the kernel each time cost six calls.
fn copy(from: u64, to: u64, len: usize) -> bool {
    if from < 4096 || to < 4096 { return false; }
    unsafe { core::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, len); }
    true
}
unsafe fn copy_in<T: Copy>(from: u64, to: &mut T) -> bool { copy(from, to as *mut T as u64, size_of::<T>()) }
unsafe fn copy_out<T: Copy>(to: u64, from: &T) -> bool { copy(from as *const T as u64, to, size_of::<T>()) }

/// A path the program gives.
unsafe fn given(p: u64) -> Result<&'static [u8], i64> {
    if p < 4096 { return Err(EFAULT); }
    Ok(text(p))
}

/// Where a path of HarmonyOS lies for Android.
pub fn place(dir: u64, path: &[u8], last: bool, out: &mut Buf, rest: &mut Buf) -> Result<(), i64> {
    named(dir, path, last, out, rest)?;
    mounted::cover(out)
}

/// Puts the process into its "/", as the kernel does when it enters another room.
fn stand(out: &mut Buf) -> Result<(), i64> {
    out.cut(0);
    out.add(me().root).and_then(|_| out.add(b"/")).map_err(|e| -(e as i64))?;
    mounted::cover(out)?;
    call(CHDIR, [out.zero() as u64, 0, 0, 0, 0, 0]);
    Ok(())
}

/// The same path without links, before anything that is mounted counts.
fn named(dir: u64, path: &[u8], last: bool, out: &mut Buf, rest: &mut Buf) -> Result<(), i64> {
    let covered = mounted::any();
    let mut link = |p: *const u8, to: &mut [u8; MAX]| {
        let mut there = Buf::new();
        let p = if covered { there.add(unsafe { text(p as u64) }).ok()?; mounted::cover(&mut there).ok()?; there.zero() } else { p };
        match call(READLINKAT, [AT_CWD, p as u64, to.as_mut_ptr() as u64, MAX as u64 - 1, 0, 0]) { n if n >= 0 => Some(n as usize), _ => None }
    };
    let root = me().root;
    // /proc/self/maps tells Android's paths, and programs open what they read there.
    let path = path.strip_prefix(root).filter(|p| p.first() == Some(&b'/')).unwrap_or(path);
    let mut base = Buf::new();
    if path.first() != Some(&b'/') {
        // The folder it is meant from: the process' own, or an open one.
        let n = if dir as i32 == AT_CWD as i32 { call(GETCWD, [base.room().as_mut_ptr() as u64, MAX as u64, 0, 0, 0, 0]) - 1 } else {
            call(READLINKAT, [AT_CWD, fd_name(dir as u32).as_ptr() as u64, base.room().as_mut_ptr() as u64, MAX as u64 - 1, 0, 0])
        };
        if n < 0 { return Err(if dir as i32 == AT_CWD as i32 { n } else { -9 }); }
        base.set_len(n as usize);
        if mounted::back(base.get(), rest)? { base.cut(0); base.add(rest.get()).map_err(|e| -(e as i64))?; }
    }
    resolve(root, base.get(), path, last, out, rest, &mut link).map_err(|e| -(e as i64))?;
    // Number 1 has another number for Android.
    if let Some(more) = out.get().strip_prefix(b"/proc/1").filter(|m| m.is_empty() || m[0] == b'/') {
        let mut name = [0u8; 10];
        number(shared::real(1) as u32, &mut name);
        rest.cut(0);
        rest.add(more).map_err(|e| -(e as i64))?;
        out.cut(6);
        out.add(name.split(|c| *c == 0).next().unwrap_or(&[])).and_then(|_| out.add(rest.get())).map_err(|e| -(e as i64))?;
    }
    Ok(())
}

/// /proc's name of an open file, with a zero at its end.
pub fn fd_name(fd: u32) -> [u8; 25] {
    let mut name = *b"/proc/self/fd/\0\0\0\0\0\0\0\0\0\0\0";
    number(fd, &mut name[14..]);
    name
}

fn number(mut n: u32, to: &mut [u8]) {
    let mut digits = [0u8; 10];
    let mut i = 10;
    loop { i -= 1; digits[i] = b'0' + (n % 10) as u8; n /= 10; if n == 0 { break; } }
    to[..10 - i].copy_from_slice(&digits[i..]);
}

const NO_FOLLOW: u64 = 0x100;
const FOLLOW: u64 = 0x400;
const EMPTY: u64 = 0x1000;

pub unsafe fn answer(n: u64, a: [u64; 6]) -> i64 {
    match try_answer(n, a) { Ok(r) | Err(r) => r }
}

unsafe fn try_answer(n: u64, a: [u64; 6]) -> Result<i64, i64> {
    let (mut out, mut rest) = (Buf::new(), Buf::new());
    // (folder, path) in two arguments from `i` on, put in the place where they lie.
    let mut at = |i: usize, last: bool| -> Result<i64, i64> {
        place(a[i], given(a[i + 1])?, last, &mut out, &mut rest)?;
        let mut b = a;
        (b[i], b[i + 1]) = (AT_CWD, out.zero() as u64);
        Ok(call(n, b))
    };
    let flag = |i: usize, f: u64| a[i] & f != 0;
    Ok(match n {
        OPENAT => {
            place(a[0], given(a[1])?, !flag(2, 0o100000) && a[2] & 0o300 != 0o300, &mut out, &mut rest)?;
            // The kernel's log is closed to apps: what HarmonyOS writes there goes into a file beside its root.
            if inside(me().root, out.get()) == Some(b"/dev/kmsg") && a[2] & 3 != 0 {
                out.cut(0);
                out.add(me().root).and(out.add(b"/../kmsg.log")).map_err(|e| -(e as i64))?;
                return Ok(call(OPENAT, [AT_CWD, out.zero() as u64, 0o2101 | a[2] & 0o2000000, 0o600, 0, 0]));
            }
            match inside(me().root, out.get()) {
                Some(b"/dev/binder") => return Ok(binder::open(0, a[2])),
                Some(b"/dev/hwbinder") => return Ok(binder::open(1, a[2])),
                Some(b"/dev/vndbinder") => return Ok(binder::open(2, a[2])),
                _ => {}
            }
            if let Some(fd) = stand_in::open(inside(me().root, out.get()).unwrap_or(out.get()), a[2]) { return Ok(fd); }
            // The settings of Android's kernel are not HarmonyOS' to change.
            if out.get().starts_with(b"/proc/sys/") && a[2] & 3 != 0 { return Ok(call(OPENAT, [AT_CWD, c"/dev/null".as_ptr() as u64, a[2] & 0o2000003, 0, 0, 0])); }
            call(OPENAT, [AT_CWD, out.zero() as u64, a[2], a[3], 0, 0])
        }
        // Programs fall back to openat.
        OPENAT2 => ENOSYS,
        MKDIRAT | UNLINKAT => at(0, false)?,
        MKNODAT => match at(0, false)? {
            // An app makes no devices. What HarmonyOS means by them lies elsewhere; the name is there.
            EPERM | EACCES if matches!(a[2] & 0o170000, 0o020000 | 0o060000) => {
                let fd = call(OPENAT, [AT_CWD, out.zero() as u64, 0o2000301, 0o600, 0, 0]);
                if fd >= 0 { call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]); 0 } else { fd }
            }
            r => r,
        },
        FACCESSAT | FCHMODAT => at(0, true)?,
        FACCESSAT2 | NEWFSTATAT | STATX | UTIMENSAT => {
            let flags = if n == STATX { 2 } else { 3 };
            // Without a path the open file itself is meant.
            let open = a[1] == 0 || flag(flags, EMPTY) && given(a[1])?.is_empty();
            let mut r = if open { call(n, a) } else { at(0, !flag(flags, NO_FOLLOW))? };
            // Android refuses an app this one; the older has no flags.
            if r == ENOSYS && n == FACCESSAT2 && !open { r = call(FACCESSAT, [AT_CWD, out.zero() as u64, a[2], 0, 0, 0]); }
            // init waits five seconds for each of these chips and parts of the disk, which never come.
            if r == -2 && n == NEWFSTATAT && me().program.ends_with(b"/init") && matches!(given(a[1])?, b"/sys/class/graphics/fb0/" | b"/sys/devices/platform/huawei_sensor" | b"/dev/block/by-name/oeminfo" | b"/dev/block/by-name/nvme" | b"/dev/nve0") { r = 0; }
            if r == 0 && n == NEWFSTATAT && open { stand_in::looks_like(a[0], a[2] as *mut u32); }
            if r == 0 && (n == NEWFSTATAT || n == STATX) { owner(n, a, if open { None } else { Some(out.zero() as u64) }); }
            r
        }
        READLINKAT => {
            let path = given(a[1])?;
            if path.is_empty() { return Ok(call(n, a)); }
            if path == b"/proc/self/exe" { return Ok(give(me().program, a[2], a[3])); }
            let r = at(0, false)?;
            // A link of /proc names a place of Android's: told as HarmonyOS knows it.
            if r > 0 && out.get().starts_with(b"/proc/") && r < a[3] as i64 {
                let found = core::slice::from_raw_parts(a[2] as *const u8, r as usize);
                if mounted::back(found, &mut rest)? { return Ok(give(rest.get(), a[2], a[3])); }
            }
            r
        }
        SYMLINKAT => {
            place(a[1], given(a[2])?, false, &mut out, &mut rest)?;
            call(n, [a[0], AT_CWD, out.zero() as u64, 0, 0, 0])
        }
        LINKAT | RENAMEAT | RENAMEAT2 => {
            let mut to = Buf::new();
            place(a[0], given(a[1])?, n == LINKAT && flag(4, FOLLOW), &mut out, &mut rest)?;
            place(a[2], given(a[3])?, false, &mut to, &mut rest)?;
            match call(n, [AT_CWD, out.zero() as u64, AT_CWD, to.zero() as u64, if n == LINKAT { 0 } else { a[4] }, 0]) {
                // Android lets no app give a file a second name.
                EACCES if n == LINKAT => copy_of(out.zero() as u64, to.zero() as u64),
                r => r,
            }
        }
        5 | 6 | 8 | 9 if given(a[1])?.starts_with(b"security.") => {
            place(AT_CWD, given(a[0])?, !matches!(n, 6 | 9), &mut out, &mut rest)?;
            label(n, out.zero() as u64, a)
        }
        7 | 10 => if given(a[1])?.starts_with(b"security.") { label(n, a[0], a) } else { call(n, a) },
        // The C library keeps what set_tid_address answers as the process' number.
        GETPID | GETPPID | SET_TID_ADDRESS => shared::seen(call(n, a)),
        // To all that it may reach: Android's app would be among them.
        KILL if a[0] as i32 == -1 => 0,
        KILL | 130 => call(n, [shared::real(a[0] as i32 as i64) as u64, a[1], 0, 0, 0, 0]),
        TGKILL => call(n, [shared::real(a[0] as i32 as i64) as u64, shared::real(a[1] as i32 as i64) as u64, a[2], 0, 0, 0]),
        IOCTL => binder::ioctl(a[0], a[1] as u32, a[2]).or_else(|| stand_in::ioctl(a[0], a[1] as u32, a[2])).unwrap_or_else(|| match call(n, a) {
            // Android refuses an app each question that is not on its list; a kernel that does not know one says this, which programs expect.
            EACCES => -25,
            r => r,
        }),
        MMAP => binder::mmap(a).unwrap_or_else(|| call(n, a)),
        // Only what is shown a second time elsewhere changes paths (`mounted.rs`). Of rooms of its own a process gets that
        // for mounts; the others are said to be made.
        40 => {
            const BIND_: u64 = 0x1000;
            const ALL: u64 = 0x4000;
            if a[3] & (BIND_ | 0x20) != BIND_ { return Ok(0); }
            let mut to = Buf::new();
            for (path, into) in [(a[0], &mut out), (a[1], &mut to)] {
                named(AT_CWD, given(path)?, true, into, &mut rest)?;
                rest.cut(0);
                rest.add(into.get()).map_err(|e| -(e as i64))?;
                mounted::cover(&mut rest)?;
                let there = call(FACCESSAT, [AT_CWD, rest.zero() as u64, 0, 0, 0, 0]);
                if there != 0 { return Err(there); }
            }
            mounted::mount(out.get(), to.get(), a[3] & ALL != 0)?;
            0
        }
        39 => { named(AT_CWD, given(a[0])?, true, &mut out, &mut rest)?; mounted::unmount(out.get())?; 0 }
        41 | 51 => {
            named(AT_CWD, given(a[0])?, true, &mut out, &mut rest)?;
            mounted::enter(out.get())?;
            if n == 41 {
                // Whoever stood in the old "/" stands in the new one.
                stand(&mut out)?;
            }
            0
        }
        97 => { if a[0] & 0x2_0000 != 0 { mounted::unshare()?; } 0 }
        268 => { if a[1] == 0 || a[1] & 0x2_0000 != 0 { mounted::load(a[0]); stand(&mut out)?; } 0 }
        90 => {
            if a[1] != 0 && !copy_out(a[1], &if me().ids[1] == 0 { [u32::MAX, u32::MAX, 0, u32::MAX >> 23, u32::MAX >> 23, 0] } else { [0; 6] }) { return Err(EFAULT); }
            0
        }
        91 | 112 | 161 | 162 | 170 => 0,
        // Its end ends the process, and with it init: the app sees that.
        REBOOT => if a[2] == 0 || a[2] == 0x89abcdef { 0 } else { exit(0) },
        // Android gives an app no first place; asking for one is no error.
        119 | 140 | 274 => match call(n, a) { EPERM | EACCES => 0, r => r },
        STATFS if given(a[0])? == b"/sys/fs/selinux" => {
            let mut told = [0u64; 15];
            (told[0], told[1]) = (0xf97c_ff8c, 4096);
            if copy_out(a[1], &told) { 0 } else { EFAULT }
        }
        CHDIR | STATFS | TRUNCATE | 5 | 6 | 8 | 9 | 11 | 12 => {
            // Of each pair of attribute calls the second looks at a link itself.
            place(AT_CWD, given(a[0])?, !matches!(n, 6 | 9 | 12), &mut out, &mut rest)?;
            call(n, [out.zero() as u64, a[1], a[2], a[3], a[4], a[5]])
        }
        GETCWD => {
            let n = call(GETCWD, [out.room().as_mut_ptr() as u64, MAX as u64, 0, 0, 0, 0]);
            if n < 0 { return Err(n); }
            out.set_len(n as usize - 1);
            let path = if mounted::back(out.get(), &mut rest)? { &mut rest } else { &mut out };
            let len = path.get().len() + 1;
            if a[1] < len as u64 { return Err(-34); }
            if !copy(path.zero() as u64, a[0], len) { return Err(EFAULT); }
            len as i64
        }
        // An app's process is one Android user. Who it is for HarmonyOS is remembered here, and handed on by `exec`.
        // shortcut: whom a file belongs to is remembered for folders alone.
        FCHOWNAT => {
            if flag(4, EMPTY) && given(a[1])?.is_empty() { return Ok(give_to(None, a[0], a[2], a[3])); }
            place(a[0], given(a[1])?, !flag(4, NO_FOLLOW), &mut out, &mut rest)?;
            let e = call(FACCESSAT, [AT_CWD, out.zero() as u64, 0, 0, 0, 0]);
            // A link that leads nowhere is there all the same.
            if e != 0 && !(flag(4, NO_FOLLOW) && call(READLINKAT, [AT_CWD, out.zero() as u64, out.zero() as u64, 0, 0, 0]) == -22) { return Err(e); }
            give_to(Some(out.zero() as u64), 0, a[2], a[3])
        }
        FCHOWN => give_to(None, a[0], a[1], a[2]),
        SETGROUPS => 0,
        158 => 0, // getgroups: none
        GETUID => me().ids[0] as i64,
        175 => me().ids[1] as i64,
        176 => me().ids[3] as i64,
        GETEGID => me().ids[4] as i64,
        GETRESUID | GETRESGID => {
            let from = if n == GETRESUID { 0 } else { 3 };
            if (0..3).all(|i| copy_out(a[i], &me().ids[from + i])) { 0 } else { EFAULT }
        }
        SETREGID..=147 | 149 | 151 | SETFSGID => { let r = become_(n, a); if r == 0 { shared::note(); } r }
        SIGACTION => {
            if a[0] == SIGSYS {
                if a[2] != 0 && !copy_out(a[2], &Action { handler: 0, flags: 0, restorer: 0, mask: 0 }) { return Err(EFAULT); }
                return Ok(0);
            }
            if a[1] == 0 { return Ok(call(n, a)); }
            let mut new = Action { handler: 0, flags: 0, restorer: 0, mask: 0 };
            if !copy_in(a[1], &mut new) { return Err(EFAULT); }
            new.mask &= !SIGSYS_BIT;
            call(n, [a[0], &new as *const _ as u64, a[2], a[3], 0, 0])
        }
        BIND | CONNECT | SENDTO => {
            let i = if n == SENDTO { 4 } else { 1 };
            let mut name = [0u8; 110];
            let Some((len, dir)) = socket(a[i], a[i + 1], n != BIND, &mut name, &mut out, &mut rest)? else {
                let r = call(n, a);
                return Ok(if r < 0 && n == BIND && name[..2] == [16, 0] { 0 } else { r });
            };
            let mut b = a;
            (b[i], b[i + 1]) = (name.as_ptr() as u64, len);
            let r = call(n, b);
            call(CLOSE, [dir, 0, 0, 0, 0, 0]);
            r
        }
        // Said to be done: a filter of HarmonyOS' own would also refuse what Harker asks of Android.
        // Without one the question is whether there could be: EFAULT says yes.
        SECCOMP if a[0] == 1 && a[2] == 0 => EFAULT,
        PRCTL if a[0] == 22 && a[1] == 2 && a[2] == 0 => EFAULT,
        PRCTL if a[0] == 23 => 1,
        PRCTL | SECCOMP => 0,
        // Clocks that wake a sleeping phone are Android's alone: these run without waking it.
        TIMERFD_CREATE => call(n, [match a[0] { 8 | 10 | 11 => 0, 9 => 7, c => c }, a[1], 0, 0, 0, 0]),
        FSTAT => {
            let r = call(n, a);
            if r == 0 { stand_in::looks_like(a[0], a[1] as *mut u32); owner(NEWFSTATAT, [a[0], 0, a[1], 0, 0, 0], None); }
            r
        }
        // Android's filter hands over what it has newer calls for.
        202 => call(242, [a[0], a[1], a[2], 0, 0, 0]),
        // Meant for HarmonyOS' folder: its input service gives up when Android refuses it news of /dev/input.
        27 => { place(AT_CWD, given(a[1])?, !flag(2, 0x0200_0000), &mut out, &mut rest)?; call(n, [a[0], out.zero() as u64, a[2], 0, 0, 0]) }
        // The kernel's news of devices, which no app hears: a socket in a folder, to which Harmou sends its own.
        SOCKET if (a[0], a[2]) == (16, 15) => {
            let fd = call(n, [1, a[1] & !0xf | 2, 0, 0, 0, 0]);
            if fd >= 0 {
                let mut own = [0u8; 40];
                own[0] = 1;
                own[2..14].copy_from_slice(b"/dev/uevent/");
                number(call(GETPID, [0; 6]) as u32, &mut own[14..25]);
                let end = own[2..].iter().position(|c| *c == 0).unwrap_or(0) + 2;
                own[end] = b'.';
                number(fd as u32, &mut own[end + 1..]);
                let mut name = [0u8; 110];
                // Where there is no such folder none come.
                if let Ok(Some((len, dir))) = socket(own.as_ptr() as u64, 40, false, &mut name, &mut out, &mut rest) {
                    call(BIND, [fd as u64, name.as_ptr() as u64, len, 0, 0, 0]);
                    call(CLOSE, [dir, 0, 0, 0, 0, 0]);
                }
            }
            fd
        }
        // Buffers larger than Android allows an app: as large as it may have them.
        SETSOCKOPT => call(n, [a[0], a[1], match (a[1], a[2]) { (1, 32) => 7, (1, 33) => 8, _ => a[2] }, a[3], a[4], 0]),
        GETSOCKOPT => {
            let r = call(n, a);
            if r == 0 && (a[1], a[2]) == (1, 17) && *(a[4] as *const u32) >= 12 { stand_in::who(a[3]); }
            r
        }
        RECVMSG => {
            let mut before = [0u64; 2];
            let netlink = copy_in(a[1], &mut before) && before[0] != 0 && before[1] as u32 == 12;
            let r = call(n, a);
            if r >= 0 {
                let head = &*(a[1] as *const [u64; 7]);
                // Harmou's news of devices: from the kernel, as the reader wants it.
                if netlink && head[1] as u32 == 0 {
                    *(head[0] as *mut [u32; 3]) = [16, 0, 1];
                    *((a[1] + 8) as *mut u32) = 12;
                }
                let (mut at, end) = (head[4], head[4] + head[5]);
                while head[4] != 0 && at + 16 <= end {
                    let len = *(at as *const u64);
                    if len < 16 { break; }
                    if *((at + 8) as *const [u32; 2]) == [1, 2] && len >= 28 { stand_in::who(at + 16); }
                    at += (len + 7) & !7;
                }
            }
            r
        }
        EXECVE => exec(a[0], a[1], a[2], &mut out, &mut rest)?,
        _ => call(n, a),
    })
}

/// HarmonyOS' labels of files: Android's own must stay, so theirs lie beside them, and nothing goes by them.
unsafe fn label(n: u64, file: u64, a: [u64; 6]) -> i64 {
    const NONE: &[u8] = b"u:object_r:unlabeled:s0\0";
    let name = match text(a[1]) {
        b"security.selinux" => c"user.harker.selinux",
        b"security.sehash" => c"user.harker.sehash",
        _ => return if n < 8 { 0 } else { -61 },
    };
    let r = call(n, [file, name.as_ptr() as u64, a[2], a[3], a[4], 0]);
    match r {
        // Links and devices take none.
        EPERM | -95 if n < 8 => 0,
        EPERM | -95 | -61 if n >= 8 && name == c"user.harker.selinux" => {
            if a[3] == 0 { return NONE.len() as i64; }
            if a[3] < NONE.len() as u64 { return -34; }
            if copy(NONE.as_ptr() as u64, a[2], NONE.len()) { NONE.len() as i64 } else { EFAULT }
        }
        r => r,
    }
}

const OWNER: &core::ffi::CStr = c"user.harker.owner";

/// The user and group that a folder was given to.
fn given_to(path: Option<u64>, fd: u64) -> [u32; 2] {
    let mut who = [0u32; 2];
    let (name, to) = (OWNER.as_ptr() as u64, who.as_mut_ptr() as u64);
    let r = match path { Some(p) => call(9, [p, name, to, 8, 0, 0]), None => call(10, [fd, name, to, 8, 0, 0]) };
    if r == 8 { who } else { [0; 2] }
}

fn give_to(path: Option<u64>, fd: u64, user: u64, group: u64) -> i64 {
    let was = given_to(path, fd);
    let new = [user as u32, group as u32];
    let who: [u32; 2] = core::array::from_fn(|i| if new[i] == u32::MAX { was[i] } else { new[i] });
    if who != was {
        let (name, from) = (OWNER.as_ptr() as u64, who.as_ptr() as u64);
        match path { Some(p) => call(6, [p, name, from, 8, 0, 0]), None => call(7, [fd, name, from, 8, 0, 0]) };
    }
    0
}

/// A second file in the place of a second name.
/// shortcut: what is written to one later is not in the other, upgrade when a program relies on that.
unsafe fn copy_of(from: u64, to: u64) -> i64 {
    let from = call(OPENAT, [AT_CWD, from, 0o2100000, 0, 0, 0]);
    if from < 0 { return from; }
    let mut st = [0u32; 32];
    let mut r = call(FSTAT, [from as u64, st.as_mut_ptr() as u64, 0, 0, 0, 0]);
    // Only files have a content to copy.
    if r == 0 && st[4] & 0o170000 != 0o100000 { r = EACCES; }
    if r == 0 {
        let made = call(OPENAT, [AT_CWD, to, 0o2000301, 0o600, 0, 0]);
        r = made;
        if made >= 0 {
            r = loop { match call(71, [made as u64, from as u64, 0, 1 << 30, 0, 0]) { n if n > 0 => {} n => break n } };
            if r == 0 { r = call(FCHMOD, [made as u64, st[4] as u64 & 0o7777, 0, 0, 0, 0]); }
            call(CLOSE, [made as u64, 0, 0, 0, 0, 0]);
            if r != 0 { call(UNLINKAT, [AT_CWD, to, 0, 0, 0, 0]); }
        }
    }
    call(CLOSE, [from as u64, 0, 0, 0, 0, 0]);
    r
}

/// What belongs to the app is root's for HarmonyOS, or whose folder it was made.
unsafe fn owner(n: u64, a: [u64; 6], path: Option<u64>) {
    let (to, mode, id) = if n == STATX { (a[4], *((a[4] + 28) as *const u16) as u32, a[4] + 20) } else { (a[2], *((a[2] + 16) as *const u32), a[2] + 24) };
    let id = id as *mut u32;
    // A pipe marked so by harmou::machine is an input device, whose number is in the mark.
    if to != 0 && mode & 0o171000 == 0o011000 {
        let minor = 64 + (mode & 7);
        if n == STATX { *((to + 28) as *mut u16) = 0o020660; *((to + 128) as *mut [u32; 2]) = [13, minor]; }
        else { *((to + 16) as *mut u32) = 0o020660; *((to + 32) as *mut u64) = 13 << 8 | minor as u64; }
    }
    if to == 0 || *id != call(GETUID, [0; 6]) as u32 { return; }
    let who = if mode & 0o170000 == 0o040000 { given_to(path, a[0]) } else { [0; 2] };
    (*id, *id.add(1)) = (who[0], who[1]);
}

/// The calls that change who the process is: root may become anyone, others only one of those they are already.
unsafe fn become_(n: u64, a: [u64; 6]) -> i64 {
    let all = &mut *me_mut().ids.as_mut_ptr().cast::<[[u32; 3]; 2]>();
    let root = all[0][1] == 0;
    let ids = &mut all[matches!(n, 143 | 144 | 149 | SETFSGID) as usize];
    let was = *ids;
    const KEEP: u32 = u32::MAX;
    let (x, y, z) = (a[0] as u32, a[1] as u32, a[2] as u32);
    let want = match n {
        // setfsuid and setfsgid answer with the one before; files do not ask for it here.
        151 | SETFSGID => return was[1] as i64,
        144 | 146 => if x == KEEP { return -22 } else if root { [x; 3] } else { [KEEP, x, KEEP] },
        143 | 145 => [x, y, if x != KEEP || y != KEEP && y != was[0] { if y == KEEP { was[1] } else { y } } else { KEEP }],
        _ => [x, y, z],
    };
    if !root && want.iter().any(|w| *w != KEEP && !was.contains(w)) { return -1; }
    for (i, w) in ids.iter_mut().zip(want) { if w != KEEP { *i = w; } }
    0
}

/// The name of a socket that is a file. Where it lies for Android may be longer than the 108 bytes there are, so it is told
/// from its folder, which is open until the call is done. None for all other addresses.
/// shortcut: getsockname tells that name, translate it back when a program asks.
unsafe fn socket(at: u64, len: u64, follow: bool, name: &mut [u8; 110], out: &mut Buf, rest: &mut Buf) -> Result<Option<(u64, u64)>, i64> {
    if at == 0 || !(3..=110).contains(&len) { return Ok(None); }
    if !copy(at, name.as_mut_ptr() as u64, len as usize) { return Err(EFAULT); }
    if name[..2] != [1, 0] || name[2] == 0 { return Ok(None); }
    let asked = name[2..len as usize].split(|c| *c == 0).next().unwrap_or(&[]);
    place(AT_CWD, asked, follow, out, rest)?;
    let whole = out.get();
    let cut = whole.iter().rposition(|c| *c == b'/').unwrap_or(0);
    let mut last = [0u8; 80];
    let end = whole.len() - cut;
    if end > last.len() { return Err(-36); }
    last[..end].copy_from_slice(&whole[cut..]);
    out.cut(cut.max(1));
    let dir = call(OPENAT, [AT_CWD, out.zero() as u64, 0o10000000 | 0o2000000, 0, 0, 0]);
    if dir < 0 { return Err(dir); }
    *name = [0; 110];
    name[0] = 1;
    name[2..16].copy_from_slice(b"/proc/self/fd/");
    number(dir as u32, &mut name[16..]);
    let n = name[2..].iter().position(|c| *c == 0).unwrap_or(0) + 2;
    name[n..n + end].copy_from_slice(&last[..end]);
    Ok(Some(((n + end + 1) as u64, dir as u64)))
}

/// A link's text for the program: cut to its room, without a zero.
fn give(s: &[u8], to: u64, room: u64) -> i64 {
    let n = s.len().min(room as usize);
    if n == 0 { return -22; }
    if copy(s.as_ptr() as u64, to, n) { n as i64 } else { EFAULT }
}

/// Another program in this process: Harker once more, which then starts it.
unsafe fn exec(path: u64, argv: u64, env: u64, out: &mut Buf, rest: &mut Buf) -> Result<i64, i64> {
    let asked = given(path)?;
    place(AT_CWD, asked, true, out, rest)?;
    let host = out.zero() as u64;
    let e = call(FACCESSAT, [AT_CWD, host, 1, 0, 0, 0]);
    if e != 0 { return Err(e); }
    let fd = call(OPENAT, [AT_CWD, host, 0o2000000, 0, 0, 0]);
    if fd < 0 { return Err(fd); }
    let mut line = [0u8; 256];
    let program = elf::is_program(fd as u64);
    let script = if program { None } else { elf::script(fd as u64, &mut line) };
    call(CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
    if !program && script.is_none() { return Err(ENOEXEC); }

    let mut count = 0;
    if argv != 0 { while *(argv as *const u64).add(count) != 0 { count += 1; } }
    // The program's name as HarmonyOS knows it: a relative one would mean another file once the folder changes.
    if !mounted::back(out.get(), rest)? { return Err(ENOEXEC); }
    let known = rest.get();
    let root = me().root;
    let view = if mounted::inherits() { mounted::save(true) } else { -1 };
    let (texts, size) = (8 * (count as u64 + 8), 8 * (count as u64 + 8) + (root.len() + known.len() + 600) as u64);
    // shortcut: after vfork the mapping stays behind in the parent, a few KB for each start; give it back when that adds up.
    let list = map(0, size, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0)?;
    let (mut i, mut t) = (0, list + texts);
    let mut text = |parts: &[&[u8]]| { let at = t; for p in parts { core::ptr::copy_nonoverlapping(p.as_ptr(), t as *mut u8, p.len()); t += p.len() as u64; } t += 1; at };
    let mut put = |v: u64| { *(list as *mut u64).add(i) = v; i += 1; };
    put(text(&[b"harker"]));
    let mut ids = [b'+'; 77];
    for (to, id) in ids.chunks_exact_mut(11).zip(me().ids.into_iter().chain([(view + 1) as u32])) { let mut id = id; for c in to[..10].iter_mut().rev() { *c = b'0' + (id % 10) as u8; id /= 10; } }
    put(text(&[b"+", &ids, root]));
    let name = text(&[known]);
    if let Some((by, more)) = script {
        let by = text(&[&line[by]]);
        put(by);
        put(by);
        if !more.is_empty() { put(text(&[&line[more]])); }
        put(if asked[0] == b'/' { path } else { name });
    } else {
        put(name);
        put(if count > 0 { *(argv as *const u64) } else { name });
    }
    for k in 1..count { put(*(argv as *const u64).add(k)); }
    put(0);
    let e = call(EXECVE, [me().own.as_ptr() as u64, list, env, 0, 0, 0]);
    call(MUNMAP, [list, size, 0, 0, 0, 0]);
    if view >= 0 { call(CLOSE, [view as u64, 0, 0, 0, 0, 0]); }
    Err(e)
}
