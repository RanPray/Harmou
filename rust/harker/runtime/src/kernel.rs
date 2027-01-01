//! The host's Linux, called directly: Harker has no C library.
use core::arch::asm;

pub const GETCWD: u64 = 17;
pub const MKNODAT: u64 = 33;
pub const MKDIRAT: u64 = 34;
pub const UNLINKAT: u64 = 35;
pub const SYMLINKAT: u64 = 36;
pub const LINKAT: u64 = 37;
pub const RENAMEAT: u64 = 38;
pub const STATFS: u64 = 43;
pub const IOCTL: u64 = 29;
pub const TRUNCATE: u64 = 45;
pub const FTRUNCATE: u64 = 46;
pub const FACCESSAT: u64 = 48;
pub const CHDIR: u64 = 49;
pub const FCHMOD: u64 = 52;
pub const FCHMODAT: u64 = 53;
pub const FCHOWNAT: u64 = 54;
pub const FCHOWN: u64 = 55;
pub const OPENAT: u64 = 56;
pub const CLOSE: u64 = 57;
pub const FCNTL: u64 = 25;
pub const LSEEK: u64 = 62;
pub const WRITE_: u64 = 64;
pub const PREAD: u64 = 67;
pub const READLINKAT: u64 = 78;
pub const NEWFSTATAT: u64 = 79;
pub const UTIMENSAT: u64 = 88;
pub const EXIT_GROUP: u64 = 94;
pub const SIGACTION: u64 = 134;
pub const SIGPROCMASK: u64 = 135;
pub const SETREGID: u64 = 143;
pub const GETRESUID: u64 = 148;
pub const GETRESGID: u64 = 150;
pub const SETFSGID: u64 = 152;
pub const SETGROUPS: u64 = 159;
pub const FSTAT: u64 = 80;
pub const TIMERFD_CREATE: u64 = 85;
pub const SET_TID_ADDRESS: u64 = 96;
pub const FUTEX: u64 = 98;
pub const KILL: u64 = 129;
pub const TGKILL: u64 = 131;
pub const GETPID: u64 = 172;
pub const GETPPID: u64 = 173;
pub const PRCTL: u64 = 167;
pub const GETUID: u64 = 174;
pub const GETEGID: u64 = 177;
pub const GETTID: u64 = 178;
pub const SOCKET: u64 = 198;
pub const BIND: u64 = 200;
pub const CONNECT: u64 = 203;
pub const SENDTO: u64 = 206;
pub const RECVFROM: u64 = 207;
pub const SETSOCKOPT: u64 = 208;
pub const GETSOCKOPT: u64 = 209;
pub const SENDMSG: u64 = 211;
pub const RECVMSG: u64 = 212;
pub const REBOOT: u64 = 142;
pub const MUNMAP: u64 = 215;
pub const CLONE: u64 = 220;
pub const EXECVE: u64 = 221;
pub const MMAP: u64 = 222;
pub const MADVISE: u64 = 233;
pub const MPROTECT: u64 = 226;
pub const RENAMEAT2: u64 = 276;
pub const SECCOMP: u64 = 277;
pub const GETRANDOM: u64 = 278;
pub const MEMFD: u64 = 279;
pub const STATX: u64 = 291;
pub const OPENAT2: u64 = 437;
pub const FACCESSAT2: u64 = 439;

pub const AT_CWD: u64 = -100i64 as u64;
pub const READ: u64 = 1;
pub const WRITE: u64 = 2;
pub const EXEC: u64 = 4;
pub const SHARED: u64 = 1;
pub const PRIVATE: u64 = 2;
pub const FIXED: u64 = 0x10;
pub const ANONYMOUS: u64 = 0x20;
pub const FIXED_NOREPLACE: u64 = 0x10_0000;

pub const EPERM: i64 = -1;
pub const EACCES: i64 = -13;
pub const ENOEXEC: i64 = -8;
pub const EFAULT: i64 = -14;
pub const ENOSYS: i64 = -38;

#[inline(always)]
pub fn call(n: u64, a: [u64; 6]) -> i64 {
    let r;
    unsafe { asm!("svc #0", in("x8") n, inlateout("x0") a[0] => r, in("x1") a[1], in("x2") a[2], in("x3") a[3], in("x4") a[4], in("x5") a[5], options(nostack)) }
    r
}

pub fn map(at: u64, len: u64, allow: u64, flags: u64, fd: i64, from: u64) -> Result<u64, i64> {
    let r = call(MMAP, [at, len, allow, flags, fd as u64, from]);
    if (-4095..0).contains(&r) { Err(r) } else { Ok(r as u64) }
}

/// A text of C that lives as long as the process.
pub unsafe fn text(p: u64) -> &'static [u8] { core::ffi::CStr::from_ptr(p as *const _).to_bytes() }

pub fn say(s: &[u8]) { call(WRITE_, [2, s.as_ptr() as u64, s.len() as u64, 0, 0, 0]); }
pub fn exit(code: u64) -> ! { loop { call(EXIT_GROUP, [code, 0, 0, 0, 0, 0]); } }

pub fn die(why: &[u8], code: i64) -> ! {
    say(why);
    if code != 0 {
        let (mut digits, mut n, mut i) = (*b": error      \n", code.unsigned_abs(), 12);
        while n > 0 && i > 7 { digits[i] = b'0' + (n % 10) as u8; n /= 10; i -= 1; }
        say(&digits);
    } else { say(b"\n"); }
    exit(127)
}
