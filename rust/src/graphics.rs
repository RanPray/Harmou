//! Graphics settings shared by Android and the settings pages.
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
}

impl Settings {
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
    fn meter_uses_completed_frames() {
        assert_eq!(meter_line(60, 1.004, "Turnip", "Still"), "60 FPS · Turnip");
        assert_eq!(meter_line(0, 1.0, "PanVK", "Still"), "Still · PanVK");
    }
}
