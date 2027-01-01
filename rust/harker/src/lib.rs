//! The parts of Harker, Harmou's Rust user-space runtime, that need no system: the kernel check and HarmonyOS' paths.
//! `runtime/` is the program itself.
#![cfg_attr(not(test), no_std)]

pub mod mounts;
pub mod path;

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
