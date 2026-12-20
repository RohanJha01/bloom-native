//! Complete native replica of Bloom's Dynamic Island notch:
//! - Command Center, Calendar + Pomodoro Timer, System Monitor, Connected Devices,
//!   Media Player (with album art, visualizer & seek bar)
//! - In-notch Wi-Fi panel (scan, connect/disconnect/forget, inline password input)
//!   & Bluetooth panel (paired devices, audio connect/disconnect, remove)
//! - Smart / Fixed / Peek visibility modes, live themes, and 12h/24h clock.

use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use windows::core::{Interface, Result};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1Brush, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1PathGeometry,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
    D2D1_COLOR_SPACE_SRGB, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::core::agents::{AgentSession, AgentTracker};
use crate::core::backend::{BackendEvent, MediaSnapshot};
use crate::core::settings::{
    with_alpha, BloomSettings, MediaLayout, NotchMode, PanelKind, StatusWidget, ThemePalette,
};
use crate::core::spring::Spring;
use crate::core::weather::{format_temperature_c, WeatherData, WeatherKind, DEFAULT_CITY};
use crate::platform::battery::BatteryDetails;
use crate::platform::bluetooth::BtDevice;
use crate::platform::jack::WiredAudioConnection;
use crate::platform::system::SystemSnapshot;
use crate::platform::types::WifiStatus;
use crate::platform::usb::UsbConnection;
use crate::platform::wifi::WifiNetworkList;
use crate::render::gpu::TextFormats;
use crate::render::icons;

pub const WINDOW_WIDTH_DIP: f32 = 540.0;
pub const WINDOW_HEIGHT_DIP: f32 = 340.0;
pub const FLARE_WIDTH_DIP: f32 = 13.0;

const COLLAPSED_WIDTH: f32 = 140.0;
const COLLAPSED_HEIGHT: f32 = 36.0;
const COLLAPSED_MEDIA_WIDTH: f32 = 200.0;
const COLLAPSED_TIMER_WIDTH: f32 = 198.0;
const COLLAPSED_AGENT_WIDTH: f32 = 240.0;
const COLLAPSED_HOVER_WIDTH: f32 = 166.0;
const COLLAPSED_RADIUS: f32 = 18.0;

const AGENT_SESSIONS_WIDTH: f32 = 400.0;
const AGENT_SESSION_ROW_HEIGHT: f32 = 42.0;
const AGENT_SESSIONS_MAX_ROWS: usize = 4;
const AGENT_SESSIONS_CHROME: f32 = 11.0;
const AGENT_SESSIONS_RADIUS: f32 = 18.0;

const AGENT_READY_RGB: (f32, f32, f32) = (0.557, 0.878, 0.769); // #8ee0c4
const AGENT_ATTN_RGB: (f32, f32, f32) = (0.914, 0.722, 0.451); // #e9b873
const AGENT_ERROR_RGB: (f32, f32, f32) = (0.937, 0.573, 0.573); // #ef9292
const AGENT_WORKING_RGB: (f32, f32, f32) = (0.682, 0.722, 0.784); // #aeb8c8

const CC_WIDTH: f32 = 375.0;
const CC_HEIGHT: f32 = 230.0;
const CC_RADIUS: f32 = 18.0;

const CAL_WIDTH: f32 = 480.0;
const CAL_RADIUS: f32 = 28.0;

const SYS_WIDTH: f32 = 360.0;
const SYS_HEIGHT: f32 = 236.0;
const SYS_RADIUS: f32 = 18.0;

const DEV_WIDTH: f32 = 350.0;
const DEV_HEIGHT: f32 = 240.0;
const DEV_RADIUS: f32 = 18.0;

const MEDIA_WIDTH: f32 = 340.0;
const MEDIA_HEIGHT: f32 = 136.0;
const MEDIA_RADIUS: f32 = 18.0;

const SUB_WIDTH: f32 = 375.0;
const SUB_HEIGHT: f32 = 300.0;
const SUB_RADIUS: f32 = 18.0;

