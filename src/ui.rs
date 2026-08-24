use iced::theme::Palette;
use iced::widget::{button, column, container, row, rule, scrollable, text, text_input};
use iced::{application, Border, Color, Element, Font, Length, Task, Theme};

use crate::device;
use crate::protocol::cmds;

// ---------------------------------------------------------------------------
// Palette foundation — one lock for the whole app (MANDATORY)
// ---------------------------------------------------------------------------
pub fn app_theme(_: &App) -> Theme {
    Theme::custom(
        "kye535-dark",
        Palette {
            background: Color::from_rgb(0.085, 0.095, 0.115), // #15181D
            text: Color::from_rgb(0.91, 0.92, 0.93),          // #E8EBEE
            primary: Color::from_rgb(0.09, 0.74, 0.62),       // #17BDA0 teal — single saturated accent
            success: Color::from_rgb(0.25, 0.72, 0.48),
            warning: Color::from_rgb(0.92, 0.66, 0.18),
            danger: Color::from_rgb(0.86, 0.30, 0.30),
        },
    )
}

// ---------------------------------------------------------------------------
// Helpers: typography & spacing
// ---------------------------------------------------------------------------
fn mono(s: &str) -> iced::widget::Text<'_, iced::Theme, iced::Renderer> {
    text(s).font(Font::MONOSPACE)
}
fn caption(s: &str) -> iced::widget::Text<'_, iced::Theme, iced::Renderer> {
    text(s).size(11)
}
fn label(s: &str) -> iced::widget::Text<'_, iced::Theme, iced::Renderer> {
    text(s).size(13)
}
fn body(s: &str) -> iced::widget::Text<'_, iced::Theme, iced::Renderer> {
    text(s).size(14)
}
fn section_title(s: &str) -> iced::widget::Text<'_, iced::Theme, iced::Renderer> {
    text(s).size(18)
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Profiles,
    Raw,
    Diagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataState {
    Ready,
    Loading,
    Empty,
    Error,
}

pub struct App {
    section: Section,
    active_profile: usize,
    // per-profile tri-state (local edits, not yet flushed)
    dpi: [u8; 5],
    poll: [u8; 5],
    buttons: [[u8; 7]; 5],
    // device / diagnostics
    data_state: DataState,
    connected: bool,
    device_path: String,
    last_read_hex: String,
    last_error: Option<String>,
    raw_hex: String,
    hid_rows: Vec<HidRow>,
    status_msg: String,
}

#[derive(Debug, Clone)]
struct HidRow {
    path: String,
    iface: u8,
    usage_page: u16,
    usage: u16,
    is_mouse: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    SectionSelected(Section),
    ProfileSelected(usize),
    DpiSelected(u8),
    PollSelected(u8),
    ButtonChanged { btn: usize, func: u8 },
    ActivateProfile,
    ReadDevice,
    SendRaw,
    RawHexChanged(String),
    RefreshInfo,
    DismissError,
}

// ---------------------------------------------------------------------------
// Constants for display
// ---------------------------------------------------------------------------
const DPI_LABELS: [&str; 5] = ["400", "800", "1200", "1600", "2000"];
const DPI_LEVEL_TIP: [&str; 5] = ["L0 · 400 dpi", "L1 · 800", "L2 · 1200", "L3 · 1600", "L4 · 2000"];
const POLL_LABELS: [&str; 4] = ["125 Hz", "250 Hz", "500 Hz", "1000 Hz"];
const BUTTON_NAMES: [&str; 7] = ["LMB", "RMB", "MMB", "Side 1", "Side 2", "Side 3", "Side 4"];
const FUNC_LABELS: [&str; 7] = ["Off", "Left", "Right", "Middle", "Side-1", "Side-2", "Side-3"];

impl App {
    fn new() -> (Self, Task<Message>) {
        let mut app = Self {
            section: Section::Profiles,
            active_profile: 0,
            dpi: [2, 2, 2, 2, 2],
            poll: [3, 3, 3, 3, 3],
            buttons: [[1, 2, 3, 4, 5, 6, 0]; 5],
            data_state: DataState::Empty,
            connected: false,
            device_path: "—".to_string(),
            last_read_hex: "—".to_string(),
            last_error: None,
            raw_hex: "0507010900000000".to_string(),
            hid_rows: Vec::new(),
            status_msg: "Plug in KYE 0458:006a to begin.".to_string(),
        };
        app.refresh_hid();
        (app, Task::none())
    }

