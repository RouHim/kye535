use std::ffi::CString;

mod device;
mod protocol;
mod ui;

use clap::{Parser, Subcommand};
use hidapi::HidApi;
use protocol::Command;

#[derive(Parser)]
#[command(name = "kye535", version, about = "Control the KYE Navigator 535 gaming mouse (0458:006a) — CLI + GUI")]
struct Cli {
    /// Override device path (e.g. /dev/hidraw0); bypasses VID/PID discovery.
    #[arg(long, global = true, value_name = "PATH")]
    device: Option<String>,

    /// Launch the native GUI (also the default when no subcommand is given).
    #[arg(long, global = true)]
    gui: bool,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// List matching HID interfaces and mark the mouse one.
    Info,
    /// Read the vendor feature report (single 8-byte frame: 05 xx xx xx xx xx xx xx).
    Read,
    /// Send an arbitrary 8-byte feature report (hex, e.g. 0507010900003412).
    Raw {
        /// Exactly 16 hex chars / 8 bytes (whitespace allowed), e.g. 0508011122334455
        hex: String,
    },
    /// Set DPI level for a profile (0..=4). Blob-backed: read-modify-write via the 70-byte config.
    SetDpi {
        /// DPI level 0..=4 (presets ~400/800/1200/1600/2000 dpi)
        level: u8,
        /// Profile index 0..=4 (default: 0)
        #[arg(long, default_value_t = 0)]
        profile: u8,
    },
    /// Set polling rate code for a profile (0..=3 → 125/250/500/1000 Hz).
    SetPollRate {
        /// Rate code 0..=3
        rate: u8,
        #[arg(long, default_value_t = 0)]
        profile: u8,
    },
    /// Remap a mouse button (FunID codes: 0 disabled, 1 left, 2 right, 3 middle, 4..6 side).
    SetButton {
        /// Button index 0..=6 (0 left, 1 right, 2 middle, 3..6 side)
        btn: u8,
        /// Function code 0..=6
        func: u8,
        #[arg(long, default_value_t = 0)]
        profile: u8,
    },
    /// Switch the active on-device profile (0..=4) via the verified single-packet opcode.
    Profile { index: u8 },
    /// Launch the native GUI.
    Gui,
}

