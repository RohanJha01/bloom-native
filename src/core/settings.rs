//! Persistent settings matching Bloom's `%APPDATA%\bloom\settings.json`
//! format, plus theme palette resolution and Windows Registry autostart.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};

use windows::core::{w, PCWSTR};

static LAST_SELF_SAVE_MS: AtomicI64 = AtomicI64::new(0);

fn epoch_ms_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn ms_since_last_self_save() -> i64 {
    let last = LAST_SELF_SAVE_MS.load(Ordering::Relaxed);
    if last == 0 {
        i64::MAX
    } else {
        epoch_ms_now().saturating_sub(last)
    }
}
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotchMode {
    Smart,
    Fixed,
    Peek,
}

impl NotchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NotchMode::Smart => "smart",
            NotchMode::Fixed => "fixed",
            NotchMode::Peek => "peek",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "fixed" => NotchMode::Fixed,
            "peek" => NotchMode::Peek,
            _ => NotchMode::Smart,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NotchMode::Smart => "Smart",
            NotchMode::Fixed => "Fixed",
            NotchMode::Peek => "Peek",
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            NotchMode::Smart => NotchMode::Fixed,
            NotchMode::Fixed => NotchMode::Peek,
            NotchMode::Peek => NotchMode::Smart,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
    Adaptive,
    Custom,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::Adaptive => "adaptive",
            ThemeMode::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => ThemeMode::Light,
            "adaptive" => ThemeMode::Adaptive,
            "custom" => ThemeMode::Custom,
            _ => ThemeMode::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
            ThemeMode::Adaptive => "Adaptive",
            ThemeMode::Custom => "Custom",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    CommandCenter,
    Calendar,
    System,
    Devices,
    Media,
}

impl PanelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PanelKind::CommandCenter => "command-center",
            PanelKind::Calendar => "calendar",
            PanelKind::System => "system",
            PanelKind::Devices => "devices",
            PanelKind::Media => "media",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "command-center" => Some(PanelKind::CommandCenter),
            "calendar" => Some(PanelKind::Calendar),
            "system" => Some(PanelKind::System),
            "devices" => Some(PanelKind::Devices),
            "media" => Some(PanelKind::Media),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PanelKind::CommandCenter => "Controls",
            PanelKind::Calendar => "Calendar",
            PanelKind::System => "System",
            PanelKind::Devices => "Devices",
            PanelKind::Media => "Music",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudSide {
    Left,
    Right,
}

impl HudSide {
    pub fn as_str(self) -> &'static str {
        match self {
            HudSide::Left => "left",
            HudSide::Right => "right",
        }
    }

    pub fn parse(s: &str, fallback: Self) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => HudSide::Left,
            "right" => HudSide::Right,
            _ => fallback,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            HudSide::Left => "Left",
            HudSide::Right => "Right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaLayout {
    Classic,
    Compact,
}

impl MediaLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaLayout::Classic => "classic",
            MediaLayout::Compact => "compact",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "compact" => MediaLayout::Compact,
            _ => MediaLayout::Classic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaLayout::Classic => "Classic",
            MediaLayout::Compact => "Compact",
        }
    }
}

pub const MAX_WIDGETS_PER_ZONE: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusWidget {
    Weather,
    Battery,
    Cpu,
    Ram,
    Disk,
    Net,
}