    fn refresh_hid(&mut self) {
        self.hid_rows.clear();
        self.connected = false;
        self.device_path = "—".to_string();
        match hidapi::HidApi::new() {
            Ok(api) => {
                for d in api.device_list() {
                    if d.vendor_id() == 0x0458 && d.product_id() == 0x006a {
                        let is_mouse = d.usage_page() == 0x0001 && d.usage() == 0x0002;
                        if is_mouse {
                            self.connected = true;
                            self.device_path = d.path().to_string_lossy().to_string();
                        }
                        self.hid_rows.push(HidRow {
                            path: d.path().to_string_lossy().to_string(),
                            iface: d.interface_number() as u8,
                            usage_page: d.usage_page(),
                            usage: d.usage(),
                            is_mouse,
                        });
                    }
                }
                if self.hid_rows.is_empty() {
                    self.data_state = DataState::Empty;
                    self.status_msg = "No 0458:006a device found.".to_string();
                } else {
                    self.data_state = DataState::Ready;
                    self.status_msg = if self.connected {
                        "Mouse interface ready.".to_string()
                    } else {
                        "Device found, but mouse interface not enumerated.".to_string()
                    };
                }
            }
            Err(e) => {
                self.data_state = DataState::Error;
                self.last_error = Some(e.to_string());
                self.status_msg = "HID init failed.".to_string();
            }
        }
    }

    fn do_read(&mut self) {
        self.data_state = DataState::Loading;
        self.last_error = None;
        match hidapi::HidApi::new() {
            Ok(api) => {
                let dev = device::open_mouse(&api);
                match dev {
                    Ok(d) => match device::read_command(&d) {
                        Ok(cmd) => {
                            let hex = cmd.wire().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                            self.last_read_hex = hex;
                            self.data_state = DataState::Ready;
                            self.status_msg = "Read-back OK.".to_string();
                            if cmd.data == [0u8; 7] {
                                self.status_msg = "Read OK — device returned all-zero payload.".to_string();
                            }
                        }
                        Err(e) => {
                            self.data_state = DataState::Error;
                            self.last_error = Some(e.clone());
                            self.status_msg = e;
                        }
                    },
                    Err(e) => {
                        self.data_state = DataState::Error;
                        self.last_error = Some(e.clone());
                        self.status_msg = e;
                    }
                }
            }
            Err(e) => {
                self.data_state = DataState::Error;
                self.last_error = Some(e.to_string());
            }
        }
    }

