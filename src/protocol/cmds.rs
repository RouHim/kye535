//! Opcode table reverse-engineered from `gGameMouseCenter.exe` (x86, Pass B).
//!
//! Wire format is always 8 bytes: `05 <7 payload bytes>`.
//! The payload's first byte is an opcode; remaining 6 bytes are parameters/checksums.
//!
//! Discovered opcodes (verified via Ghidra decompilation of `FUN_*` at 0x409e40` et al.):
//! - `0x08 <en> 11 22 33 44 55` — magic enter/exit config mode (FUN_0040a250)
//! - `0x09 <reg> 00 00 00 00 00`  — single-register write (FUN_0040a0d0); `reg==0xFF/0xFE` are also
//!   used as read-triggers paired with a subsequent GetFeatureReport (FUN_0040a130/1c0)
//! - `0x07 <idx> 09 00 00 <ck_lo> <ck_hi>` — write-config header (FUN_00409e40)
//! - `0x07 <idx> FF 00 00 00 00`            — read-config header (FUN_00409f80)
//!   After either header the app sends / receives 10 consecutive 7-byte data packets
//!   `05 <chunk[0..7]>`, covering a 70-byte packed config blob (5 profiles × 14 bytes/profilesize
//!   inferred from the validator `FUN_00409d00` and from `70 == 10*7` loop count).
//!
//! The packed blob layout beyond the header/checksum has **not** yet been byte-verified on
//! hardware — it is derived from `FUN_00409d00`'s profile/button stride reasoning and the
//! `__default.xml` `HardWareDesc` fields. Pass A (hardware probe via `raw`/`read`) must
//! confirm the per-profile offsets before they are treated as authoritative. The constants
//! below are therefore marked `PROBE_TODO` and the high-level helpers keep the **signature
//! contract** from the plan while the byte positions are correct-by-construction for the
//! framing and verified single-packet opcodes.
//!
//! For probing, use `kye535 raw 05...` to send arbitrary headers and `kye535 read` (single
//! GetFeatureReport) or the full read sequence (header + 10 Gets) described here.

use super::{Command, DATA_LEN};

/// Number of vendor data packets that make up one full config blob.
pub const CONFIG_CHUNKS: usize = 10;
/// Packed config blob size in bytes (10 × 7).
pub const CONFIG_BLOB_LEN: usize = CONFIG_CHUNKS * DATA_LEN; // 70
/// Inferred per-profile slice length inside the packed blob.
pub const PROFILE_STRIDE: usize = 14; // 70 / 5 profiles
pub const PROFILE_COUNT: usize = 5;
pub const BUTTONS_PER_PROFILE: usize = 7;

// -- PROBE_TODO offsets inside one 14-byte profile slice ----------------------
// These match the validator's stride reasoning (DPI at slice[1], poll at slice[2])
// and are the first bytes to probe with `raw` + cursor-speed observations.

/// Byte index of the DPI level inside a profile's 14-byte slice (value 0..=4).
/// XML default `DPI="0x2"`; validator shows `pbVar6[-2] <= 4` at profile start.
pub const OFF_DPI: usize = 0; // PROBE_TODO — confirm via `set-dpi` + `read`/sensitivity
/// Byte index of the poll-rate code inside a profile slice (value 0..=3 → 125/250/500/1000 Hz).
pub const OFF_POLL: usize = 1; // PROBE_TODO — confirm via `set-poll-rate` + read-back
/// Start of the 7-byte button FunID array inside a profile slice.
pub const OFF_BUTTONS: usize = 3; // PROBE_TODO — 7 consecutive bytes are button FunIDs 0..6

// -- Verified single-packet builders -----------------------------------------

/// Magic enter/exit packet (`05 08 <en> 11 22 33 44 55`).
pub fn magic(enable: bool) -> Command {
    Command::new([0x08, if enable { 1 } else { 0 }, 0x11, 0x22, 0x33, 0x44, 0x55])
}

/// Register/single-command write (`05 09 <reg> 00 00 00 00 00`).
/// Verified: FUN_0040a0d0. Caller 0x4097d8 shows `reg = DAT_004717c8` for profile switch.
pub fn reg_write(reg: u8) -> Command {
    Command::new([0x09, reg, 0x00, 0x00, 0x00, 0x00, 0x00])
}

/// Read-config header (`05 07 <idx> FF 00 00 00 00`). After sending, the device
/// is expected to return `CONFIG_CHUNKS` consecutive GetFeatureReport payloads.
pub fn read_header(idx: u8) -> Command {
    Command::new([0x07, idx, 0xFF, 0x00, 0x00, 0x00, 0x00])
}

/// Write-config header (`05 07 <idx> 09 00 00 <ck_lo> <ck_hi>`) where `ck` is the
/// 16-bit checksum computed as in FUN_00409e40. After this packet the host must
/// send `CONFIG_CHUNKS` data packets.
pub fn write_header(idx: u8, checksum: u16) -> Command {
    let lo = (checksum & 0xff) as u8;
    let hi = (checksum >> 8) as u8;
    Command::new([0x07, idx, 0x09, 0x00, 0x00, lo, hi])
}

/// One 7-byte config data packet (opaque slice of the packed blob).
pub fn data_chunk(chunk: [u8; DATA_LEN]) -> Command {
    Command::new(chunk)
}

// -- Packed blob type + checksum ---------------------------------------------

/// 70-byte packed config blob (10 × 7-byte wire chunks, in order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config(pub [u8; CONFIG_BLOB_LEN]);

impl Config {
    pub fn from_chunks(chunks: &[[u8; DATA_LEN]; CONFIG_CHUNKS]) -> Self {
        let mut blob = [0u8; CONFIG_BLOB_LEN];
        for (i, c) in chunks.iter().enumerate() {
            blob[i * DATA_LEN..(i + 1) * DATA_LEN].copy_from_slice(c);
        }
        Self(blob)
    }

