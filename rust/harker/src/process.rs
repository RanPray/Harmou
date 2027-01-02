//! Host PID slots for Harker's sparse process identity table.

/// Linux's PID_MAX_LIMIT on a 64-bit kernel. Valid PIDs are below it.
pub const PID_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Identity {
    pub pid: u32,
    pub ids: [u32; 6],
    pub token: u64,
    pub first_token: u64,
}

/// Byte offset of an identity in the sparse mapping. PIDs never alias.
pub fn identity_offset(pid: u32) -> Option<usize> {
    let slot = pid as usize;
    (slot > 0 && slot < PID_LIMIT).then(|| slot * size_of::<Identity>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_xiaomi_pids_use_distinct_slots() {
        let bms_event = 18_107;
        let msdp = 26_299;
        assert_eq!(bms_event % 8192, msdp % 8192);
        assert_ne!(identity_offset(bms_event), identity_offset(msdp));
    }

    #[test]
    fn identity_slot_checks_linux_pid_bounds() {
        assert_eq!(identity_offset(0), None);
        assert_eq!(identity_offset(PID_LIMIT as u32), None);
        assert_eq!(identity_offset(PID_LIMIT as u32 - 1), Some((PID_LIMIT - 1) * size_of::<Identity>()));
    }
}