    fn do_send_raw(&mut self) {
        let s: String = self.raw_hex.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = match hex::decode(&s) {
            Ok(b) => b,
            Err(e) => {
                self.last_error = Some(format!("hex parse: {e}"));
                self.data_state = DataState::Error;
                return;
            }
        };
        if bytes.len() != 8 {
            self.last_error = Some(format!("raw expects 8 bytes, got {}", bytes.len()));
            self.data_state = DataState::Error;
            return;
        }
        if bytes[0] != crate::protocol::REPORT_ID {
            self.last_error = Some(format!("byte 0 must be {:02x}", crate::protocol::REPORT_ID));
            self.data_state = DataState::Error;
            return;
        }
        let mut arr = [0u8; 8];
        arr.copy_from_slice(&bytes);
        let Some(cmd) = crate::protocol::Command::from_wire(&arr) else {
            self.last_error = Some("report id mismatch".into());
            self.data_state = DataState::Error;
            return;
        };
        match hidapi::HidApi::new().and_then(|api| device::open_mouse(&api).map_err(|e| hidapi::HidError::HidApiError { message: e })) {
            Ok(dev) => match device::send_command(&dev, &cmd) {
                Ok(()) => {
                    self.status_msg = format!("Sent {}", bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
                    self.data_state = DataState::Ready;
                    self.last_error = None;
                    // try read-back
                    if let Ok(rb) = device::read_command(&dev) {
                        self.last_read_hex = rb.wire().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                    }
                }
                Err(e) => {
                    self.last_error = Some(e.to_string());
                    self.data_state = DataState::Error;
                }
            },
            Err(e) => {
                self.last_error = Some(e.to_string());
                self.data_state = DataState::Error;
            }
        }
    }

    fn do_activate(&mut self) {
        let idx = self.active_profile as u8;
        let cmd = cmds::activate_profile(idx);
        match hidapi::HidApi::new().and_then(|api| device::open_mouse(&api).map_err(|e| hidapi::HidError::HidApiError { message: e })) {
            Ok(dev) => match device::send_command(&dev, &cmd) {
                Ok(()) => {
                    self.status_msg = format!("Profile {} activated (09 {idx:02x}).", idx);
                    self.last_error = None;
                }
                Err(e) => {
                    self.last_error = Some(e.to_string());
                    self.data_state = DataState::Error;
                }
            },
            Err(e) => {
                self.last_error = Some(e.to_string());
                self.data_state = DataState::Error;
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SectionSelected(s) => self.section = s,
            Message::ProfileSelected(p) => self.active_profile = p,
            Message::DpiSelected(l) => self.dpi[self.active_profile] = l,
            Message::PollSelected(r) => self.poll[self.active_profile] = r,
            Message::ButtonChanged { btn, func } => self.buttons[self.active_profile][btn] = func,
            Message::ActivateProfile => self.do_activate(),
            Message::ReadDevice => self.do_read(),
            Message::SendRaw => self.do_send_raw(),
            Message::RawHexChanged(s) => self.raw_hex = s,
            Message::RefreshInfo => self.refresh_hid(),
            Message::DismissError => self.last_error = None,
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        // ---- Fixed chrome: header (outside scrollable) ----
        let header = self.header_view();
        let sidebar = self.sidebar_view();

        let content: Element<'_, Message> = match self.section {
            Section::Profiles => self.profiles_view(),
            Section::Raw => self.raw_view(),
            Section::Diagnostics => self.diagnostics_view(),
        };

        let scroll = scrollable(content)
            .height(Length::Fill)
            .style(scrollable_style);

        let main_col = column![header, scroll]
            .spacing(0)
            .width(Length::FillPortion(4));

        container(row![sidebar, main_col].spacing(0))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(app_container_style)
            .into()
    }

    fn header_view(&self) -> Element<'_, Message> {
        let is_connected = self.connected;
        let dot = container(text("●").size(11).style(move |t: &Theme| text::Style { color: Some(if is_connected { t.extended_palette().success.base.color } else { t.extended_palette().danger.base.color }) }))
            .padding(0);

        let status = column![
            row![dot, body(if self.connected { "Connected" } else { "Not connected" }).size(13)].spacing(8),
            text(self.device_path.clone()).font(Font::MONOSPACE).size(11),
        ]
        .spacing(4);

        let actions = row![
            secondary_button("Read", Message::ReadDevice, !self.connected),
            secondary_button("Refresh", Message::RefreshInfo, false),
        ]
        .spacing(8);

        // rightmost profile indicator
        let profile_badge = container(
            row![
                caption("ACTIVE PROFILE").style(|t: &Theme| text::Style { color: Some(t.extended_palette().background.strongest.color) }),
                text(format!("P{}", self.active_profile)).font(Font::MONOSPACE).size(14),
            ]
            .spacing(8)
        )
        .padding(8)
        .style(badge_style);

        let header_row = row![
            column![
                text("KYE 535").size(13).style(|t: &Theme| text::Style { color: Some(t.extended_palette().background.strongest.color) }),
                mono("0458:006a · Navigator 535").size(11),
            ]
            .spacing(4)
            .width(Length::FillPortion(2)),
            container(status).width(Length::FillPortion(3)),
            actions,
            profile_badge,
        ]
        .spacing(12)
        .padding(12);

        container(header_row)
            .width(Length::Fill)
            .style(header_style)
            .into()
    }

    fn sidebar_view(&self) -> Element<'_, Message> {
        let nav = column![
            caption("SECTIONS").style(|t: &Theme| text::Style { color: Some(t.extended_palette().background.strong.color) }),
            nav_button("Profiles", Section::Profiles, self.section),
            nav_button("Raw / Probing", Section::Raw, self.section),
            nav_button("Diagnostics", Section::Diagnostics, self.section),
        ]
        .spacing(4);

        let profile_picker = column![
            caption("PROFILE").style(|t: &Theme| text::Style { color: Some(t.extended_palette().background.strong.color) }),
            row![
                profile_chip(0, self.active_profile),
                profile_chip(1, self.active_profile),
                profile_chip(2, self.active_profile),
                profile_chip(3, self.active_profile),
                profile_chip(4, self.active_profile),
            ]
            .spacing(8),
            caption("Select to edit. Apply writes via 09 <idx>.").size(11),
        ]
        .spacing(8);

        let hint = container(
            column![
                label("Reverse-engineered").size(11),
                mono("REPORT_ID 05 · 7-byte payload").size(11),
                mono("FUN_00409e40 / FUN_0040a250").size(11),
            ]
            .spacing(4),
        )
        .padding(12)
        .style(hint_style);

        let sidebar_col = column![nav, profile_picker, hint]
            .spacing(24)
            .padding(16);

        container(sidebar_col)
            .width(Length::FillPortion(1))
            .height(Length::Fill)
            .style(sidebar_style)
            .into()
    }

