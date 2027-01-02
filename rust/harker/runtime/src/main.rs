//! Harker starts a program of HarmonyOS as an ordinary process of an Android app, without root and without a virtual
//! machine. It maps the program and its loader out of HarmonyOS' folder, and then stays in the process: a seccomp
//! filter hands it the system calls whose answer has to be HarmonyOS' and not Android's (`sys.rs`).
//!
//! The method is that of Droidmony's runtime (`runtime/`, AGPL-3.0), which this takes over step by step.
//!
//!     harker ROOT PROGRAM ARGV0 [ARGUMENTS...]
//!     harker --self-test FOLDER
//!
//! A "+" before ROOT, with the users, the groups and the file of its mounts: started by a program of HarmonyOS, so the filter is there already.
#![no_std]
#![no_main]

mod elf;
mod binder;
mod kernel;
mod mounted;
mod shared;
mod stand_in;
mod sys;

use core::arch::global_asm;
use kernel::*;

/// Where this program is linked to (.cargo/config.toml). The filter lets calls from here through.
pub const BASE: u64 = 0x20_0000_0000;
pub const SPAN: u64 = 0x40_0000;

global_asm!(
    ".global _start",
    "_start:",
    "mov x29, #0",
    "mov x30, #0",
    "mov x0, sp",
    "and sp, x0, #-16",
    "b main",
    // enter(stack, from, words, program): the program's first stack takes the place of ours.
    ".global enter",
    "enter:",
    "mov sp, x0",
    "1: cbz x2, 2f",
    "ldr x4, [x1], #8",
    "str x4, [x0], #8",
    "sub x2, x2, #1",
    "b 1b",
    "2: mov x16, x3",
    "mov x0, #0",
    "mov x1, #0",
    "mov x29, #0",
    "mov x30, #0",
    "br x16",
    ".global back",
    "back:",
    "mov x8, #139",
    "svc #0",
);
extern "C" { fn enter(stack: u64, from: *const u64, words: u64, program: u64) -> !; }

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { die(b"harker: a mistake of its own", 0) }

/// Everything a process has to know about itself, set once before the program runs.
pub struct Me { pub root: &'static [u8], pub program: &'static [u8], pub own: [u8; 512],
    /// Users (real, effective, saved), then groups.
    pub ids: [u32; 6],
    /// HarmonyOS' access tokens.
    pub token: u64, pub first_token: u64 }
static mut ME: Me = Me { root: b"", program: b"", own: [0; 512], ids: [0; 6], token: 0, first_token: 0 };
pub fn me_mut() -> &'static mut Me { unsafe { &mut *core::ptr::addr_of_mut!(ME) } }
pub fn me() -> &'static Me { unsafe { &*core::ptr::addr_of!(ME) } }