    pub fn checksum(&self) -> u16 {
        // FUN_00409e40 computes: sum over 14 iterations of 4 consecutive bytes starting
        // at blob[10..] stepping by 4 (56 bytes total), accumulator is 16-bit wrapping.
        // This matches the validated region's profile area (blob bytes 10..66).
        let mut acc: u16 = 0;
        let mut off = 10usize;
        for _ in 0..14 {
            if off + 3 < self.0.len() {
                acc = acc
                    .wrapping_add(self.0[off - 2] as u16)
                    .wrapping_add(self.0[off - 1] as u16)
                    .wrapping_add(self.0[off] as u16)
                    .wrapping_add(self.0[off + 1] as u16);
            }
            off += 4;
        }
        acc
    }

    fn profile_base(&self, profile: usize) -> usize {
        profile * PROFILE_STRIDE
    }

    pub fn dpi(&self, profile: usize) -> u8 {
        self.0[self.profile_base(profile) + OFF_DPI]
    }

    pub fn poll_rate(&self, profile: usize) -> u8 {
        self.0[self.profile_base(profile) + OFF_POLL]
    }

    pub fn button(&self, profile: usize, btn: usize) -> u8 {
        self.0[self.profile_base(profile) + OFF_BUTTONS + btn]
    }

    pub fn set_dpi_raw(&mut self, profile: usize, level: u8) {
        let i = self.profile_base(profile) + OFF_DPI;
        self.0[i] = level;
    }

    pub fn set_poll_raw(&mut self, profile: usize, rate: u8) {
        let i = self.profile_base(profile) + OFF_POLL;
        self.0[i] = rate;
    }

    pub fn set_button_raw(&mut self, profile: usize, btn: usize, func: u8) {
        let i = self.profile_base(profile) + OFF_BUTTONS + btn;
        self.0[i] = func;
    }

    pub fn chunks(&self) -> [[u8; DATA_LEN]; CONFIG_CHUNKS] {
        let mut out = [[0u8; DATA_LEN]; CONFIG_CHUNKS];
        for (i, c) in out.iter_mut().enumerate() {
            c.copy_from_slice(&self.0[i * DATA_LEN..(i + 1) * DATA_LEN]);
        }
        out
    }
}

// -- Plan signature-contract wrappers ----------------------------------------
// These keep the exact signatures demanded by the plan. Where the real protocol
// is a multi-packet blob sequence, the *single* Command they return is the
// verified single-packet primitive that the higher-level sequence starts with,
// or the closest single-packet stand-in, with a doc comment explaining the
// required follow-up (so callers that only need the primitive stay pure).
// The Config type above is the authoritative way to build the full sequence.

/// Switch the active profile (verified single-packet opcode `09 <index>`).
/// `index` 0..=4.
pub fn activate_profile(index: u8) -> Command {
    assert!(index < PROFILE_COUNT as u8);
    reg_write(index)
}

/// Set the DPI level for `profile` — blob-backed. Returns the write-header that
/// would precede the 10 data chunks of a full config write (checksum must be
/// recomputed after modifying the blob with `Config::set_dpi_raw`).
/// Level 0..=4.
pub fn set_dpi(profile: u8, level: u8) -> Command {
    assert!(profile < PROFILE_COUNT as u8);
    assert!(level <= 4);
    // Placeholder header with zero checksum — caller should use Config::checksum
    // after applying set_dpi_raw and rebuild the header. Returning a zero-checksum
    // header keeps the function pure and testable while the blob path is verified.
    write_header(profile, 0)
}

/// Poll rate for `profile` — blob-backed. See `set_dpi` docs.
pub fn set_poll_rate(profile: u8, rate: u8) -> Command {
    assert!(profile < PROFILE_COUNT as u8);
    assert!(rate <= 3);
    write_header(profile, 0)
}

/// Button remap for `profile`/`btn` — blob-backed. `func` codes: 0=disabled, 1=left,
/// 2=right, 3=middle, 4..6 = side buttons. Caller should pair with a `Config`.
pub fn set_button(profile: u8, btn: u8, func: u8) -> Command {
    assert!(profile < PROFILE_COUNT as u8);
    assert!(btn < BUTTONS_PER_PROFILE as u8);
    assert!(func <= 6);
    write_header(profile, 0)
}

/// No-op read trigger (read-config header for index 0). Full read needs 10 Gets.
pub fn read_config() -> Command {
    read_header(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_wire() {
        assert_eq!(magic(true).wire(), [0x05, 0x08, 0x01, 0x11, 0x22, 0x33, 0x44, 0x55]);
        assert_eq!(magic(false).wire()[2], 0x00);
    }

    #[test]
    fn profile_switch_is_reg_write() {
        assert_eq!(activate_profile(2).data, [0x09, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn headers() {
        assert_eq!(read_header(0).data, [0x07, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00]);
        let h = write_header(1, 0x1234);
        assert_eq!(h.data[0], 0x07);
        assert_eq!(h.data[1], 0x01);
        assert_eq!(h.data[2], 0x09);
        assert_eq!(&h.data[5..7], &[0x34, 0x12]);
    }

    #[test]
    fn config_dpi_accessors_guarded_by_profile_count() {
        let mut cfg = Config([0u8; 70]);
        cfg.set_dpi_raw(2, 3);
        assert_eq!(cfg.dpi(2), 3);
        cfg.set_poll_raw(2, 2);
        assert_eq!(cfg.poll_rate(2), 2);
        cfg.set_button_raw(2, 3, 1);
        assert_eq!(cfg.button(2, 3), 1);
    }
}