    fn profiles_view(&self) -> Element<'_, Message> {
        let p = self.active_profile;
        // error banner if any
        let close_btn: Element<'_, Message> = button(text("×").size(14))
                .on_press(Message::DismissError)
                .padding(4)
                .style(|t: &Theme, s| button_style(t, s, ButtonVariant::Secondary))
                .into();
        let banner: Element<'_, Message> = if let Some(err) = &self.last_error {
            container(row![text(err).size(13).width(Length::Fill), close_btn].spacing(8))
            .padding(12)
            .style(error_banner_style)
            .into()
        } else if !self.connected {
            container(
                column![
                    body("No mouse interface detected.").size(14),
                    caption("Connect the KYE 535 and hit Refresh. The mouse interface is Generic Desktop / Mouse (usage 0001:0002). Keyboard interface cannot accept vendor reports.").size(11),
                ]
                .spacing(4),
            )
            .padding(12)
            .style(warning_banner_style)
            .into()
        } else {
            container(
                row![
                    text(format!("P{} · STRIDE 14 · 70-byte blob (10×7)", p)).font(iced::Font::MONOSPACE).size(11),
                    text(format!("DPI off {}  Poll off {}  Buttons off {}", cmds::OFF_DPI, cmds::OFF_POLL, cmds::OFF_BUTTONS)).font(iced::Font::MONOSPACE).size(11),
                ]
                .spacing(16),
            )
            .padding(8)
            .style(subtle_bar_style)
            .into()
        };

        // DPI row
        let dpi_row = column![
            row![
                label("DPI level").width(Length::Fixed(120.0)),
                mono(DPI_LABELS[self.dpi[p] as usize]).size(13).width(Length::Fixed(80.0)),
                caption(DPI_LEVEL_TIP[self.dpi[p] as usize]).size(11),
            ]
            .spacing(8),
            row![
                dpi_button(0, self.dpi[p]),
                dpi_button(1, self.dpi[p]),
                dpi_button(2, self.dpi[p]),
                dpi_button(3, self.dpi[p]),
                dpi_button(4, self.dpi[p]),
            ]
            .spacing(8),
            caption("Blob-backed: write_header + 10 chunks · checksum validated region blob[10..66] — PROBE_TODO until hardware confirms offset.").size(11),
        ]
        .spacing(8);

        // Poll rate
        let poll_row = column![
            row![
                label("Polling rate").width(Length::Fixed(120.0)),
                mono(POLL_LABELS[self.poll[p] as usize]).size(13),
            ]
            .spacing(8),
            row![
                poll_button(0, self.poll[p]),
                poll_button(1, self.poll[p]),
                poll_button(2, self.poll[p]),
                poll_button(3, self.poll[p]),
            ]
            .spacing(8),
        ]
        .spacing(8);

        // Button map — column of rows (dense, no card per row, hairline-separated via spacing)
        let mut btn_col = column![].spacing(8);
        for (i, name) in BUTTON_NAMES.iter().enumerate() {
            let cur = self.buttons[p][i];
            let func_row = row(FUNC_LABELS
                    .iter()
                    .enumerate()
                    .map(|(fi, fl)| {
                        let active = fi as u8 == cur;
                        button(text(*fl).size(11))
                            .on_press(Message::ButtonChanged { btn: i, func: fi as u8 })
                            .padding([4, 8])
                            .style(move |t, s| mini_select_style(t, s, active))
                            .into()
                    })
                    .collect::<Vec<Element<'_, Message>>>())
                .spacing(4);
            let row_el: Element<'_, Message> = row![
                text(*name).font(Font::MONOSPACE).size(13).width(Length::Fixed(64.0)),
                func_row,
                text(format!("→ {:02x}", cur)).font(Font::MONOSPACE).size(11),
            ]
            .spacing(8)
            .into();
            btn_col = btn_col.push(row_el);
        }

        let buttons_panel = column![
            row![label("Button map").size(13), caption("FunID 0=off 1=Left 2=Right 3=Middle 4..6=Side").size(11)].spacing(12),
            btn_col,
            caption("Layout: profile*14 + OFF_BUTTONS + btn. Seven consecutive FunIDs per profile.").size(11),
        ]
        .spacing(8);
        // Actions
        let actions = row![
            primary_button("Activate P", Message::ActivateProfile),
            secondary_button("Read back", Message::ReadDevice, false),
            container(text(self.last_read_hex.clone()).font(Font::MONOSPACE).size(12)).padding(8).style(code_block_style).width(Length::Fill),
        ]
        .spacing(8);

        // Assemble
        let body_col = column![
            banner,
            subtle_rule(),
            dpi_row,
            subtle_rule(),
            poll_row,
            subtle_rule(),
            buttons_panel,
            subtle_rule(),
            row![label("Last read-back").size(11), text(self.last_read_hex.clone()).font(iced::Font::MONOSPACE).size(12)].spacing(12),
            actions,
            caption("DPI / Poll / Buttons are blob-backed. For now the UI keeps the Config model local; use Raw to probe byte positions, then extend to full 70-byte write sequence.").size(11),
        ]
        .spacing(12)
        .padding(16);

        container(body_col).width(Length::Fill).style(panel_style).into()
    }

    fn raw_view(&self) -> Element<'_, Message> {
        let input = text_input("05 + 7 bytes hex, e.g. 0508091122334455 or 05 07 00 09 00 00 …", &self.raw_hex)
            .on_input(Message::RawHexChanged)
            .padding(10)
            .size(14)
            .font(Font::MONOSPACE)
            .style(input_style);

        let wire_preview: String = {
            let s: String = self.raw_hex.chars().filter(|c| !c.is_whitespace()).collect();
            if s.len() == 16 {
                s.as_bytes()
                    .chunks(2)
                    .map(|c| String::from_utf8_lossy(c).to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                "—".to_string()
            }
        };

        let examples = column![
            mono("Examples — verified opcodes:").size(11),
            row![
                mono("05 08 01 11 22 33 44 55").size(11),
                caption("magic enter").size(11),
            ]
            .spacing(8),
            row![
                mono("05 09 02 00 00 00 00 00").size(11),
                caption("reg_write 02").size(11),
            ]
            .spacing(8),
            row![
                mono("05 07 00 ff 00 00 00 00").size(11),
                caption("read_header idx 0").size(11),
            ]
            .spacing(8),
            row![
                mono("05 07 00 09 00 00 ab cd").size(11),
                caption("write_header + checksum").size(11),
            ]
            .spacing(8),
        ]
        .spacing(4);

        let body_col = column![
            section_title("Raw feature report").size(18),
            caption("Sends one 8-byte Feature report 05 xx… via hidapi send_feature_report. Always 05 in byte 0.").size(11),
            input,
            row![
                label("Wire preview").size(12).width(Length::Fixed(100.0)),
                text(wire_preview.clone()).font(Font::MONOSPACE).size(13),
            ]
            .spacing(8),
            row![
                primary_button("Send raw", Message::SendRaw),
                secondary_button("Read", Message::ReadDevice, false),
            ]
            .spacing(8),
            container(
                column![
                    row![label("Last read-back").size(11), text(self.last_read_hex.clone()).font(Font::MONOSPACE).size(12)].spacing(8),
                    text(self.status_msg.clone()).font(Font::MONOSPACE).size(12),
                ]
                .spacing(8)
            )
            .padding(12)
            .style(code_block_style),
            subtle_rule(),
            examples,
            {
                let tip: Element<'_, Message> = if let Some(err) = &self.last_error {
                    container(text(err.clone()).size(12))
                        .padding(8)
                        .style(error_banner_style)
                        .into()
                } else {
                    container(text("Tip: probe one byte at a time and watch cursor speed to confirm OFF_DPI / OFF_POLL.").size(11)).into()
                };
                tip
            },
        ]
        .spacing(12)
        .padding(16);

        container(body_col).width(Length::Fill).style(panel_style).into()
    }

    fn diagnostics_view(&self) -> Element<'_, Message> {
        let state_line: Element<'_, Message> = match self.data_state {
            DataState::Loading => row![text("Reading…").size(13), mono("get_feature_report(05)").size(11)].spacing(8).into(),
            DataState::Error => container(text(self.last_error.clone().unwrap_or_default()).size(12))
                .padding(8)
                .style(error_banner_style)
                .into(),
            DataState::Empty => container(
                column![
                    body("No 0458:006a interfaces found.").size(14),
                    caption("Is the mouse plugged in? Try lsusb / hidraw permissions, then Refresh.").size(11),
                ]
                .spacing(4),
            )
            .padding(12)
            .style(warning_banner_style)
            .into(),
            DataState::Ready => mono(&self.status_msg).size(12).into(),
        };

        let mut list = column![].spacing(8);
        if self.hid_rows.is_empty() {
            list = list.push(caption("No rows — empty state above explains how to populate.").size(11));
        } else {
            // header
            list = list.push(
                row![
                    caption("PATH").width(Length::FillPortion(3)),
                    caption("IF").width(Length::Fixed(36.0)),
                    caption("USAGE_PAGE").width(Length::Fixed(90.0)),
                    caption("USAGE").width(Length::Fixed(70.0)),
                    caption("ROLE").width(Length::Fixed(110.0)),
                ]
                .spacing(8),
            );
            list = list.push(subtle_rule());
            for r in &self.hid_rows {
                let role = if r.is_mouse { "mouse · target" } else { "—" };
                let is_mouse = r.is_mouse;
                let role_style = move |t: &Theme| text::Style { color: Some(if is_mouse { t.palette().primary } else { t.extended_palette().background.strongest.color }) };
                list = list.push(
                    row![
                        text(r.path.clone()).font(Font::MONOSPACE).size(11).width(Length::FillPortion(3)),
                        text(format!("{}", r.iface)).font(Font::MONOSPACE).size(11).width(Length::Fixed(36.0)),
                        text(format!("{:04x}", r.usage_page)).font(Font::MONOSPACE).size(11).width(Length::Fixed(90.0)),
                        text(format!("{:04x}", r.usage)).font(Font::MONOSPACE).size(11).width(Length::Fixed(70.0)),
                        text(role).size(11).width(Length::Fixed(110.0)).style(role_style),
                    ]
                    .spacing(8),
                );
            }
        }

        let body_col = column![
            section_title("Diagnostics · HID interfaces").size(18),
            caption("Filters 0458:006a. Mouse interface is usage_page 0001 / usage 0002.").size(11),
            state_line,
            list,
            row![
                secondary_button("Refresh", Message::RefreshInfo, false),
                secondary_button("Read 05", Message::ReadDevice, !self.connected),
                text(format!("last: {}", self.last_read_hex)).font(Font::MONOSPACE).size(11),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .padding(16);

        container(body_col).width(Length::Fill).style(panel_style).into()
    }
}