const HIDDEN_SLIDE_Y: f32 = -46.0;
const SETTLED_MARGIN_X_DIP: f32 = 6.0;
const SETTLED_MARGIN_BOTTOM_DIP: f32 = 10.0;
const ANIM_MARGIN_DIP: f32 = 24.0;
const TIMER_PRESETS_MIN: [u32; 4] = [5, 15, 25, 50];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Panel(PanelKind),
    WifiSub,
    BluetoothSub,
    AgentSessions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    Volume,
    Brightness,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiAction {
    ToggleWifi,
    OpenWifiPanel,
    WifiScan,
    WifiConnect {
        ssid: String,
        password: Option<String>,
    },
    WifiDisconnect,
    WifiForget(String),
    OpenWifiSettings,
    ToggleBluetooth,
    OpenBluetoothPanel,
    BtRefresh,
    BtSetConnected {
        id: String,
        connected: bool,
    },
    BtUnpair(String),
    OpenBluetoothSettings,
    OpenDevicesPanel,
    OpenSystemPanel,
    CycleNotchMode,
    ToggleMute,
    SetVolume(u32),
    SetBrightness(u32),
    OpenDnd,
    OpenBatterySaver,
    OpenSystemTray,
    OpenNotifications,
    OpenBloomSettings,
    RestartApp,
    PanelChanged(PanelKind),
    Collapse,
    TimerToggle,
    TimerReset,
    TimerPreset(u32),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek(i64),
    BackToCommandCenter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HitId {
    PrevPanel,
    NextPanel,
    PanelDot(PanelKind),
    TopCenter,
    WifiToggle,
    WifiArrow,
    BtToggle,
    BtArrow,
    DevicesTile,
    NotchModeTile,
    CircleDnd,
    CircleBatterySaver,
    CircleTray,
    CircleNotifications,
    CircleSettings,
    CircleRestart,
    VolumeIcon,
    VolumeSlider,
    BrightnessSlider,
    CalPrevMonth,
    CalNextMonth,
    CalToday,
    TimerToggle,
    TimerReset,
    TimerPreset(u32),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeekBar,
    SubBack,
    SubScan,
    SubRadioToggle,
    SubFooterSettings,
    WifiRow(usize),
    WifiConnectBtn(usize),
    WifiDisconnectBtn,
    WifiForgetBtn(usize),
    WifiPasswordSubmit,
    WifiPasswordCancel,
    BtRow(usize),
    BtConnectBtn(usize),
    BtForgetBtn(usize),
    StatusWidget(StatusWidget),
    AgentSessionDismiss(usize),
    PillBody,
}

struct HitBox {
    id: HitId,
    rect: D2D_RECT_F,
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

pub struct IslandUi {
    pub settings: BloomSettings,
    palette: ThemePalette,
    view: ViewMode,
    hovered: bool,
    edge_hovered: bool,
    expanded: bool,
    overlapped: bool,
    fullscreen: bool,
    hovered_hit: Option<HitId>,
    dragging_slider: Option<SliderKind>,

    // Springs
    width: Spring,
    height: Spring,
    radius: Spring,
    bg_alpha: Spring,
    expand_t: Spring,
    hover_t: Spring,
    slide_y: Spring,
    vis_bars: [f32; 5],
    vis_target: [f32; 5],

    // Live backend state
    clock_text: String,
    today: (i32, u32, u32),
    cal_year: i32,
    cal_month: u32,
    battery: BatteryDetails,
    system: SystemSnapshot,
    weather: Option<WeatherData>,
    wifi: WifiStatus,
    wifi_list: WifiNetworkList,
    wifi_scanning: bool,
    wifi_selected: Option<String>,
    wifi_ask_pw: Option<String>,
    wifi_password: String,
    wifi_error: Option<String>,
    wifi_busy: Option<String>,
    wifi_scroll: f32,

    bluetooth_on: bool,
    bt_devices: Vec<BtDevice>,
    bt_selected: Option<String>,
    bt_error: Option<String>,
    bt_busy: Option<String>,
    bt_scroll: f32,

    usb_devices: Vec<UsbConnection>,
    jack_devices: Vec<WiredAudioConnection>,
    dev_scroll: f32,

    battery_saver_on: bool,
    volume: f32,
    is_muted: bool,
    brightness: u32,
    media: MediaSnapshot,
    artwork_key: Option<String>,
    media_ambience_rgb: Option<(f32, f32, f32)>,
    last_media_track_key: Option<String>,
    event_peek_until: Option<Instant>,
    low_battery_peeked: bool,

    // AI agent alerts
    agents: AgentTracker,
    agent_phase: f32,

    // Pomodoro timer
    timer_preset_min: u32,
    timer_remaining_secs: u32,
    timer_running: bool,
}

impl IslandUi {
    pub fn new(settings: BloomSettings) -> Self {
        let palette = settings.resolve_palette();
        let (clock_text, today) = read_local_clock_and_date(settings.time_format_24h);
        let initial_panel = initial_panel_for(&settings);
        let initial_hidden = settings.notch_mode == NotchMode::Peek;
        let seeded_weather = if settings.weather_enabled {
            settings.weather_cached_temp_c.map(|temp_c| WeatherData {
                temp_c,
                kind: WeatherKind::parse(&settings.weather_cached_condition)
                    .unwrap_or(WeatherKind::PartlyCloudy),
                city: if settings.weather_city.is_empty() {
                    DEFAULT_CITY.to_string()
                } else {
                    settings.weather_city.clone()
                },
                lat: settings.weather_lat.unwrap_or(0.0),
                lon: settings.weather_lon.unwrap_or(0.0),
            })
        } else {
            None
        };
        Self {
            palette,
            view: ViewMode::Panel(initial_panel),
            hovered: false,
            edge_hovered: false,
            expanded: false,
            overlapped: false,
            fullscreen: false,
            hovered_hit: None,
            dragging_slider: None,
            width: Spring::new(COLLAPSED_WIDTH, 400.0, 31.0),
            height: Spring::new(COLLAPSED_HEIGHT, 450.0, 29.0),
            radius: Spring::new(COLLAPSED_RADIUS, 600.0, 35.0),
            bg_alpha: Spring::new(palette.collapsed_alpha, 260.0, 30.0).with_epsilon(0.002, 0.002),
            expand_t: Spring::new(0.0, 380.0, 32.0).with_epsilon(0.002, 0.002),
            hover_t: Spring::new(0.0, 420.0, 34.0).with_epsilon(0.002, 0.002),
            slide_y: Spring::new(
                if initial_hidden { HIDDEN_SLIDE_Y } else { 0.0 },
                550.0,
                45.0,
            )
            .with_epsilon(0.05, 0.05),
            vis_bars: [0.22; 5],
            vis_target: [0.22; 5],
            clock_text,
            today,
            cal_year: today.0,
            cal_month: today.1,
            battery: BatteryDetails::default(),
            system: SystemSnapshot::default(),
            weather: seeded_weather,
            wifi: WifiStatus {
                enabled: false,
                connected: false,
                ssid: None,
            },
            wifi_list: WifiNetworkList {
                networks: Vec::new(),
                location_denied: false,
            },
            wifi_scanning: false,
            wifi_selected: None,
            wifi_ask_pw: None,
            wifi_password: String::new(),
            wifi_error: None,
            wifi_busy: None,
            wifi_scroll: 0.0,
            bluetooth_on: false,
            bt_devices: Vec::new(),
            bt_selected: None,
            bt_error: None,
            bt_busy: None,
            bt_scroll: 0.0,
            usb_devices: Vec::new(),
            jack_devices: Vec::new(),
            dev_scroll: 0.0,
            battery_saver_on: false,
            volume: 0.5,
            is_muted: false,
            brightness: 50,
            media: MediaSnapshot::default(),
            artwork_key: None,
            media_ambience_rgb: None,
            last_media_track_key: None,
            event_peek_until: None,
            low_battery_peeked: false,
            agents: AgentTracker::default(),
            agent_phase: 0.0,
            timer_preset_min: 25,
            timer_remaining_secs: 25 * 60,
            timer_running: false,
            settings,
        }
    }

    pub fn apply_settings(&mut self, settings: BloomSettings) {
        self.settings = settings;
        self.palette = self.settings.resolve_palette();
        let (clock, today) = read_local_clock_and_date(self.settings.time_format_24h);
        self.clock_text = clock;
        self.today = today;
        let enabled = self.settings.enabled_panels();
        if let ViewMode::Panel(p) = self.view {
            if !enabled.contains(&p) {
                self.view = ViewMode::Panel(enabled[0]);
            }
        }
        self.apply_targets();
    }

    pub fn current_view(&self) -> ViewMode {
        self.view
    }

    pub fn is_text_input_active(&self) -> bool {
        self.expanded && self.view == ViewMode::WifiSub && self.wifi_ask_pw.is_some()
    }

    pub fn system_panel_open(&self) -> bool {
        self.expanded && self.view == ViewMode::Panel(PanelKind::System)
    }

    pub fn artwork_payload(&self) -> Option<(&str, u32, u32, &[u8])> {
        if !self.settings.album_art_enabled || !self.media.has_media {
            return None;
        }
        let key = self.artwork_key.as_deref()?;
        let (w, h, ref px) = self.media.artwork_rgba.as_ref()?;
        Some((key, *w, *h, px.as_slice()))
    }

    pub fn refresh_clock(&mut self) -> bool {
        let (clock, today) = read_local_clock_and_date(self.settings.time_format_24h);
        let old_today = self.today;
        let changed = clock != self.clock_text || today != old_today;
        self.clock_text = clock;
        if today != old_today && (self.cal_year, self.cal_month) == (old_today.0, old_today.1) {
            self.cal_year = today.0;
            self.cal_month = today.1;
        }
        self.today = today;
        changed
    }

    pub fn ms_until_next_minute() -> u32 {
        let st = unsafe { GetLocalTime() };
        let elapsed_ms = u32::from(st.wSecond) * 1000 + u32::from(st.wMilliseconds);
        60_050u32.saturating_sub(elapsed_ms).max(100)
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn is_collapsed_hovered(&self) -> bool {
        !self.expanded && self.hovered
    }

    pub fn visible_widgets(&self, left_side: bool) -> Vec<StatusWidget> {
        let src = if left_side {
            &self.settings.status_widgets.left
        } else {
            &self.settings.status_widgets.right
        };
        src.iter()
            .copied()
            .filter(|w| match w {
                StatusWidget::Weather => {
                    self.settings.weather_enabled
                        && (self.weather.is_some() || self.settings.weather_cached_temp_c.is_some())
                }
                StatusWidget::Battery => self.battery.present,
                StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk | StatusWidget::Net => {
                    true
                }
            })
            .collect()
    }

    fn widget_width(&self, w: StatusWidget) -> f32 {
        match w {
            StatusWidget::Weather => {
                if self.settings.weather_fahrenheit {
                    60.0
                } else {
                    56.0
                }
            }
            StatusWidget::Battery => 50.0,
            StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk => 44.0,
            StatusWidget::Net => 54.0,
        }
    }

    fn widget_text(&self, w: StatusWidget) -> String {
        match w {
            StatusWidget::Weather => {
                if let Some(ref data) = self.weather {
                    data.format_temp(self.settings.weather_fahrenheit)
                } else if let Some(t) = self.settings.weather_cached_temp_c {
                    format_temperature_c(t, self.settings.weather_fahrenheit)
                } else {
                    "--°".to_string()
                }
            }
            StatusWidget::Battery => format!("{}%", self.battery.percent.unwrap_or(0)),
            StatusWidget::Cpu => format!("{}%", self.system.cpu_percent),
            StatusWidget::Ram => {
                let pct = if self.system.memory_total_bytes > 0 {
                    ((self.system.memory_used_bytes as f64 / self.system.memory_total_bytes as f64)
                        * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u32
                } else {
                    0
                };
                format!("{pct}%")
            }
            StatusWidget::Disk => {
                let pct = if self.system.disk_total_bytes > 0 {
                    let used = self
                        .system
                        .disk_total_bytes
                        .saturating_sub(self.system.disk_free_bytes);
                    ((used as f64 / self.system.disk_total_bytes as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u32
                } else {
                    0
                };
                format!("{pct}%")
            }
            StatusWidget::Net => format_net_compact(self.system.net_down_bps),
        }
    }

    fn widget_rects(&self, lx: f32, rx: f32) -> Vec<(StatusWidget, D2D_RECT_F)> {
        let gap = 8.0;
        let mut out = Vec::new();
        let mut x = lx + 16.0;
        for w in self.visible_widgets(true) {
            let ww = self.widget_width(w);
            out.push((
                w,
                D2D_RECT_F {
                    left: x,
                    top: 0.0,
                    right: x + ww,
                    bottom: COLLAPSED_HEIGHT,
                },
            ));
            x += ww + gap;
        }
        let mut rx_cur = rx - 16.0;
        for w in self.visible_widgets(false).into_iter().rev() {
            let ww = self.widget_width(w);
            out.push((
                w,
                D2D_RECT_F {
                    left: rx_cur - ww,
                    top: 0.0,
                    right: rx_cur,
                    bottom: COLLAPSED_HEIGHT,
                },
            ));
            rx_cur -= ww + gap;
        }
        out
    }

    pub fn is_overlapped(&self) -> bool {
        self.overlapped
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging_slider.is_some()
    }

    pub fn timer_is_running(&self) -> bool {
        self.timer_running
    }

    pub fn wifi_enabled(&self) -> bool {
        self.wifi.enabled
    }

    pub fn bluetooth_enabled(&self) -> bool {
        self.bluetooth_on
    }

    pub fn is_hidden(&self) -> bool {
        !self.should_be_visible() && self.slide_y.is_settled() && self.slide_y.value() <= -40.0
    }

    pub fn is_visualizer_active(&self) -> bool {
        self.settings.visualizer_enabled
            && self.media.is_playing
            && !self.is_hidden()
            && ((!self.expanded && self.settings.music_compact_notch)
                || self.view == ViewMode::Panel(PanelKind::Media))
    }

    pub fn check_event_peek_expired(&mut self) -> bool {
        if let Some(until) = self.event_peek_until {
            if Instant::now() >= until {
                self.event_peek_until = None;
                self.apply_targets();
                return true;
            }
        }
        false
    }

    pub fn active_agent(&self) -> Option<&AgentSession> {
        if self.settings.agent_alerts_enabled {
            self.agents.primary()
        } else {
            None
        }
    }

    pub fn is_agent_animating(&self) -> bool {
        if self.is_hidden() {
            return false;
        }
        if self.expanded {
            return self.view == ViewMode::AgentSessions
                && self.agents.sessions().iter().any(|s| s.state.is_live());
        }
        self.active_agent().is_some_and(|a| a.state.is_live())
    }

    pub fn next_agent_expiry_ms(&self) -> Option<u32> {
        if self.settings.agent_alerts_enabled {
            self.agents.next_expiry_ms()
        } else {
            None
        }
    }

    pub fn prune_agents(&mut self) -> bool {
        let changed = self.agents.prune();
        if changed {
            if self.view == ViewMode::AgentSessions && self.agents.sessions().is_empty() {
                self.expanded = false;
            }
            self.apply_targets();
        }
        changed
    }

    pub fn should_be_visible(&self) -> bool {
        let peek_event = self.event_peek_until.is_some_and(|t| Instant::now() < t);
        let has_agent = self.active_agent().is_some();
        match self.settings.notch_mode {
            NotchMode::Fixed => !self.fullscreen || self.expanded || self.edge_hovered,
            NotchMode::Smart => {
                !self.overlapped
                    || self.edge_hovered
                    || self.hovered
                    || self.expanded
                    || self.dragging_slider.is_some()
                    || peek_event
                    || has_agent
            }
            NotchMode::Peek => {
                self.edge_hovered
                    || self.hovered
                    || self.expanded
                    || self.dragging_slider.is_some()
                    || peek_event
                    || has_agent
            }
        }
    }

    pub fn apply_backend_event(&mut self, event: BackendEvent) -> bool {
        match event {
            BackendEvent::Battery(details) => {
                let changed = self.battery != details;
                if let Some(pct) = details.percent {
                    if details.present
                        && !details.charging
                        && pct <= self.settings.low_battery_threshold
                    {
                        if !self.low_battery_peeked {
                            self.low_battery_peeked = true;
                            if self.settings.notch_mode == NotchMode::Peek {
                                self.event_peek_until =
                                    Some(Instant::now() + Duration::from_secs(3));
                                self.apply_targets();
                            }
                        }
                    } else if details.charging || pct > self.settings.low_battery_threshold {
                        self.low_battery_peeked = false;
                    }
                }
                let presence_changed = self.battery.present != details.present;
                self.battery = details;
                if presence_changed || changed {
                    self.apply_targets();
                }
                changed
            }
            BackendEvent::System(snap) => {
                self.system = snap;
                true
            }
            BackendEvent::Wifi(status) => {
                let changed = self.wifi.enabled != status.enabled
                    || self.wifi.connected != status.connected
                    || self.wifi.ssid != status.ssid;
                self.wifi = status;
                changed
            }
            BackendEvent::WifiList(list) => {
                self.wifi_scanning = false;
                self.wifi_list = list;
                true
            }
            BackendEvent::WifiActionResult { ssid: _, error } => {
                self.wifi_busy = None;
                if let Some(err) = error {
                    if err == "wrong-password" || err == "password-required" {
                        if let Some(sel) = self.wifi_selected.clone() {
                            self.wifi_ask_pw = Some(sel);
                        }
                    }
                    self.wifi_error = Some(friendly_wifi_error(&err).to_string());
                } else {
                    self.wifi_error = None;
                    self.wifi_ask_pw = None;
                    self.wifi_password.clear();
                    self.wifi_selected = None;
                }
                true
            }
            BackendEvent::Bluetooth(on) => {
                let changed = self.bluetooth_on != on;
                self.bluetooth_on = on;
                changed
            }
            BackendEvent::BtList(list) => {
                self.bt_devices = list;
                true
            }
            BackendEvent::BtActionResult { id: _, error } => {
                self.bt_busy = None;
                self.bt_error = error.map(|e| friendly_bt_error(&e).to_string());
                if self.bt_error.is_none() {
                    self.bt_selected = None;
                }
                true
            }
            BackendEvent::WiredDevices { usb, jack } => {
                self.usb_devices = usb;
                self.jack_devices = jack;
                true
            }
            BackendEvent::BatterySaver(on) => {
                let changed = self.battery_saver_on != on;
                self.battery_saver_on = on;
                changed
            }
            BackendEvent::Volume { volume, is_muted } => {
                let changed = (self.volume - volume).abs() > 0.005 || self.is_muted != is_muted;
                self.volume = volume.clamp(0.0, 1.0);
                self.is_muted = is_muted;
                changed
            }
            BackendEvent::Brightness(val) => {
                let clamped = val.min(100);
                let changed = self.brightness != clamped;
                self.brightness = clamped;
                changed
            }
            BackendEvent::Media(snap) => {
                let changed = self.media != snap
                    || self.media.artwork_rgba.is_some() != snap.artwork_rgba.is_some();
                let new_key = if snap.has_media {
                    Some(format!("{}|{}", snap.title, snap.artist))
                } else {
                    None
                };
                if new_key != self.artwork_key {
                    self.media_ambience_rgb = snap
                        .artwork_rgba
                        .as_ref()
                        .and_then(|(_, _, px)| dominant_rgb_from_rgba(px));
                    if snap.is_playing
                        && new_key.is_some()
                        && new_key != self.last_media_track_key
                        && self.settings.notch_mode == NotchMode::Peek
                    {
                        self.event_peek_until = Some(Instant::now() + Duration::from_millis(2500));
                    }
                    self.last_media_track_key = new_key.clone();
                }
                self.artwork_key = new_key;
                self.media = snap;
                if !self.media.is_playing {
                    self.vis_target = [0.20; 5];
                }
                self.apply_targets();
                changed
            }
            BackendEvent::Visualizer(bands) => {
                self.vis_target = bands;
                self.is_visualizer_active()
            }
            BackendEvent::Weather(data) => {
                let changed = self.weather.as_ref() != Some(&data);
                self.weather = Some(data);
                self.apply_targets();
                changed
            }
            BackendEvent::CitySearchResults(_)
            | BackendEvent::HudEdgeHover { .. }
            | BackendEvent::SettingsFileChanged => false,
            BackendEvent::AgentAlert(ev) => {
                self.agents.apply(ev);
                self.apply_targets();
                self.settings.agent_alerts_enabled
            }
            BackendEvent::NotchOverlap {
                overlapped,
                fullscreen,
                ..
            } => {
                let changed = self.overlapped != overlapped || self.fullscreen != fullscreen;
                self.overlapped = overlapped;
                self.fullscreen = fullscreen;
                self.apply_targets();
                changed
            }
            BackendEvent::EdgeHover(edge) => {
                if self.edge_hovered == edge {
                    return false;
                }
                self.edge_hovered = edge;
                self.apply_targets();
                true
            }
            BackendEvent::OutsideClick => {
                if self.expanded && !self.is_text_input_active() {
                    self.edge_hovered = false;
                    self.hovered = false;
                    self.set_expanded(false)
                } else {
                    false
                }
            }
        }
    }

    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        if !hovered {
            self.hovered_hit = None;
        }
        self.apply_targets();
        true
    }

    pub fn set_expanded(&mut self, expanded: bool) -> bool {
        if self.expanded == expanded {
            return false;
        }
        self.expanded = expanded;
        self.dragging_slider = None;
        self.hovered_hit = None;
        if expanded {
            let p = initial_panel_for(&self.settings);
            self.view = ViewMode::Panel(p);
        } else {
            self.wifi_ask_pw = None;
            self.wifi_password.clear();
            self.wifi_error = None;
            self.bt_error = None;
        }
        self.apply_targets();
        true
    }

    pub fn toggle_expanded(&mut self) -> bool {
        self.set_expanded(!self.expanded)
    }

    pub fn open_view(&mut self, view: ViewMode) {
        self.view = view;
        self.expanded = true;
        self.wifi_error = None;
        self.bt_error = None;
        if view != ViewMode::WifiSub {
            self.wifi_ask_pw = None;
            self.wifi_password.clear();
        }
        self.apply_targets();
    }

    pub fn cycle_panel(&mut self, forward: bool) -> PanelKind {
        let enabled = self.settings.enabled_panels();
        let cur = match self.view {
            ViewMode::Panel(p) => p,
            _ => PanelKind::CommandCenter,
        };
        let idx = enabled.iter().position(|&p| p == cur).unwrap_or(0);
        let next_idx = if forward {
            (idx + 1) % enabled.len()
        } else {
            (idx + enabled.len() - 1) % enabled.len()
        };
        let next = enabled[next_idx];
        self.view = ViewMode::Panel(next);
        self.expanded = true;
        if self.settings.remember_panel {
            self.settings.last_panel = next;
        }
        self.apply_targets();
        next
    }

    /// Returns `(needs_redraw, finished_now)`.
    pub fn tick_pomodoro(&mut self) -> (bool, bool) {
        if !self.timer_running {
            return (false, false);
        }
        if self.timer_remaining_secs > 1 {
            self.timer_remaining_secs -= 1;
            (true, false)
        } else {
            self.timer_remaining_secs = 0;
            self.timer_running = false;
            (true, true)
        }
    }

    pub fn on_scroll(&mut self, delta: i16) -> (bool, Option<PanelKind>) {
        if !self.expanded || delta == 0 {
            return (false, None);
        }
        let step = if delta < 0 { 32.0 } else { -32.0 };
        match self.view {
            ViewMode::WifiSub => {
                let max_scroll = ((self.wifi_list.networks.len() as f32 * 40.0) - 200.0).max(0.0);
                self.wifi_scroll = (self.wifi_scroll + step).clamp(0.0, max_scroll);
                (true, None)
            }
            ViewMode::BluetoothSub => {
                let max_scroll = ((self.bt_devices.len() as f32 * 42.0) - 200.0).max(0.0);
                self.bt_scroll = (self.bt_scroll + step).clamp(0.0, max_scroll);
                (true, None)
            }
            ViewMode::Panel(PanelKind::Devices) => {
                let count = 1
                    + self.bt_devices.iter().filter(|d| d.connected).count()
                    + self.usb_devices.len()
                    + self.jack_devices.len();
                let max_scroll = ((count as f32 * 42.0) - 180.0).max(0.0);
                self.dev_scroll = (self.dev_scroll + step).clamp(0.0, max_scroll);
                (true, None)
            }
            _ => {
                let next = self.cycle_panel(delta < 0);
                (true, Some(next))
            }
        }
    }

    pub fn on_key_down(&mut self, vk: u16) -> (bool, Option<UiAction>) {
        if !self.expanded || self.is_text_input_active() {
            return (false, None);
        }
        match vk {
            0x25 => {
                // VK_LEFT
                let next = self.cycle_panel(false);
                (true, Some(UiAction::PanelChanged(next)))
            }
            0x27 => {
                // VK_RIGHT
                let next = self.cycle_panel(true);
                (true, Some(UiAction::PanelChanged(next)))
            }
            0x1B => {
                // VK_ESCAPE
                if matches!(self.view, ViewMode::WifiSub | ViewMode::BluetoothSub) {
                    self.open_view(ViewMode::Panel(PanelKind::CommandCenter));
                    (true, Some(UiAction::BackToCommandCenter))
                } else {
                    self.set_expanded(false);
                    (true, Some(UiAction::Collapse))
                }
            }
            _ => (false, None),
        }
    }

    pub fn on_char(&mut self, ch: char) -> (bool, Option<UiAction>) {
        if !self.is_text_input_active() {
            return (false, None);
        }
        match ch {
            '\r' | '\n' => {
                if let Some(ssid) = self.wifi_ask_pw.clone() {
                    if self.wifi_password.len() < 8 {
                        self.wifi_error = Some("Passwords are 8 to 63 characters.".to_string());
                        return (true, None);
                    }
                    self.wifi_busy = Some(ssid.clone());
                    self.wifi_error = None;
                    let pw = Some(self.wifi_password.clone());
                    return (true, Some(UiAction::WifiConnect { ssid, password: pw }));
                }
                (false, None)
            }
            '\x08' => {
                self.wifi_password.pop();
                self.wifi_error = None;
                (true, None)
            }
            '\x1b' => {
                self.wifi_ask_pw = None;
                self.wifi_password.clear();
                self.wifi_error = None;
                (true, None)
            }
            c if !c.is_control() && self.wifi_password.len() < 63 => {
                self.wifi_password.push(c);
                self.wifi_error = None;
                (true, None)
            }
            _ => (false, None),
        }
    }

    fn calendar_panel_height(&self) -> f32 {
        112.0
            + calendar_rows(
                self.cal_year,
                self.cal_month,
                self.settings.calendar_monday_first,
            ) as f32
                * 30.0
    }

    fn target_dims(&self) -> (f32, f32, f32, f32) {
        let clock_24h_trim = if self.settings.time_format_24h {
            16.0
        } else {
            0.0
        };
        if self.expanded {
            let (w, h, r) = match self.view {
                ViewMode::Panel(PanelKind::CommandCenter) => (CC_WIDTH, CC_HEIGHT, CC_RADIUS),
                ViewMode::Panel(PanelKind::Calendar) => {
                    (CAL_WIDTH, self.calendar_panel_height(), CAL_RADIUS)
                }
                ViewMode::Panel(PanelKind::System) => (SYS_WIDTH, SYS_HEIGHT, SYS_RADIUS),
                ViewMode::Panel(PanelKind::Devices) => (DEV_WIDTH, DEV_HEIGHT, DEV_RADIUS),
                ViewMode::Panel(PanelKind::Media) => (MEDIA_WIDTH, MEDIA_HEIGHT, MEDIA_RADIUS),
                ViewMode::WifiSub | ViewMode::BluetoothSub => (SUB_WIDTH, SUB_HEIGHT, SUB_RADIUS),
                ViewMode::AgentSessions => {
                    let rows = self
                        .agents
                        .sessions()
                        .len()
                        .clamp(1, AGENT_SESSIONS_MAX_ROWS);
                    let h = COLLAPSED_HEIGHT
                        + AGENT_SESSIONS_CHROME
                        + rows as f32 * AGENT_SESSION_ROW_HEIGHT;
                    (AGENT_SESSIONS_WIDTH, h, AGENT_SESSIONS_RADIUS)
                }
            };
            (w, h, r, 1.0)
        } else if self.hovered {
            let side_w = |left_side: bool| -> f32 {
                let ws = self.visible_widgets(left_side);
                if ws.is_empty() {
                    0.0
                } else {
                    ws.iter().map(|&w| self.widget_width(w)).sum::<f32>()
                        + 8.0 * (ws.len().saturating_sub(1)) as f32
                        + 16.0
                }
            };
            let max_side_w = side_w(true).max(side_w(false));
            let hover_w = if max_side_w > 0.0 {
                (max_side_w * 2.0 + 118.0 - clock_24h_trim).clamp(210.0, 380.0)
            } else {
                COLLAPSED_HOVER_WIDTH - clock_24h_trim
            };
            (hover_w, COLLAPSED_HEIGHT, COLLAPSED_RADIUS, 1.0)
        } else if let Some(agent) = self.active_agent() {
            let alpha = if agent.state.is_toast() {
                1.0
            } else {
                self.palette.collapsed_alpha
            };
            (
                COLLAPSED_AGENT_WIDTH,
                COLLAPSED_HEIGHT,
                COLLAPSED_RADIUS,
                alpha,
            )
        } else if self.settings.music_enabled
            && self.settings.music_compact_notch
            && self.media.is_playing
        {
            (
                COLLAPSED_MEDIA_WIDTH - clock_24h_trim,
                COLLAPSED_HEIGHT,
                COLLAPSED_RADIUS,
                self.palette.collapsed_alpha,
            )
        } else if self.timer_running {
            (
                COLLAPSED_TIMER_WIDTH - clock_24h_trim,
                COLLAPSED_HEIGHT,
                COLLAPSED_RADIUS,
                self.palette.collapsed_alpha,
            )
        } else {
            (
                COLLAPSED_WIDTH - clock_24h_trim,
                COLLAPSED_HEIGHT,
                COLLAPSED_RADIUS,
                self.palette.collapsed_alpha,
            )
        }
    }

    fn apply_targets(&mut self) {
        let (w, h, r, alpha) = self.target_dims();
        self.width.set_target(w);
        self.height.set_target(h);
        self.radius.set_target(r);
        self.bg_alpha.set_target(alpha);
        self.expand_t
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        self.hover_t.set_target(if !self.expanded && self.hovered {
            1.0
        } else {
            0.0
        });
        self.slide_y.set_target(if self.should_be_visible() {
            0.0
        } else {
            HIDDEN_SLIDE_Y
        });
    }

    pub fn is_animating(&self) -> bool {
        !self.width.is_settled()
            || !self.height.is_settled()
            || !self.radius.is_settled()
            || !self.bg_alpha.is_settled()
            || !self.expand_t.is_settled()
            || !self.hover_t.is_settled()
            || !self.slide_y.is_settled()
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let mut active = false;
        active |= self.width.step(dt_secs);
        active |= self.height.step(dt_secs);
        active |= self.radius.step(dt_secs);
        active |= self.bg_alpha.step(dt_secs);
        active |= self.expand_t.step(dt_secs);
        active |= self.hover_t.step(dt_secs);
        active |= self.slide_y.step(dt_secs);

        let blend = (dt_secs * 18.0).clamp(0.0, 1.0);
        for i in 0..5 {
            self.vis_bars[i] += (self.vis_target[i] - self.vis_bars[i]) * blend;
        }
        if self.active_agent().is_some_and(|a| a.state.is_live()) {
            self.agent_phase = (self.agent_phase + dt_secs) % 3600.0;
        }
        active
    }

    pub fn notch_span_dip(&self) -> (f32, f32, f32, f32, f32) {
        let pill_w = self.width.value().max(1.0);
        let h = self.height.value().max(1.0);
        let pill_left = (WINDOW_WIDTH_DIP - pill_w) * 0.5;
        let pill_right = pill_left + pill_w;
        (
            pill_left - FLARE_WIDTH_DIP,
            pill_left,
            pill_right,
            pill_right + FLARE_WIDTH_DIP,
            h,
        )
    }

    /// Union of the current animated span and target span so clicks inside an
    /// expanding or switching panel are never treated as outside clicks.
    pub fn target_notch_span_dip(&self) -> (f32, f32, f32, f32, f32) {
        let (tw, th, _, _) = self.target_dims();
        let pill_w = self.width.value().max(tw).max(1.0);
        let h = self.height.value().max(th).max(1.0);
        let pill_left = (WINDOW_WIDTH_DIP - pill_w) * 0.5;
        let pill_right = pill_left + pill_w;
        (
            pill_left - FLARE_WIDTH_DIP,
            pill_left,
            pill_right,
            pill_right + FLARE_WIDTH_DIP,
            h,
        )
    }

    pub fn hit_test_dip(&self, x: f32, y: f32) -> bool {
        if self.is_hidden() {
            return false;
        }
        let slide = self.slide_y.value();
        let (x0, lx, rx, x1, h) = self.notch_span_dip();
        let vis_h = (h + slide).max(0.0);
        if y < 0.0 || y > vis_h {
            return false;
        }
        if y < FLARE_WIDTH_DIP + slide {
            x >= x0 && x <= x1
        } else {
            x >= lx && x <= rx
        }
    }

    pub fn settled_region_px(&self, dpi_scale: f32) -> (i32, i32, i32, i32) {
        if self.is_hidden() {
            return (0, 0, 0, 0);
        }
        let scale = dpi_scale.max(0.5);
        let (x0, _, _, x1, h) = self.notch_span_dip();
        let left = ((x0 - SETTLED_MARGIN_X_DIP) * scale).floor() as i32;
        let right = ((x1 + SETTLED_MARGIN_X_DIP) * scale).ceil() as i32;
        let bottom =
            ((h + self.slide_y.value() + SETTLED_MARGIN_BOTTOM_DIP).max(0.0) * scale).ceil() as i32;
        clamp_region(left, right, bottom, scale)
    }

    pub fn animation_region_px(&self, dpi_scale: f32) -> (i32, i32, i32, i32) {
        let scale = dpi_scale.max(0.5);
        let (cur_x0, _, _, cur_x1, cur_h) = self.notch_span_dip();
        let (tgt_w, tgt_h, _, _) = self.target_dims();
        let tgt_pill_l = (WINDOW_WIDTH_DIP - tgt_w) * 0.5;
        let tgt_x0 = tgt_pill_l - FLARE_WIDTH_DIP;
        let tgt_x1 = tgt_pill_l + tgt_w + FLARE_WIDTH_DIP;

        let left = ((cur_x0.min(tgt_x0) - ANIM_MARGIN_DIP) * scale).floor() as i32;
        let right = ((cur_x1.max(tgt_x1) + ANIM_MARGIN_DIP) * scale).ceil() as i32;
        let bottom = ((cur_h.max(tgt_h) + ANIM_MARGIN_DIP) * scale).ceil() as i32;
        clamp_region(left, right, bottom, scale)
    }

    fn hit_boxes(&self) -> Vec<HitBox> {
        let (_, lx, rx, _, h) = self.notch_span_dip();
        let mut boxes = Vec::new();
        if !self.expanded {
            if self.hovered && self.hover_t.value() > 0.3 {
                for (w, rect) in self.widget_rects(lx, rx) {
                    boxes.push(HitBox {
                        id: HitId::StatusWidget(w),
                        rect,
                    });
                }
            }
            boxes.push(HitBox {
                id: HitId::PillBody,
                rect: D2D_RECT_F {
                    left: lx,
                    top: 0.0,
                    right: rx,
                    bottom: h,
                },
            });
            return boxes;
        }

        let cx = (lx + rx) * 0.5;
        let cl = lx + 16.0;
        let cr = rx - 16.0;

        // Shared top status bar (except subviews which show < Back header).
        // Push navigation controls before status widgets so chevrons always win hit-testing.
        if !matches!(
            self.view,
            ViewMode::WifiSub | ViewMode::BluetoothSub | ViewMode::AgentSessions
        ) {
            boxes.push(HitBox {
                id: HitId::PrevPanel,
                rect: D2D_RECT_F {
                    left: cx - 68.0,
                    top: 4.0,
                    right: cx - 40.0,
                    bottom: 32.0,
                },
            });
            boxes.push(HitBox {
                id: HitId::NextPanel,
                rect: D2D_RECT_F {
                    left: cx + 40.0,
                    top: 4.0,
                    right: cx + 68.0,
                    bottom: 32.0,
                },
            });
            boxes.push(HitBox {
                id: HitId::TopCenter,
                rect: D2D_RECT_F {
                    left: cx - 40.0,
                    top: 2.0,
                    right: cx + 40.0,
                    bottom: 34.0,
                },
            });
            for (w, rect) in self.widget_rects(lx, rx) {
                boxes.push(HitBox {
                    id: HitId::StatusWidget(w),
                    rect,
                });
            }

            if let ViewMode::Panel(active_panel) = self.view {
                let enabled = self.settings.enabled_panels();
                if enabled.len() > 1 {
                    let total_w: f32 = enabled
                        .iter()
                        .map(|&p| if p == active_panel { 22.0 } else { 18.0 })
                        .sum();
                    let mut x = cx - total_w * 0.5;
                    for p in enabled {
                        let w = if p == active_panel { 22.0 } else { 18.0 };
                        boxes.push(HitBox {
                            id: HitId::PanelDot(p),
                            rect: D2D_RECT_F {
                                left: x,
                                top: h - 18.0,
                                right: x + w,
                                bottom: h - 2.0,
                            },
                        });
                        x += w;
                    }
                }
            }
        }

        match self.view {
            ViewMode::Panel(PanelKind::CommandCenter) => {
                let cc_l = lx + 14.0;
                let cc_r = rx - 14.0;
                let gap = 10.0;
                let tile_h = 34.0;
                let tile_w = (cc_r - cc_l - gap) * 0.5;
                let y0 = 46.0;
                let y1 = y0 + tile_h + gap;

                boxes.push(HitBox {
                    id: HitId::WifiArrow,
                    rect: D2D_RECT_F {
                        left: cc_l + tile_w - 26.0,
                        top: y0,
                        right: cc_l + tile_w,
                        bottom: y0 + tile_h,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::WifiToggle,
                    rect: D2D_RECT_F {
                        left: cc_l,
                        top: y0,
                        right: cc_l + tile_w - 26.0,
                        bottom: y0 + tile_h,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::DevicesTile,
                    rect: D2D_RECT_F {
                        left: cc_l + tile_w + gap,
                        top: y0,
                        right: cc_r,
                        bottom: y0 + tile_h,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::BtArrow,
                    rect: D2D_RECT_F {
                        left: cc_l + tile_w - 26.0,
                        top: y1,
                        right: cc_l + tile_w,
                        bottom: y1 + tile_h,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::BtToggle,
                    rect: D2D_RECT_F {
                        left: cc_l,
                        top: y1,
                        right: cc_l + tile_w - 26.0,
                        bottom: y1 + tile_h,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::NotchModeTile,
                    rect: D2D_RECT_F {
                        left: cc_l + tile_w + gap,
                        top: y1,
                        right: cc_r,
                        bottom: y1 + tile_h,
                    },
                });

                let cy_row = 148.0;
                let r_btn = 16.0;
                let ids = [
                    HitId::CircleDnd,
                    HitId::CircleBatterySaver,
                    HitId::CircleTray,
                    HitId::CircleNotifications,
                    HitId::CircleSettings,
                    HitId::CircleRestart,
                ];
                let step = (cc_r - cc_l - r_btn * 2.0) / 5.0;
                for (i, id) in ids.iter().enumerate() {
                    let bx = cc_l + r_btn + step * i as f32;
                    boxes.push(HitBox {
                        id: id.clone(),
                        rect: D2D_RECT_F {
                            left: bx - r_btn,
                            top: cy_row - r_btn,
                            right: bx + r_btn,
                            bottom: cy_row + r_btn,
                        },
                    });
                }

                let track_l = cc_l + 90.0;
                let track_r = cc_r - 36.0;
                boxes.push(HitBox {
                    id: HitId::VolumeIcon,
                    rect: D2D_RECT_F {
                        left: cc_l - 2.0,
                        top: 172.0,
                        right: cc_l + 20.0,
                        bottom: 192.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::VolumeSlider,
                    rect: D2D_RECT_F {
                        left: track_l - 4.0,
                        top: 172.0,
                        right: track_r + 4.0,
                        bottom: 192.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::BrightnessSlider,
                    rect: D2D_RECT_F {
                        left: track_l - 4.0,
                        top: 194.0,
                        right: track_r + 4.0,
                        bottom: 214.0,
                    },
                });
            }
            ViewMode::Panel(PanelKind::Calendar) => {
                let div_x = lx + 240.0;
                if (self.cal_year, self.cal_month) != (self.today.0, self.today.1) {
                    boxes.push(HitBox {
                        id: HitId::CalToday,
                        rect: D2D_RECT_F {
                            left: div_x - 98.0,
                            top: 52.0,
                            right: div_x - 54.0,
                            bottom: 72.0,
                        },
                    });
                }
                boxes.push(HitBox {
                    id: HitId::CalPrevMonth,
                    rect: D2D_RECT_F {
                        left: div_x - 52.0,
                        top: 49.0,
                        right: div_x - 30.0,
                        bottom: 75.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::CalNextMonth,
                    rect: D2D_RECT_F {
                        left: div_x - 28.0,
                        top: 49.0,
                        right: div_x - 6.0,
                        bottom: 75.0,
                    },
                });
                let rc = (div_x + rx - 10.0) * 0.5;
                boxes.push(HitBox {
                    id: HitId::TimerToggle,
                    rect: D2D_RECT_F {
                        left: rc - 66.0,
                        top: 146.0,
                        right: rc + 44.0,
                        bottom: 190.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::TimerReset,
                    rect: D2D_RECT_F {
                        left: rc + 52.0,
                        top: 150.0,
                        right: rc + 88.0,
                        bottom: 186.0,
                    },
                });
                let pw = 44.0;
                let pgap = 6.0;
                let px0 = rc - (pw * 4.0 + pgap * 3.0) * 0.5;
                for (i, &mins) in TIMER_PRESETS_MIN.iter().enumerate() {
                    let x0 = px0 + i as f32 * (pw + pgap);
                    boxes.push(HitBox {
                        id: HitId::TimerPreset(mins),
                        rect: D2D_RECT_F {
                            left: x0,
                            top: 204.0,
                            right: x0 + pw,
                            bottom: 232.0,
                        },
                    });
                }
            }
            ViewMode::Panel(PanelKind::Media) => {
                let ml = lx + 14.0;
                let mr = rx - 14.0;
                boxes.push(HitBox {
                    id: HitId::MediaSeekBar,
                    rect: D2D_RECT_F {
                        left: ml,
                        top: 88.0,
                        right: mr,
                        bottom: 104.0,
                    },
                });
                let my = 115.0;
                boxes.push(HitBox {
                    id: HitId::MediaPrev,
                    rect: D2D_RECT_F {
                        left: cx - 54.0,
                        top: my - 14.0,
                        right: cx - 22.0,
                        bottom: my + 14.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::MediaPlayPause,
                    rect: D2D_RECT_F {
                        left: cx - 16.0,
                        top: my - 16.0,
                        right: cx + 16.0,
                        bottom: my + 16.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::MediaNext,
                    rect: D2D_RECT_F {
                        left: cx + 22.0,
                        top: my - 14.0,
                        right: cx + 54.0,
                        bottom: my + 14.0,
                    },
                });
            }
            ViewMode::WifiSub => {
                boxes.push(HitBox {
                    id: HitId::SubBack,
                    rect: D2D_RECT_F {
                        left: cl - 4.0,
                        top: 10.0,
                        right: cl + 28.0,
                        bottom: 38.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubScan,
                    rect: D2D_RECT_F {
                        left: cr - 78.0,
                        top: 12.0,
                        right: cr - 50.0,
                        bottom: 36.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubRadioToggle,
                    rect: D2D_RECT_F {
                        left: cr - 42.0,
                        top: 12.0,
                        right: cr,
                        bottom: 36.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubFooterSettings,
                    rect: D2D_RECT_F {
                        left: cl,
                        top: SUB_HEIGHT - 30.0,
                        right: cr,
                        bottom: SUB_HEIGHT - 6.0,
                    },
                });

                if self.wifi.enabled {
                    let list_top = 48.0;
                    let list_bottom = SUB_HEIGHT - 34.0;
                    let mut y = list_top - self.wifi_scroll;
                    for (idx, net) in self.wifi_list.networks.iter().enumerate() {
                        let is_sel = self.wifi_selected.as_deref() == Some(&net.ssid);
                        let asking_pw = self.wifi_ask_pw.as_deref() == Some(&net.ssid);
                        let row_h = if asking_pw {
                            104.0
                        } else if is_sel {
                            74.0
                        } else {
                            38.0
                        };
                        if y + row_h >= list_top && y <= list_bottom {
                            let row_r = D2D_RECT_F {
                                left: cl,
                                top: y.max(list_top),
                                right: cr,
                                bottom: (y + 38.0).min(list_bottom),
                            };
                            boxes.push(HitBox {
                                id: HitId::WifiRow(idx),
                                rect: row_r,
                            });
                            if asking_pw {
                                let by = y + 72.0;
                                if by + 24.0 <= list_bottom && by >= list_top {
                                    boxes.push(HitBox {
                                        id: HitId::WifiPasswordSubmit,
                                        rect: D2D_RECT_F {
                                            left: cr - 122.0,
                                            top: by,
                                            right: cr - 58.0,
                                            bottom: by + 24.0,
                                        },
                                    });
                                    boxes.push(HitBox {
                                        id: HitId::WifiPasswordCancel,
                                        rect: D2D_RECT_F {
                                            left: cr - 52.0,
                                            top: by,
                                            right: cr - 8.0,
                                            bottom: by + 24.0,
                                        },
                                    });
                                }
                            } else if is_sel {
                                let by = y + 42.0;
                                if by + 24.0 <= list_bottom && by >= list_top {
                                    if net.connected {
                                        boxes.push(HitBox {
                                            id: HitId::WifiDisconnectBtn,
                                            rect: D2D_RECT_F {
                                                left: cl + 10.0,
                                                top: by,
                                                right: cl + 96.0,
                                                bottom: by + 24.0,
                                            },
                                        });
                                    } else {
                                        boxes.push(HitBox {
                                            id: HitId::WifiConnectBtn(idx),
                                            rect: D2D_RECT_F {
                                                left: cl + 10.0,
                                                top: by,
                                                right: cl + 86.0,
                                                bottom: by + 24.0,
                                            },
                                        });
                                    }
                                    if net.saved {
                                        boxes.push(HitBox {
                                            id: HitId::WifiForgetBtn(idx),
                                            rect: D2D_RECT_F {
                                                left: cr - 72.0,
                                                top: by,
                                                right: cr - 10.0,
                                                bottom: by + 24.0,
                                            },
                                        });
                                    }
                                }
                            }
                        }
                        y += row_h + 3.0;
                    }
                }
            }
            ViewMode::BluetoothSub => {
                boxes.push(HitBox {
                    id: HitId::SubBack,
                    rect: D2D_RECT_F {
                        left: cl - 4.0,
                        top: 10.0,
                        right: cl + 28.0,
                        bottom: 38.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubScan,
                    rect: D2D_RECT_F {
                        left: cr - 78.0,
                        top: 12.0,
                        right: cr - 50.0,
                        bottom: 36.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubRadioToggle,
                    rect: D2D_RECT_F {
                        left: cr - 42.0,
                        top: 12.0,
                        right: cr,
                        bottom: 36.0,
                    },
                });
                boxes.push(HitBox {
                    id: HitId::SubFooterSettings,
                    rect: D2D_RECT_F {
                        left: cl,
                        top: SUB_HEIGHT - 30.0,
                        right: cr,
                        bottom: SUB_HEIGHT - 6.0,
                    },
                });

                if self.bluetooth_on {
                    let list_top = 48.0;
                    let list_bottom = SUB_HEIGHT - 34.0;
                    let mut y = list_top - self.bt_scroll;
                    for (idx, dev) in self.bt_devices.iter().enumerate() {
                        let is_sel = self.bt_selected.as_deref() == Some(&dev.id);
                        let row_h = if is_sel { 74.0 } else { 40.0 };
                        if y + row_h >= list_top && y <= list_bottom {
                            boxes.push(HitBox {
                                id: HitId::BtRow(idx),
                                rect: D2D_RECT_F {
                                    left: cl,
                                    top: y.max(list_top),
                                    right: cr,
                                    bottom: (y + 40.0).min(list_bottom),
                                },
                            });
                            if is_sel {
                                let by = y + 43.0;
                                if by + 24.0 <= list_bottom && by >= list_top {
                                    if dev.can_connect {
                                        boxes.push(HitBox {
                                            id: HitId::BtConnectBtn(idx),
                                            rect: D2D_RECT_F {
                                                left: cl + 10.0,
                                                top: by,
                                                right: cl + 96.0,
                                                bottom: by + 24.0,
                                            },
                                        });
                                    }
                                    boxes.push(HitBox {
                                        id: HitId::BtForgetBtn(idx),
                                        rect: D2D_RECT_F {
                                            left: cr - 72.0,
                                            top: by,
                                            right: cr - 10.0,
                                            bottom: by + 24.0,
                                        },
                                    });
                                }
                            }
                        }
                        y += row_h + 3.0;
                    }
                }
            }
            ViewMode::AgentSessions => {
                boxes.push(HitBox {
                    id: HitId::TopCenter,
                    rect: D2D_RECT_F {
                        left: lx + 12.0,
                        top: 0.0,
                        right: rx - 12.0,
                        bottom: COLLAPSED_HEIGHT,
                    },
                });
                let count = self.agents.sessions().len().min(AGENT_SESSIONS_MAX_ROWS);
                for idx in 0..count {
                    let row_top = 41.0 + idx as f32 * AGENT_SESSION_ROW_HEIGHT;
                    boxes.push(HitBox {
                        id: HitId::AgentSessionDismiss(idx),
                        rect: D2D_RECT_F {
                            left: rx - 30.0,
                            top: row_top + 6.0,
                            right: rx - 6.0,
                            bottom: row_top + AGENT_SESSION_ROW_HEIGHT - 6.0,
                        },
                    });
                }
            }
            _ => {}
        }
        boxes
    }

    fn slider_fraction(&self, x: f32) -> f32 {
        let (_, lx, rx, _, _) = self.notch_span_dip();
        let track_l = lx + 14.0 + 90.0;
        let track_r = rx - 14.0 - 36.0;
        ((x - track_l) / (track_r - track_l).max(1.0)).clamp(0.0, 1.0)
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) -> (bool, Option<UiAction>) {
        if let Some(kind) = self.dragging_slider {
            let frac = self.slider_fraction(x);
            let action = match kind {
                SliderKind::Volume => {
                    self.volume = frac;
                    self.is_muted = frac <= 0.001;
                    UiAction::SetVolume((frac * 100.0).round() as u32)
                }
                SliderKind::Brightness => {
                    let pct = (frac * 100.0).round() as u32;
                    self.brightness = pct;
                    UiAction::SetBrightness(pct)
                }
            };
            return (true, Some(action));
        }

        let next_hit = self
            .hit_boxes()
            .into_iter()
            .find(|b| contains(b.rect, x, y))
            .map(|b| b.id);
        let changed = self.hovered_hit != next_hit;
        self.hovered_hit = next_hit;
        (changed, None)
    }

    pub fn on_mouse_down(&mut self, x: f32, y: f32) -> (bool, Option<UiAction>) {
        if !self.expanded || self.view != ViewMode::Panel(PanelKind::CommandCenter) {
            return (false, None);
        }
        let hit = self
            .hit_boxes()
            .into_iter()
            .find(|b| contains(b.rect, x, y))
            .map(|b| b.id);
        match hit {
            Some(HitId::VolumeSlider) => {
                self.dragging_slider = Some(SliderKind::Volume);
                let frac = self.slider_fraction(x);
                self.volume = frac;
                self.is_muted = frac <= 0.001;
                (
                    true,
                    Some(UiAction::SetVolume((frac * 100.0).round() as u32)),
                )
            }
            Some(HitId::BrightnessSlider) => {
                self.dragging_slider = Some(SliderKind::Brightness);
                let pct = (self.slider_fraction(x) * 100.0).round() as u32;
                self.brightness = pct;
                (true, Some(UiAction::SetBrightness(pct)))
            }
            _ => (false, None),
        }
    }

    pub fn on_mouse_up(&mut self, x: f32, y: f32) -> (bool, Option<UiAction>) {
        if self.dragging_slider.take().is_some() {
            return (true, None);
        }
        if !self.hit_test_dip(x, y) {
            return (false, None);
        }
        if !self.expanded {
            let hit = self
                .hit_boxes()
                .into_iter()
                .find(|b| contains(b.rect, x, y))
                .map(|b| b.id);
            if let Some(HitId::StatusWidget(w)) = hit {
                return self.open_panel_for_widget(w);
            }
            if self.active_agent().is_some() {
                self.open_view(ViewMode::AgentSessions);
                return (true, None);
            }
            self.set_expanded(true);
            return (true, None);
        }

        let hit = self
            .hit_boxes()
            .into_iter()
            .find(|b| contains(b.rect, x, y))
            .map(|b| b.id);
        let action = match hit {
            Some(HitId::PrevPanel) => Some(UiAction::PanelChanged(self.cycle_panel(false))),
            Some(HitId::NextPanel) => Some(UiAction::PanelChanged(self.cycle_panel(true))),
            Some(HitId::PanelDot(target)) => {
                self.view = ViewMode::Panel(target);
                if self.settings.remember_panel {
                    self.settings.last_panel = target;
                }
                self.apply_targets();
                Some(UiAction::PanelChanged(target))
            }
            Some(HitId::TopCenter) => {
                self.set_expanded(false);
                Some(UiAction::Collapse)
            }
            Some(HitId::WifiToggle) => {
                let target = !self.wifi.enabled;
                self.wifi.enabled = target;
                if !target {
                    self.wifi.connected = false;
                    self.wifi.ssid = None;
                }
                Some(UiAction::ToggleWifi)
            }
            Some(HitId::WifiArrow) => {
                self.wifi_scroll = 0.0;
                self.open_view(ViewMode::WifiSub);
                self.wifi_scanning = self.wifi.enabled;
                Some(UiAction::OpenWifiPanel)
            }
            Some(HitId::DevicesTile) => {
                self.dev_scroll = 0.0;
                self.open_view(ViewMode::Panel(PanelKind::Devices));
                Some(UiAction::OpenDevicesPanel)
            }
            Some(HitId::BtToggle) => {
                self.bluetooth_on = !self.bluetooth_on;
                Some(UiAction::ToggleBluetooth)
            }
            Some(HitId::BtArrow) => {
                self.bt_scroll = 0.0;
                self.open_view(ViewMode::BluetoothSub);
                Some(UiAction::OpenBluetoothPanel)
            }
            Some(HitId::NotchModeTile) => {
                self.settings.notch_mode = self.settings.notch_mode.cycle();
                self.apply_targets();
                Some(UiAction::CycleNotchMode)
            }
            Some(HitId::CircleDnd) => Some(UiAction::OpenDnd),
            Some(HitId::CircleBatterySaver) => Some(UiAction::OpenBatterySaver),
            Some(HitId::CircleTray) => Some(UiAction::OpenSystemTray),
            Some(HitId::CircleNotifications) => Some(UiAction::OpenNotifications),
            Some(HitId::CircleSettings) => Some(UiAction::OpenBloomSettings),
            Some(HitId::CircleRestart) => Some(UiAction::RestartApp),
            Some(HitId::VolumeIcon) => {
                self.is_muted = !self.is_muted;
                Some(UiAction::ToggleMute)
            }
            Some(HitId::CalPrevMonth) => {
                if self.cal_month == 1 {
                    self.cal_month = 12;
                    self.cal_year -= 1;
                } else {
                    self.cal_month -= 1;
                }
                return (true, None);
            }
            Some(HitId::CalNextMonth) => {
                if self.cal_month == 12 {
                    self.cal_month = 1;
                    self.cal_year += 1;
                } else {
                    self.cal_month += 1;
                }
                return (true, None);
            }
            Some(HitId::CalToday) => {
                self.cal_year = self.today.0;
                self.cal_month = self.today.1;
                return (true, None);
            }
            Some(HitId::TimerToggle) => {
                if self.timer_remaining_secs == 0 {
                    self.timer_remaining_secs = self.timer_preset_min * 60;
                }
                self.timer_running = !self.timer_running;
                Some(UiAction::TimerToggle)
            }
            Some(HitId::TimerReset) => {
                self.timer_running = false;
                self.timer_remaining_secs = self.timer_preset_min * 60;
                Some(UiAction::TimerReset)
            }
            Some(HitId::TimerPreset(mins)) => {
                self.timer_preset_min = mins;
                self.timer_running = false;
                self.timer_remaining_secs = mins * 60;
                Some(UiAction::TimerPreset(mins))
            }
            Some(HitId::MediaPrev) => Some(UiAction::MediaPrev),
            Some(HitId::MediaPlayPause) => Some(UiAction::MediaPlayPause),
            Some(HitId::MediaNext) => Some(UiAction::MediaNext),
            Some(HitId::MediaSeekBar) if self.media.duration_ms > 0 => {
                let (_, lx, rx, _, _) = self.notch_span_dip();
                let frac = ((x - (lx + 16.0)) / ((rx - lx) - 32.0).max(1.0)).clamp(0.0, 1.0);
                let target_ms = (frac * self.media.duration_ms as f32) as i64;
                self.media.position_ms = target_ms;
                Some(UiAction::MediaSeek(target_ms))
            }
            Some(HitId::SubBack) => {
                self.open_view(ViewMode::Panel(PanelKind::CommandCenter));
                Some(UiAction::BackToCommandCenter)
            }
            Some(HitId::SubScan) => match self.view {
                ViewMode::WifiSub => {
                    self.wifi_scanning = true;
                    Some(UiAction::WifiScan)
                }
                ViewMode::BluetoothSub => Some(UiAction::BtRefresh),
                _ => None,
            },
            Some(HitId::SubRadioToggle) => match self.view {
                ViewMode::WifiSub => {
                    self.wifi.enabled = !self.wifi.enabled;
                    Some(UiAction::ToggleWifi)
                }
                ViewMode::BluetoothSub => {
                    self.bluetooth_on = !self.bluetooth_on;
                    Some(UiAction::ToggleBluetooth)
                }
                _ => None,
            },
            Some(HitId::SubFooterSettings) => match self.view {
                ViewMode::WifiSub => Some(UiAction::OpenWifiSettings),
                ViewMode::BluetoothSub => Some(UiAction::OpenBluetoothSettings),
                _ => None,
            },
            Some(HitId::WifiRow(idx)) => {
                if let Some(net) = self.wifi_list.networks.get(idx) {
                    if self.wifi_selected.as_deref() == Some(&net.ssid) {
                        self.wifi_selected = None;
                        self.wifi_ask_pw = None;
                        self.wifi_password.clear();
                    } else {
                        self.wifi_selected = Some(net.ssid.clone());
                        self.wifi_ask_pw = None;
                        self.wifi_password.clear();
                        self.wifi_error = None;
                    }
                    return (true, None);
                }
                None
            }
            Some(HitId::WifiConnectBtn(idx)) => {
                if let Some(net) = self.wifi_list.networks.get(idx).cloned() {
                    let is_personal = matches!(net.security, "wpa" | "wpa2" | "wpa3");
                    if !net.saved && is_personal {
                        self.wifi_ask_pw = Some(net.ssid);
                        self.wifi_password.clear();
                        self.wifi_error = None;
                        return (true, None);
                    }
                    if !net.saved && net.security != "open" && net.security != "owe" {
                        return (true, Some(UiAction::OpenWifiSettings));
                    }
                    self.wifi_busy = Some(net.ssid.clone());
                    self.wifi_error = None;
                    return (
                        true,
                        Some(UiAction::WifiConnect {
                            ssid: net.ssid,
                            password: None,
                        }),
                    );
                }
                None
            }
            Some(HitId::WifiDisconnectBtn) => {
                self.wifi_selected = None;
                Some(UiAction::WifiDisconnect)
            }
            Some(HitId::WifiForgetBtn(idx)) => {
                let ssid = self.wifi_list.networks.get(idx).map(|n| n.ssid.clone());
                self.wifi_selected = None;
                ssid.map(UiAction::WifiForget)
            }
            Some(HitId::WifiPasswordSubmit) => {
                if let Some(ssid) = self.wifi_ask_pw.clone() {
                    if self.wifi_password.len() < 8 {
                        self.wifi_error = Some("Passwords are 8 to 63 characters.".to_string());
                        return (true, None);
                    }
                    self.wifi_busy = Some(ssid.clone());
                    self.wifi_error = None;
                    let pw = Some(self.wifi_password.clone());
                    return (true, Some(UiAction::WifiConnect { ssid, password: pw }));
                }
                None
            }
            Some(HitId::WifiPasswordCancel) => {
                self.wifi_ask_pw = None;
                self.wifi_password.clear();
                self.wifi_error = None;
                return (true, None);
            }
            Some(HitId::BtRow(idx)) => {
                if let Some(dev) = self.bt_devices.get(idx) {
                    if self.bt_selected.as_deref() == Some(&dev.id) {
                        self.bt_selected = None;
                    } else {
                        self.bt_selected = Some(dev.id.clone());
                        self.bt_error = None;
                    }
                    return (true, None);
                }
                None
            }
            Some(HitId::BtConnectBtn(idx)) => {
                if let Some(dev) = self.bt_devices.get(idx).cloned() {
                    self.bt_busy = Some(dev.id.clone());
                    self.bt_error = None;
                    return (
                        true,
                        Some(UiAction::BtSetConnected {
                            id: dev.id,
                            connected: !dev.connected,
                        }),
                    );
                }
                None
            }
            Some(HitId::BtForgetBtn(idx)) => {
                if let Some(dev) = self.bt_devices.get(idx).cloned() {
                    self.bt_selected = None;
                    return (true, Some(UiAction::BtUnpair(dev.id)));
                }
                None
            }
            Some(HitId::AgentSessionDismiss(idx)) => {
                self.agents.dismiss_session(idx);
                if self.agents.sessions().is_empty() {
                    self.set_expanded(false);
                } else {
                    self.apply_targets();
                }
                return (true, None);
            }
            Some(HitId::StatusWidget(w)) => {
                return self.open_panel_for_widget(w);
            }
            _ => None,
        };
        (action.is_some(), action)
    }

    fn open_panel_for_widget(&mut self, widget: StatusWidget) -> (bool, Option<UiAction>) {
        match widget {
            StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk | StatusWidget::Net => {
                if self.settings.system_enabled {
                    self.open_view(ViewMode::Panel(PanelKind::System));
                    (true, Some(UiAction::OpenSystemPanel))
                } else {
                    self.set_expanded(true);
                    (true, None)
                }
            }
            StatusWidget::Battery => {
                if self.settings.devices_enabled {
                    self.dev_scroll = 0.0;
                    self.open_view(ViewMode::Panel(PanelKind::Devices));
                    (true, Some(UiAction::OpenDevicesPanel))
                } else {
                    self.set_expanded(true);
                    (true, None)
                }
            }
            StatusWidget::Weather => {
                self.set_expanded(true);
                (true, None)
            }
        }
    }

    pub fn draw(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        album_art: Option<&ID2D1Bitmap1>,
    ) -> Result<()> {
        unsafe {
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let slide = self.slide_y.value();
            let (x0, lx, rx, x1, h) = self.notch_span_dip();
            if h + slide <= 0.5 {
                return Ok(());
            }

            let pill_w = rx - lx;
            let radius = self.radius.value().max(1.0);
            let bg_alpha = self.bg_alpha.value().clamp(0.0, 1.0);
            let expand_t = self.expand_t.value().clamp(0.0, 1.0);

            let closed_path = build_notch_path(factory, x0, pill_w, h, radius, true)?;
            let open_path = build_notch_path(factory, x0, pill_w, h, radius, false)?;

            let screen_clip = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: WINDOW_WIDTH_DIP,
                bottom: WINDOW_HEIGHT_DIP,
            };
            ctx.PushAxisAlignedClip(&screen_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            for (y_off, stroke_w, alpha) in [(2.6f32, 4.5f32, 0.06f32), (1.3, 2.2, 0.11)] {
                let s_brush = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: alpha,
                    },
                    None,
                )?;
                ctx.SetTransform(&Matrix3x2::translation(0.0, slide + y_off));
                ctx.DrawGeometry(&open_path, &s_brush, stroke_w, None);
            }
            ctx.SetTransform(&Matrix3x2::translation(0.0, slide));

            let (br, bg, bb) = self.palette.bg_rgb;
            let fill_brush = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: br,
                    g: bg,
                    b: bb,
                    a: bg_alpha,
                },
                None,
            )?;
            ctx.FillGeometry(&closed_path, &fill_brush, None);

            if self.settings.edge_shine_enabled {
                draw_specular_rim(
                    ctx,
                    &closed_path,
                    &open_path,
                    (x0, x1, h),
                    self.palette.rim_light,
                    if self.hovered { 1.0 } else { 0.0 },
                )?;
            }

            let content_clip = D2D_RECT_F {
                left: lx + 1.0,
                top: 0.0,
                right: rx - 1.0,
                bottom: (h - 1.0).max(1.0),
            };
            ctx.PushAxisAlignedClip(&content_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            let collapsed_alpha = (1.0 - expand_t * 2.5).clamp(0.0, 1.0);
            if collapsed_alpha > 0.02 {
                self.draw_collapsed(factory, ctx, tf, (lx, rx), collapsed_alpha, album_art)?;
            }

            let expanded_alpha = ((expand_t - 0.15) / 0.85).clamp(0.0, 1.0);
            if expanded_alpha > 0.02 {
                match self.view {
                    ViewMode::WifiSub => {
                        self.draw_wifi_sub(factory, ctx, tf, (lx, rx), expanded_alpha)?;
                    }
                    ViewMode::BluetoothSub => {
                        self.draw_bluetooth_sub(factory, ctx, tf, (lx, rx), expanded_alpha)?;
                    }
                    ViewMode::AgentSessions => {
                        self.draw_agent_sessions(factory, ctx, tf, (lx, rx), expanded_alpha)?;
                    }
                    ViewMode::Panel(panel) => {
                        self.draw_top_bar(factory, ctx, tf, (lx, rx), expanded_alpha)?;
                        match panel {
                            PanelKind::CommandCenter => self.draw_command_center(
                                factory,
                                ctx,
                                tf,
                                (lx, rx),
                                expanded_alpha,
                            )?,
                            PanelKind::Calendar => self.draw_calendar_timer(
                                factory,
                                ctx,
                                tf,
                                (lx, rx),
                                expanded_alpha,
                            )?,
                            PanelKind::System => {
                                self.draw_system_panel(ctx, tf, (lx, rx), expanded_alpha)?;
                            }
                            PanelKind::Devices => {
                                self.draw_devices_panel(
                                    factory,
                                    ctx,
                                    tf,
                                    (lx, rx),
                                    expanded_alpha,
                                )?;
                            }
                            PanelKind::Media => self.draw_media_panel(
                                factory,
                                ctx,
                                tf,
                                (lx, rx),
                                expanded_alpha,
                                album_art,
                            )?,
                        }
                        self.draw_panel_dots(ctx, (lx, rx, h), panel, expanded_alpha)?;
                    }
                }
            }

            ctx.PopAxisAlignedClip();
            ctx.SetTransform(&Matrix3x2::identity());
            ctx.PopAxisAlignedClip();
        }
        Ok(())
    }

    fn draw_collapsed(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
        album_art: Option<&ID2D1Bitmap1>,
    ) -> Result<()> {
        let (lx, rx) = span;
        let bar = D2D_RECT_F {
            left: lx,
            top: 0.0,
            right: rx,
            bottom: COLLAPSED_HEIGHT,
        };
        let hover_t = self.hover_t.value().clamp(0.0, 1.0);
        let compact_alpha = alpha * (1.0 - hover_t);

        unsafe {
            let clock_alpha = if self.active_agent().is_some() && !self.hovered {
                0.0
            } else {
                alpha
            };
            if clock_alpha > 0.02 {
                let fg =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, clock_alpha), None)?;
                let clock = to_utf16(&self.clock_text);
                ctx.DrawText(
                    &clock,
                    &tf.clock,
                    &bar,
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            if hover_t > 0.02 {
                self.draw_status_widgets_row(factory, ctx, tf, span, alpha * hover_t, hover_t)?;
            }

            if let Some(agent) = (compact_alpha > 0.02)
                .then(|| self.active_agent())
                .flatten()
            {
                self.draw_agent_compact_header(factory, ctx, tf, span, agent, compact_alpha)?;
            } else if compact_alpha > 0.02
                && self.settings.music_enabled
                && self.settings.music_compact_notch
                && self.media.is_playing
            {
                let art_r = D2D_RECT_F {
                    left: lx + 12.0,
                    top: 7.0,
                    right: lx + 34.0,
                    bottom: 29.0,
                };
                if let Some(bmp) = album_art {
                    if self.settings.media_compact_glow_enabled {
                        let glow_rgb = self.media_ambience_rgb.unwrap_or((
                            self.palette.accent.r,
                            self.palette.accent.g,
                            self.palette.accent.b,
                        ));
                        let glow_b = ctx.CreateSolidColorBrush(
                            &rgba_c(glow_rgb.0, glow_rgb.1, glow_rgb.2, 0.34 * compact_alpha),
                            None,
                        )?;
                        ctx.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: art_r.left - 3.0,
                                    top: art_r.top - 3.0,
                                    right: art_r.right + 3.0,
                                    bottom: art_r.bottom + 3.0,
                                },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            &glow_b,
                        );
                    }
                    ctx.DrawBitmap(
                        bmp,
                        Some(&art_r),
                        compact_alpha,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                } else {
                    icons::draw_music_note(
                        factory,
                        ctx,
                        lx + 22.0,
                        COLLAPSED_HEIGHT * 0.5,
                        with_alpha(self.palette.accent, compact_alpha),
                    )?;
                }
                if self.settings.visualizer_enabled {
                    self.draw_visualizer_bars(
                        ctx,
                        rx - 36.0,
                        COLLAPSED_HEIGHT * 0.5,
                        15.0,
                        compact_alpha,
                    )?;
                }
            } else if compact_alpha > 0.02 && self.timer_running {
                let mins = self.timer_remaining_secs / 60;
                let secs = self.timer_remaining_secs % 60;
                let t_u16 = to_utf16(&format!("{mins}:{secs:02}"));
                let accent = ctx
                    .CreateSolidColorBrush(&with_alpha(self.palette.accent, compact_alpha), None)?;
                ctx.DrawText(
                    &t_u16,
                    &tf.small_right,
                    &D2D_RECT_F {
                        left: rx - 50.0,
                        top: 0.0,
                        right: rx - 14.0,
                        bottom: COLLAPSED_HEIGHT,
                    },
                    &accent,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    fn agent_status_rgb(state: crate::core::agents::AgentState) -> (f32, f32, f32) {
        match state {
            crate::core::agents::AgentState::Done => AGENT_READY_RGB,
            crate::core::agents::AgentState::Waiting => AGENT_ATTN_RGB,
            crate::core::agents::AgentState::Error => AGENT_ERROR_RGB,
            _ => AGENT_WORKING_RGB,
        }
    }

    fn agent_status_label(agent: &AgentSession) -> &str {
        match agent.state {
            crate::core::agents::AgentState::Done => "Done",
            crate::core::agents::AgentState::Waiting => "Needs input",
            crate::core::agents::AgentState::Error => "Error",
            _ if !agent.message.is_empty() => agent.message.as_str(),
            _ => "Thinking",
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_agent_compact_header(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        agent: &AgentSession,
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cy = COLLAPSED_HEIGHT * 0.5;
        let logo_cx = lx + 26.0;
        let is_working = agent.state.is_live();

        self.draw_agent_logo_animated(
            factory,
            ctx,
            logo_cx,
            cy,
            18.0,
            &agent.agent,
            is_working,
            alpha,
        )?;

        unsafe {
            let count = self.agents.sessions().len();
            if count > 1 && self.view != ViewMode::AgentSessions {
                let (br, bg, bb) = self.palette.bg_rgb;
                let badge_bg = ctx.CreateSolidColorBrush(&rgba_c(br, bg, bb, alpha), None)?;
                let badge_border =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, 0.32 * alpha), None)?;
                let badge_fg =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, alpha), None)?;
                let ell = D2D1_ELLIPSE {
                    point: Vector2 {
                        X: logo_cx + 8.0,
                        Y: cy + 7.0,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                ctx.FillEllipse(&ell, &badge_bg);
                ctx.DrawEllipse(&ell, &badge_border, 1.0, None);
                ctx.DrawText(
                    &to_utf16(&count.to_string()),
                    &tf.cc_sub,
                    &D2D_RECT_F {
                        left: logo_cx + 2.0,
                        top: cy + 1.0,
                        right: logo_cx + 14.0,
                        bottom: cy + 13.0,
                    },
                    &badge_fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let status_label = Self::agent_status_label(agent);
            let label_r = D2D_RECT_F {
                left: lx + 44.0,
                top: 0.0,
                right: rx - 58.0,
                bottom: COLLAPSED_HEIGHT,
            };
            if is_working {
                self.draw_shimmer_text(
                    ctx,
                    &tf.agent_status,
                    status_label,
                    (
                        self.palette.text.r,
                        self.palette.text.g,
                        self.palette.text.b,
                    ),
                    0.78,
                    label_r,
                    alpha,
                )?;
            } else {
                let rgb = Self::agent_status_rgb(agent.state);
                let sb = ctx.CreateSolidColorBrush(&rgba_c(rgb.0, rgb.1, rgb.2, alpha), None)?;
                ctx.DrawText(
                    &to_utf16(status_label),
                    &tf.agent_status,
                    &label_r,
                    &sb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let elapsed = agent.format_elapsed(Instant::now());
            let muted =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.text_muted, alpha), None)?;
            ctx.DrawText(
                &to_utf16(&elapsed),
                &tf.agent_elapsed,
                &D2D_RECT_F {
                    left: rx - 54.0,
                    top: 0.0,
                    right: rx - 16.0,
                    bottom: COLLAPSED_HEIGHT,
                },
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_agent_logo_animated(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        cx: f32,
        cy: f32,
        size: f32,
        kind: &crate::core::agents::AgentKind,
        is_working: bool,
        alpha: f32,
    ) -> Result<()> {
        let (ar, ag, ab) = kind.color();
        let is_opencode = matches!(kind, crate::core::agents::AgentKind::OpenCode);
        let logo_alpha = if is_working && is_opencode {
            // Original CSS: 3s ease-in-out pulse between 0.65 and 1.0
            let wave = 0.5 - 0.5 * (self.agent_phase * std::f32::consts::TAU / 3.0).cos();
            alpha * (1.0 - 0.35 * wave)
        } else {
            alpha
        };

        unsafe {
            if is_working && !is_opencode {
                // Original CSS: 3.6s linear full rotation
                let angle_rad = (self.agent_phase / 3.6).rem_euclid(1.0) * std::f32::consts::TAU;
                let (s, c) = angle_rad.sin_cos();
                let mut prev = Matrix3x2::identity();
                ctx.GetTransform(&mut prev);
                let rot = Matrix3x2 {
                    M11: c,
                    M12: s,
                    M21: -s,
                    M22: c,
                    M31: cx - c * cx + s * cy + prev.M31,
                    M32: cy - s * cx - c * cy + prev.M32,
                };
                ctx.SetTransform(&rot);
                let res = icons::draw_agent_icon(
                    factory,
                    ctx,
                    cx,
                    cy,
                    size,
                    kind,
                    rgba_c(ar, ag, ab, logo_alpha),
                );
                ctx.SetTransform(&prev);
                res?;
            } else {
                icons::draw_agent_icon(
                    factory,
                    ctx,
                    cx,
                    cy,
                    size,
                    kind,
                    rgba_c(ar, ag, ab, logo_alpha),
                )?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_shimmer_text(
        &self,
        ctx: &ID2D1DeviceContext,
        format: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
        text: &str,
        base_rgb: (f32, f32, f32),
        base_dim_alpha: f32,
        rect: D2D_RECT_F,
        alpha: f32,
    ) -> Result<()> {
        // Original CSS: 4.8s period (0..16% rest, 16..66% sweep, 66..100% rest)
        let cycle = (self.agent_phase / 4.8).rem_euclid(1.0);
        let sweep = if cycle < 0.16 {
            1.0
        } else if cycle < 0.66 {
            let u = (cycle - 0.16) / 0.50;
            // Smooth ease-in-out
            1.0 - (u * u * (3.0 - 2.0 * u))
        } else {
            0.0
        };
        // Sweep across the text box from right->left matching background-position 100%->0%
        let p_mid = (sweep * 1.4 - 0.2).clamp(0.02, 0.98);
        let p0 = (p_mid - 0.22).clamp(0.0, p_mid - 0.01);
        let p2 = (p_mid + 0.22).clamp(p_mid + 0.01, 1.0);
        let dim = rgba_c(base_rgb.0, base_rgb.1, base_rgb.2, base_dim_alpha * alpha);
        let bright = with_alpha(self.palette.text, alpha);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: p0,
                color: dim,
            },
            D2D1_GRADIENT_STOP {
                position: p_mid,
                color: bright,
            },
            D2D1_GRADIENT_STOP {
                position: p2,
                color: dim,
            },
        ];
        unsafe {
            let collection = ctx.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let brush = ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 {
                        X: rect.left,
                        Y: rect.top,
                    },
                    endPoint: Vector2 {
                        X: rect.right,
                        Y: rect.top + (rect.bottom - rect.top) * 0.36,
                    },
                },
                None,
                &collection,
            )?;
            ctx.DrawText(
                &to_utf16(text),
                format,
                &rect,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn draw_agent_sessions(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let now = Instant::now();

        unsafe {
            if let Some(primary) = self.active_agent() {
                self.draw_agent_compact_header(factory, ctx, tf, span, primary, alpha)?;
            } else {
                let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
                ctx.DrawText(
                    &to_utf16(&self.clock_text),
                    &tf.clock,
                    &D2D_RECT_F {
                        left: lx,
                        top: 0.0,
                        right: rx,
                        bottom: COLLAPSED_HEIGHT,
                    },
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let divider =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, 0.09 * alpha), None)?;
            let logo_bg =
                ctx.CreateSolidColorBrush(&rgba_c(0.502, 0.502, 0.502, 0.09 * alpha), None)?;
            let hover_b =
                ctx.CreateSolidColorBrush(&rgba_c(0.502, 0.502, 0.502, 0.12 * alpha), None)?;

            ctx.DrawLine(
                Vector2 { X: lx, Y: 36.0 },
                Vector2 { X: rx, Y: 36.0 },
                &divider,
                1.0,
                None,
            );

            for (idx, sess) in self
                .agents
                .sessions()
                .iter()
                .take(AGENT_SESSIONS_MAX_ROWS)
                .enumerate()
            {
                let row_l = lx + 5.0;
                let row_r = rx - 5.0;
                let row_top = 41.0 + idx as f32 * AGENT_SESSION_ROW_HEIGHT;
                let row_bot = row_top + AGENT_SESSION_ROW_HEIGHT;
                let row_cy = (row_top + row_bot) * 0.5;
                let rgb = Self::agent_status_rgb(sess.state);

                let row_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: row_l,
                        top: row_top,
                        right: row_r,
                        bottom: row_bot,
                    },
                    radiusX: 9.0,
                    radiusY: 9.0,
                };
                let x_hov = self.hovered_hit == Some(HitId::AgentSessionDismiss(idx));
                if x_hov {
                    ctx.FillRoundedRectangle(&row_rr, &hover_b);
                } else if sess.state.is_toast() {
                    let unread_b = ctx
                        .CreateSolidColorBrush(&rgba_c(rgb.0, rgb.1, rgb.2, 0.08 * alpha), None)?;
                    ctx.FillRoundedRectangle(&row_rr, &unread_b);
                }

                // 22x22 rounded-6px logo container
                let logo_cx = row_l + 20.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: logo_cx - 11.0,
                            top: row_cy - 11.0,
                            right: logo_cx + 11.0,
                            bottom: row_cy + 11.0,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &logo_bg,
                );
                let (ar, ag, ab) = sess.agent.color();
                icons::draw_agent_icon(
                    factory,
                    ctx,
                    logo_cx,
                    row_cy,
                    15.0,
                    &sess.agent,
                    rgba_c(ar, ag, ab, alpha),
                )?;

                // Project + Agent label
                let project = if sess.title.is_empty() {
                    sess.agent.label()
                } else {
                    sess.title.as_str()
                };
                ctx.DrawText(
                    &to_utf16(project),
                    &tf.tile_title,
                    &D2D_RECT_F {
                        left: row_l + 39.0,
                        top: row_top + 6.0,
                        right: row_r - 134.0,
                        bottom: row_top + 23.0,
                    },
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(sess.agent.label()),
                    &tf.tile_sub,
                    &D2D_RECT_F {
                        left: row_l + 39.0,
                        top: row_top + 21.0,
                        right: row_r - 134.0,
                        bottom: row_bot - 5.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Status dot + label + elapsed
                let lbl = Self::agent_status_label(sess);
                let dot_b = ctx.CreateSolidColorBrush(&rgba_c(rgb.0, rgb.1, rgb.2, alpha), None)?;
                let dot_x = row_r - 124.0;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: dot_x,
                            Y: row_cy,
                        },
                        radiusX: 2.5,
                        radiusY: 2.5,
                    },
                    &dot_b,
                );
                let status_r = D2D_RECT_F {
                    left: dot_x + 7.0,
                    top: row_top,
                    right: row_r - 58.0,
                    bottom: row_bot,
                };
                if sess.state.is_live() {
                    self.draw_shimmer_text(
                        ctx,
                        &tf.small,
                        lbl,
                        AGENT_WORKING_RGB,
                        0.70,
                        status_r,
                        alpha,
                    )?;
                } else {
                    ctx.DrawText(
                        &to_utf16(lbl),
                        &tf.small,
                        &status_r,
                        &dot_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let elapsed = sess.format_elapsed(now);
                ctx.DrawText(
                    &to_utf16(&elapsed),
                    &tf.small_right,
                    &D2D_RECT_F {
                        left: row_r - 56.0,
                        top: row_top,
                        right: row_r - 26.0,
                        bottom: row_bot,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                icons::draw_close_x(
                    factory,
                    ctx,
                    row_r - 14.0,
                    row_cy,
                    3.8,
                    if x_hov { fg_c } else { muted_c },
                )?;
            }
        }
        Ok(())
    }

    fn draw_visualizer_bars(
        &self,
        ctx: &ID2D1DeviceContext,
        left: f32,
        cy: f32,
        max_h: f32,
        alpha: f32,
    ) -> Result<()> {
        unsafe {
            let b =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, 0.92 * alpha), None)?;
            for (i, &val) in self.vis_bars.iter().enumerate() {
                let bh = (val.clamp(0.18, 1.0) * max_h).max(3.0);
                let x = left + i as f32 * 4.5;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x,
                            top: cy - bh * 0.5,
                            right: x + 2.5,
                            bottom: cy + bh * 0.5,
                        },
                        radiusX: 1.25,
                        radiusY: 1.25,
                    },
                    &b,
                );
            }
        }
        Ok(())
    }

    fn draw_status_widgets_row(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
        slide_t: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cy = COLLAPSED_HEIGHT * 0.5;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let slide_offset = (1.0 - slide_t.clamp(0.0, 1.0)) * 8.0;

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let center_x = (lx + rx) * 0.5;

            for (w, rect) in self.widget_rects(lx, rx) {
                let is_left = rect.right <= center_x;
                let dx = if is_left { -slide_offset } else { slide_offset };
                let r = D2D_RECT_F {
                    left: rect.left + dx,
                    top: rect.top,
                    right: rect.right + dx,
                    bottom: rect.bottom,
                };
                let hovered = self.hovered_hit == Some(HitId::StatusWidget(w));
                let is_low_bat = w == StatusWidget::Battery
                    && self.battery.present
                    && !self.battery.charging
                    && self
                        .battery
                        .percent
                        .is_some_and(|p| p <= self.settings.low_battery_threshold);
                let low_b = ctx.CreateSolidColorBrush(
                    &with_alpha(rgba_c(0.96, 0.34, 0.32, 1.0), alpha),
                    None,
                )?;
                let accent_b = ctx.CreateSolidColorBrush(&with_alpha(w.color(), alpha), None)?;
                let text_b = if is_low_bat {
                    &low_b
                } else if hovered {
                    &accent_b
                } else {
                    &fg
                };
                let icon_c = if hovered {
                    with_alpha(w.color(), alpha)
                } else {
                    let _ = &muted;
                    with_alpha(self.palette.text, alpha * 0.94)
                };

                let text_left = match w {
                    StatusWidget::Weather => {
                        let kind = self
                            .weather
                            .as_ref()
                            .map(|d| d.kind)
                            .unwrap_or(WeatherKind::PartlyCloudy);
                        icons::draw_weather_kind(factory, ctx, r.left + 8.0, cy, kind, icon_c)?;
                        r.left + 19.5
                    }
                    StatusWidget::Battery => {
                        let pct = self.battery.percent.unwrap_or(0);
                        icons::draw_battery_status(
                            factory,
                            ctx,
                            r.left,
                            cy,
                            pct,
                            self.battery.charging,
                            self.battery.plugged_in,
                            self.settings.low_battery_threshold,
                            self.palette.text,
                            alpha,
                        )?;
                        r.left + 22.0
                    }
                    StatusWidget::Cpu => {
                        icons::draw_cpu_icon(ctx, r.left + 6.5, cy, icon_c)?;
                        r.left + 15.0
                    }
                    StatusWidget::Ram => {
                        icons::draw_ram_icon(ctx, r.left + 6.5, cy, icon_c)?;
                        r.left + 15.0
                    }
                    StatusWidget::Disk => {
                        icons::draw_disk_icon(ctx, r.left + 6.5, cy, icon_c)?;
                        r.left + 15.0
                    }
                    StatusWidget::Net => {
                        icons::draw_net_icon(factory, ctx, r.left + 6.5, cy, icon_c)?;
                        r.left + 15.0
                    }
                };
                let txt = to_utf16(&self.widget_text(w));
                ctx.DrawText(
                    &txt,
                    &tf.stat,
                    &D2D_RECT_F {
                        left: text_left,
                        top: 0.0,
                        right: r.right + 2.0,
                        bottom: COLLAPSED_HEIGHT,
                    },
                    text_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    fn draw_top_bar(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cx = (lx + rx) * 0.5;
        let cy = COLLAPSED_HEIGHT * 0.5;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);

        self.draw_status_widgets_row(factory, ctx, tf, span, alpha, 1.0)?;

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;

            let hover_b =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_hover, alpha), None)?;
            let prev_hovered = self.hovered_hit == Some(HitId::PrevPanel);
            let next_hovered = self.hovered_hit == Some(HitId::NextPanel);
            if prev_hovered {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 64.0,
                            top: cy - 10.0,
                            right: cx - 44.0,
                            bottom: cy + 10.0,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &hover_b,
                );
            }
            if next_hovered {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + 44.0,
                            top: cy - 10.0,
                            right: cx + 64.0,
                            bottom: cy + 10.0,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &hover_b,
                );
            }
            let prev_c = if prev_hovered { fg_c } else { muted_c };
            let next_c = if next_hovered { fg_c } else { muted_c };
            icons::draw_chevron(factory, ctx, cx - 54.0, cy, false, 4.0, prev_c)?;
            icons::draw_chevron(factory, ctx, cx + 54.0, cy, true, 4.0, next_c)?;

            let clock = to_utf16(&self.clock_text);
            ctx.DrawText(
                &clock,
                &tf.clock,
                &D2D_RECT_F {
                    left: cx - 40.0,
                    top: 0.0,
                    right: cx + 40.0,
                    bottom: COLLAPSED_HEIGHT,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn draw_panel_dots(
        &self,
        ctx: &ID2D1DeviceContext,
        geom: (f32, f32, f32),
        active_panel: PanelKind,
        alpha: f32,
    ) -> Result<()> {
        let enabled = self.settings.enabled_panels();
        if enabled.len() <= 1 {
            return Ok(());
        }
        let (lx, rx, h) = geom;
        let cx = (lx + rx) * 0.5;
        let cy = h - 9.0;
        let gap = 7.0;
        let widths: Vec<f32> = enabled
            .iter()
            .map(|&p| if p == active_panel { 16.0 } else { 5.0 })
            .collect();
        let total_w: f32 = widths.iter().sum::<f32>() + gap * (enabled.len() - 1) as f32;
        let mut x = cx - total_w * 0.5;
        let dot_h = 4.5;

        unsafe {
            for (p, w) in enabled.into_iter().zip(widths) {
                let is_active = p == active_panel;
                let is_hovered = self.hovered_hit == Some(HitId::PanelDot(p));
                let col = if is_active {
                    with_alpha(self.palette.text, 0.88 * alpha)
                } else if is_hovered {
                    with_alpha(self.palette.text, 0.85 * alpha)
                } else {
                    with_alpha(self.palette.text_muted, 0.45 * alpha)
                };
                let b = ctx.CreateSolidColorBrush(&col, None)?;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x,
                            top: cy - dot_h * 0.5,
                            right: x + w,
                            bottom: cy + dot_h * 0.5,
                        },
                        radiusX: dot_h * 0.5,
                        radiusY: dot_h * 0.5,
                    },
                    &b,
                );
                x += w + gap;
            }
        }
        Ok(())
    }

    fn draw_command_center(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cl = lx + 14.0;
        let cr = rx - 14.0;
        let gap = 10.0;
        let tile_h = 34.0;
        let tile_w = (cr - cl - gap) * 0.5;
        let y0 = 46.0;
        let y1 = y0 + tile_h + gap;

        let wifi_sub = if self.wifi.enabled {
            self.wifi.ssid.as_deref().unwrap_or("On")
        } else {
            "Off"
        };
        let bt_sub = if self.bluetooth_on { "On" } else { "Off" };
        let dev_count = self.bt_devices.iter().filter(|d| d.connected).count()
            + self.usb_devices.len()
            + self.jack_devices.len()
            + usize::from(self.battery.present);
        let dev_sub = format!("{dev_count} connected");

        self.draw_capsule_tile(
            factory,
            ctx,
            tf,
            D2D_RECT_F {
                left: cl,
                top: y0,
                right: cl + tile_w,
                bottom: y0 + tile_h,
            },
            ("Wi-Fi", wifi_sub, self.wifi.enabled, true),
            HitId::WifiToggle,
            Some(HitId::WifiArrow),
            alpha,
        )?;
        self.draw_capsule_tile(
            factory,
            ctx,
            tf,
            D2D_RECT_F {
                left: cl + tile_w + gap,
                top: y0,
                right: cr,
                bottom: y0 + tile_h,
            },
            ("Devices", &dev_sub, false, true),
            HitId::DevicesTile,
            None,
            alpha,
        )?;
        self.draw_capsule_tile(
            factory,
            ctx,
            tf,
            D2D_RECT_F {
                left: cl,
                top: y1,
                right: cl + tile_w,
                bottom: y1 + tile_h,
            },
            ("Bluetooth", bt_sub, self.bluetooth_on, true),
            HitId::BtToggle,
            Some(HitId::BtArrow),
            alpha,
        )?;
        self.draw_capsule_tile(
            factory,
            ctx,
            tf,
            D2D_RECT_F {
                left: cl + tile_w + gap,
                top: y1,
                right: cr,
                bottom: y1 + tile_h,
            },
            ("Notch Mode", self.settings.notch_mode.label(), false, false),
            HitId::NotchModeTile,
            None,
            alpha,
        )?;

        let cy_row = 148.0;
        let r_btn = 16.0;
        let step = (cr - cl - r_btn * 2.0) / 5.0;
        let buttons = [
            (HitId::CircleDnd, false),
            (HitId::CircleBatterySaver, self.battery_saver_on),
            (HitId::CircleTray, false),
            (HitId::CircleNotifications, false),
            (HitId::CircleSettings, false),
            (HitId::CircleRestart, false),
        ];
        unsafe {
            for (i, (id, active)) in buttons.iter().enumerate() {
                let bx = cl + r_btn + step * i as f32;
                let hovered = self.hovered_hit.as_ref() == Some(id);
                let bg_c = if *active {
                    with_alpha(self.palette.active_bg, alpha)
                } else if hovered {
                    with_alpha(self.palette.tile_hover, alpha)
                } else {
                    with_alpha(self.palette.tile_bg, alpha)
                };
                let fg_c = if *active {
                    with_alpha(self.palette.active_fg, alpha)
                } else {
                    with_alpha(self.palette.text, 0.90 * alpha)
                };
                let bg = ctx.CreateSolidColorBrush(&bg_c, None)?;
                let border =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_border, alpha), None)?;
                let ell = D2D1_ELLIPSE {
                    point: Vector2 { X: bx, Y: cy_row },
                    radiusX: r_btn,
                    radiusY: r_btn,
                };
                ctx.FillEllipse(&ell, &bg);
                ctx.DrawEllipse(&ell, &border, 1.0, None);

                match id {
                    HitId::CircleDnd => icons::draw_moon(factory, ctx, bx, cy_row, fg_c)?,
                    HitId::CircleBatterySaver => icons::draw_battery_saver(ctx, bx, cy_row, fg_c)?,
                    HitId::CircleTray => icons::draw_tray_grid(ctx, bx, cy_row, fg_c)?,
                    HitId::CircleNotifications => icons::draw_bell(factory, ctx, bx, cy_row, fg_c)?,
                    HitId::CircleSettings => icons::draw_gear(ctx, bx, cy_row, fg_c)?,
                    HitId::CircleRestart => icons::draw_restart(factory, ctx, bx, cy_row, fg_c)?,
                    _ => {}
                }
            }
        }

        let vol_pct = if self.is_muted { 0.0 } else { self.volume };
        self.draw_slider_row(
            factory,
            ctx,
            tf,
            (cl, cr, 174.0),
            "Volume",
            vol_pct,
            SliderKind::Volume,
            alpha,
        )?;
        self.draw_slider_row(
            factory,
            ctx,
            tf,
            (cl, cr, 196.0),
            "Brightness",
            self.brightness as f32 / 100.0,
            SliderKind::Brightness,
            alpha,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_capsule_tile(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        rect: D2D_RECT_F,
        info: (&str, &str, bool, bool),
        hit_id: HitId,
        arrow_hit_id: Option<HitId>,
        alpha: f32,
    ) -> Result<()> {
        let (title, sub, active, has_chevron) = info;
        let hovered = self.hovered_hit.as_ref() == Some(&hit_id);
        let arrow_hovered = arrow_hit_id.is_some() && self.hovered_hit == arrow_hit_id;
        let r = (rect.bottom - rect.top) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;

        let bg_c = if active {
            with_alpha(self.palette.active_bg, alpha)
        } else if hovered {
            with_alpha(self.palette.tile_hover, alpha)
        } else {
            with_alpha(self.palette.tile_bg, alpha)
        };
        let fg_c = if active {
            with_alpha(self.palette.active_fg, alpha)
        } else {
            with_alpha(self.palette.text, alpha)
        };
        let sub_c = if active {
            with_alpha(self.palette.active_fg, 0.70 * alpha)
        } else {
            with_alpha(self.palette.text_muted, alpha)
        };

        unsafe {
            let bg = ctx.CreateSolidColorBrush(&bg_c, None)?;
            let border =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_border, alpha), None)?;
            let rr = D2D1_ROUNDED_RECT {
                rect,
                radiusX: r,
                radiusY: r,
            };
            ctx.FillRoundedRectangle(&rr, &bg);
            if !active {
                ctx.DrawRoundedRectangle(&rr, &border, 1.0, None);
            }

            let ix = rect.left + 17.0;
            let icon_bg_c = if active {
                with_alpha(self.palette.active_fg, 0.08 * alpha)
            } else {
                with_alpha(self.palette.tile_bg, alpha)
            };
            let icon_bg = ctx.CreateSolidColorBrush(&icon_bg_c, None)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: ix, Y: cy },
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &icon_bg,
            );
            match title {
                "Wi-Fi" => icons::draw_wifi(factory, ctx, ix, cy, fg_c, active)?,
                "Bluetooth" => icons::draw_bluetooth(factory, ctx, ix, cy, fg_c)?,
                "Devices" => icons::draw_device_kind(factory, ctx, ix, cy, "audio", fg_c)?,
                _ => icons::draw_notch_icon(factory, ctx, ix, cy, fg_c)?,
            }

            let fg_b = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let sub_b = ctx.CreateSolidColorBrush(&sub_c, None)?;
            let t_u16 = to_utf16(title);
            let s_u16 = to_utf16(sub);
            let text_r = if has_chevron {
                rect.right - 22.0
            } else {
                rect.right - 10.0
            };
            ctx.DrawText(
                &t_u16,
                &tf.cc_title,
                &D2D_RECT_F {
                    left: rect.left + 33.0,
                    top: rect.top + 4.0,
                    right: text_r,
                    bottom: rect.top + 18.0,
                },
                &fg_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            ctx.DrawText(
                &s_u16,
                &tf.cc_sub,
                &D2D_RECT_F {
                    left: rect.left + 33.0,
                    top: rect.top + 16.0,
                    right: text_r,
                    bottom: rect.bottom - 3.0,
                },
                &sub_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if has_chevron {
                if arrow_hovered {
                    let pill_c = if active {
                        with_alpha(self.palette.active_fg, 0.22 * alpha)
                    } else {
                        with_alpha(self.palette.tile_hover, alpha)
                    };
                    let pill_b = ctx.CreateSolidColorBrush(&pill_c, None)?;
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: rect.right - 13.0,
                                Y: cy,
                            },
                            radiusX: 9.0,
                            radiusY: 9.0,
                        },
                        &pill_b,
                    );
                }
                let chev_c = if arrow_hovered { fg_c } else { sub_c };
                icons::draw_chevron(factory, ctx, rect.right - 13.0, cy, true, 3.2, chev_c)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider_row(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        layout: (f32, f32, f32),
        label: &str,
        value: f32,
        kind: SliderKind,
        alpha: f32,
    ) -> Result<()> {
        let (cl, cr, y) = layout;
        let cy = y + 8.0;
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let fg_c = with_alpha(self.palette.text, alpha);

        unsafe {
            match kind {
                SliderKind::Volume => {
                    icons::draw_volume_icon(factory, ctx, cl + 9.0, cy, self.is_muted, muted_c)?;
                }
                SliderKind::Brightness => icons::draw_sun_icon(ctx, cl + 9.0, cy, muted_c)?,
            }
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let track =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_border, alpha), None)?;
            let lbl_u16 = to_utf16(label);
            ctx.DrawText(
                &lbl_u16,
                &tf.slider_label,
                &D2D_RECT_F {
                    left: cl + 22.0,
                    top: y - 2.0,
                    right: cl + 86.0,
                    bottom: y + 18.0,
                },
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            let track_l = cl + 90.0;
            let track_r = cr - 36.0;
            let track_t = cy - 3.0;
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: track_l,
                        top: track_t,
                        right: track_r,
                        bottom: track_t + 6.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                },
                &track,
            );
            let frac = value.clamp(0.0, 1.0);
            if frac > 0.01 {
                let fill_r = track_l + (track_r - track_l) * frac;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: track_l,
                            top: track_t,
                            right: fill_r.max(track_l + 6.0),
                            bottom: track_t + 6.0,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &fg,
                );
            }
            let pct_u16 = to_utf16(&format!("{}%", (frac * 100.0).round() as u32));
            ctx.DrawText(
                &pct_u16,
                &tf.slider_val,
                &D2D_RECT_F {
                    left: cr - 32.0,
                    top: y - 2.0,
                    right: cr,
                    bottom: y + 18.0,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn draw_calendar_timer(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let div_x = lx + 240.0;
        let cal_l = lx + 18.0;
        let cal_r = div_x - 14.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let inv_c = with_alpha(self.palette.active_fg, alpha);

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let inv = ctx.CreateSolidColorBrush(&inv_c, None)?;
            let divider =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.divider, alpha), None)?;
            let active_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.active_bg, alpha), None)?;

            let show_today = (self.cal_year, self.cal_month) != (self.today.0, self.today.1);
            let month_title =
                to_utf16(&format!("{} {}", month_name(self.cal_month), self.cal_year));
            ctx.DrawText(
                &month_title,
                &tf.cal_month,
                &D2D_RECT_F {
                    left: cal_l,
                    top: 52.0,
                    right: if show_today {
                        div_x - 102.0
                    } else {
                        div_x - 54.0
                    },
                    bottom: 78.0,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let hover_b =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_hover, alpha), None)?;
            if show_today {
                let today_r = D2D_RECT_F {
                    left: div_x - 98.0,
                    top: 55.0,
                    right: div_x - 54.0,
                    bottom: 75.0,
                };
                let tile_b =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: today_r,
                        radiusX: 7.0,
                        radiusY: 7.0,
                    },
                    if self.hovered_hit == Some(HitId::CalToday) {
                        &hover_b
                    } else {
                        &tile_b
                    },
                );
                ctx.DrawText(
                    &to_utf16("Today"),
                    &tf.small_center,
                    &today_r,
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            for (hit, cx_btn, is_right) in [
                (HitId::CalPrevMonth, div_x - 41.0, false),
                (HitId::CalNextMonth, div_x - 17.0, true),
            ] {
                let is_hov = self.hovered_hit == Some(hit);
                if is_hov {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx_btn - 10.0,
                                top: 55.0,
                                right: cx_btn + 10.0,
                                bottom: 75.0,
                            },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &hover_b,
                    );
                }
                icons::draw_chevron(
                    factory,
                    ctx,
                    cx_btn,
                    65.0,
                    is_right,
                    3.6,
                    if is_hov { fg_c } else { muted_c },
                )?;
            }

            let col_w = (cal_r - cal_l) / 7.0;
            let dows = if self.settings.calendar_monday_first {
                ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            } else {
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            };
            for (i, d) in dows.iter().enumerate() {
                let x = cal_l + i as f32 * col_w;
                let u16_d = to_utf16(d);
                ctx.DrawText(
                    &u16_d,
                    &tf.cal_dow,
                    &D2D_RECT_F {
                        left: x,
                        top: 84.0,
                        right: x + col_w,
                        bottom: 102.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let first_dow = if self.settings.calendar_monday_first {
                first_weekday_monday(self.cal_year, self.cal_month)
            } else {
                (first_weekday_monday(self.cal_year, self.cal_month) + 1) % 7
            } as usize;
            let days = days_in_month(self.cal_year, self.cal_month);
            let row_h = 28.0;
            for day in 1..=days {
                let idx = first_dow + (day - 1) as usize;
                let row = idx / 7;
                let col = idx % 7;
                let x = cal_l + col as f32 * col_w;
                let y = 104.0 + row as f32 * row_h;
                let is_today = self.cal_year == self.today.0
                    && self.cal_month == self.today.1
                    && day == self.today.2;
                let cell = D2D_RECT_F {
                    left: x + 2.0,
                    top: y + 1.0,
                    right: x + col_w - 2.0,
                    bottom: y + row_h - 1.0,
                };
                if is_today {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: cell,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &active_bg,
                    );
                }
                let txt = to_utf16(&day.to_string());
                ctx.DrawText(
                    &txt,
                    &tf.cal_day,
                    &cell,
                    if is_today { &inv } else { &fg },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let cal_h = self.calendar_panel_height();
            ctx.DrawLine(
                Vector2 { X: div_x, Y: 50.0 },
                Vector2 {
                    X: div_x,
                    Y: cal_h - 20.0,
                },
                &divider,
                1.0,
                None,
            );

            let rc = (div_x + rx - 10.0) * 0.5;
            let hint_u16 = to_utf16(if self.timer_running {
                "Focus session"
            } else {
                "Click preset to adjust"
            });
            ctx.DrawText(
                &hint_u16,
                &tf.timer_hint,
                &D2D_RECT_F {
                    left: div_x + 12.0,
                    top: 58.0,
                    right: rx - 16.0,
                    bottom: 80.0,
                },
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            let mins = self.timer_remaining_secs / 60;
            let secs = self.timer_remaining_secs % 60;
            let time_u16 = to_utf16(&format!("{mins:02}:{secs:02}"));
            ctx.DrawText(
                &time_u16,
                &tf.timer_big,
                &D2D_RECT_F {
                    left: div_x + 12.0,
                    top: 80.0,
                    right: rx - 16.0,
                    bottom: 136.0,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            let btn_rect = D2D_RECT_F {
                left: rc - 66.0,
                top: 146.0,
                right: rc + 44.0,
                bottom: 190.0,
            };
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: btn_rect,
                    radiusX: 22.0,
                    radiusY: 22.0,
                },
                &active_bg,
            );
            let btn_cy = (btn_rect.top + btn_rect.bottom) * 0.5;
            if self.timer_running {
                icons::draw_pause(ctx, btn_rect.left + 26.0, btn_cy, 11.0, inv_c)?;
            } else {
                icons::draw_play(factory, ctx, btn_rect.left + 26.0, btn_cy, 11.0, inv_c)?;
            }
            let btn_txt = to_utf16(if self.timer_running { "Pause" } else { "Start" });
            ctx.DrawText(
                &btn_txt,
                &tf.button_bold,
                &D2D_RECT_F {
                    left: btn_rect.left + 36.0,
                    top: btn_rect.top,
                    right: btn_rect.right - 14.0,
                    bottom: btn_rect.bottom,
                },
                &inv,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            let rst_x = rc + 70.0;
            if self.hovered_hit == Some(HitId::TimerReset) {
                let rst_bg =
                    ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_hover, alpha), None)?;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: rst_x,
                            Y: btn_cy,
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    &rst_bg,
                );
            }
            icons::draw_restart(factory, ctx, rst_x, btn_cy, muted_c)?;

            let pw = 44.0;
            let pgap = 6.0;
            let px0 = rc - (pw * 4.0 + pgap * 3.0) * 0.5;
            let pill_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_hover, alpha), None)?;
            for (i, &pmin) in TIMER_PRESETS_MIN.iter().enumerate() {
                let x0 = px0 + i as f32 * (pw + pgap);
                let pr = D2D_RECT_F {
                    left: x0,
                    top: 204.0,
                    right: x0 + pw,
                    bottom: 232.0,
                };
                let active = self.timer_preset_min == pmin;
                if active {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pr,
                            radiusX: 8.0,
                            radiusY: 8.0,
                        },
                        &pill_bg,
                    );
                }
                let ptxt = to_utf16(&format!("{pmin}m"));
                ctx.DrawText(
                    &ptxt,
                    &tf.preset,
                    &pr,
                    if active { &fg } else { &muted },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    fn draw_system_panel(
        &self,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cl = lx + 12.0;
        let cr = rx - 12.0;
        let gap = 6.0;
        let tw = (cr - cl - gap) * 0.5;
        let tw3 = (cr - cl - gap * 2.0) / 3.0;
        let s = &self.system;

        let cpu_val = format!("{}%", s.cpu_percent);
        let cpu_det = format!("{} cores", s.cpu_cores.max(1));
        let mem_val = format_bytes(s.memory_used_bytes);
        let mem_det = format!("of {}", format_bytes(s.memory_total_bytes));
        let disk_val = format_bytes(s.disk_free_bytes);
        let disk_det = format!("free of {}", format_bytes(s.disk_total_bytes));
        let gpu_val = s
            .gpu_percent
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "—".to_string());
        let gpu_det = s.gpu_percent.map(|p| {
            if p < 15 {
                "Quiet"
            } else if p < 60 {
                "Active"
            } else {
                "Busy"
            }
        });
        let net_val = format_bytes(s.net_down_bps);
        let net_det = format!("↑ {}/s", format_bytes(s.net_up_bps));

        let row1 = [
            (
                cl,
                46.0,
                tw,
                86.0,
                "Processor",
                cpu_val.as_str(),
                cpu_det.as_str(),
            ),
            (
                cl + tw + gap,
                46.0,
                tw,
                86.0,
                "Memory",
                mem_val.as_str(),
                mem_det.as_str(),
            ),
        ];
        let row2 = [
            (
                cl,
                138.0,
                tw3,
                76.0,
                "Storage",
                disk_val.as_str(),
                disk_det.as_str(),
            ),
            (
                cl + tw3 + gap,
                138.0,
                tw3,
                76.0,
                "GPU",
                gpu_val.as_str(),
                gpu_det.unwrap_or("No counter"),
            ),
            (
                cl + (tw3 + gap) * 2.0,
                138.0,
                tw3,
                76.0,
                "Network",
                net_val.as_str(),
                net_det.as_str(),
            ),
        ];

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&with_alpha(self.palette.text, alpha), None)?;
            let muted =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.text_muted, alpha), None)?;
            let bg = ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;
            let border =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_border, alpha), None)?;

            for (x, y, w, h, lbl, val, det) in row1 {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                ctx.FillRoundedRectangle(&rr, &bg);
                ctx.DrawRoundedRectangle(&rr, &border, 1.0, None);
                ctx.DrawText(
                    &to_utf16(lbl),
                    &tf.tile_sub,
                    &D2D_RECT_F {
                        left: x + 10.0,
                        top: y + 8.0,
                        right: x + w - 10.0,
                        bottom: y + 22.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(val),
                    &tf.metric_big,
                    &D2D_RECT_F {
                        left: x + 10.0,
                        top: y + 36.0,
                        right: x + w - 10.0,
                        bottom: y + 62.0,
                    },
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(det),
                    &tf.cc_sub,
                    &D2D_RECT_F {
                        left: x + 10.0,
                        top: y + 62.0,
                        right: x + w - 10.0,
                        bottom: y + h - 7.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            for (x, y, w, h, lbl, val, det) in row2 {
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x,
                        top: y,
                        right: x + w,
                        bottom: y + h,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                ctx.FillRoundedRectangle(&rr, &bg);
                ctx.DrawRoundedRectangle(&rr, &border, 1.0, None);
                ctx.DrawText(
                    &to_utf16(lbl),
                    &tf.slider_label,
                    &D2D_RECT_F {
                        left: x + 9.0,
                        top: y + 7.0,
                        right: x + w - 9.0,
                        bottom: y + 20.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(val),
                    &tf.metric_compact,
                    &D2D_RECT_F {
                        left: x + 9.0,
                        top: y + 32.0,
                        right: x + w - 9.0,
                        bottom: y + 54.0,
                    },
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(det),
                    &tf.cc_sub,
                    &D2D_RECT_F {
                        left: x + 9.0,
                        top: y + 54.0,
                        right: x + w - 9.0,
                        bottom: y + h - 6.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    fn draw_devices_panel(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cl = lx + 16.0;
        let cr = rx - 16.0;
        let list_top = 48.0;
        let list_bottom = DEV_HEIGHT - 18.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);

        let mut rows: Vec<(String, String, &'static str, Option<u8>, bool)> = Vec::new();
        if self.battery.present {
            let sub = if self.battery.charging {
                "Charging".to_string()
            } else if self.battery.plugged_in {
                "Plugged in".to_string()
            } else {
                self.battery.power_mode.unwrap_or("On battery").to_string()
            };
            rows.push((
                "This PC".to_string(),
                sub,
                "computer",
                self.battery.percent,
                self.battery.charging,
            ));
        }
        for d in self.bt_devices.iter().filter(|d| d.connected) {
            rows.push((
                d.name.clone(),
                "Bluetooth".to_string(),
                d.kind,
                d.battery,
                false,
            ));
        }
        for d in &self.usb_devices {
            rows.push((d.name.clone(), "USB".to_string(), "usb", None, false));
        }
        for d in &self.jack_devices {
            rows.push((
                d.name.to_string(),
                "3.5mm Audio".to_string(),
                "audio",
                None,
                false,
            ));
        }

        unsafe {
            let clip = D2D_RECT_F {
                left: cl,
                top: list_top,
                right: cr,
                bottom: list_bottom,
            };
            ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let bg = ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;
            let low_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.96, 0.34, 0.32, 1.0), alpha), None)?;
            let ok_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.24, 0.86, 0.45, 1.0), alpha), None)?;

            let mut y = list_top - self.dev_scroll;
            for (name, sub, kind, level, _charging) in rows {
                let row_r = D2D_RECT_F {
                    left: cl,
                    top: y,
                    right: cr,
                    bottom: y + 40.0,
                };
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_r,
                        radiusX: 11.0,
                        radiusY: 11.0,
                    },
                    &bg,
                );
                icons::draw_device_kind(factory, ctx, cl + 18.0, y + 20.0, kind, fg_c)?;
                ctx.DrawText(
                    &to_utf16(&name),
                    &tf.tile_title,
                    &D2D_RECT_F {
                        left: cl + 36.0,
                        top: y + 5.0,
                        right: cr - 64.0,
                        bottom: y + 22.0,
                    },
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(&sub),
                    &tf.tile_sub,
                    &D2D_RECT_F {
                        left: cl + 36.0,
                        top: y + 20.0,
                        right: cr - 64.0,
                        bottom: y + 36.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if let Some(pct) = level {
                    let is_low = pct <= self.settings.low_battery_threshold;
                    ctx.DrawText(
                        &to_utf16(&format!("{pct}%")),
                        &tf.stat_right,
                        &D2D_RECT_F {
                            left: cr - 58.0,
                            top: y + 6.0,
                            right: cr - 12.0,
                            bottom: y + 24.0,
                        },
                        if is_low { &low_b } else { &fg },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let bar_l = cr - 54.0;
                    let bar_w = 42.0;
                    let track = ctx.CreateSolidColorBrush(
                        &with_alpha(self.palette.tile_border, alpha),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bar_l,
                                top: y + 27.0,
                                right: bar_l + bar_w,
                                bottom: y + 30.0,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        &track,
                    );
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bar_l,
                                top: y + 27.0,
                                right: bar_l + (bar_w * (pct as f32 / 100.0)).max(3.0),
                                bottom: y + 30.0,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        if is_low { &low_b } else { &ok_b },
                    );
                }
                y += 45.0;
            }
            ctx.PopAxisAlignedClip();
        }
        Ok(())
    }

    fn draw_media_panel(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
        album_art: Option<&ID2D1Bitmap1>,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cx = (lx + rx) * 0.5;
        let cl = lx + 14.0;
        let cr = rx - 14.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let inv_c = with_alpha(self.palette.active_fg, alpha);

        let title = if self.media.has_media && !self.media.title.is_empty() {
            self.media.title.as_str()
        } else {
            "Nothing Playing"
        };
        let artist = if self.media.has_media && !self.media.artist.is_empty() {
            self.media.artist.as_str()
        } else {
            "Start audio in any app"
        };

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let active_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.active_bg, alpha), None)?;
            let tile_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;

            // Optional ambient glow behind album art matching `bloom-media-ambience-enabled`
            let is_compact = self.settings.media_layout == MediaLayout::Compact;
            let art_size = if is_compact { 38.0 } else { 44.0 };
            let art_top = 42.0;
            let art_r = D2D_RECT_F {
                left: cl,
                top: art_top,
                right: cl + art_size,
                bottom: art_top + art_size,
            };
            if self.settings.media_ambience_enabled && album_art.is_some() {
                let rgb = self.media_ambience_rgb.unwrap_or((
                    self.palette.accent.r,
                    self.palette.accent.g,
                    self.palette.accent.b,
                ));
                let glow_b =
                    ctx.CreateSolidColorBrush(&rgba_c(rgb.0, rgb.1, rgb.2, 0.20 * alpha), None)?;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: art_r.left - 8.0,
                            top: art_r.top - 8.0,
                            right: art_r.right + 8.0,
                            bottom: art_r.bottom + 8.0,
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    &glow_b,
                );
            }
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: art_r,
                    radiusX: if is_compact { 8.0 } else { 9.0 },
                    radiusY: if is_compact { 8.0 } else { 9.0 },
                },
                &tile_bg,
            );
            if let Some(bmp) = album_art {
                ctx.DrawBitmap(
                    bmp,
                    Some(&art_r),
                    alpha,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            } else {
                icons::draw_music_note(
                    factory,
                    ctx,
                    cl + art_size * 0.5,
                    art_top + art_size * 0.5,
                    muted_c,
                )?;
            }

            let text_l = cl + art_size + 10.0;
            ctx.DrawText(
                &to_utf16(title),
                &tf.media_title,
                &D2D_RECT_F {
                    left: text_l,
                    top: art_top + 2.0,
                    right: cr - 32.0,
                    bottom: art_top + 22.0,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            ctx.DrawText(
                &to_utf16(artist),
                &tf.media_sub,
                &D2D_RECT_F {
                    left: text_l,
                    top: art_top + 20.0,
                    right: cr - 32.0,
                    bottom: art_top + 38.0,
                },
                &muted,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if self.settings.visualizer_enabled {
                self.draw_visualizer_bars(ctx, cr - 24.0, art_top + art_size * 0.5, 18.0, alpha)?;
            }

            // Seek bar
            let frac = if self.media.duration_ms > 0 {
                (self.media.position_ms as f32 / self.media.duration_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let track =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_border, alpha), None)?;
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cl,
                        top: 94.0,
                        right: cr,
                        bottom: 98.0,
                    },
                    radiusX: 2.0,
                    radiusY: 2.0,
                },
                &track,
            );
            if frac > 0.005 {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl,
                            top: 94.0,
                            right: cl + (cr - cl) * frac,
                            bottom: 98.0,
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    &fg,
                );
            }
            let my = 115.0;
            if self.media.duration_ms > 0 {
                ctx.DrawText(
                    &to_utf16(&format_ms(self.media.position_ms)),
                    &tf.small,
                    &D2D_RECT_F {
                        left: cl,
                        top: my - 8.0,
                        right: cl + 60.0,
                        bottom: my + 8.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &to_utf16(&format_ms(self.media.duration_ms)),
                    &tf.small_right,
                    &D2D_RECT_F {
                        left: cr - 60.0,
                        top: my - 8.0,
                        right: cr,
                        bottom: my + 8.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            icons::draw_skip(factory, ctx, cx - 38.0, my, false, fg_c)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: my },
                    radiusX: 14.0,
                    radiusY: 14.0,
                },
                &active_bg,
            );
            if self.media.is_playing {
                icons::draw_pause(ctx, cx, my, 9.0, inv_c)?;
            } else {
                icons::draw_play(factory, ctx, cx, my, 9.0, inv_c)?;
            }
            icons::draw_skip(factory, ctx, cx + 38.0, my, true, fg_c)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sub_header(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        title: &str,
        enabled: bool,
        alpha: f32,
    ) -> Result<()> {
        let (lx, rx) = span;
        let cl = lx + 16.0;
        let cr = rx - 16.0;
        let cy = 24.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let divider =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.divider, alpha), None)?;
            icons::draw_chevron(factory, ctx, cl + 6.0, cy, false, 4.5, fg_c)?;
            ctx.DrawText(
                &to_utf16(title),
                &tf.heading,
                &D2D_RECT_F {
                    left: cl + 22.0,
                    top: 10.0,
                    right: cr - 90.0,
                    bottom: 38.0,
                },
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            icons::draw_restart(factory, ctx, cr - 64.0, cy, muted_c)?;

            // On/off pill toggle
            let sw_l = cr - 38.0;
            let sw_r = cr;
            let track_c = if enabled {
                with_alpha(self.palette.accent, alpha)
            } else {
                with_alpha(self.palette.tile_border, alpha)
            };
            let track_b = ctx.CreateSolidColorBrush(&track_c, None)?;
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: sw_l,
                        top: cy - 10.0,
                        right: sw_r,
                        bottom: cy + 10.0,
                    },
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &track_b,
            );
            let knob_x = if enabled { sw_r - 10.0 } else { sw_l + 10.0 };
            let knob_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(1.0, 1.0, 1.0, 1.0), alpha), None)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: knob_x, Y: cy },
                    radiusX: 7.5,
                    radiusY: 7.5,
                },
                &knob_b,
            );
            ctx.DrawLine(
                Vector2 { X: cl, Y: 42.0 },
                Vector2 { X: cr, Y: 42.0 },
                &divider,
                1.0,
                None,
            );
        }
        Ok(())
    }

    fn draw_wifi_sub(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        self.draw_sub_header(factory, ctx, tf, span, "Wi-Fi", self.wifi.enabled, alpha)?;
        let (lx, rx) = span;
        let cl = lx + 16.0;
        let cr = rx - 16.0;
        let list_top = 48.0;
        let list_bottom = SUB_HEIGHT - 34.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let inv_c = with_alpha(self.palette.active_fg, alpha);

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let inv = ctx.CreateSolidColorBrush(&inv_c, None)?;
            let active_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.active_bg, alpha), None)?;
            let tile_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;
            let err_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.96, 0.38, 0.36, 1.0), alpha), None)?;
            let ok_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.24, 0.86, 0.45, 1.0), alpha), None)?;

            if !self.wifi.enabled {
                ctx.DrawText(
                    &to_utf16("Wi-Fi is turned off"),
                    &tf.media_sub,
                    &D2D_RECT_F {
                        left: cl,
                        top: 90.0,
                        right: cr,
                        bottom: 130.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            } else if self.wifi_list.location_denied {
                ctx.DrawText(
                    &to_utf16("Enable Location access in Windows Settings to scan."),
                    &tf.small,
                    &D2D_RECT_F {
                        left: cl,
                        top: 90.0,
                        right: cr,
                        bottom: 130.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            } else {
                let clip = D2D_RECT_F {
                    left: cl,
                    top: list_top,
                    right: cr,
                    bottom: list_bottom,
                };
                ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                let mut y = list_top - self.wifi_scroll;
                for net in &self.wifi_list.networks {
                    let is_sel = self.wifi_selected.as_deref() == Some(&net.ssid);
                    let asking_pw = self.wifi_ask_pw.as_deref() == Some(&net.ssid);
                    let row_h = if asking_pw {
                        104.0
                    } else if is_sel {
                        74.0
                    } else {
                        38.0
                    };
                    if y + row_h >= list_top && y <= list_bottom {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cl,
                                top: y,
                                right: cr,
                                bottom: y + row_h,
                            },
                            radiusX: 11.0,
                            radiusY: 11.0,
                        };
                        if is_sel || net.connected {
                            ctx.FillRoundedRectangle(&rr, &tile_bg);
                        }
                        icons::draw_wifi_signal(
                            factory,
                            ctx,
                            cl + 16.0,
                            y + 19.0,
                            net.signal,
                            fg_c,
                            with_alpha(muted_c, 0.45),
                        )?;
                        ctx.DrawText(
                            &to_utf16(&net.ssid),
                            &tf.tile_title,
                            &D2D_RECT_F {
                                left: cl + 34.0,
                                top: y + 4.0,
                                right: cr - 74.0,
                                bottom: y + 34.0,
                            },
                            &fg,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if net.security != "open" && net.security != "owe" {
                            icons::draw_lock(factory, ctx, cr - 58.0, y + 19.0, muted_c)?;
                        }
                        let badge = if self.wifi_busy.as_deref() == Some(&net.ssid) {
                            "…"
                        } else if net.connected {
                            "Connected"
                        } else if net.saved {
                            "Saved"
                        } else {
                            ""
                        };
                        if !badge.is_empty() {
                            ctx.DrawText(
                                &to_utf16(badge),
                                &tf.small_right,
                                &D2D_RECT_F {
                                    left: cr - 64.0,
                                    top: y + 4.0,
                                    right: cr - 10.0,
                                    bottom: y + 34.0,
                                },
                                if net.connected { &ok_b } else { &muted },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        if asking_pw {
                            let pw_rect = D2D_RECT_F {
                                left: cl + 10.0,
                                top: y + 40.0,
                                right: cr - 10.0,
                                bottom: y + 66.0,
                            };
                            let border = ctx.CreateSolidColorBrush(
                                &with_alpha(self.palette.accent, alpha),
                                None,
                            )?;
                            ctx.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: pw_rect,
                                    radiusX: 7.0,
                                    radiusY: 7.0,
                                },
                                &border,
                                1.2,
                                None,
                            );
                            let masked: String = if self.wifi_password.is_empty() {
                                "Type password…".to_string()
                            } else {
                                "•".repeat(self.wifi_password.chars().count())
                            };
                            ctx.DrawText(
                                &to_utf16(&masked),
                                &tf.small,
                                &D2D_RECT_F {
                                    left: pw_rect.left + 8.0,
                                    top: pw_rect.top,
                                    right: pw_rect.right - 8.0,
                                    bottom: pw_rect.bottom,
                                },
                                if self.wifi_password.is_empty() {
                                    &muted
                                } else {
                                    &fg
                                },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let by = y + 72.0;
                            ctx.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: cr - 122.0,
                                        top: by,
                                        right: cr - 58.0,
                                        bottom: by + 24.0,
                                    },
                                    radiusX: 6.0,
                                    radiusY: 6.0,
                                },
                                &active_bg,
                            );
                            ctx.DrawText(
                                &to_utf16("Join"),
                                &tf.small_center,
                                &D2D_RECT_F {
                                    left: cr - 122.0,
                                    top: by,
                                    right: cr - 58.0,
                                    bottom: by + 24.0,
                                },
                                &inv,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            ctx.DrawText(
                                &to_utf16("Cancel"),
                                &tf.small_center,
                                &D2D_RECT_F {
                                    left: cr - 52.0,
                                    top: by,
                                    right: cr - 8.0,
                                    bottom: by + 24.0,
                                },
                                &muted,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            if let Some(ref err) = self.wifi_error {
                                ctx.DrawText(
                                    &to_utf16(err),
                                    &tf.small,
                                    &D2D_RECT_F {
                                        left: cl + 10.0,
                                        top: by,
                                        right: cr - 128.0,
                                        bottom: by + 24.0,
                                    },
                                    &err_b,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        } else if is_sel {
                            let by = y + 42.0;
                            let (btn_lbl, btn_r) = if net.connected {
                                ("Disconnect", cl + 96.0)
                            } else {
                                ("Connect", cl + 86.0)
                            };
                            ctx.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: cl + 10.0,
                                        top: by,
                                        right: btn_r,
                                        bottom: by + 24.0,
                                    },
                                    radiusX: 6.0,
                                    radiusY: 6.0,
                                },
                                &active_bg,
                            );
                            ctx.DrawText(
                                &to_utf16(btn_lbl),
                                &tf.small_center,
                                &D2D_RECT_F {
                                    left: cl + 10.0,
                                    top: by,
                                    right: btn_r,
                                    bottom: by + 24.0,
                                },
                                &inv,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            if net.saved {
                                ctx.DrawText(
                                    &to_utf16("Forget"),
                                    &tf.small_center,
                                    &D2D_RECT_F {
                                        left: cr - 72.0,
                                        top: by,
                                        right: cr - 10.0,
                                        bottom: by + 24.0,
                                    },
                                    &muted,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                    }
                    y += row_h + 3.0;
                }
                if self.wifi_list.networks.is_empty() {
                    ctx.DrawText(
                        &to_utf16(if self.wifi_scanning {
                            "Scanning for networks…"
                        } else {
                            "No networks found"
                        }),
                        &tf.media_sub,
                        &D2D_RECT_F {
                            left: cl,
                            top: 88.0,
                            right: cr,
                            bottom: 118.0,
                        },
                        &muted,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                ctx.PopAxisAlignedClip();
            }

            let footer_txt = if let Some(ref err) = self.wifi_error {
                err.as_str()
            } else {
                "More Wi-Fi settings ›"
            };
            ctx.DrawText(
                &to_utf16(footer_txt),
                &tf.small,
                &D2D_RECT_F {
                    left: cl,
                    top: SUB_HEIGHT - 28.0,
                    right: cr,
                    bottom: SUB_HEIGHT - 8.0,
                },
                if self.wifi_error.is_some() {
                    &err_b
                } else {
                    &muted
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn draw_bluetooth_sub(
        &self,
        factory: &ID2D1Factory1,
        ctx: &ID2D1DeviceContext,
        tf: &TextFormats,
        span: (f32, f32),
        alpha: f32,
    ) -> Result<()> {
        self.draw_sub_header(
            factory,
            ctx,
            tf,
            span,
            "Bluetooth",
            self.bluetooth_on,
            alpha,
        )?;
        let (lx, rx) = span;
        let cl = lx + 16.0;
        let cr = rx - 16.0;
        let list_top = 48.0;
        let list_bottom = SUB_HEIGHT - 34.0;
        let fg_c = with_alpha(self.palette.text, alpha);
        let muted_c = with_alpha(self.palette.text_muted, alpha);
        let inv_c = with_alpha(self.palette.active_fg, alpha);

        unsafe {
            let fg = ctx.CreateSolidColorBrush(&fg_c, None)?;
            let muted = ctx.CreateSolidColorBrush(&muted_c, None)?;
            let inv = ctx.CreateSolidColorBrush(&inv_c, None)?;
            let active_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.active_bg, alpha), None)?;
            let tile_bg =
                ctx.CreateSolidColorBrush(&with_alpha(self.palette.tile_bg, alpha), None)?;
            let ok_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.24, 0.86, 0.45, 1.0), alpha), None)?;
            let err_b =
                ctx.CreateSolidColorBrush(&with_alpha(rgba_c(0.96, 0.38, 0.36, 1.0), alpha), None)?;

            if !self.bluetooth_on {
                ctx.DrawText(
                    &to_utf16("Bluetooth is turned off"),
                    &tf.media_sub,
                    &D2D_RECT_F {
                        left: cl,
                        top: 90.0,
                        right: cr,
                        bottom: 130.0,
                    },
                    &muted,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            } else {
                let clip = D2D_RECT_F {
                    left: cl,
                    top: list_top,
                    right: cr,
                    bottom: list_bottom,
                };
                ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                let mut y = list_top - self.bt_scroll;
                for dev in &self.bt_devices {
                    let is_sel = self.bt_selected.as_deref() == Some(&dev.id);
                    let row_h = if is_sel { 74.0 } else { 40.0 };
                    if y + row_h >= list_top && y <= list_bottom {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cl,
                                top: y,
                                right: cr,
                                bottom: y + row_h,
                            },
                            radiusX: 11.0,
                            radiusY: 11.0,
                        };
                        if is_sel || dev.connected {
                            ctx.FillRoundedRectangle(&rr, &tile_bg);
                        }
                        icons::draw_device_kind(factory, ctx, cl + 16.0, y + 20.0, dev.kind, fg_c)?;
                        ctx.DrawText(
                            &to_utf16(&dev.name),
                            &tf.tile_title,
                            &D2D_RECT_F {
                                left: cl + 34.0,
                                top: y + 4.0,
                                right: cr - 78.0,
                                bottom: y + 36.0,
                            },
                            &fg,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let status = if self.bt_busy.as_deref() == Some(&dev.id) {
                            "…".to_string()
                        } else if let Some(b) = dev.battery {
                            if dev.connected {
                                format!("{b}%")
                            } else {
                                "Paired".to_string()
                            }
                        } else if dev.connected {
                            "Connected".to_string()
                        } else {
                            "Paired".to_string()
                        };
                        ctx.DrawText(
                            &to_utf16(&status),
                            &tf.small_right,
                            &D2D_RECT_F {
                                left: cr - 76.0,
                                top: y + 4.0,
                                right: cr - 10.0,
                                bottom: y + 36.0,
                            },
                            if dev.connected { &ok_b } else { &muted },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if is_sel {
                            let by = y + 43.0;
                            if dev.can_connect {
                                let lbl = if dev.connected {
                                    "Disconnect"
                                } else {
                                    "Connect"
                                };
                                ctx.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: cl + 10.0,
                                            top: by,
                                            right: cl + 96.0,
                                            bottom: by + 24.0,
                                        },
                                        radiusX: 6.0,
                                        radiusY: 6.0,
                                    },
                                    &active_bg,
                                );
                                ctx.DrawText(
                                    &to_utf16(lbl),
                                    &tf.small_center,
                                    &D2D_RECT_F {
                                        left: cl + 10.0,
                                        top: by,
                                        right: cl + 96.0,
                                        bottom: by + 24.0,
                                    },
                                    &inv,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            ctx.DrawText(
                                &to_utf16("Remove"),
                                &tf.small_center,
                                &D2D_RECT_F {
                                    left: cr - 72.0,
                                    top: by,
                                    right: cr - 10.0,
                                    bottom: by + 24.0,
                                },
                                &muted,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                    y += row_h + 3.0;
                }
                if self.bt_devices.is_empty() {
                    ctx.DrawText(
                        &to_utf16("No paired devices"),
                        &tf.media_sub,
                        &D2D_RECT_F {
                            left: cl,
                            top: 88.0,
                            right: cr,
                            bottom: 118.0,
                        },
                        &muted,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                ctx.PopAxisAlignedClip();
            }

            let footer_txt = if let Some(ref err) = self.bt_error {
                err.as_str()
            } else {
                "Add device in Bluetooth Settings ›"
            };
            ctx.DrawText(
                &to_utf16(footer_txt),
                &tf.small,
                &D2D_RECT_F {
                    left: cl,
                    top: SUB_HEIGHT - 28.0,
                    right: cr,
                    bottom: SUB_HEIGHT - 8.0,
                },
                if self.bt_error.is_some() {
                    &err_b
                } else {
                    &muted
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }
}

fn initial_panel_for(s: &BloomSettings) -> PanelKind {
    let enabled = s.enabled_panels();
    let preferred = if s.remember_panel {
        s.last_panel
    } else {
        s.default_panel
    };
    if enabled.contains(&preferred) {
        preferred
    } else {
        enabled[0]
    }
}

fn rgba_c(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn dominant_rgb_from_rgba(rgba: &[u8]) -> Option<(f32, f32, f32)> {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut weight_sum = 0u64;
    for px in rgba.chunks_exact(4).step_by(4) {
        let a = u64::from(px[3]);
        if a < 64 {
            continue;
        }
        let r = u64::from(px[0]);
        let g = u64::from(px[1]);
        let b = u64::from(px[2]);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let w = 1 + (max_c - min_c);
        r_sum += r * w;
        g_sum += g * w;
        b_sum += b * w;
        weight_sum += w;
    }
    if weight_sum == 0 {
        return None;
    }
    Some((
        (r_sum as f32 / weight_sum as f32 / 255.0).clamp(0.15, 1.0),
        (g_sum as f32 / weight_sum as f32 / 255.0).clamp(0.15, 1.0),
        (b_sum as f32 / weight_sum as f32 / 255.0).clamp(0.15, 1.0),
    ))
}

fn friendly_wifi_error(code: &str) -> &str {
    match code {
        "wrong-password" => "Wrong password.",
        "password-required" => "Enter the password.",
        "password-length" => "Passwords are 8 to 63 characters.",
        "unsupported" => "Connect in Windows Settings.",
        "not-found" => "Network out of range.",
        "timeout" => "Couldn't connect in time.",
        "no-adapter" => "No Wi-Fi adapter found.",
        "location-denied" => "Location access is off.",
        other => other,
    }
}

fn friendly_bt_error(code: &str) -> &str {
    match code {
        "not-found" => "Refresh and try again.",
        "unsupported" => "Audio devices only.",
        "timeout" => "Device didn't answer.",
        other => other,
    }
}

fn format_net_compact(bps: u64) -> String {
    if bps == 0 {
        "0K".to_string()
    } else if bps < 1024 * 1024 {
        format!("{}K", (bps as f64 / 1024.0).round() as u64)
    } else {
        format!("{:.1}M", bps as f64 / (1024.0 * 1024.0))
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 || val >= 100.0 {
        format!("{val:.0} {}", units[idx])
    } else {
        format!("{val:.1} {}", units[idx])
    }
}

fn format_ms(ms: i64) -> String {
    let total = (ms.max(0) / 1000) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn build_notch_path(
    factory: &ID2D1Factory1,
    x0: f32,
    pill_w: f32,
    h: f32,
    radius: f32,
    closed: bool,
) -> Result<ID2D1PathGeometry> {
    let lx = x0 + FLARE_WIDTH_DIP;
    let rx = lx + pill_w;
    let x1 = rx + FLARE_WIDTH_DIP;
    let r = radius.clamp(1.0, (pill_w * 0.5).min(h * 0.5));
    let side_bottom = (h - r).max(FLARE_WIDTH_DIP);

    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 { X: x0, Y: 0.0 },
            if closed {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            },
        );
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: x0 + 10.0,
                Y: 0.0,
            },
            point2: Vector2 { X: lx, Y: 3.0 },
            point3: Vector2 {
                X: lx,
                Y: FLARE_WIDTH_DIP,
            },
        });
        sink.AddLine(Vector2 {
            X: lx,
            Y: side_bottom,
        });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 { X: lx + r, Y: h },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddLine(Vector2 { X: rx - r, Y: h });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 {
                X: rx,
                Y: side_bottom,
            },
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddLine(Vector2 {
            X: rx,
            Y: FLARE_WIDTH_DIP,
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 { X: rx, Y: 3.0 },
            point2: Vector2 {
                X: x1 - 10.0,
                Y: 0.0,
            },
            point3: Vector2 { X: x1, Y: 0.0 },
        });
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
        Ok(geom.into())
    }
}

fn draw_specular_rim(
    ctx: &ID2D1DeviceContext,
    closed_path: &ID2D1PathGeometry,
    open_path: &ID2D1PathGeometry,
    span: (f32, f32, f32),
    rgb: (f32, f32, f32),
    hover_t: f32,
) -> Result<()> {
    let (x0, x1, h) = span;
    let total_w = (x1 - x0).max(28.0);
    let flare_stop = (FLARE_WIDTH_DIP / total_w).clamp(0.01, 0.45);
    let (lr, lg, lb) = rgb;

    unsafe {
        let fade_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba_c(1.0, 1.0, 1.0, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: flare_stop,
                color: rgba_c(1.0, 1.0, 1.0, 1.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0 - flare_stop,
                color: rgba_c(1.0, 1.0, 1.0, 1.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba_c(1.0, 1.0, 1.0, 0.0),
            },
        ];
        let fade_col = ctx.CreateGradientStopCollection(
            &fade_stops,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_BUFFER_PRECISION_8BPC_UNORM,
            D2D1_EXTEND_MODE_CLAMP,
            D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
        )?;
        let fade_brush = ctx.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x0, Y: 0.0 },
                endPoint: Vector2 { X: x1, Y: 0.0 },
            },
            None,
            &fade_col,
        )?;

        let light_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba_c(lr, lg, lb, 0.16 + 0.04 * hover_t),
            },
            D2D1_GRADIENT_STOP {
                position: 0.45,
                color: rgba_c(lr, lg, lb, 0.22 + 0.05 * hover_t),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba_c(lr, lg, lb, 0.34 + 0.08 * hover_t),
            },
        ];
        let light_col = ctx.CreateGradientStopCollection(
            &light_stops,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_BUFFER_PRECISION_8BPC_UNORM,
            D2D1_EXTEND_MODE_CLAMP,
            D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
        )?;
        let light_brush = ctx.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: 0.0, Y: 0.0 },
                endPoint: Vector2 { X: 0.0, Y: h },
            },
            None,
            &light_col,
        )?;

        let mask_geo: ID2D1Geometry = closed_path.cast()?;
        let opacity_brush: ID2D1Brush = fade_brush.cast()?;
        let mut layer_params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F {
                left: x0,
                top: 0.0,
                right: x1,
                bottom: h + 2.0,
            },
            geometricMask: ManuallyDrop::new(Some(mask_geo)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(Some(opacity_brush)),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };

        ctx.PushLayer(&layer_params, None);
        light_brush.SetOpacity(0.18);
        ctx.DrawGeometry(open_path, &light_brush, 4.0, None);
        light_brush.SetOpacity(0.92);
        ctx.DrawGeometry(open_path, &light_brush, 1.5, None);
        ctx.PopLayer();

        ManuallyDrop::drop(&mut layer_params.geometricMask);
        ManuallyDrop::drop(&mut layer_params.opacityBrush);
    }
    Ok(())
}

fn clamp_region(left: i32, right: i32, bottom: i32, scale: f32) -> (i32, i32, i32, i32) {
    let max_w = (WINDOW_WIDTH_DIP * scale).ceil() as i32;
    let max_h = (WINDOW_HEIGHT_DIP * scale).ceil() as i32;
    (
        left.clamp(0, max_w),
        0,
        right.clamp(1, max_w),
        bottom.clamp(1, max_h),
    )
}

fn read_local_clock_and_date(use_24h: bool) -> (String, (i32, u32, u32)) {
    let st = unsafe { GetLocalTime() };
    let clock = if use_24h {
        format!("{:02}:{:02}", st.wHour, st.wMinute)
    } else {
        let suffix = if st.wHour >= 12 { "PM" } else { "AM" };
        let hour12 = match st.wHour % 12 {
            0 => 12,
            h => h,
        };
        format!("{hour12:02}:{:02} {suffix}", st.wMinute)
    };
    (
        clock,
        (
            i32::from(st.wYear),
            u32::from(st.wMonth),
            u32::from(st.wDay),
        ),
    )
}

pub(crate) fn read_local_date() -> (i32, u32, u32) {
    let st = unsafe { GetLocalTime() };
    (
        i32::from(st.wYear),
        u32::from(st.wMonth),
        u32::from(st.wDay),
    )
}

pub(crate) fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 30,
    }
}

pub fn first_weekday_monday(year: i32, month: u32) -> u32 {
    let offsets = [0i32, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let dow_sun = (y + y / 4 - y / 100 + y / 400 + offsets[(month - 1) as usize] + 1).rem_euclid(7);
    ((dow_sun + 6) % 7) as u32
}

pub fn calendar_rows(year: i32, month: u32, monday_first: bool) -> u32 {
    let first_dow = if monday_first {
        first_weekday_monday(year, month)
    } else {
        (first_weekday_monday(year, month) + 1) % 7
    };
    (first_dow + days_in_month(year, month)).div_ceil(7)
}

fn to_utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn december_2026_calendar_math_matches() {
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(first_weekday_monday(2026, 12), 1);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
    }

    #[test]
    fn notch_modes_smart_fixed_peek_work() {
        let mut ui = IslandUi::new(BloomSettings::default());
        assert!(ui.should_be_visible()); // Smart on desktop

        ui.apply_backend_event(BackendEvent::NotchOverlap {
            overlapped: true,
            fullscreen: false,
            corner_left_covered: false,
            corner_right_covered: false,
            any_app_visible: true,
        });
        assert!(!ui.should_be_visible());

        ui.apply_backend_event(BackendEvent::EdgeHover(true));
        assert!(ui.should_be_visible());

        ui.apply_backend_event(BackendEvent::EdgeHover(false));
        assert!(!ui.should_be_visible());

        ui.settings.notch_mode = NotchMode::Fixed;
        assert!(ui.should_be_visible());

        ui.settings.notch_mode = NotchMode::Peek;
        assert!(!ui.should_be_visible());
    }

    #[test]
    fn wifi_password_input_handles_typing_and_enter() {
        let mut ui = IslandUi::new(BloomSettings::default());
        ui.open_view(ViewMode::WifiSub);
        ui.wifi_ask_pw = Some("HomeWifi".to_string());
        assert!(ui.is_text_input_active());

        for ch in "secret123".chars() {
            ui.on_char(ch);
        }
        assert_eq!(ui.wifi_password, "secret123");

        let (_, act) = ui.on_char('\r');
        assert_eq!(
            act,
            Some(UiAction::WifiConnect {
                ssid: "HomeWifi".to_string(),
                password: Some("secret123".to_string()),
            })
        );
    }

    #[test]
    fn pomodoro_counts_down_and_stops_at_zero() {
        let mut ui = IslandUi::new(BloomSettings::default());
        ui.timer_remaining_secs = 2;
        ui.timer_running = true;
        assert_eq!(ui.tick_pomodoro(), (true, false));
        assert_eq!(ui.tick_pomodoro(), (true, true));
        assert_eq!(ui.tick_pomodoro(), (false, false));
    }

    #[test]
    fn panel_cycling_respects_enabled_panels() {
        let s = BloomSettings {
            system_enabled: false,
            devices_enabled: false,
            ..BloomSettings::default()
        };
        let mut ui = IslandUi::new(s);
        // Initial window is Calendar (index 0).
        assert_eq!(ui.current_view(), ViewMode::Panel(PanelKind::Calendar));
        // Left from leftmost wraps to rightmost (Media).
        assert_eq!(ui.cycle_panel(false), PanelKind::Media);
        // Right from rightmost wraps back to leftmost (Calendar).
        assert_eq!(ui.cycle_panel(true), PanelKind::Calendar);
        // Forward order: Calendar -> CommandCenter -> Media -> Calendar.
        assert_eq!(ui.cycle_panel(true), PanelKind::CommandCenter);
        assert_eq!(ui.cycle_panel(true), PanelKind::Media);
        assert_eq!(ui.cycle_panel(true), PanelKind::Calendar);

        // Collapsing and reopening always opens Calendar by default.
        ui.cycle_panel(true);
        ui.set_expanded(false);
        ui.set_expanded(true);
        assert_eq!(ui.current_view(), ViewMode::Panel(PanelKind::Calendar));
    }

    #[test]
    fn hover_expands_collapsed_width_and_uses_widget_config() {
        let mut ui = IslandUi::new(BloomSettings::default());
        let (collapsed_w, _, _, _) = ui.target_dims();
        assert_eq!(collapsed_w, COLLAPSED_WIDTH);

        ui.set_hovered(true);
        let (hover_w_initial, _, _, _) = ui.target_dims();
        assert!(
            hover_w_initial > 300.0,
            "expected hover width > 300, got {hover_w_initial}"
        );

        ui.apply_backend_event(BackendEvent::Battery(BatteryDetails {
            present: true,
            percent: Some(85),
            ..BatteryDetails::default()
        }));
        ui.apply_backend_event(BackendEvent::Weather(WeatherData {
            temp_c: 20.0,
            kind: WeatherKind::ClearDay,
            city: "London".to_string(),
            lat: 51.5,
            lon: -0.1,
        }));
        let (hover_w_full, _, _, _) = ui.target_dims();
        assert!(
            hover_w_full > 360.0,
            "expected hover width > 360 with weather+battery, got {hover_w_full}"
        );
        assert_eq!(ui.widget_text(StatusWidget::Weather), "20°C");
        ui.settings.weather_fahrenheit = true;
        assert_eq!(ui.widget_text(StatusWidget::Weather), "68°F");

        // target_notch_span_dip covers the target expanded dimensions immediately.
        ui.set_expanded(true);
        let (_, tlx, trx, _, th) = ui.target_notch_span_dip();
        assert!(trx - tlx >= CAL_WIDTH - 0.5);
        assert!(th >= ui.calendar_panel_height() - 0.5);

        assert_eq!(format_net_compact(0), "0K");
        assert_eq!(format_net_compact(42 * 1024), "42K");
        assert_eq!(format_net_compact(2 * 1024 * 1024), "2.0M");
    }

    #[test]
    fn agent_alerts_expand_peek_and_dismiss() {
        let s = BloomSettings {
            notch_mode: NotchMode::Peek,
            ..BloomSettings::default()
        };
        let mut ui = IslandUi::new(s);
        assert!(!ui.should_be_visible());

        ui.apply_backend_event(BackendEvent::AgentAlert(
            crate::core::agents::AgentAlertEvent {
                agent: crate::core::agents::AgentKind::Antigravity,
                state: crate::core::agents::AgentState::Thinking,
                session_id: "agy-1".to_string(),
                title: "bloom".to_string(),
                message: "Thinking…".to_string(),
            },
        ));
        assert!(ui.should_be_visible());
        assert!(ui.is_agent_animating());
        let (w_live, h_live, _, _) = ui.target_dims();
        assert_eq!(w_live, COLLAPSED_AGENT_WIDTH);
        assert_eq!(h_live, COLLAPSED_HEIGHT);

        ui.apply_backend_event(BackendEvent::AgentAlert(
            crate::core::agents::AgentAlertEvent {
                agent: crate::core::agents::AgentKind::Antigravity,
                state: crate::core::agents::AgentState::Done,
                session_id: "agy-1".to_string(),
                title: "bloom".to_string(),
                message: "Finished".to_string(),
            },
        ));
        assert!(!ui.is_agent_animating());
        let (w_toast, h_toast, _, a_toast) = ui.target_dims();
        assert_eq!(w_toast, COLLAPSED_AGENT_WIDTH);
        assert_eq!(h_toast, COLLAPSED_HEIGHT);
        assert_eq!(a_toast, 1.0);

        ui.set_hovered(true);
        let (_, _, _, a_hover) = ui.target_dims();
        assert_eq!(a_hover, 1.0);
        ui.set_hovered(false);

        assert!(ui.agents.dismiss_primary());
        assert!(ui.active_agent().is_none());
        assert!(!ui.should_be_visible());
    }

    #[test]
    fn agent_done_hides_over_fullscreen_and_outside_click_clears_hover() {
        let mut ui = IslandUi::new(BloomSettings::default()); // Smart mode
        ui.apply_backend_event(BackendEvent::NotchOverlap {
            overlapped: true,
            fullscreen: true,
            corner_left_covered: true,
            corner_right_covered: true,
            any_app_visible: true,
        });
        assert!(!ui.should_be_visible());

        // Done peeks over fullscreen app.
        ui.apply_backend_event(BackendEvent::AgentAlert(
            crate::core::agents::AgentAlertEvent {
                agent: crate::core::agents::AgentKind::Antigravity,
                state: crate::core::agents::AgentState::Done,
                session_id: "agy-fs".to_string(),
                title: "bloom".to_string(),
                message: "Done".to_string(),
            },
        ));
        assert!(ui.should_be_visible());

        // Simulate expiry (as prune_agents does after TTL elapses).
        assert!(ui.agents.dismiss_primary());
        assert!(!ui.should_be_visible());
        ui.apply_targets();
        assert_eq!(ui.slide_y.target(), HIDDEN_SLIDE_Y);

        // Outside click while expanded clears stuck edge_hovered/hovered so notch hides.
        ui.apply_backend_event(BackendEvent::EdgeHover(true));
        ui.set_hovered(true);
        ui.set_expanded(true);
        assert!(ui.should_be_visible());
        assert!(ui.apply_backend_event(BackendEvent::OutsideClick));
        assert!(!ui.edge_hovered);
        assert!(!ui.hovered);
        assert!(!ui.should_be_visible());
        assert_eq!(ui.slide_y.target(), HIDDEN_SLIDE_Y);
    }
}