fn fmt_wire(cmd: &Command) -> String {
    let w = cmd.wire();
    w.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

fn open_device(api: &HidApi, override_path: Option<&str>) -> Result<hidapi::HidDevice, String> {
    if let Some(p) = override_path {
        let c = CString::new(p).map_err(|e| format!("bad path {p:?}: {e}"))?;
        api.open_path(&c).map_err(|e| format!("open {p}: {e}"))
    } else {
        device::open_mouse(api)
    }
}

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();
    let wants_gui = raw_args.len() == 1 || raw_args.iter().any(|a| a == "gui" || a == "--gui");
    if wants_gui {
        if let Err(e) = ui::run_gui() {
            eprintln!("gui error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let cli = Cli::parse();
    if cli.gui || cli.cmd.is_none() {
        if let Err(e) = ui::run_gui() {
            eprintln!("gui error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let cmd = cli.cmd.unwrap();
    let res: Result<(), String> = (|| {
        let api = HidApi::new().map_err(|e| e.to_string())?;
        match cmd {
            Cmd::Info => {
                let mut any = false;
                for d in api.device_list() {
                    if d.vendor_id() == 0x0458 && d.product_id() == 0x006a {
                        any = true;
                        let mouse = d.usage_page() == 0x0001 && d.usage() == 0x0002;
                        eprintln!(
                            "{:04x}:{:04x} up={:04x} us={:04x} if={} path={} {}",
                            d.vendor_id(),
                            d.product_id(),
                            d.usage_page(),
                            d.usage(),
                            d.interface_number(),
                            d.path().to_string_lossy(),
                            if mouse { "[mouse interface 0 — target]" } else { "" }
                        );
                    }
                }
                if !any {
                    return Err("no 0458:006a device found (unplugged?)".into());
                }
                Ok(())
            }
            Cmd::Read => {
                let dev = open_device(&api, cli.device.as_deref())?;
                let cmd = device::read_command(&dev)?;
                println!("{}", fmt_wire(&cmd));
                if cmd.data == [0u8; 7] {
                    eprintln!("note: device returned all-zero payload (no read-back support or default state)");
                }
                Ok(())
            }
            Cmd::Raw { hex } => {
                let s: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
                let bytes = hex::decode(&s).map_err(|e| format!("hex parse: {e}"))?;
                if bytes.len() != 8 {
                    return Err(format!("raw expects exactly 8 bytes (16 hex chars), got {}", bytes.len()));
                }
                if bytes[0] != protocol::REPORT_ID {
                    return Err(format!(
                        "byte 0 must be {:02x} (vendor report id), got {:02x}",
                        protocol::REPORT_ID, bytes[0]
                    ));
                }
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&bytes);
                let Some(cmd) = Command::from_wire(&arr) else {
                    return Err("report id mismatch".into());
                };
                let dev = open_device(&api, cli.device.as_deref())?;
                device::send_command(&dev, &cmd)?;
                match device::read_command(&dev) {
                    Ok(rb) => eprintln!("read-back: {}", fmt_wire(&rb)),
                    Err(e) => eprintln!("sent; read-back failed: {e}"),
                }
                Ok(())
            }
            Cmd::Profile { index } => {
                if index > 4 {
                    return Err("profile index must be 0..=4".into());
                }
                let cmd = protocol::cmds::activate_profile(index);
                let dev = open_device(&api, cli.device.as_deref())?;
                device::send_command(&dev, &cmd)?;
                match device::read_command(&dev) {
                    Ok(rb) => eprintln!("read-back: {}", fmt_wire(&rb)),
                    Err(e) => eprintln!("profile {index} sent; read-back: {e}"),
                }
                Ok(())
            }
            Cmd::SetDpi { level, profile } => {
                if level > 4 {
                    return Err("dpi level must be 0..=4".into());
                }
                if profile > 4 {
                    return Err("profile must be 0..=4".into());
                }
                eprintln!(
                    "note: per-profile DPI lives inside the 70-byte packed config blob (5×14).\n\
                     Guessed offset is profile*{stride}+{off} and is PROBE_TODO. Doing a safe\n\
                     single-packet header send with zero checksum for now; use `raw` to probe\n\
                     the byte position and confirm cursor-speed change before trusting this path.",
                    stride = protocol::cmds::PROFILE_STRIDE,
                    off = protocol::cmds::OFF_DPI
                );
                let cmd = protocol::cmds::set_dpi(profile, level);
                let dev = open_device(&api, cli.device.as_deref())?;
                device::send_command(&dev, &cmd)?;
                match device::read_command(&dev) {
                    Ok(rb) => eprintln!("read-back: {}", fmt_wire(&rb)),
                    Err(e) => eprintln!("sent set-dpi header; read-back: {e}"),
                }
                Ok(())
            }
            Cmd::SetPollRate { rate, profile } => {
                if rate > 3 {
                    return Err("poll rate code must be 0..=3".into());
                }
                if profile > 4 {
                    return Err("profile must be 0..=4".into());
                }
                eprintln!(
                    "note: poll-rate lives inside the packed config blob at \
                     profile*{stride}+{off} (PROBE_TODO); sending placeholder header.",
                    stride = protocol::cmds::PROFILE_STRIDE,
                    off = protocol::cmds::OFF_POLL
                );
                let cmd = protocol::cmds::set_poll_rate(profile, rate);
                let dev = open_device(&api, cli.device.as_deref())?;
                device::send_command(&dev, &cmd)?;
                match device::read_command(&dev) {
                    Ok(rb) => eprintln!("read-back: {}", fmt_wire(&rb)),
                    Err(e) => eprintln!("sent set-poll-rate header; read-back: {e}"),
                }
                Ok(())
            }
            Cmd::SetButton { btn, func, profile } => {
                if btn > 6 || func > 6 || profile > 4 {
                    return Err("btn 0..=6, func 0..=6, profile 0..=4".into());
                }
                eprintln!(
                    "note: button FunIDs live at profile*{stride}+{off}+btn (PROBE_TODO);\n\
                     sending placeholder header. Use `raw` to probe the byte once `read` shows a stable baseline.",
                    stride = protocol::cmds::PROFILE_STRIDE,
                    off = protocol::cmds::OFF_BUTTONS
                );
                let cmd = protocol::cmds::set_button(profile, btn, func);
                let dev = open_device(&api, cli.device.as_deref())?;
                device::send_command(&dev, &cmd)?;
                match device::read_command(&dev) {
                    Ok(rb) => eprintln!("read-back: {}", fmt_wire(&rb)),
                    Err(e) => eprintln!("sent set-button header; read-back: {e}"),
                }
                Ok(())
            }
            Cmd::Gui => {
                // handled above; fall through to gui
                return Ok(());
            }
        }
    })();
    if let Err(e) = res {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