// ---------------------------------------------------------------------------
// Entry point for the GUI
// ---------------------------------------------------------------------------
pub fn run_gui() -> iced::Result {
    application(App::new, App::update, App::view)
        .title("KYE 535 — Navigator Config")
        .theme(app_theme)
        .window_size((980.0, 640.0))
        .run()
}

// ---------------------------------------------------------------------------
// Styled primitives — every widget status from the palette (TELLS: forbidden to skip)
// Shape system: controls radius 4, containers radius 8, one scale only.
// Spacing scale: 4/8/12/16/24 only.
// ---------------------------------------------------------------------------
#[derive(Clone, Copy)]
enum ButtonVariant {
    Primary,
    Secondary,
    Danger,
}

fn button_style(theme: &Theme, status: button::Status, variant: ButtonVariant) -> button::Style {
    let ext = theme.extended_palette();
    let (base, strong, weak) = match variant {
        ButtonVariant::Primary => (ext.primary.base, ext.primary.strong, ext.primary.weak),
        ButtonVariant::Secondary => (ext.secondary.base, ext.secondary.strong, ext.secondary.weak),
        ButtonVariant::Danger => (ext.danger.base, ext.danger.strong, ext.danger.weak),
    };
    let pair = match status {
        button::Status::Active => base,
        button::Status::Hovered => strong,
        button::Status::Pressed => weak,
        button::Status::Disabled => ext.background.weakest,
    };
    button::Style {
        background: Some(pair.color.into()),
        text_color: pair.text,
        border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() },
        ..Default::default()
    }
}

