use hidapi::{HidApi, HidDevice};

use crate::protocol::{Command, REPORT_ID, WIRE_LEN};

/// Open the NAVIGATOR 535 mouse interface specifically.
///
/// `HidApi::open(0x0458, 0x006a)` would return whichever interface enumerates
/// first (the boot-keyboard interface on config 1.1), which cannot accept the
/// vendor feature report. Filter by usage page/usage instead:
/// Generic Desktop (0x0001) / Mouse (0x0002).
pub fn open_mouse(api: &HidApi) -> Result<HidDevice, String> {
    let info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == 0x0458
                && d.product_id() == 0x006a
                && d.usage_page() == 0x0001
                && d.usage() == 0x0002
        })
        .ok_or_else(|| "NAVIGATOR 535 mouse interface not found (unplugged?)".to_string())?;
    info.open_device(api).map_err(|e| e.to_string())
}

/// Send a vendor command as a HID Feature report over the mouse interface.
pub fn send_command(dev: &HidDevice, cmd: &Command) -> Result<(), String> {
    dev.send_feature_report(&cmd.wire())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Read the current vendor feature report back from the device.
///
/// Some mice never implement read-back and return zeros; callers should treat
/// an all-zero payload accordingly rather than failing hard here.
pub fn read_command(dev: &HidDevice) -> Result<Command, String> {
    let mut w = [0u8; WIRE_LEN];
    w[0] = REPORT_ID; // required by the API: buf[0] is the requested report id
    let n = dev.get_feature_report(&mut w).map_err(|e| e.to_string())?;
    if n != WIRE_LEN {
        return Err(format!("short feature report: {n} bytes"));
    }
    Command::from_wire(&w).ok_or_else(|| "read-back report id mismatch".to_string())
}