#[no_mangle]
unsafe extern "C" fn main(sp: *const u64) -> ! {
    let argc = *sp as usize;
    let argv = sp.add(1);
    let arg = |i: usize| text(*argv.add(i));
    if argc == 3 && arg(1) == b"--self-test" { self_test(arg(2)); }
    if argc < 4 { die(b"usage: harker ROOT PROGRAM ARGV0 [ARGUMENTS...]", 0); }
    let mut view = 0;
    let (again, root) = match arg(1) {
        [b'+', r @ ..] if r.len() > 77 => {
            for (id, c) in me_mut().ids.iter_mut().zip(r.chunks_exact(11)) { *id = c[..10].iter().fold(0u32, |n, c| n.wrapping_mul(10).wrapping_add((c - b'0') as u32)); }
            view = r[66..76].iter().fold(0u64, |n, c| n * 10 + (c - b'0') as u64);
            (true, &r[77..])
        }
        r => (false, r),
    };
    if root.len() < 2 || root[0] != b'/' || root.len() > 1024 { die(b"harker: ROOT has to be a whole path", 0); }
    let m = me_mut();
    (m.root, m.program) = (root, arg(2));
    let n = call(READLINKAT, [AT_CWD, c"/proc/self/exe".as_ptr() as u64, m.own.as_mut_ptr() as u64, 511, 0, 0]);
    if n <= 0 { die(b"harker: where is it itself", n); }
    if !again {
        // The kernel's own name for the root: a phone is given /data/user/0 and tells /data/data, and what it tells is compared.
        let mut b = harker::path::Buf::new();
        let _ = b.add(root);
        call(CHDIR, [b.zero() as u64, 0, 0, 0, 0, 0]);
        let n = call(GETCWD, [b.room().as_mut_ptr() as u64, harker::path::MAX as u64, 0, 0, 0, 0]);
        b.set_len((n - 1).max(0) as usize);
        if b.get().first() == Some(&b'/') && b.get() != root {
            *(argv.add(1) as *mut u64) = b.zero() as u64;
            die(b"harker: cannot start again", call(EXECVE, [m.own.as_ptr() as u64, argv as u64, argv.add(argc + 1) as u64, 0, 0, 0]));
        }
    }

    shared::attach(root, !again && matches!(m.program, b"/init" | b"/bin/init" | b"/system/bin/init"));
    if view != 0 { mounted::load(view - 1); call(CLOSE, [view - 1, 0, 0, 0, 0, 0]); }
    sys::answer_signals();
    let program = elf::load(m.program).unwrap_or_else(|e| { say(m.program); die(b": cannot be started", e) });
    let loader = program.loader().map(|l| elf::load(l).unwrap_or_else(|e| { say(l); die(b": the loader cannot be started", e) }));

    let env = argv.add(argc + 1);
    let mut envs = 0;
    while *env.add(envs) != 0 { envs += 1; }
    let aux = env.add(envs + 1);
    let mut pairs = 1;
    while *aux.add(2 * (pairs - 1)) != 0 { pairs += 1; }

    // argc, argv, the environment and the kernel's notes, as a program finds them.
    let words = 1 + (argc - 3) + 1 + envs + 1 + 2 * pairs;
    let list = match map(0, words as u64 * 8, READ | WRITE, PRIVATE | ANONYMOUS, -1, 0) { Ok(p) => p as *mut u64, Err(e) => die(b"harker: no memory", e) };
    let mut at = 0;
    let mut put = |v: u64| { *list.add(at) = v; at += 1; };
    put(argc as u64 - 3);
    for i in 3..argc { put(*argv.add(i)); }
    put(0);
    for i in 0..envs { put(*env.add(i)); }
    put(0);
    for i in 0..pairs {
        let (key, value) = (*aux.add(2 * i), *aux.add(2 * i + 1));
        put(key);
        put(match key {
            3 => program.headers,
            5 => program.count,
            7 => loader.as_ref().map_or(0, |l| l.base),
            9 => program.entry,
            11..=14 | 23 => 0, // HarmonyOS' programs are root to themselves
            31 => *argv.add(2),
            _ => value,
        });
    }
    if !again {
        let e = sys::filter();
        if e != 0 { die(b"harker: seccomp", e); }
    }
    let name = m.program.iter().rposition(|c| *c == b'/').map_or(0, |i| i + 1);
    call(PRCTL, [15, m.program.as_ptr() as u64 + name as u64, 0, 0, 0, 0]);
    enter((sp as u64 - words as u64 * 8) & !15, list, words as u64, loader.map_or(program.entry, |l| l.entry))
}

/// Whether this phone lets Harker work: code out of a file in `folder` runs, and a call it makes is answered here.
unsafe fn self_test(folder: &'static [u8]) -> ! {
    // mov x8, #174 (getuid); svc #0; ret
    const CODE: [u32; 3] = [0xd28015c8, 0xd4000001, 0xd65f03c0];
    let mut b = harker::path::Buf::new();
    if b.add(folder).and(b.add(b"/harker-self-test")).is_err() { die(b"harker: the folder's path is too long", 0); }
    let path = b.zero() as u64;
    let fd = call(OPENAT, [AT_CWD, path, 0o2 | 0o100 | 0o1000, 0o700, 0, 0]);
    if fd < 0 { die(b"harker: cannot write its test", fd); }
    call(WRITE_, [fd as u64, CODE.as_ptr() as u64, 12, 0, 0, 0]);
    let code = map(0, 4096, READ | EXEC, PRIVATE, fd, 0);
    call(UNLINKAT, [AT_CWD, path, 0, 0, 0, 0]);
    let code = match code { Ok(c) => c, Err(e) => die(b"harker: code from files is not allowed", e) };
    sys::answer_signals();
    let e = sys::filter();
    if e != 0 { die(b"harker: seccomp", e); }
    let uid = core::mem::transmute::<u64, extern "C" fn() -> i64>(code)();
    if uid != 0 { die(b"harker: the call was not answered", uid); }
    say(b"harker: ok\n");
    exit(0)
}