fn primary_button<'a>(label: &'a str, msg: Message) -> Element<'a, Message> {
    button(text(label).size(13))
        .on_press(msg)
        .padding([8, 14])
        .style(|t, s| button_style(t, s, ButtonVariant::Primary))
        .into()
}
fn secondary_button<'a>(label: &'a str, msg: Message, disabled: bool) -> Element<'a, Message> {
    let mut b = button(text(label).size(13)).padding([8, 14]).style(|t, s| button_style(t, s, ButtonVariant::Secondary));
    if !disabled {
        b = b.on_press(msg);
    }
    b.into()
}

fn nav_button<'a>(label: &'a str, section: Section, active: Section) -> Element<'a, Message> {
    button(text(label).size(13))
        .on_press(Message::SectionSelected(section))
        .padding(8)
        .width(Length::Fill)
        .style(move |t, s| nav_button_style(t, s, section == active))
        .into()
}
fn nav_button_style(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let ext = theme.extended_palette();
    if active {
        let pair = ext.primary.base;
        button::Style {
            background: Some(pair.color.into()),
            text_color: pair.text,
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() },
            ..Default::default()
        }
    } else {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => ext.background.strong.color,
            _ => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: theme.palette().text,
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() },
            ..Default::default()
        }
    }
}

fn profile_chip<'a>(idx: usize, active: usize) -> Element<'a, Message> {
    let is_active = idx == active;
    button(text(format!("P{}", idx)).font(Font::MONOSPACE).size(12))
        .on_press(Message::ProfileSelected(idx))
        .padding([6, 10])
        .style(move |t: &Theme, s| {
            let ext = t.extended_palette();
            if is_active {
                let p = ext.primary.base;
                button::Style { background: Some(p.color.into()), text_color: p.text, border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() }
            } else {
                let bg = match s {
                    button::Status::Hovered | button::Status::Pressed => ext.background.strong.color,
                    _ => ext.background.weak.color,
                };
                button::Style { background: Some(bg.into()), text_color: t.palette().text, border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() }
            }
        })
        .into()
}

