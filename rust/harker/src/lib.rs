//! The parts of Harker, Harmou's Rust user-space runtime, that need no system: the kernel check and HarmonyOS' paths.
//! `runtime/` is the program itself.
#![cfg_attr(not(test), no_std)]

pub mod mounts;
pub mod path;
pub mod process;

/// The oldest Android host Linux kernel supported by Harker's current target.
pub const MIN_KERNEL: (u32, u32) = (4, 19);

/// Check the numeric Linux version. Android commonly adds its build ID after it.
pub fn supports_host_kernel(release: &str) -> bool {
    let mut parts = release.split(['.', '-', '+']);
    let major = parts.next().and_then(|part| part.parse::<u32>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u32>().ok());

    match (major, minor) {
        (Some(major), Some(minor)) => (major, minor) >= MIN_KERNEL,
        _ => false,
    }
}

/// `/proc/PID/cmdline` of a program in Harker as that program means it: without "harker ROOT PROGRAM", which comes first.
pub fn own_words<'a>(all: &'a [u8], root: &[u8]) -> &'a [u8] {
    let after = |s: &'a [u8]| s.iter().position(|c| *c == 0).map(|i| (&s[..i], &s[i + 1..]));
    match after(all).and_then(|(_, rest)| after(rest)) {
        // Before the folder may stand who started it.
        Some((folder, rest)) if folder.ends_with(root) && (folder.len() == root.len() || folder[0] == b'+') => after(rest).map_or(all, |(_, own)| own),
        _ => all,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_of_its_own() {
        for started in ["harker\0/r\0/bin/sh\0sh\0-c\0", "harker\0+77/r\0/bin/sh\0sh\0-c\0"] { assert_eq!(super::own_words(started.as_bytes(), b"/r"), b"sh\0-c\0"); }
        assert_eq!(super::own_words(b"/system/bin/app\0x\0", b"/r"), b"/system/bin/app\0x\0");
        assert_eq!(super::own_words(b"", b"/r"), b"");
    }
}
