pub const MIN_ANDROID_API: u32 = 31;
pub const MIN_INSTALL_BYTES: u64 = 30_000_000_000;

/// Values collected by the Android host. An absent value must not pass a required check.
pub struct DeviceInfo<'a> {
    pub android_api: u32,
    pub kernel_release: &'a str,
    pub supports_arm64: bool,
    pub soc_manufacturer: &'a str,
    pub soc_model: &'a str,
    pub has_kgsl: bool,
    pub available_install_bytes: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Compatibility {
    pub arm64: bool,
    pub qualcomm_graphics_candidate: bool,
    pub android_supported: bool,
    pub kernel_supported: bool,
    /// Bytes still required, or no value when the install volume could not be read.
    pub install_shortfall: Option<u64>,
}

impl Compatibility {
    /// Eligibility to attempt a boot. Actual Adreno compatibility is checked by the runtime.
    pub fn can_try_start(&self) -> bool {
        self.arm64
            && self.qualcomm_graphics_candidate
            && self.android_supported
            && self.kernel_supported
    }

    pub fn can_install(&self) -> bool {
        self.can_try_start() && self.install_shortfall == Some(0)
    }
}

impl DeviceInfo<'_> {
    pub fn compatibility(&self) -> Compatibility {
        let manufacturer = self.soc_manufacturer.trim();
        let model = self.soc_model.trim();
        let reports_snapdragon = manufacturer.eq_ignore_ascii_case("Qualcomm")
            || manufacturer.eq_ignore_ascii_case("QTI")
            || model
                .get(.."Snapdragon".len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Snapdragon"));
        Compatibility {
            arm64: self.supports_arm64,
            qualcomm_graphics_candidate: reports_snapdragon || self.has_kgsl,
            android_supported: self.android_api >= MIN_ANDROID_API,
            kernel_supported: harker::supports_host_kernel(self.kernel_release),
            install_shortfall: self
                .available_install_bytes
                .map(|bytes| MIN_INSTALL_BYTES.saturating_sub(bytes)),
        }
    }
}