fn dpi_button<'a>(level: u8, active: u8) -> Element<'a, Message> {
    let on = level == active;
    button(mono(DPI_LABELS[level as usize]).size(12))
        .on_press(Message::DpiSelected(level))
        .padding([6, 10])
        .style(move |t, s| mini_select_style(t, s, on))
        .into()
}
fn poll_button<'a>(code: u8, active: u8) -> Element<'a, Message> {
    let on = code == active;
    button(mono(POLL_LABELS[code as usize]).size(12))
        .on_press(Message::PollSelected(code))
        .padding([6, 10])
        .style(move |t, s| mini_select_style(t, s, on))
        .into()
}

fn mini_select_style(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let ext = theme.extended_palette();
    if active {
        let p = ext.primary.base;
        return button::Style { background: Some(p.color.into()), text_color: p.text, border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() };
    }
    let bg = match status {
        button::Status::Hovered => ext.background.strong.color,
        button::Status::Pressed => ext.background.strongest.color,
        _ => ext.background.weak.color,
    };
    button::Style { background: Some(bg.into()), text_color: theme.palette().text, border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() }
}

fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let ext = theme.extended_palette();
    let pal = theme.palette();
    let border = match status {
        text_input::Status::Focused { .. } => pal.primary,
        _ => ext.background.strong.color,
    };
    let (bg, val) = match status {
        text_input::Status::Disabled => (ext.background.weakest.color, ext.background.strongest.color),
        _ => (ext.background.weak.color, pal.text),
    };
    text_input::Style {
        background: bg.into(),
        border: Border { color: border, width: 1.0, radius: 4.0.into() },
        icon: pal.text,
        placeholder: ext.background.strongest.color,
        value: val,
        selection: pal.primary,
    }
}

