//! What Harmou needs, held against what the phone has.
use crate::ui::{Check, Level};

pub const MIN_ANDROID_API: u32 = 31;
pub const MIN_INSTALL_BYTES: u64 = 30_000_000_000;
/// Android counts only what it can use: of 6 GB that a phone is sold with, hardware keeps a part.
pub const MIN_MEMORY: u64 = 4 << 30;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gpu { Adreno, Mali, Other }

/// Turnip's system-memory mode avoids corruption reported with Adreno 825 GMEM tiling.
/// Scope it to the exact GPU; other Adreno and Mali devices keep their driver defaults.
pub fn turnip_debug(gpu: Gpu, name: &str) -> Option<&'static str> {
    if gpu != Gpu::Adreno { return None; }
    let name = name.to_ascii_lowercase();
    let normalized: String = name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| *part != "tm")
        .collect();
    (normalized == "adreno825").then_some("sysmem")
}

/// Values read from the phone. An absent one does not pass its check.
pub struct Device {
    pub chip: String,
    pub arm64: bool,
    pub gpu: Gpu,
    pub gpu_name: String,
    pub memory: Option<u64>,
    pub free: Option<u64>,
    pub android_api: u32,
    pub android: String,
    pub kernel: String,
    /// Whether Harker's own test passed here, once it has run.
    pub harker: Option<bool>,
    pub installed: bool,
    /// Android ends the programs of an app beyond 32.
    pub limited: bool,
}

pub fn checks(d: &Device) -> Vec<Check> {
    let gb = |v: Option<u64>| v.map_or("—".into(), |b| format!("{:.1} GB", b as f64 / 1e9));
    let row = |icon, title, value: String, good: bool, notes: [&'static str; 2]| Check { icon, title, value, note: notes[!good as usize], level: if good { Level::Ok } else { Level::Fail } };
    let (gpu, gpu_level) = match d.gpu { Gpu::Adreno => ("gpu_ok", Level::Ok), Gpu::Mali => ("gpu_mali", Level::Warn), Gpu::Other => ("gpu_bad", Level::Fail) };
    let mut all = vec![
        row("cpu", "processor", d.chip.clone(), d.arm64, ["chip_ok", "chip_bad"]),
        Check { icon: "monitor-smartphone", title: "gpu", value: d.gpu_name.clone(), note: gpu, level: gpu_level },
        row("memory-stick", "RAM", gb(d.memory), d.memory.is_some_and(|m| m > MIN_MEMORY), ["ram_ok", "ram_min"]),
        row("hard-drive", "storage_row", gb(d.free), d.installed || d.free.is_some_and(|f| f >= MIN_INSTALL_BYTES), ["storage_ok", "storage_min"]),
        row("smartphone", "Android", d.android.clone(), d.android_api >= MIN_ANDROID_API, ["android_ok", "android_bad"]),
        row("terminal", "Kernel", d.kernel.split('-').next().unwrap_or("—").into(), harker::supports_host_kernel(&d.kernel), ["kernel_ok", "kernel_bad"]),
    ];
    let lift = if d.android_api >= 34 { "children_14" } else { "children_12" };
    all.push(Check { icon: "layers", title: "children", value: String::new(), note: if d.limited { lift } else { "children_ok" }, level: if d.limited { Level::Warn } else { Level::Ok } });
    // Room can be made, so it does not rule the phone out.
    if all[3].level == Level::Fail { all[3].level = Level::Warn; }
    if let Some(ok) = d.harker { all.push(row("layers", "harker", String::new(), ok, ["harker_ok", "harker_bad"])); }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysmem_is_scoped_to_adreno_825() {
        assert_eq!(turnip_debug(Gpu::Adreno, "Adreno (TM) 825"), Some("sysmem"));
        assert_eq!(turnip_debug(Gpu::Adreno, "Adreno825"), Some("sysmem"));
        assert_eq!(turnip_debug(Gpu::Adreno, "Adreno (TM) 830"), None);
        assert_eq!(turnip_debug(Gpu::Mali, "Adreno (TM) 825"), None);
    }

    #[test]
    fn only_what_passes_is_called_good() {
        let mut d = Device { chip: "SM8735".into(), arm64: true, gpu: Gpu::Adreno, gpu_name: "Adreno".into(), memory: Some(7_500_000_000), free: Some(40_000_000_000), android_api: 36, android: "16".into(), kernel: "6.6.30-android15-8".into(), harker: Some(true), installed: false, limited: false };
        assert!(checks(&d).iter().all(|c| c.level == Level::Ok));
        (d.free, d.gpu) = (Some(29_999_999_999), Gpu::Mali);
        let c = checks(&d);
        assert_eq!((c[1].level, c[3].level, c[3].note), (Level::Warn, Level::Warn, "storage_min"));
        d.limited = true;
        assert_eq!((checks(&d)[6].level, checks(&d)[6].note), (Level::Warn, "children_14"));
        d.installed = true;
        assert_eq!(checks(&d)[3].level, Level::Ok);
        (d.memory, d.kernel, d.harker, d.arm64) = (None, "4.14.117".into(), Some(false), false);
        assert_eq!(checks(&d).iter().filter(|c| c.level == Level::Fail).count(), 4);
    }
}
