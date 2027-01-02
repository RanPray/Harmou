//! Installs Vulkan ICDs supplied explicitly for the HarmonyOS guest.
use harmou::graphics::Driver;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

const LIMIT: u64 = 128 * 1024 * 1024;

fn name(hardware: Driver) -> Option<&'static str> {
    match hardware {
        Driver::Turnip => Some("vulkan.tu.so"),
        Driver::PanVk => {
            #[repr(C)]
            struct Version { major: u16, minor: u16 }
            let mut version = Version { major: 0, minor: 0 };
            let device = File::options().read(true).write(true).open("/dev/mali0");
            let jm = device.is_ok_and(|file| unsafe { libc::ioctl(file.as_raw_fd(), 0xc004_8034u32 as _, &mut version) } != 0);
            Some(if jm { "vulkan.mali.jm.so" } else { "vulkan.mali.so" })
        }
        _ => None,
    }
}

fn imported(data: &Path, hardware: Driver) -> Option<PathBuf> {
    Some(data.join("imported-gpu").join(name(hardware)?))
}

pub fn has_import(data: &Path, hardware: Driver) -> bool {
    imported(data, hardware).is_some_and(|path| path.is_file())
}

pub fn import(mut file: File, data: &Path, hardware: Driver) -> io::Result<()> {
    let target = imported(data, hardware).ok_or_else(|| io::Error::other("unsupported GPU"))?;
    let mut magic = [0; 4];
    file.read_exact_at(&mut magic, 0)?;
    let bytes = if &magic == b"PK\x03\x04" {
        harmou::firmware::zip_component(&file, name(hardware).unwrap(), LIMIT)?
    } else {
        let mut bytes = Vec::new();
        (&mut file).take(LIMIT + 1).read_to_end(&mut bytes)?;
        bytes
    };
    // An ARM64 little-endian ELF shared object exporting the Vulkan ICD entry point.
    if bytes.len() as u64 > LIMIT || bytes.len() < 64
        || !bytes.starts_with(b"\x7fELF\x02\x01\x01") || bytes[16..20] != [3, 0, 183, 0]
        || !bytes.windows(b"vk_icdGetInstanceProcAddr\0".len()).any(|word| word == b"vk_icdGetInstanceProcAddr\0")
        || bytes.windows(b"liblog.so\0".len()).any(|word| word == b"liblog.so\0")
    {
        return Err(io::Error::other("expected a HarmonyOS ARM64 Vulkan ICD"));
    }
    fs::create_dir_all(target.parent().unwrap())?;
    let temporary = target.with_extension("new");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, target)?;
    if temporary.exists() { fs::remove_file(temporary)?; }
    Ok(())
}

/// Repoint only the selected GPU's ICD file. Existing mappings in a running guest are never modified.
pub fn select(dir: &Path, data: &Path, hardware: Driver, selected: Driver) -> io::Result<()> {
    let Some(name) = name(hardware) else { return Ok(()) };
    let folder = dir.join("root/vendor/lib64/passthrough");
    let target = folder.join(name);
    let imported = if selected == Driver::Imported {
        Some(imported(data, hardware).ok_or_else(|| io::Error::other("no compatible GPU driver slot"))?)
    } else {
        None
    };
    harmou::graphics::activate_guest_driver(&target, imported.as_deref())
        .map_err(|err| io::Error::new(err.kind(), format!("selecting {selected:?} in {name}: {err}")))
}

#[cfg(feature = "emulator")]
pub fn test_driver_selection(data: &Path) -> io::Result<()> {
    let case = data.join("driver-test");
    let guest = case.join("guest");
    let folder = guest.join("root/vendor/lib64/passthrough");
    let target = folder.join("vulkan.tu.so");
    let imported = imported(&case, Driver::Turnip).unwrap();

    let check = |expected: &[u8]| -> io::Result<()> {
        if fs::read(&target)? == expected { Ok(()) } else { Err(io::Error::other("incorrect Vulkan ICD")) }
    };
    let result = (|| {
        fs::create_dir_all(&folder)?;
        fs::create_dir_all(imported.parent().unwrap())?;
        fs::write(&target, b"bundled")?;
        fs::write(imported, b"imported")?;
        for (driver, expected) in [(Driver::Turnip, &b"bundled"[..]), (Driver::Imported, &b"imported"[..]), (Driver::Turnip, &b"bundled"[..])] {
            select(&guest, &case, Driver::Turnip, driver)?;
            check(expected)?;
        }
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(case);
    result.and(cleanup)
}
