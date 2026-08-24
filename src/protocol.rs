pub mod cmds;

/// Vendor Feature report id (interface 0, Usage Page FF00 / Usage 01).
pub const REPORT_ID: u8 = 0x05;
/// Vendor command payload length (excludes the report-id byte).
pub const DATA_LEN: usize = 7;
/// Full feature-report length as it appears on the wire: report id + payload.
pub const WIRE_LEN: usize = 8;

/// 7-byte vendor command payload (excludes the report-id byte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    pub data: [u8; DATA_LEN],
}

impl Command {
    pub fn new(data: [u8; DATA_LEN]) -> Self {
        Self { data }
    }

    /// [0x05, data[0..7]] as sent on the wire.
    pub fn wire(&self) -> [u8; WIRE_LEN] {
        let mut w = [0u8; WIRE_LEN];
        w[0] = REPORT_ID;
        w[1..].copy_from_slice(&self.data);
        w
    }

    /// Parse an 8-byte read-back; None if report id != 0x05.
    pub fn from_wire(w: &[u8; WIRE_LEN]) -> Option<Self> {
        if w[0] != REPORT_ID {
            return None;
        }
        let mut d = [0u8; DATA_LEN];
        d.copy_from_slice(&w[1..]);
        Some(Self { data: d })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_round_trip() {
        let cmd = Command::new([0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07]);
        let w = cmd.wire();
        assert_eq!(w[0], 0x05);
        assert_eq!(&w[1..], &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07]);
        assert_eq!(Command::from_wire(&w), Some(cmd));
    }

    #[test]
    fn from_wire_rejects_wrong_report_id() {
        let mut w = [0u8; WIRE_LEN];
        w[0] = 0x01; // not the vendor report id
        assert_eq!(Command::from_wire(&w), None);
        w[0] = 0xff;
        assert_eq!(Command::from_wire(&w), None);
    }

    #[test]
    fn wire_prefix_is_report_id() {
        let cmd = Command::new([0xAA; DATA_LEN]);
        let w = cmd.wire();
        assert_eq!(w.len(), WIRE_LEN);
        assert_eq!(w[0], REPORT_ID);
    }
}