fn subtle_rule<'a>() -> Element<'a, Message> {
    rule::horizontal(1).style(rule_style).into()
}
fn rule_style(t: &Theme) -> rule::Style {
    rule::Style { color: t.extended_palette().background.strong.color, radius: 0.0.into(), fill_mode: rule::FillMode::Full, snap: true }
}
fn scrollable_style(t: &Theme, _: scrollable::Status) -> scrollable::Style {
    let ext = t.extended_palette();
    let rail = scrollable::Rail {
        background: None,
        border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() },
        scroller: scrollable::Scroller { background: ext.background.strong.color.into(), border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() } },
    };
    scrollable::Style {
        container: container::Style { background: Some(ext.background.weak.color.into()), text_color: Some(t.palette().text), ..Default::default() },
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll { background: ext.background.weak.color.into(), border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, shadow: iced::Shadow::default(), icon: t.palette().text },
    }
}
fn app_container_style(t: &Theme) -> container::Style {
    container::Style { background: Some(t.palette().background.into()), text_color: Some(t.palette().text), ..Default::default() }
}
fn sidebar_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.weak.color.into()), text_color: Some(t.palette().text), border: Border { color: ext.background.strong.color, width: 1.0, radius: 0.0.into() }, ..Default::default() }
}
fn header_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.weak.color.into()), text_color: Some(t.palette().text), border: Border { color: ext.background.strong.color, width: 1.0, radius: 0.0.into() }, ..Default::default() }
}
fn panel_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.weak.color.into()), text_color: Some(t.palette().text), border: Border { color: ext.background.strong.color, width: 1.0, radius: 8.0.into() }, ..Default::default() }
}
fn badge_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.strong.color.into()), text_color: Some(t.palette().text), border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() }
}
fn hint_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.strong.color.into()), text_color: Some(t.palette().text), border: Border { color: ext.background.strongest.color, width: 1.0, radius: 8.0.into() }, ..Default::default() }
}
fn code_block_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.strong.color.into()), text_color: Some(t.palette().text), border: Border { color: ext.background.strongest.color, width: 1.0, radius: 4.0.into() }, ..Default::default() }
}
fn error_banner_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.danger.weak.color.into()), text_color: Some(ext.danger.weak.text), border: Border { color: ext.danger.base.color, width: 1.0, radius: 4.0.into() }, ..Default::default() }
}
fn warning_banner_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.warning.weak.color.into()), text_color: Some(ext.warning.weak.text), border: Border { color: ext.warning.base.color, width: 1.0, radius: 4.0.into() }, ..Default::default() }
}
fn subtle_bar_style(t: &Theme) -> container::Style {
    let ext = t.extended_palette();
    container::Style { background: Some(ext.background.strong.color.into()), text_color: Some(t.palette().text), border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() }, ..Default::default() }
}