impl StatusWidget {
    pub const ALL: [StatusWidget; 6] = [
        StatusWidget::Weather,
        StatusWidget::Battery,
        StatusWidget::Cpu,
        StatusWidget::Ram,
        StatusWidget::Disk,
        StatusWidget::Net,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StatusWidget::Weather => "weather",
            StatusWidget::Battery => "battery",
            StatusWidget::Cpu => "cpu",
            StatusWidget::Ram => "ram",
            StatusWidget::Disk => "disk",
            StatusWidget::Net => "net",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "weather" => Some(StatusWidget::Weather),
            "battery" => Some(StatusWidget::Battery),
            "cpu" => Some(StatusWidget::Cpu),
            "ram" => Some(StatusWidget::Ram),
            "disk" => Some(StatusWidget::Disk),
            "net" => Some(StatusWidget::Net),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StatusWidget::Weather => "Weather",
            StatusWidget::Battery => "Battery",
            StatusWidget::Cpu => "CPU",
            StatusWidget::Ram => "RAM",
            StatusWidget::Disk => "Disk",
            StatusWidget::Net => "Net",
        }
    }

    /// Exact Bloom accent colors from `StatusWidgetConfig.tsx`.
    pub fn color(self) -> D2D1_COLOR_F {
        match self {
            StatusWidget::Weather => rgba(0.376, 0.647, 0.980, 1.0), // #60a5fa
            StatusWidget::Battery => rgba(0.290, 0.871, 0.502, 1.0), // #4ade80
            StatusWidget::Cpu => rgba(0.976, 0.451, 0.086, 1.0),     // #f97316
            StatusWidget::Ram => rgba(0.655, 0.545, 0.980, 1.0),     // #a78bfa
            StatusWidget::Disk => rgba(0.220, 0.741, 0.973, 1.0),    // #38bdf8
            StatusWidget::Net => rgba(0.176, 0.831, 0.749, 1.0),     // #2dd4bf
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusWidgetsConfig {
    pub left: Vec<StatusWidget>,
    pub right: Vec<StatusWidget>,
}

impl Default for StatusWidgetsConfig {
    fn default() -> Self {
        Self {
            left: vec![StatusWidget::Weather, StatusWidget::Battery],
            right: vec![StatusWidget::Cpu, StatusWidget::Ram],
        }
    }
}

impl StatusWidgetsConfig {
    pub fn from_json_str(raw: &str) -> Option<Self> {
        let parsed: serde_json::Value = serde_json::from_str(raw).ok()?;
        let parse_side = |key: &str| -> Vec<StatusWidget> {
            let mut out = Vec::new();
            if let Some(arr) = parsed.get(key).and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(w) = item.as_str().and_then(StatusWidget::parse) {
                        if !out.contains(&w) && out.len() < MAX_WIDGETS_PER_ZONE {
                            out.push(w);
                        }
                    }
                }
            }
            out
        };
        let left = parse_side("left");
        let mut right = parse_side("right");
        right.retain(|w| !left.contains(w));
        Some(Self { left, right })
    }

    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            r#"{"left":["weather","battery"],"right":["cpu","ram"]}"#.to_string()
        })
    }

    pub fn contains(&self, widget: StatusWidget) -> bool {
        self.left.contains(&widget) || self.right.contains(&widget)
    }

    pub fn available(&self) -> Vec<StatusWidget> {
        StatusWidget::ALL
            .iter()
            .copied()
            .filter(|w| !self.contains(*w))
            .collect()
    }

    pub fn uses_system_metrics(&self) -> bool {
        self.left.iter().chain(self.right.iter()).any(|w| {
            matches!(
                w,
                StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk | StatusWidget::Net
            )
        })
    }

    pub fn move_within(&mut self, widget: StatusWidget, delta: isize) -> bool {
        for side in [&mut self.left, &mut self.right] {
            if let Some(idx) = side.iter().position(|&w| w == widget) {
                let target = idx as isize + delta;
                if target >= 0 && (target as usize) < side.len() {
                    side.swap(idx, target as usize);
                    return true;
                }
                return false;
            }
        }
        false
    }

    pub fn swap_side(&mut self, widget: StatusWidget) -> bool {
        if let Some(idx) = self.left.iter().position(|&w| w == widget) {
            if self.right.len() >= MAX_WIDGETS_PER_ZONE {
                return false;
            }
            let item = self.left.remove(idx);
            self.right.push(item);
            return true;
        }
        if let Some(idx) = self.right.iter().position(|&w| w == widget) {
            if self.left.len() >= MAX_WIDGETS_PER_ZONE {
                return false;
            }
            let item = self.right.remove(idx);
            self.left.push(item);
            return true;
        }
        false
    }

    pub fn remove(&mut self, widget: StatusWidget) -> bool {
        let before = self.left.len() + self.right.len();
        self.left.retain(|&w| w != widget);
        self.right.retain(|&w| w != widget);
        (self.left.len() + self.right.len()) != before
    }

    pub fn add_from_pool(&mut self, widget: StatusWidget) -> bool {
        if self.contains(widget) {
            return false;
        }
        if self.left.len() < MAX_WIDGETS_PER_ZONE {
            self.left.push(widget);
            true
        } else if self.right.len() < MAX_WIDGETS_PER_ZONE {
            self.right.push(widget);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub is_light: bool,
    pub bg_rgb: (f32, f32, f32),
    pub collapsed_alpha: f32,
    pub expanded_alpha: f32,
    pub text: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub tile_bg: D2D1_COLOR_F,
    pub tile_hover: D2D1_COLOR_F,
    pub tile_border: D2D1_COLOR_F,
    pub active_bg: D2D1_COLOR_F,
    pub active_fg: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub rim_light: (f32, f32, f32),
}

#[derive(Clone, Debug)]
pub struct BloomSettings {
    pub notch_mode: NotchMode,
    pub edge_delay_ms: u32,
    pub autostart: bool,
    pub remember_panel: bool,
    pub default_panel: PanelKind,
    pub last_panel: PanelKind,
    pub command_center_enabled: bool,
    pub calendar_enabled: bool,
    pub calendar_monday_first: bool,
    pub system_enabled: bool,
    pub devices_enabled: bool,
    pub music_enabled: bool,
    pub music_compact_notch: bool,
    pub media_layout: MediaLayout,
    pub media_ambience_enabled: bool,
    pub media_compact_glow_enabled: bool,
    pub visualizer_enabled: bool,
    pub album_art_enabled: bool,
    pub timer_sound_enabled: bool,
    pub theme_mode: ThemeMode,
    pub theme_color: String,
    pub theme_opacity: f32,
    pub theme_saturation: f32,
    pub theme_brightness: f32,
    pub corners_enabled: bool,
    pub edge_shine_enabled: bool,
    pub scale: f32,
    pub time_format_24h: bool,
    pub low_battery_threshold: u8,
    pub weather_enabled: bool,
    pub weather_fahrenheit: bool,
    pub weather_city: String,
    pub weather_lat: Option<f64>,
    pub weather_lon: Option<f64>,
    pub weather_cached_temp_c: Option<f64>,
    pub weather_cached_condition: String,
    pub status_widgets: StatusWidgetsConfig,
    pub volume_overlay_enabled: bool,
    pub volume_overlay_position: HudSide,
    pub volume_edge_enabled: bool,
    pub brightness_overlay_enabled: bool,
    pub brightness_overlay_position: HudSide,
    pub brightness_edge_enabled: bool,
    pub desktop_calendar_enabled: bool,
    pub desktop_calendar_simple: bool,
    pub desktop_calendar_x: Option<i32>,
    pub desktop_calendar_y: Option<i32>,
    pub desktop_calendar_scale: f32,
    pub desktop_calendar_opacity: f32,
    pub desktop_widgets_locked: bool,
    pub agent_alerts_enabled: bool,
    pub agent_sound_enabled: bool,
}

impl Default for BloomSettings {
    fn default() -> Self {
        Self {
            notch_mode: NotchMode::Smart,
            edge_delay_ms: 150,
            autostart: true,
            remember_panel: false,
            default_panel: PanelKind::Calendar,
            last_panel: PanelKind::Calendar,
            command_center_enabled: true,
            calendar_enabled: true,
            calendar_monday_first: true,
            system_enabled: true,
            devices_enabled: true,
            music_enabled: true,
            music_compact_notch: true,
            media_layout: MediaLayout::Classic,
            media_ambience_enabled: true,
            media_compact_glow_enabled: true,
            visualizer_enabled: true,
            album_art_enabled: true,
            timer_sound_enabled: true,
            theme_mode: ThemeMode::Dark,
            theme_color: "#007aff".to_string(),
            theme_opacity: 0.80,
            theme_saturation: 0.50,
            theme_brightness: 0.15,
            corners_enabled: false,
            edge_shine_enabled: true,
            scale: 1.0,
            time_format_24h: false,
            low_battery_threshold: 20,
            weather_enabled: true,
            weather_fahrenheit: false,
            weather_city: String::new(),
            weather_lat: None,
            weather_lon: None,
            weather_cached_temp_c: None,
            weather_cached_condition: String::new(),
            status_widgets: StatusWidgetsConfig::default(),
            volume_overlay_enabled: true,
            volume_overlay_position: HudSide::Left,
            volume_edge_enabled: true,
            brightness_overlay_enabled: true,
            brightness_overlay_position: HudSide::Right,
            brightness_edge_enabled: true,
            desktop_calendar_enabled: false,
            desktop_calendar_simple: false,
            desktop_calendar_x: None,
            desktop_calendar_y: None,
            desktop_calendar_scale: 1.0,
            desktop_calendar_opacity: 0.90,
            desktop_widgets_locked: false,
            agent_alerts_enabled: true,
            agent_sound_enabled: false,
        }
    }
}

impl BloomSettings {
    pub fn settings_dir() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            PathBuf::from(appdata).join("bloom")
        } else {
            PathBuf::from(".")
        }
    }

    pub fn settings_path() -> PathBuf {
        Self::settings_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        match std::fs::read_to_string(&path) {
            Ok(content) => Self::from_json_str(&content),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = Self::settings_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("settings.json");
        let tmp = dir.join("settings.json.tmp");
        let json = self.to_json_string()?;
        std::fs::write(&tmp, json.as_bytes()).map_err(|e| e.to_string())?;
        LAST_SELF_SAVE_MS.store(epoch_ms_now(), Ordering::Relaxed);
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
    }

    pub fn from_json_str(content: &str) -> Self {
        let mut s = Self::default();
        let Ok(map) = serde_json::from_str::<HashMap<String, serde_json::Value>>(content) else {
            return s;
        };

        let get_str = |k: &str| {
            map.get(k).and_then(|v| {
                if let Some(st) = v.as_str() {
                    Some(st.to_string())
                } else if v.is_boolean() || v.is_number() {
                    Some(v.to_string())
                } else {
                    None
                }
            })
        };
        let get_bool = |k: &str, default: bool| match get_str(k).as_deref() {
            Some("true") | Some("1") => true,
            Some("false") | Some("0") => false,
            _ => default,
        };

        if let Some(v) = get_str("bloom-notch-mode") {
            s.notch_mode = NotchMode::parse(&v);
        }
        if let Some(v) = get_str("bloom-notch-edge-delay").and_then(|x| x.parse::<u32>().ok()) {
            s.edge_delay_ms = v.min(1500);
        }
        s.autostart = get_bool("bloom-autostart", s.autostart);
        s.remember_panel = get_bool("bloom-notch-remember-panel", s.remember_panel);
        if let Some(p) = get_str("bloom-notch-default-panel").and_then(|x| PanelKind::parse(&x)) {
            s.default_panel = p;
        }
        if let Some(p) = get_str("bloom-notch-last-panel").and_then(|x| PanelKind::parse(&x)) {
            s.last_panel = p;
        }
        s.command_center_enabled = get_bool(
            "bloom-notch-command-center-enabled",
            s.command_center_enabled,
        );
        s.calendar_enabled = get_bool("bloom-calendar-enabled", s.calendar_enabled);
        s.calendar_monday_first = get_bool("bloom-calendar-monday-first", s.calendar_monday_first);
        s.system_enabled = get_bool("bloom-notch-system-enabled", s.system_enabled);
        s.devices_enabled = get_bool("bloom-notch-devices-enabled", s.devices_enabled);
        s.music_enabled = get_bool("bloom-music-mode-enabled", s.music_enabled);
        s.music_compact_notch = get_bool("bloom-music-compact-notch", s.music_compact_notch);
        if let Some(v) = get_str("bloom-media-layout") {
            s.media_layout = MediaLayout::parse(&v);
        }
        s.media_ambience_enabled =
            get_bool("bloom-media-ambience-enabled", s.media_ambience_enabled);
        s.media_compact_glow_enabled = get_bool(
            "bloom-media-compact-glow-enabled",
            s.media_compact_glow_enabled,
        );
        s.visualizer_enabled = get_bool(
            "bloom-media-visualizer-enabled",
            get_bool("bloom-visualizer-enabled", s.visualizer_enabled),
        );
        s.album_art_enabled = get_bool("bloom-media-album-art-enabled", s.album_art_enabled);
        s.timer_sound_enabled = get_bool("bloom-timer-sound-enabled", s.timer_sound_enabled);

        if let Some(v) = get_str("bloom-theme-mode") {
            s.theme_mode = ThemeMode::parse(&v);
        }
        if let Some(v) = get_str("bloom-theme-color") {
            if parse_hex_rgb(&v).is_some() {
                s.theme_color = v;
            }
        }
        if let Some(v) = get_str("bloom-theme-opacity").and_then(|x| x.parse::<f32>().ok()) {
            s.theme_opacity = v.clamp(0.10, 1.0);
        }
        if let Some(v) = get_str("bloom-theme-saturation").and_then(|x| x.parse::<f32>().ok()) {
            s.theme_saturation = v.clamp(0.0, 1.0);
        }
        if let Some(v) = get_str("bloom-theme-brightness").and_then(|x| x.parse::<f32>().ok()) {
            s.theme_brightness = v.clamp(0.0, 1.0);
        }
        s.corners_enabled = get_bool("bloom-corners-enabled", s.corners_enabled);
        s.edge_shine_enabled = get_bool("bloom-edge-shine-enabled", s.edge_shine_enabled);
        if let Some(v) = get_str("bloom-scale").and_then(|x| x.parse::<f32>().ok()) {
            s.scale = v.clamp(0.80, 1.30);
        }
        s.time_format_24h = get_bool("bloom-time-format-24h", s.time_format_24h);
        if let Some(v) = get_str("bloom-low-battery-threshold").and_then(|x| x.parse::<u8>().ok()) {
            s.low_battery_threshold = v.clamp(5, 50);
        }
        s.weather_enabled = get_bool("bloom-weather-enabled", s.weather_enabled);
        if let Some(v) = get_str("bloom-temp-unit") {
            s.weather_fahrenheit = v.trim().eq_ignore_ascii_case("fahrenheit");
        }
        if let Some(v) = get_str("bloom-weather-city") {
            s.weather_city = v;
        }
        s.weather_lat = get_str("bloom-weather-lat")
            .and_then(|x| x.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        s.weather_lon = get_str("bloom-weather-lon")
            .and_then(|x| x.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        s.weather_cached_temp_c = get_str("bloom-weather-cached-temp")
            .and_then(|x| x.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        if let Some(v) = get_str("bloom-weather-cached-condition") {
            s.weather_cached_condition = v;
        }
        if let Some(raw) = map.get("bloom-status-widgets") {
            let parsed = if let Some(raw_str) = raw.as_str() {
                StatusWidgetsConfig::from_json_str(raw_str)
            } else {
                StatusWidgetsConfig::from_json_str(&raw.to_string())
            };
            if let Some(cfg) = parsed {
                s.status_widgets = cfg;
            }
        }
        s.volume_overlay_enabled =
            get_bool("bloom-volume-overlay-enabled", s.volume_overlay_enabled);
        if let Some(v) = get_str("bloom-volume-overlay-position") {
            s.volume_overlay_position = HudSide::parse(&v, HudSide::Left);
        }
        s.volume_edge_enabled = get_bool("bloom-volume-edge-enabled", s.volume_edge_enabled);
        s.brightness_overlay_enabled = get_bool(
            "bloom-brightness-overlay-enabled",
            s.brightness_overlay_enabled,
        );
        if let Some(v) = get_str("bloom-brightness-overlay-position") {
            s.brightness_overlay_position = HudSide::parse(&v, HudSide::Right);
        }
        s.brightness_edge_enabled =
            get_bool("bloom-brightness-edge-enabled", s.brightness_edge_enabled);
        s.desktop_calendar_enabled =
            get_bool("bloom-desktop-calendar-enabled", s.desktop_calendar_enabled);
        s.desktop_calendar_simple =
            get_bool("bloom-desktop-calendar-simple", s.desktop_calendar_simple);
        s.desktop_calendar_x = get_str("bloom-desktop-calendar-x").and_then(|x| x.parse().ok());
        s.desktop_calendar_y = get_str("bloom-desktop-calendar-y").and_then(|x| x.parse().ok());
        if let Some(v) = get_str("bloom-desktop-calendar-scale").and_then(|x| x.parse::<f32>().ok())
        {
            s.desktop_calendar_scale = v.clamp(0.70, 1.60);
        }
        if let Some(v) =
            get_str("bloom-desktop-calendar-opacity").and_then(|x| x.parse::<f32>().ok())
        {
            s.desktop_calendar_opacity = v.clamp(0.25, 1.0);
        }
        s.desktop_widgets_locked =
            get_bool("bloom-desktop-widgets-locked", s.desktop_widgets_locked);
        s.agent_alerts_enabled = get_bool("bloom-agent-alerts-enabled", s.agent_alerts_enabled);
        s.agent_sound_enabled = get_bool("bloom-agent-sound-enabled", s.agent_sound_enabled);
        if !map.contains_key("bloom-notch-panel-order-v2") {
            s.remember_panel = false;
            s.default_panel = PanelKind::Calendar;
            s.last_panel = PanelKind::Calendar;
        }
        s
    }

    pub fn to_json_string(&self) -> Result<String, String> {
        let mut map = serde_json::Map::new();
        let b = |v: bool| serde_json::Value::String(if v { "true" } else { "false" }.to_string());
        let s = |v: &str| serde_json::Value::String(v.to_string());

        map.insert("bloom-notch-mode".into(), s(self.notch_mode.as_str()));
        map.insert(
            "bloom-notch-edge-delay".into(),
            s(&self.edge_delay_ms.to_string()),
        );
        map.insert("bloom-autostart".into(), b(self.autostart));
        map.insert("bloom-notch-remember-panel".into(), b(self.remember_panel));
        map.insert(
            "bloom-notch-default-panel".into(),
            s(self.default_panel.as_str()),
        );
        map.insert("bloom-notch-last-panel".into(), s(self.last_panel.as_str()));
        map.insert(
            "bloom-notch-command-center-enabled".into(),
            b(self.command_center_enabled),
        );
        map.insert("bloom-calendar-enabled".into(), b(self.calendar_enabled));
        map.insert(
            "bloom-calendar-monday-first".into(),
            b(self.calendar_monday_first),
        );
        map.insert("bloom-notch-system-enabled".into(), b(self.system_enabled));
        map.insert(
            "bloom-notch-devices-enabled".into(),
            b(self.devices_enabled),
        );
        map.insert("bloom-music-mode-enabled".into(), b(self.music_enabled));
        map.insert(
            "bloom-music-compact-notch".into(),
            b(self.music_compact_notch),
        );
        map.insert("bloom-media-layout".into(), s(self.media_layout.as_str()));
        map.insert(
            "bloom-media-ambience-enabled".into(),
            b(self.media_ambience_enabled),
        );
        map.insert(
            "bloom-media-compact-glow-enabled".into(),
            b(self.media_compact_glow_enabled),
        );
        map.insert(
            "bloom-media-visualizer-enabled".into(),
            b(self.visualizer_enabled),
        );
        map.insert(
            "bloom-media-album-art-enabled".into(),
            b(self.album_art_enabled),
        );
        map.insert(
            "bloom-timer-sound-enabled".into(),
            b(self.timer_sound_enabled),
        );
        map.insert("bloom-theme-mode".into(), s(self.theme_mode.as_str()));
        map.insert("bloom-theme-color".into(), s(&self.theme_color));
        map.insert(
            "bloom-theme-opacity".into(),
            s(&format!("{:.2}", self.theme_opacity)),
        );
        map.insert(
            "bloom-theme-saturation".into(),
            s(&format!("{:.2}", self.theme_saturation)),
        );
        map.insert(
            "bloom-theme-brightness".into(),
            s(&format!("{:.2}", self.theme_brightness)),
        );
        map.insert("bloom-corners-enabled".into(), b(self.corners_enabled));
        map.insert(
            "bloom-edge-shine-enabled".into(),
            b(self.edge_shine_enabled),
        );
        map.insert("bloom-scale".into(), s(&format!("{:.2}", self.scale)));
        map.insert("bloom-time-format-24h".into(), b(self.time_format_24h));
        map.insert(
            "bloom-low-battery-threshold".into(),
            s(&self.low_battery_threshold.to_string()),
        );
        map.insert("bloom-weather-enabled".into(), b(self.weather_enabled));
        map.insert(
            "bloom-temp-unit".into(),
            s(if self.weather_fahrenheit {
                "fahrenheit"
            } else {
                "celsius"
            }),
        );
        if !self.weather_city.is_empty() {
            map.insert("bloom-weather-city".into(), s(&self.weather_city));
        }
        if let Some(lat) = self.weather_lat {
            map.insert("bloom-weather-lat".into(), s(&format!("{lat:.4}")));
        }
        if let Some(lon) = self.weather_lon {
            map.insert("bloom-weather-lon".into(), s(&format!("{lon:.4}")));
        }
        if let Some(temp) = self.weather_cached_temp_c {
            map.insert("bloom-weather-cached-temp".into(), s(&format!("{temp:.1}")));
        }
        if !self.weather_cached_condition.is_empty() {
            map.insert(
                "bloom-weather-cached-condition".into(),
                s(&self.weather_cached_condition),
            );
        }
        map.insert(
            "bloom-status-widgets".into(),
            s(&self.status_widgets.to_json_string()),
        );
        map.insert(
            "bloom-volume-overlay-enabled".into(),
            b(self.volume_overlay_enabled),
        );
        map.insert(
            "bloom-volume-overlay-position".into(),
            s(self.volume_overlay_position.as_str()),
        );
        map.insert(
            "bloom-volume-edge-enabled".into(),
            b(self.volume_edge_enabled),
        );
        map.insert(
            "bloom-brightness-overlay-enabled".into(),
            b(self.brightness_overlay_enabled),
        );
        map.insert(
            "bloom-brightness-overlay-position".into(),
            s(self.brightness_overlay_position.as_str()),
        );
        map.insert(
            "bloom-brightness-edge-enabled".into(),
            b(self.brightness_edge_enabled),
        );
        map.insert(
            "bloom-desktop-calendar-enabled".into(),
            b(self.desktop_calendar_enabled),
        );
        map.insert(
            "bloom-desktop-calendar-simple".into(),
            b(self.desktop_calendar_simple),
        );
        if let Some(x) = self.desktop_calendar_x {
            map.insert("bloom-desktop-calendar-x".into(), s(&x.to_string()));
        }
        if let Some(y) = self.desktop_calendar_y {
            map.insert("bloom-desktop-calendar-y".into(), s(&y.to_string()));
        }
        map.insert(
            "bloom-desktop-calendar-scale".into(),
            s(&format!(
                "{:.2}",
                self.desktop_calendar_scale.clamp(0.70, 1.60)
            )),
        );
        map.insert(
            "bloom-desktop-calendar-opacity".into(),
            s(&format!(
                "{:.2}",
                self.desktop_calendar_opacity.clamp(0.25, 1.0)
            )),
        );
        map.insert(
            "bloom-desktop-widgets-locked".into(),
            b(self.desktop_widgets_locked),
        );
        map.insert(
            "bloom-agent-alerts-enabled".into(),
            b(self.agent_alerts_enabled),
        );
        map.insert(
            "bloom-agent-sound-enabled".into(),
            b(self.agent_sound_enabled),
        );
        map.insert("bloom-notch-panel-order-v2".into(), b(true));

        serde_json::to_string_pretty(&serde_json::Value::Object(map)).map_err(|e| e.to_string())
    }

    pub fn enabled_panels(&self) -> Vec<PanelKind> {
        let mut out = Vec::new();
        if self.calendar_enabled {
            out.push(PanelKind::Calendar);
        }
        if self.command_center_enabled {
            out.push(PanelKind::CommandCenter);
        }
        if self.system_enabled {
            out.push(PanelKind::System);
        }
        if self.devices_enabled {
            out.push(PanelKind::Devices);
        }
        if self.music_enabled {
            out.push(PanelKind::Media);
        }
        if out.is_empty() {
            out.push(PanelKind::Calendar);
        }
        out
    }

    pub fn enabled_panel_count(&self) -> usize {
        self.enabled_panels().len()
    }

    pub fn resolve_palette(&self) -> ThemePalette {
        let op = self.theme_opacity.clamp(0.25, 1.0);
        // Hovering or expanding always transitions to full 100% opacity.
        let op_exp = 1.0;
        let custom_rgb = parse_hex_rgb(&self.theme_color).unwrap_or((0.0, 0.48, 1.0));
        let accent_rgb = match self.theme_mode {
            ThemeMode::Adaptive => read_windows_accent_rgb().unwrap_or(custom_rgb),
            _ => custom_rgb,
        };

        match self.theme_mode {
            ThemeMode::Light => ThemePalette {
                is_light: true,
                bg_rgb: (0.961, 0.961, 0.969), // rgb(245, 245, 247)
                collapsed_alpha: op,
                expanded_alpha: op_exp,
                text: rgba(0.110, 0.110, 0.118, 1.0), // #1c1c1e
                text_muted: rgba(0.110, 0.110, 0.118, 0.65),
                tile_bg: rgba(0.0, 0.0, 0.0, 0.04),
                tile_hover: rgba(0.0, 0.0, 0.0, 0.09),
                tile_border: rgba(0.0, 0.0, 0.0, 0.12),
                active_bg: rgba(0.08, 0.08, 0.10, 0.96),
                active_fg: rgba(1.0, 1.0, 1.0, 1.0),
                accent: rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.98),
                divider: rgba(0.0, 0.0, 0.0, 0.10),
                rim_light: (0.0, 0.0, 0.0),
            },
            ThemeMode::Custom | ThemeMode::Adaptive => {
                // Match `src/theme.ts`: keep accent hue, apply saturation/brightness sliders.
                let (h, _, _) = rgb_to_hsl(accent_rgb.0, accent_rgb.1, accent_rgb.2);
                let bg = hsl_to_rgb(
                    h,
                    self.theme_saturation.clamp(0.0, 1.0),
                    self.theme_brightness.clamp(0.0, 1.0),
                );
                let is_light = self.theme_brightness > 0.55;
                if is_light {
                    ThemePalette {
                        is_light: true,
                        bg_rgb: bg,
                        collapsed_alpha: op,
                        expanded_alpha: op_exp,
                        text: rgba(0.11, 0.11, 0.12, 0.96),
                        text_muted: rgba(0.11, 0.11, 0.12, 0.65),
                        tile_bg: rgba(0.0, 0.0, 0.0, 0.06),
                        tile_hover: rgba(0.0, 0.0, 0.0, 0.12),
                        tile_border: rgba(0.0, 0.0, 0.0, 0.12),
                        active_bg: rgba(0.09, 0.09, 0.11, 0.95),
                        active_fg: rgba(1.0, 1.0, 1.0, 0.98),
                        accent: rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.96),
                        divider: rgba(0.0, 0.0, 0.0, 0.10),
                        rim_light: (0.0, 0.0, 0.0),
                    }
                } else {
                    ThemePalette {
                        is_light: false,
                        bg_rgb: bg,
                        collapsed_alpha: op,
                        expanded_alpha: op_exp,
                        text: rgba(1.0, 1.0, 1.0, 0.96),
                        text_muted: rgba(0.92, 0.93, 0.98, 0.65),
                        tile_bg: rgba(1.0, 1.0, 1.0, 0.07),
                        tile_hover: rgba(1.0, 1.0, 1.0, 0.14),
                        tile_border: rgba(1.0, 1.0, 1.0, 0.14),
                        active_bg: rgba(1.0, 1.0, 1.0, 0.97),
                        active_fg: rgba(0.07, 0.07, 0.09, 1.0),
                        accent: rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.96),
                        divider: rgba(1.0, 1.0, 1.0, 0.10),
                        rim_light: (1.0, 1.0, 1.0),
                    }
                }
            }
            ThemeMode::Dark => ThemePalette {
                is_light: false,
                bg_rgb: (0.0, 0.0, 0.0),
                collapsed_alpha: op,
                expanded_alpha: op_exp,
                text: rgba(1.0, 1.0, 1.0, 1.0),
                text_muted: rgba(1.0, 1.0, 1.0, 0.60),
                tile_bg: rgba(1.0, 1.0, 1.0, 0.04),
                tile_hover: rgba(1.0, 1.0, 1.0, 0.10),
                tile_border: rgba(1.0, 1.0, 1.0, 0.10),
                active_bg: rgba(1.0, 1.0, 1.0, 0.98),
                active_fg: rgba(0.05, 0.05, 0.06, 1.0),
                accent: rgba(0.24, 0.86, 0.45, 0.95),
                divider: rgba(1.0, 1.0, 1.0, 0.08),
                rim_light: (1.0, 1.0, 1.0),
            },
        }
    }
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn with_alpha(c: D2D1_COLOR_F, mul: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: (c.a * mul).clamp(0.0, 1.0),
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(f32, f32, f32)> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0))
    } else {
        None
    }
}

