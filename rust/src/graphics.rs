//! Graphics settings and guest driver installation shared by Android and its tests.
use std::fs;
use std::io;
use std::path::Path;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Driver {
    #[default]
    Auto,
    System,
    Turnip,
    PanVk,
    Imported,
}

impl Driver {
    pub const ALL: [Self; 5] = [Self::Auto, Self::System, Self::Turnip, Self::PanVk, Self::Imported];

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "gpu_auto",
            Self::System => "gpu_system",
            Self::Turnip => "gpu_turnip",
            Self::PanVk => "gpu_panvk",
            Self::Imported => "gpu_imported",
        }
    }
}

#[derive(Default)]
pub struct Settings {
    pub selected: Driver,
    pub hardware: Driver,
    pub imported: bool,
    pub importing: bool,
    pub meter: bool,
    pub message: Option<&'static str>,
    /// The rate that was chosen for HarmonyOS' screen, 0 for the highest, and those the phone has.
    pub rate: u32,
    pub rates: Vec<u32>,
}

impl Settings {
    pub fn hz(&self) -> u32 { if self.rates.contains(&self.rate) { self.rate } else { self.rates.last().copied().unwrap_or(60) } }

    /// From the highest through the phone's own, and round again.
    pub fn next_rate(&mut self) { self.rate = self.rates.iter().copied().find(|r| *r > self.rate).unwrap_or(0); }

    pub fn available(&self, driver: Driver) -> bool {
        match driver {
            Driver::Auto => true,
            Driver::System => false,
            Driver::Turnip | Driver::PanVk => self.hardware == driver,
            Driver::Imported => self.imported && matches!(self.hardware, Driver::Turnip | Driver::PanVk),
        }
    }

    pub fn effective(&self) -> Driver {
        if self.selected == Driver::Auto || !self.available(self.selected) {
            self.hardware
        } else {
            self.selected
        }
    }
}

/// Activates a guest ICD using only regular files. A bundled launch needs no write
/// unless an earlier launch installed an imported ICD.
pub fn activate_guest_driver(target: &Path, imported: Option<&Path>) -> io::Result<()> {
    let bundled = target.with_extension("so.bundled");
    let staging = target.with_extension("so.new");
    let has_backup = bundled.try_exists()?;

    if let Some(imported) = imported {
        if !has_backup {
            copy_atomically(target, &bundled, &staging)?;
        }
        copy_atomically(imported, target, &staging)
    } else if has_backup {
        fs::rename(bundled, target)
    } else if fs::metadata(target)?.is_file() {
        Ok(())
    } else {
        Err(io::Error::other("bundled Vulkan ICD is not a regular file"))
    }
}

fn copy_atomically(source: &Path, target: &Path, staging: &Path) -> io::Result<()> {
    match fs::remove_file(staging) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let result = fs::copy(source, staging).and_then(|_| fs::rename(staging, target));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

pub fn meter_line(frames: u64, seconds: f64, driver: &str, still: &str) -> String {
    if frames == 0 {
        format!("{still} · {driver}")
    } else {
        let fps = (frames as f64 / seconds.max(0.001)).round() as u64;
        format!("{fps} FPS · {driver}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_a_compatible_driver() {
        let mut settings = Settings { hardware: Driver::Turnip, ..Default::default() };
        assert_eq!(settings.effective(), Driver::Turnip);
        assert!(!settings.available(Driver::PanVk));
        assert!(!settings.available(Driver::System));
        settings.selected = Driver::Imported;
        assert_eq!(settings.effective(), Driver::Turnip);
        settings.imported = true;
        assert_eq!(settings.effective(), Driver::Imported);
    }

    #[test]
    fn bundled_driver_survives_failed_and_repeated_imports() -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("harmou-driver-switch-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let guest = dir.join("vulkan.tu.so");
        let backup = guest.with_extension("so.bundled");
        let imported = dir.join("imported.so");
        fs::write(&guest, b"bundled")?;
        let original_inode = fs::metadata(&guest)?.ino();

        activate_guest_driver(&guest, None)?;
        assert_eq!(fs::metadata(&guest)?.ino(), original_inode);
        assert!(!backup.exists());
        assert!(activate_guest_driver(&guest, Some(&imported)).is_err());
        assert_eq!(fs::read(&guest)?, b"bundled");
        assert!(!guest.with_extension("so.new").exists());

        for version in [b"import 1", b"import 2"] {
            fs::write(&imported, version)?;
            activate_guest_driver(&guest, Some(&imported))?;
            assert_eq!(fs::read(&guest)?, version);
            assert_ne!(fs::metadata(&imported)?.ino(), fs::metadata(&guest)?.ino());
            assert_eq!(fs::read(&backup)?, b"bundled");
        }
        activate_guest_driver(&guest, None)?;
        assert_eq!(fs::read(&guest)?, b"bundled");
        assert!(!backup.exists());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn meter_uses_completed_frames() {
        assert_eq!(meter_line(60, 1.004, "Turnip", "Still"), "60 FPS · Turnip");
        assert_eq!(meter_line(0, 1.0, "PanVK", "Still"), "Still · PanVK");
    }
}