pub fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    (h, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r1 + m, g1 + m, b1 + m)
}

fn read_windows_accent_rgb() -> Option<(f32, f32, f32)> {
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    // DWM AccentColor is stored as ABGR.
    let r = (val & 0xFF) as f32 / 255.0;
    let g = ((val >> 8) & 0xFF) as f32 / 255.0;
    let b = ((val >> 16) & 0xFF) as f32 / 255.0;
    Some((r, g, b))
}

pub fn is_autostart_enabled() -> bool {
    let mut buf = [0u16; 260];
    let mut size = std::mem::size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            w!("BloomNative"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .is_ok()
    }
}

pub fn sync_autostart_registry(enabled: bool) {
    let _ = set_autostart_enabled(enabled);
}

pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| e.to_string())?;

        let result = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value = format!("\"{}\"", exe.display());
            let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
            RegSetValueExW(hkey, w!("BloomNative"), Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| e.to_string())
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(w!("BloomNative").as_ptr()));
            Ok(())
        };
        let _ = RegCloseKey(hkey);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_json_and_handles_defaults() {
        let s = BloomSettings {
            notch_mode: NotchMode::Peek,
            edge_delay_ms: 250,
            theme_mode: ThemeMode::Custom,
            theme_color: "#ff375f".to_string(),
            time_format_24h: true,
            low_battery_threshold: 15,
            ..BloomSettings::default()
        };

        let json = s.to_json_string().unwrap();
        let parsed = BloomSettings::from_json_str(&json);
        assert_eq!(parsed.notch_mode, NotchMode::Peek);
        assert_eq!(parsed.edge_delay_ms, 250);
        assert_eq!(parsed.theme_mode, ThemeMode::Custom);
        assert_eq!(parsed.theme_color, "#ff375f");
        assert!(parsed.time_format_24h);
        assert_eq!(parsed.low_battery_threshold, 15);
    }

    #[test]
    fn enabled_panels_always_has_fallback() {
        let s = BloomSettings {
            command_center_enabled: false,
            calendar_enabled: false,
            system_enabled: false,
            devices_enabled: false,
            music_enabled: false,
            ..BloomSettings::default()
        };
        assert_eq!(s.enabled_panels(), vec![PanelKind::Calendar]);
    }

    #[test]
    fn parses_hex_colors() {
        assert_eq!(parse_hex_rgb("#000000"), Some((0.0, 0.0, 0.0)));
        assert_eq!(parse_hex_rgb("#ffffff"), Some((1.0, 1.0, 1.0)));
        assert_eq!(parse_hex_rgb("invalid"), None);
    }

    #[test]
    fn status_widgets_config_mutations_and_round_trip() {
        let mut cfg = StatusWidgetsConfig::default();
        assert_eq!(cfg.left, vec![StatusWidget::Weather, StatusWidget::Battery]);
        assert_eq!(cfg.right, vec![StatusWidget::Cpu, StatusWidget::Ram]);
        assert_eq!(cfg.available(), vec![StatusWidget::Disk, StatusWidget::Net]);
        assert!(cfg.uses_system_metrics());

        // Cannot add when both sides are full.
        assert!(!cfg.add_from_pool(StatusWidget::Disk));
        // Reorder within left.
        assert!(cfg.move_within(StatusWidget::Battery, -1));
        assert_eq!(cfg.left, vec![StatusWidget::Battery, StatusWidget::Weather]);
        // Remove and swap across.
        assert!(cfg.remove(StatusWidget::Ram));
        assert!(cfg.swap_side(StatusWidget::Weather));
        assert_eq!(cfg.left, vec![StatusWidget::Battery]);
        assert_eq!(cfg.right, vec![StatusWidget::Cpu, StatusWidget::Weather]);
        // Now pool item fits in left.
        assert!(cfg.add_from_pool(StatusWidget::Disk));
        assert_eq!(cfg.left, vec![StatusWidget::Battery, StatusWidget::Disk]);

        let s = BloomSettings {
            weather_enabled: true,
            weather_fahrenheit: true,
            weather_city: "London".to_string(),
            weather_lat: Some(51.5072),
            weather_lon: Some(-0.1276),
            weather_cached_temp_c: Some(14.3),
            status_widgets: cfg.clone(),
            ..BloomSettings::default()
        };
        let json = s.to_json_string().unwrap();
        let parsed = BloomSettings::from_json_str(&json);
        assert!(parsed.weather_enabled);
        assert!(parsed.weather_fahrenheit);
        assert_eq!(parsed.weather_city, "London");
        assert!((parsed.weather_lat.unwrap() - 51.5072).abs() < 0.001);
        assert!((parsed.weather_lon.unwrap() + 0.1276).abs() < 0.001);
        assert!((parsed.weather_cached_temp_c.unwrap() - 14.3).abs() < 0.1);
        assert_eq!(parsed.status_widgets, cfg);
    }

    #[test]
    fn hsl_conversion_and_new_settings_round_trip() {
        let (h, s, l) = rgb_to_hsl(0.0, 0.48, 1.0);
        let (r, g, b) = hsl_to_rgb(h, s, l);
        assert!(r.abs() < 0.02);
        assert!((g - 0.48).abs() < 0.02);
        assert!((b - 1.0).abs() < 0.02);

        let st = BloomSettings {
            autostart: false,
            corners_enabled: true,
            theme_saturation: 0.72,
            theme_brightness: 0.65,
            weather_cached_condition: "clear-night".to_string(),
            media_layout: MediaLayout::Compact,
            media_ambience_enabled: false,
            media_compact_glow_enabled: false,
            volume_overlay_enabled: false,
            volume_overlay_position: HudSide::Right,
            volume_edge_enabled: false,
            brightness_overlay_enabled: true,
            brightness_overlay_position: HudSide::Left,
            brightness_edge_enabled: true,
            desktop_calendar_enabled: true,
            desktop_calendar_x: Some(120),
            desktop_calendar_y: Some(240),
            desktop_calendar_scale: 1.25,
            desktop_calendar_opacity: 0.72,
            desktop_widgets_locked: true,
            agent_alerts_enabled: false,
            agent_sound_enabled: true,
            ..BloomSettings::default()
        };
        let json = st.to_json_string().unwrap();
        let parsed = BloomSettings::from_json_str(&json);
        assert!(BloomSettings::default().autostart);
        assert!(!BloomSettings::default().remember_panel);
        assert_eq!(BloomSettings::default().default_panel, PanelKind::Calendar);
        assert!(!parsed.autostart);
        assert!(parsed.corners_enabled);
        assert!((parsed.theme_saturation - 0.72).abs() < 0.01);
        assert!((parsed.theme_brightness - 0.65).abs() < 0.01);
        assert_eq!(parsed.weather_cached_condition, "clear-night");
        assert_eq!(parsed.media_layout, MediaLayout::Compact);
        assert!(!parsed.media_ambience_enabled);
        assert!(!parsed.media_compact_glow_enabled);
        assert!(!parsed.volume_overlay_enabled);
        assert_eq!(parsed.volume_overlay_position, HudSide::Right);
        assert!(!parsed.volume_edge_enabled);
        assert!(parsed.brightness_overlay_enabled);
        assert_eq!(parsed.brightness_overlay_position, HudSide::Left);
        assert!(parsed.brightness_edge_enabled);
        assert!(parsed.desktop_calendar_enabled);
        assert_eq!(parsed.desktop_calendar_x, Some(120));
        assert_eq!(parsed.desktop_calendar_y, Some(240));
        assert!((parsed.desktop_calendar_scale - 1.25).abs() < 0.01);
        assert!((parsed.desktop_calendar_opacity - 0.72).abs() < 0.01);
        assert!(parsed.desktop_widgets_locked);
        assert!(BloomSettings::default().agent_alerts_enabled);
        assert!(!parsed.agent_alerts_enabled);
        assert!(parsed.agent_sound_enabled);

        // Pre-v2 settings migrate initial notch panel to Calendar.
        let legacy =
            r#"{"bloom-notch-remember-panel":"true","bloom-notch-default-panel":"command-center"}"#;
        let migrated = BloomSettings::from_json_str(legacy);
        assert!(!migrated.remember_panel);
        assert_eq!(migrated.default_panel, PanelKind::Calendar);
        assert_eq!(migrated.last_panel, PanelKind::Calendar);
    }
}
