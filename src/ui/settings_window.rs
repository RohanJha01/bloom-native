//! 100% native Win32 + Direct2D/DirectComposition Bloom Settings window.
//! Created on demand from the same UI thread as the Island and destroyed on
//! close so it consumes 0 MB RAM while not open.

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow,
    HTCAPTION, HTCLIENT, IDC_ARROW, SW_SHOW, WM_APP, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_TIMER, WNDCLASSW,
    WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_POPUP, WS_VISIBLE,
};
use windows_numerics::Vector2;

use crate::core::settings::{
    parse_hex_rgb, set_autostart_enabled, with_alpha, BloomSettings, HudSide, MediaLayout,
    NotchMode, PanelKind, StatusWidget, ThemeMode, MAX_WIDGETS_PER_ZONE,
};
use crate::core::weather::{CityResult, WeatherKind, DEFAULT_CITY};
use crate::render::gpu::{DCompSurface, TextFormats};
use crate::render::icons;

pub const WM_APP_SETTINGS_CHANGED: u32 = WM_APP + 2;
pub const WM_APP_SETTINGS_QUIT: u32 = WM_APP + 3;
pub const WM_APP_OPEN_FOLDER: u32 = WM_APP + 4;
pub const WM_APP_WEATHER_REFRESH: u32 = WM_APP + 5;
pub const WM_APP_CITY_SEARCH: u32 = WM_APP + 6;
pub const WM_APP_SETTINGS_RESTART: u32 = WM_APP + 7;
pub const WM_APP_TEST_AGENT_ALERT: u32 = WM_APP + 8;

const CITY_SEARCH_TIMER_ID: usize = 101;
const CONTENT_TOP: f32 = 74.0;
const CONTENT_BOTTOM: f32 = WIN_H - 16.0;

const WIN_W: f32 = 740.0;
const WIN_H: f32 = 520.0;
const SIDEBAR_W: f32 = 186.0;
const TITLEBAR_H: f32 = 42.0;

const SWATCHES: [&str; 6] = [
    "#007aff", "#af52de", "#ff375f", "#ff9f0a", "#30d158", "#0a84ff",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    General,
    Appearance,
    Notch,
    Overlays,
    Desktop,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CtrlId {
    Close,
    Tab(Tab),
    Autostart,
    Time24h,
    LowBatterySlider,
    ResetSettings,
    RestartBloom,
    ThemeMode(ThemeMode),
    Swatch(usize),
    OpacitySlider,
    SaturationSlider,
    BrightnessSlider,
    EdgeShine,
    CornersEnabled,
    ScaleSlider,
    NotchMode(NotchMode),
    EdgeDelaySlider,
    ToggleCC,
    ToggleCal,
    ToggleSys,
    ToggleDev,
    ToggleMusic,
    RememberPanel,
    DefaultPanel(PanelKind),
    CalMondayFirst,
    TimerSound,
    CompactMusic,
    MediaLayoutClassic,
    MediaLayoutCompact,
    MediaAmbience,
    MediaCompactGlow,
    Visualizer,
    AlbumArt,
    WeatherToggle,
    WeatherUnitC,
    WeatherUnitF,
    WeatherCityInput,
    WeatherCityClear,
    WeatherCityResult(usize),
    WidgetsHeader,
    WidgetMoveLeft(StatusWidget),
    WidgetMoveRight(StatusWidget),
    WidgetSwap(StatusWidget),
    WidgetRemove(StatusWidget),
    WidgetAdd(StatusWidget),
    AgentAlertsToggle,
    AgentSoundToggle,
    TestAgyAlert,
    TestClaudeAlert,
    VolumeOverlayToggle,
    VolumeSide(HudSide),
    VolumeEdgeToggle,
    BrightnessOverlayToggle,
    BrightnessSide(HudSide),
    BrightnessEdgeToggle,
    DesktopCalendarToggle,
    DesktopCalendarSimpleToggle,
    DesktopCalendarScaleSlider,
    DesktopCalendarSizePreset(u16),
    DesktopCalendarOpacitySlider,
    DesktopWidgetsLockToggle,
    DesktopWidgetsResetPos,
    OpenFolder,
    QuitBloom,
}

struct CtrlHit {
    id: CtrlId,
    rect: D2D_RECT_F,
}

fn hit_contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

struct SettingsState {
    hwnd: HWND,
    island_hwnd: isize,
    surface: DCompSurface,
    settings: BloomSettings,
    active_tab: Tab,
    scroll: f32,
    dpi: f32,
    adapter_name: String,
    dragging: Option<CtrlId>,
    city_focused: bool,
    city_query: String,
    city_results: Vec<CityResult>,
    pending_city_query: Option<String>,
    city_timer_active: bool,
    widgets_expanded: bool,
}

pub struct SettingsWindow {
    state_ptr: *mut SettingsState,
}

impl SettingsWindow {
    pub fn open_or_focus(
        existing: &mut Option<Self>,
        island_hwnd: HWND,
        parent_surface: &DCompSurface,
        settings: BloomSettings,
        adapter_name: String,
    ) {
        if let Some(ref win) = existing {
            unsafe {
                let st = &mut *win.state_ptr;
                st.settings = settings;
                if !st.city_focused {
                    st.city_query = st.settings.weather_city.clone();
                }
                st.render();
                let _ = ShowWindow(st.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(st.hwnd);
            }
            return;
        }
        if let Ok(win) = Self::create(island_hwnd, parent_surface, settings, adapter_name) {
            *existing = Some(win);
        }
    }

    pub fn is_alive(&self) -> bool {
        unsafe { !self.state_ptr.is_null() && !(*self.state_ptr).hwnd.0.is_null() }
    }

    pub fn sync_external(&mut self, settings: BloomSettings) {
        if self.state_ptr.is_null() {
            return;
        }
        unsafe {
            let st = &mut *self.state_ptr;
            st.settings = settings;
            if !st.city_focused {
                st.city_query = st.settings.weather_city.clone();
            }
            st.render();
        }
    }

    pub fn set_city_results(&mut self, results: Vec<CityResult>) {
        if self.state_ptr.is_null() {
            return;
        }
        unsafe {
            let st = &mut *self.state_ptr;
            st.city_results = results;
            st.scroll = st.scroll.clamp(0.0, st.max_scroll());
            st.render();
        }
    }

    pub fn take_pending_city_query(&mut self) -> Option<String> {
        if self.state_ptr.is_null() {
            return None;
        }
        unsafe { (*self.state_ptr).pending_city_query.take() }
    }

    pub fn close_and_drop(slot: &mut Option<Self>) {
        if let Some(win) = slot.take() {
            unsafe {
                let st = &mut *win.state_ptr;
                let hwnd = st.hwnd;
                if !hwnd.0.is_null() {
                    SetWindowLongPtrW(hwnd, GetWindowLongPtrW_INDEX, 0);
                    st.hwnd = HWND::default();
                    let _ = DestroyWindow(hwnd);
                }
                drop(Box::from_raw(win.state_ptr));
            }
        }
    }

    fn create(
        island_hwnd: HWND,
        parent_surface: &DCompSurface,
        settings: BloomSettings,
        adapter_name: String,
    ) -> Result<Self, String> {
        unsafe {
            let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let class_name = w!("BloomNativeSettings");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mon_x, mon_y, mon_w, mon_h) = if GetMonitorInfoW(mon, &mut info).as_bool() {
                (
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right - info.rcWork.left,
                    info.rcWork.bottom - info.rcWork.top,
                )
            } else {
                (0, 0, 1920, 1080)
            };

            let w_px = WIN_W.round() as i32;
            let h_px = WIN_H.round() as i32;
            let x = mon_x + (mon_w - w_px) / 2;
            let y = mon_y + (mon_h - h_px) / 2;

            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                class_name,
                w!("Bloom Settings"),
                WS_POPUP | WS_VISIBLE | WS_MINIMIZEBOX,
                x,
                y,
                w_px,
                h_px,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| e.to_string())?;

            let corner_pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::addr_of!(corner_pref).cast(),
                std::mem::size_of_val(&corner_pref) as u32,
            );

            let dpi = {
                let d = GetDpiForWindow(hwnd);
                if d == 0 {
                    96.0
                } else {
                    d as f32
                }
            };
            let scale = dpi / 96.0;
            let sw_px = (WIN_W * scale).round() as i32;
            let sh_px = (WIN_H * scale).round() as i32;
            let sx = mon_x + (mon_w - sw_px) / 2;
            let sy = mon_y + (mon_h - sh_px) / 2;
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                sx,
                sy,
                sw_px,
                sh_px,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );

            let surface =
                DCompSurface::new_shared(parent_surface, hwnd, sw_px as u32, sh_px as u32, dpi)
                    .map_err(|e| e.to_string())?;
            let state = Box::new(SettingsState {
                hwnd,
                island_hwnd: island_hwnd.0 as isize,
                surface,
                city_query: settings.weather_city.clone(),
                settings,
                active_tab: Tab::General,
                scroll: 0.0,
                dpi,
                adapter_name,
                dragging: None,
                city_focused: false,
                city_results: Vec::new(),
                pending_city_query: None,
                city_timer_active: false,
                widgets_expanded: true,
            });
            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GetWindowLongPtrW_INDEX, state_ptr as isize);
            (*state_ptr).render();
            Ok(Self { state_ptr })
        }
    }
}

use windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA as GetWindowLongPtrW_INDEX;

impl SettingsState {
    fn dpi_scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5)
    }

    fn save_and_notify(&self) {
        let _ = self.settings.save();
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.island_hwnd as *mut _)),
                WM_APP_SETTINGS_CHANGED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn notify_weather_refresh(&self) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.island_hwnd as *mut _)),
                WM_APP_WEATHER_REFRESH,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn schedule_city_search(&mut self) {
        if self.city_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), CITY_SEARCH_TIMER_ID);
            }
        }
        let q = self.city_query.trim().to_string();
        if q.len() < 2 {
            self.city_timer_active = false;
            self.city_results.clear();
            return;
        }
        unsafe {
            let _ = SetTimer(Some(self.hwnd), CITY_SEARCH_TIMER_ID, 280, None);
        }
        self.city_timer_active = true;
    }

    fn notch_content_height(&self) -> f32 {
        let row_h = 46.0;
        let sec_h = 24.0;
        let mut h = 10.0;
        // NOTCH: 2 rows
        h += sec_h + row_h * 2.0 + 10.0;
        // PANELS: 7 rows (+ optional default panel row)
        let extra_default = if !self.settings.remember_panel {
            row_h
        } else {
            0.0
        };
        h += sec_h + row_h * 7.0 + extra_default + 10.0;
        // MUSIC: 7 rows
        h += sec_h + row_h * 7.0 + 10.0;
        // WEATHER card
        h += sec_h + 92.0;
        if !self.city_results.is_empty() {
            h += self.city_results.len() as f32 * 38.0 + 6.0;
        }
        h += 14.0;
        // WIDGETS collapsible card
        h += sec_h + 46.0;
        if self.widgets_expanded {
            h += 136.0;
        }
        // AGENT ALERTS: 3 rows
        h += 14.0 + sec_h + row_h * 3.0;
        h + 24.0
    }

    fn max_scroll(&self) -> f32 {
        let view_h = CONTENT_BOTTOM - CONTENT_TOP;
        let content_h = match self.active_tab {
            Tab::General => 260.0,
            Tab::Appearance => {
                let show_adv = matches!(
                    self.settings.theme_mode,
                    ThemeMode::Custom | ThemeMode::Adaptive
                );
                let rows = if show_adv { 8.0 } else { 6.0 };
                rows * 46.0 + 34.0
            }
            Tab::Notch => self.notch_content_height(),
            Tab::Overlays => 24.0 + 6.0 * 46.0 + 34.0,
            Tab::Desktop => 24.0 + 6.0 * 46.0 + 70.0,
            Tab::About => 280.0,
        };
        (content_h - view_h).max(0.0)
    }

    fn build_hits(&self) -> Vec<CtrlHit> {
        let mut hits = vec![CtrlHit {
            id: CtrlId::Close,
            rect: D2D_RECT_F {
                left: WIN_W - 40.0,
                top: 8.0,
                right: WIN_W - 10.0,
                bottom: 34.0,
            },
        }];

        let tabs = [
            Tab::General,
            Tab::Appearance,
            Tab::Notch,
            Tab::Overlays,
            Tab::Desktop,
            Tab::About,
        ];
        for (i, &t) in tabs.iter().enumerate() {
            let y = 104.0 + i as f32 * 40.0;
            hits.push(CtrlHit {
                id: CtrlId::Tab(t),
                rect: D2D_RECT_F {
                    left: 14.0,
                    top: y,
                    right: SIDEBAR_W - 14.0,
                    bottom: y + 34.0,
                },
            });
        }

        let cl = SIDEBAR_W + 24.0;
        let cr = WIN_W - 24.0;
        let mut y = 84.0 - self.scroll;
        let row_h = 46.0;
        let sec_h = 24.0;
        let sw_rect = |ry: f32| D2D_RECT_F {
            left: cr - 54.0,
            top: ry + 11.0,
            right: cr - 12.0,
            bottom: ry + 35.0,
        };
        let slider_rect = |ry: f32| D2D_RECT_F {
            left: cr - 178.0,
            top: ry + 10.0,
            right: cr - 12.0,
            bottom: ry + 36.0,
        };
        let push_clipped = |out: &mut Vec<CtrlHit>, id: CtrlId, rect: D2D_RECT_F| {
            if rect.bottom >= CONTENT_TOP && rect.top <= CONTENT_BOTTOM {
                out.push(CtrlHit { id, rect });
            }
        };

        match self.active_tab {
            Tab::General => {
                push_clipped(&mut hits, CtrlId::Autostart, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::Time24h, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::LowBatterySlider, slider_rect(y));
                y += row_h + 26.0;
                push_clipped(
                    &mut hits,
                    CtrlId::ResetSettings,
                    D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cl + 150.0,
                        bottom: y + 34.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::RestartBloom,
                    D2D_RECT_F {
                        left: cl + 162.0,
                        top: y,
                        right: cl + 292.0,
                        bottom: y + 34.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::QuitBloom,
                    D2D_RECT_F {
                        left: cl + 304.0,
                        top: y,
                        right: cl + 416.0,
                        bottom: y + 34.0,
                    },
                );
            }
            Tab::Appearance => {
                let modes = [
                    ThemeMode::Dark,
                    ThemeMode::Light,
                    ThemeMode::Adaptive,
                    ThemeMode::Custom,
                ];
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 4.0 - 12.0;
                for (i, &m) in modes.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    push_clipped(
                        &mut hits,
                        CtrlId::ThemeMode(m),
                        D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                    );
                }
                y += row_h;
                for i in 0..SWATCHES.len() {
                    let sx = cr - 12.0 - (SWATCHES.len() - i) as f32 * 30.0;
                    push_clipped(
                        &mut hits,
                        CtrlId::Swatch(i),
                        D2D_RECT_F {
                            left: sx,
                            top: y + 11.0,
                            right: sx + 22.0,
                            bottom: y + 33.0,
                        },
                    );
                }
                y += row_h;
                push_clipped(&mut hits, CtrlId::OpacitySlider, slider_rect(y));
                y += row_h;
                if matches!(
                    self.settings.theme_mode,
                    ThemeMode::Custom | ThemeMode::Adaptive
                ) {
                    push_clipped(&mut hits, CtrlId::SaturationSlider, slider_rect(y));
                    y += row_h;
                    push_clipped(&mut hits, CtrlId::BrightnessSlider, slider_rect(y));
                    y += row_h;
                }
                push_clipped(&mut hits, CtrlId::EdgeShine, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::CornersEnabled, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::ScaleSlider, slider_rect(y));
            }
            Tab::Overlays => {
                let draw_side_hits =
                    |out: &mut Vec<CtrlHit>, ry: f32, left_id: CtrlId, right_id: CtrlId| {
                        let seg_w = 72.0;
                        let seg_l = cr - seg_w * 2.0 - 12.0;
                        push_clipped(
                            out,
                            left_id,
                            D2D_RECT_F {
                                left: seg_l,
                                top: ry + 9.0,
                                right: seg_l + seg_w - 4.0,
                                bottom: ry + 35.0,
                            },
                        );
                        push_clipped(
                            out,
                            right_id,
                            D2D_RECT_F {
                                left: seg_l + seg_w,
                                top: ry + 9.0,
                                right: seg_l + seg_w * 2.0 - 4.0,
                                bottom: ry + 35.0,
                            },
                        );
                    };
                y += sec_h;
                push_clipped(&mut hits, CtrlId::VolumeOverlayToggle, sw_rect(y));
                y += row_h;
                draw_side_hits(
                    &mut hits,
                    y,
                    CtrlId::VolumeSide(HudSide::Left),
                    CtrlId::VolumeSide(HudSide::Right),
                );
                y += row_h;
                push_clipped(&mut hits, CtrlId::VolumeEdgeToggle, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::BrightnessOverlayToggle, sw_rect(y));
                y += row_h;
                draw_side_hits(
                    &mut hits,
                    y,
                    CtrlId::BrightnessSide(HudSide::Left),
                    CtrlId::BrightnessSide(HudSide::Right),
                );
                y += row_h;
                push_clipped(&mut hits, CtrlId::BrightnessEdgeToggle, sw_rect(y));
            }
            Tab::Desktop => {
                y += sec_h;
                push_clipped(&mut hits, CtrlId::DesktopCalendarToggle, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::DesktopCalendarSimpleToggle, sw_rect(y));
                y += row_h;
                push_clipped(
                    &mut hits,
                    CtrlId::DesktopCalendarScaleSlider,
                    slider_rect(y),
                );
                y += row_h;
                let presets = [80u16, 100, 130];
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 3.0 - 12.0;
                for (i, &pct) in presets.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    push_clipped(
                        &mut hits,
                        CtrlId::DesktopCalendarSizePreset(pct),
                        D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                    );
                }
                y += row_h;
                push_clipped(
                    &mut hits,
                    CtrlId::DesktopCalendarOpacitySlider,
                    slider_rect(y),
                );
                y += row_h;
                push_clipped(&mut hits, CtrlId::DesktopWidgetsLockToggle, sw_rect(y));
                y += row_h + 18.0;
                push_clipped(
                    &mut hits,
                    CtrlId::DesktopWidgetsResetPos,
                    D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cl + 196.0,
                        bottom: y + 34.0,
                    },
                );
            }
            Tab::Notch => {
                // NOTCH section
                y += sec_h;
                let modes = [NotchMode::Smart, NotchMode::Fixed, NotchMode::Peek];
                let seg_w = 74.0;
                let seg_l = cr - seg_w * 3.0 - 12.0;
                for (i, &m) in modes.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    push_clipped(
                        &mut hits,
                        CtrlId::NotchMode(m),
                        D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                    );
                }
                y += row_h;
                push_clipped(&mut hits, CtrlId::EdgeDelaySlider, slider_rect(y));
                y += row_h + 10.0;

                // PANELS section
                y += sec_h;
                for id in [
                    CtrlId::ToggleCC,
                    CtrlId::ToggleCal,
                    CtrlId::ToggleSys,
                    CtrlId::ToggleDev,
                    CtrlId::RememberPanel,
                ] {
                    push_clipped(&mut hits, id, sw_rect(y));
                    y += row_h;
                }
                if !self.settings.remember_panel {
                    let panels = [
                        PanelKind::Calendar,
                        PanelKind::CommandCenter,
                        PanelKind::System,
                        PanelKind::Devices,
                    ];
                    let seg_w = 68.0;
                    let seg_l = cr - seg_w * 4.0 - 12.0;
                    for (i, &p) in panels.iter().enumerate() {
                        let x0 = seg_l + i as f32 * seg_w;
                        push_clipped(
                            &mut hits,
                            CtrlId::DefaultPanel(p),
                            D2D_RECT_F {
                                left: x0,
                                top: y + 9.0,
                                right: x0 + seg_w - 4.0,
                                bottom: y + 35.0,
                            },
                        );
                    }
                    y += row_h;
                }
                for id in [CtrlId::CalMondayFirst, CtrlId::TimerSound] {
                    push_clipped(&mut hits, id, sw_rect(y));
                    y += row_h;
                }
                y += 10.0;

                // MUSIC section
                y += sec_h;
                push_clipped(&mut hits, CtrlId::ToggleMusic, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::CompactMusic, sw_rect(y));
                y += row_h;
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 2.0 - 12.0;
                push_clipped(
                    &mut hits,
                    CtrlId::MediaLayoutClassic,
                    D2D_RECT_F {
                        left: seg_l,
                        top: y + 9.0,
                        right: seg_l + seg_w - 4.0,
                        bottom: y + 35.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::MediaLayoutCompact,
                    D2D_RECT_F {
                        left: seg_l + seg_w,
                        top: y + 9.0,
                        right: seg_l + seg_w * 2.0 - 4.0,
                        bottom: y + 35.0,
                    },
                );
                y += row_h;
                for id in [
                    CtrlId::MediaAmbience,
                    CtrlId::MediaCompactGlow,
                    CtrlId::Visualizer,
                    CtrlId::AlbumArt,
                ] {
                    push_clipped(&mut hits, id, sw_rect(y));
                    y += row_h;
                }
                y += 10.0;

                // WEATHER card
                y += sec_h;
                let unit_r = cr - 64.0;
                push_clipped(
                    &mut hits,
                    CtrlId::WeatherUnitC,
                    D2D_RECT_F {
                        left: unit_r - 56.0,
                        top: y + 12.0,
                        right: unit_r - 28.0,
                        bottom: y + 34.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::WeatherUnitF,
                    D2D_RECT_F {
                        left: unit_r - 28.0,
                        top: y + 12.0,
                        right: unit_r,
                        bottom: y + 34.0,
                    },
                );
                push_clipped(&mut hits, CtrlId::WeatherToggle, sw_rect(y + 2.0));
                let input_top = y + 50.0;
                push_clipped(
                    &mut hits,
                    CtrlId::WeatherCityInput,
                    D2D_RECT_F {
                        left: cl + 12.0,
                        top: input_top,
                        right: cr - 42.0,
                        bottom: input_top + 34.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::WeatherCityClear,
                    D2D_RECT_F {
                        left: cr - 38.0,
                        top: input_top,
                        right: cr - 8.0,
                        bottom: input_top + 34.0,
                    },
                );
                y += 92.0;
                if !self.city_results.is_empty() {
                    y += 4.0;
                    for i in 0..self.city_results.len() {
                        push_clipped(
                            &mut hits,
                            CtrlId::WeatherCityResult(i),
                            D2D_RECT_F {
                                left: cl + 6.0,
                                top: y,
                                right: cr - 6.0,
                                bottom: y + 36.0,
                            },
                        );
                        y += 38.0;
                    }
                    y += 2.0;
                }
                y += 14.0;

                // WIDGETS collapsible card
                y += sec_h;
                push_clipped(
                    &mut hits,
                    CtrlId::WidgetsHeader,
                    D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cr,
                        bottom: y + 42.0,
                    },
                );
                if self.widgets_expanded {
                    for (side_idx, side) in [
                        &self.settings.status_widgets.left,
                        &self.settings.status_widgets.right,
                    ]
                    .iter()
                    .enumerate()
                    {
                        let row_y = y + 52.0 + side_idx as f32 * 38.0;
                        let mut cx = cl + 68.0;
                        for (idx, &w) in side.iter().enumerate() {
                            let has_left = idx > 0;
                            let has_right = idx + 1 < side.len();
                            let w_chip = widget_chip_width(w, has_left, has_right);
                            let mut bx = cx + w_chip - 20.0;
                            push_clipped(
                                &mut hits,
                                CtrlId::WidgetRemove(w),
                                D2D_RECT_F {
                                    left: bx,
                                    top: row_y + 2.0,
                                    right: bx + 18.0,
                                    bottom: row_y + 26.0,
                                },
                            );
                            bx -= 18.0;
                            push_clipped(
                                &mut hits,
                                CtrlId::WidgetSwap(w),
                                D2D_RECT_F {
                                    left: bx,
                                    top: row_y + 2.0,
                                    right: bx + 18.0,
                                    bottom: row_y + 26.0,
                                },
                            );
                            if has_right {
                                bx -= 16.0;
                                push_clipped(
                                    &mut hits,
                                    CtrlId::WidgetMoveRight(w),
                                    D2D_RECT_F {
                                        left: bx,
                                        top: row_y + 2.0,
                                        right: bx + 16.0,
                                        bottom: row_y + 26.0,
                                    },
                                );
                            }
                            if has_left {
                                bx -= 16.0;
                                push_clipped(
                                    &mut hits,
                                    CtrlId::WidgetMoveLeft(w),
                                    D2D_RECT_F {
                                        left: bx,
                                        top: row_y + 2.0,
                                        right: bx + 16.0,
                                        bottom: row_y + 26.0,
                                    },
                                );
                            }
                            cx += w_chip + 8.0;
                        }
                    }

                    let pool_y = y + 138.0;
                    let mut px = cl + 14.0;
                    for w in self.settings.status_widgets.available() {
                        let pw = widget_pool_width(w);
                        push_clipped(
                            &mut hits,
                            CtrlId::WidgetAdd(w),
                            D2D_RECT_F {
                                left: px,
                                top: pool_y,
                                right: px + pw,
                                bottom: pool_y + 28.0,
                            },
                        );
                        px += pw + 8.0;
                    }
                }
                let card_h = 46.0 + if self.widgets_expanded { 136.0 } else { 0.0 };
                y += card_h + 14.0 + sec_h;
                push_clipped(&mut hits, CtrlId::AgentAlertsToggle, sw_rect(y));
                y += row_h;
                push_clipped(&mut hits, CtrlId::AgentSoundToggle, sw_rect(y));
                y += row_h;
                push_clipped(
                    &mut hits,
                    CtrlId::TestAgyAlert,
                    D2D_RECT_F {
                        left: cr - 186.0,
                        top: y + 9.0,
                        right: cr - 102.0,
                        bottom: y + 35.0,
                    },
                );
                push_clipped(
                    &mut hits,
                    CtrlId::TestClaudeAlert,
                    D2D_RECT_F {
                        left: cr - 94.0,
                        top: y + 9.0,
                        right: cr - 6.0,
                        bottom: y + 35.0,
                    },
                );
            }
            Tab::About => {
                hits.push(CtrlHit {
                    id: CtrlId::OpenFolder,
                    rect: D2D_RECT_F {
                        left: cl,
                        top: 236.0,
                        right: cl + 168.0,
                        bottom: 270.0,
                    },
                });
                hits.push(CtrlHit {
                    id: CtrlId::QuitBloom,
                    rect: D2D_RECT_F {
                        left: cl + 180.0,
                        top: 236.0,
                        right: cl + 306.0,
                        bottom: 270.0,
                    },
                });
            }
        }
        hits
    }

    fn apply_slider(&mut self, id: CtrlId, x: f32) {
        let cr = WIN_W - 24.0;
        let track_l = cr - 178.0;
        let track_r = cr - 12.0;
        let frac = ((x - track_l) / (track_r - track_l)).clamp(0.0, 1.0);
        match id {
            CtrlId::LowBatterySlider => {
                self.settings.low_battery_threshold = (5.0 + frac * 45.0).round() as u8;
            }
            CtrlId::OpacitySlider => {
                self.settings.theme_opacity = 0.10 + frac * 0.90;
            }
            CtrlId::SaturationSlider => {
                self.settings.theme_saturation = frac;
            }
            CtrlId::BrightnessSlider => {
                self.settings.theme_brightness = frac;
            }
            CtrlId::ScaleSlider => {
                self.settings.scale = 0.80 + frac * 0.50;
            }
            CtrlId::EdgeDelaySlider => {
                self.settings.edge_delay_ms = (frac * 1000.0).round() as u32;
            }
            CtrlId::DesktopCalendarScaleSlider => {
                self.settings.desktop_calendar_scale = (0.70 + frac * 0.90).clamp(0.70, 1.60);
            }
            CtrlId::DesktopCalendarOpacitySlider => {
                self.settings.desktop_calendar_opacity = (0.25 + frac * 0.75).clamp(0.25, 1.0);
            }
            _ => return,
        }
        self.save_and_notify();
        self.render();
    }

    fn on_click(&mut self, id: CtrlId) {
        match id {
            CtrlId::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            CtrlId::Tab(t) => {
                self.active_tab = t;
                self.scroll = 0.0;
                self.render();
            }
            CtrlId::Autostart => {
                let next = !self.settings.autostart;
                self.settings.autostart = next;
                let _ = set_autostart_enabled(next);
                self.save_and_notify();
                self.render();
            }
            CtrlId::Time24h => {
                self.settings.time_format_24h = !self.settings.time_format_24h;
                self.save_and_notify();
                self.render();
            }
            CtrlId::ResetSettings => {
                self.settings = BloomSettings::default();
                let _ = set_autostart_enabled(self.settings.autostart);
                self.save_and_notify();
                self.render();
            }
            CtrlId::RestartBloom => unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.island_hwnd as *mut _)),
                    WM_APP_SETTINGS_RESTART,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            CtrlId::ThemeMode(m) => {
                self.settings.theme_mode = m;
                self.scroll = self.scroll.clamp(0.0, self.max_scroll());
                self.save_and_notify();
                self.render();
            }
            CtrlId::Swatch(i) => {
                self.settings.theme_color = SWATCHES[i].to_string();
                self.settings.theme_mode = ThemeMode::Custom;
                self.save_and_notify();
                self.render();
            }
            CtrlId::EdgeShine => {
                self.settings.edge_shine_enabled = !self.settings.edge_shine_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::CornersEnabled => {
                self.settings.corners_enabled = !self.settings.corners_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::NotchMode(m) => {
                self.settings.notch_mode = m;
                self.save_and_notify();
                self.render();
            }
            CtrlId::ToggleCC => self.toggle_panel_flag(|s| &mut s.command_center_enabled),
            CtrlId::ToggleCal => self.toggle_panel_flag(|s| &mut s.calendar_enabled),
            CtrlId::ToggleSys => self.toggle_panel_flag(|s| &mut s.system_enabled),
            CtrlId::ToggleDev => self.toggle_panel_flag(|s| &mut s.devices_enabled),
            CtrlId::ToggleMusic => self.toggle_panel_flag(|s| &mut s.music_enabled),
            CtrlId::RememberPanel => {
                self.settings.remember_panel = !self.settings.remember_panel;
                self.scroll = self.scroll.clamp(0.0, self.max_scroll());
                self.save_and_notify();
                self.render();
            }
            CtrlId::DefaultPanel(p) => {
                self.settings.default_panel = p;
                self.save_and_notify();
                self.render();
            }
            CtrlId::CalMondayFirst => {
                self.settings.calendar_monday_first = !self.settings.calendar_monday_first;
                self.save_and_notify();
                self.render();
            }
            CtrlId::TimerSound => {
                self.settings.timer_sound_enabled = !self.settings.timer_sound_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::CompactMusic => {
                self.settings.music_compact_notch = !self.settings.music_compact_notch;
                self.save_and_notify();
                self.render();
            }
            CtrlId::MediaLayoutClassic if self.settings.media_layout != MediaLayout::Classic => {
                self.settings.media_layout = MediaLayout::Classic;
                self.save_and_notify();
                self.render();
            }
            CtrlId::MediaLayoutCompact if self.settings.media_layout != MediaLayout::Compact => {
                self.settings.media_layout = MediaLayout::Compact;
                self.save_and_notify();
                self.render();
            }
            CtrlId::MediaAmbience => {
                self.settings.media_ambience_enabled = !self.settings.media_ambience_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::MediaCompactGlow => {
                self.settings.media_compact_glow_enabled =
                    !self.settings.media_compact_glow_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::VolumeOverlayToggle => {
                self.settings.volume_overlay_enabled = !self.settings.volume_overlay_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::VolumeSide(side) if self.settings.volume_overlay_position != side => {
                self.settings.volume_overlay_position = side;
                self.save_and_notify();
                self.render();
            }
            CtrlId::VolumeEdgeToggle => {
                self.settings.volume_edge_enabled = !self.settings.volume_edge_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::BrightnessOverlayToggle => {
                self.settings.brightness_overlay_enabled =
                    !self.settings.brightness_overlay_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::BrightnessSide(side) if self.settings.brightness_overlay_position != side => {
                self.settings.brightness_overlay_position = side;
                self.save_and_notify();
                self.render();
            }
            CtrlId::BrightnessEdgeToggle => {
                self.settings.brightness_edge_enabled = !self.settings.brightness_edge_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::DesktopCalendarToggle => {
                self.settings.desktop_calendar_enabled = !self.settings.desktop_calendar_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::DesktopCalendarSimpleToggle => {
                self.settings.desktop_calendar_simple = !self.settings.desktop_calendar_simple;
                self.save_and_notify();
                self.render();
            }
            CtrlId::DesktopCalendarSizePreset(pct) => {
                self.settings.desktop_calendar_scale = (pct as f32 / 100.0).clamp(0.70, 1.60);
                self.save_and_notify();
                self.render();
            }
            CtrlId::DesktopWidgetsLockToggle => {
                self.settings.desktop_widgets_locked = !self.settings.desktop_widgets_locked;
                self.save_and_notify();
                self.render();
            }
            CtrlId::DesktopWidgetsResetPos => {
                self.settings.desktop_calendar_x = None;
                self.settings.desktop_calendar_y = None;
                self.settings.desktop_calendar_scale = 1.0;
                self.settings.desktop_calendar_opacity = 0.90;
                self.save_and_notify();
                self.render();
            }
            CtrlId::Visualizer => {
                self.settings.visualizer_enabled = !self.settings.visualizer_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::AlbumArt => {
                self.settings.album_art_enabled = !self.settings.album_art_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::WeatherToggle => {
                self.settings.weather_enabled = !self.settings.weather_enabled;
                self.save_and_notify();
                if self.settings.weather_enabled {
                    self.notify_weather_refresh();
                }
                self.render();
            }
            CtrlId::WeatherUnitC if self.settings.weather_fahrenheit => {
                self.settings.weather_fahrenheit = false;
                self.save_and_notify();
                self.render();
            }
            CtrlId::WeatherUnitF if !self.settings.weather_fahrenheit => {
                self.settings.weather_fahrenheit = true;
                self.save_and_notify();
                self.render();
            }
            CtrlId::WeatherCityInput => {
                self.city_focused = true;
                self.render();
            }
            CtrlId::WeatherCityClear => {
                self.city_query.clear();
                self.city_results.clear();
                self.city_focused = true;
                self.settings.weather_city.clear();
                self.settings.weather_lat = None;
                self.settings.weather_lon = None;
                self.save_and_notify();
                self.notify_weather_refresh();
                self.render();
            }
            CtrlId::WeatherCityResult(idx) => {
                if let Some(city) = self.city_results.get(idx).cloned() {
                    self.city_query = city.name.clone();
                    self.city_results.clear();
                    self.city_focused = false;
                    self.settings.weather_city = city.name;
                    self.settings.weather_lat = Some(city.lat);
                    self.settings.weather_lon = Some(city.lon);
                    self.save_and_notify();
                    self.notify_weather_refresh();
                    self.scroll = self.scroll.clamp(0.0, self.max_scroll());
                    self.render();
                }
            }
            CtrlId::WidgetsHeader => {
                self.widgets_expanded = !self.widgets_expanded;
                self.scroll = self.scroll.clamp(0.0, self.max_scroll());
                self.render();
            }
            CtrlId::WidgetMoveLeft(w) if self.settings.status_widgets.move_within(w, -1) => {
                self.save_and_notify();
                self.render();
            }
            CtrlId::WidgetMoveRight(w) if self.settings.status_widgets.move_within(w, 1) => {
                self.save_and_notify();
                self.render();
            }
            CtrlId::WidgetSwap(w) if self.settings.status_widgets.swap_side(w) => {
                self.save_and_notify();
                self.render();
            }
            CtrlId::WidgetRemove(w) if self.settings.status_widgets.remove(w) => {
                self.save_and_notify();
                self.render();
            }
            CtrlId::WidgetAdd(w) if self.settings.status_widgets.add_from_pool(w) => {
                self.save_and_notify();
                self.render();
            }
            CtrlId::AgentAlertsToggle => {
                self.settings.agent_alerts_enabled = !self.settings.agent_alerts_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::AgentSoundToggle => {
                self.settings.agent_sound_enabled = !self.settings.agent_sound_enabled;
                self.save_and_notify();
                self.render();
            }
            CtrlId::TestAgyAlert => unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.island_hwnd as *mut _)),
                    WM_APP_TEST_AGENT_ALERT,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            CtrlId::TestClaudeAlert => unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.island_hwnd as *mut _)),
                    WM_APP_TEST_AGENT_ALERT,
                    WPARAM(1),
                    LPARAM(0),
                );
            },
            CtrlId::OpenFolder => unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.island_hwnd as *mut _)),
                    WM_APP_OPEN_FOLDER,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            CtrlId::QuitBloom => unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.island_hwnd as *mut _)),
                    WM_APP_SETTINGS_QUIT,
                    WPARAM(0),
                    LPARAM(0),
                );
            },
            _ => {}
        }
    }

    fn toggle_panel_flag(&mut self, pick: impl FnOnce(&mut BloomSettings) -> &mut bool) {
        let count = self.settings.enabled_panel_count();
        let flag = pick(&mut self.settings);
        if *flag && count <= 1 {
            return;
        }
        *flag = !*flag;
        self.save_and_notify();
        self.render();
    }

    fn render(&mut self) {
        let settings = self.settings.clone();
        let tab = self.active_tab;
        let scroll = self.scroll;
        let adapter = self.adapter_name.clone();
        let city_focused = self.city_focused;
        let city_query = self.city_query.clone();
        let city_results = self.city_results.clone();
        let widgets_expanded = self.widgets_expanded;
        let _ = self.surface.render_with(|factory, ctx, tf| {
            draw_settings_ui(
                factory,
                ctx,
                tf,
                &settings,
                tab,
                scroll,
                &adapter,
                city_focused,
                &city_query,
                &city_results,
                widgets_expanded,
            )
        });
    }
}

fn widget_chip_width(w: StatusWidget, has_left: bool, has_right: bool) -> f32 {
    let label_w = match w {
        StatusWidget::Weather => 54.0,
        StatusWidget::Battery => 48.0,
        StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk => 34.0,
        StatusWidget::Net => 30.0,
    };
    let arrows = (if has_left { 16.0 } else { 0.0 }) + (if has_right { 16.0 } else { 0.0 });
    26.0 + label_w + arrows + 38.0
}

fn widget_pool_width(w: StatusWidget) -> f32 {
    let label_w = match w {
        StatusWidget::Weather => 54.0,
        StatusWidget::Battery => 48.0,
        StatusWidget::Cpu | StatusWidget::Ram | StatusWidget::Disk => 34.0,
        StatusWidget::Net => 30.0,
    };
    28.0 + label_w + 10.0
}

#[allow(clippy::too_many_arguments)]
fn draw_settings_ui(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    tf: &TextFormats,
    settings: &BloomSettings,
    active_tab: Tab,
    scroll: f32,
    adapter_name: &str,
    city_focused: bool,
    city_query: &str,
    city_results: &[CityResult],
    widgets_expanded: bool,
) -> windows::core::Result<()> {
    let palette = settings.resolve_palette();
    let is_light = palette.is_light;
    let window_bg = if is_light {
        D2D1_COLOR_F {
            r: 0.96,
            g: 0.96,
            b: 0.98,
            a: 0.98,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.08,
            g: 0.085,
            b: 0.10,
            a: 0.98,
        }
    };
    let sidebar_bg = if is_light {
        D2D1_COLOR_F {
            r: 0.91,
            g: 0.92,
            b: 0.94,
            a: 1.0,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.06,
            g: 0.063,
            b: 0.075,
            a: 1.0,
        }
    };

    unsafe {
        ctx.Clear(Some(&window_bg));
        let sb_b = ctx.CreateSolidColorBrush(&sidebar_bg, None)?;
        ctx.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: SIDEBAR_W,
                bottom: WIN_H,
            },
            &sb_b,
        );
        let div_b = ctx.CreateSolidColorBrush(&palette.divider, None)?;
        ctx.DrawLine(
            Vector2 {
                X: SIDEBAR_W,
                Y: 0.0,
            },
            Vector2 {
                X: SIDEBAR_W,
                Y: WIN_H,
            },
            &div_b,
            1.0,
            None,
        );

        let fg_b = ctx.CreateSolidColorBrush(&palette.text, None)?;
        let muted_b = ctx.CreateSolidColorBrush(&palette.text_muted, None)?;
        let tile_b = ctx.CreateSolidColorBrush(&palette.tile_bg, None)?;
        let tile_hover_b = ctx.CreateSolidColorBrush(&palette.tile_hover, None)?;
        let border_b = ctx.CreateSolidColorBrush(&palette.tile_border, None)?;
        let accent_b = ctx.CreateSolidColorBrush(&palette.accent, None)?;
        let active_bg_b = ctx.CreateSolidColorBrush(&palette.active_bg, None)?;
        let active_fg_b = ctx.CreateSolidColorBrush(&palette.active_fg, None)?;

        // Sidebar brand + tabs
        ctx.DrawText(
            &u16_vec("Bloom"),
            &tf.metric_big,
            &D2D_RECT_F {
                left: 22.0,
                top: 32.0,
                right: SIDEBAR_W - 16.0,
                bottom: 58.0,
            },
            &fg_b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        ctx.DrawText(
            &u16_vec("Make it yours"),
            &tf.tile_sub,
            &D2D_RECT_F {
                left: 22.0,
                top: 58.0,
                right: SIDEBAR_W - 16.0,
                bottom: 76.0,
            },
            &muted_b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );

        let tabs = [
            (Tab::General, "General"),
            (Tab::Appearance, "Appearance"),
            (Tab::Notch, "Notch"),
            (Tab::Overlays, "Overlays"),
            (Tab::Desktop, "Desktop"),
            (Tab::About, "About"),
        ];
        for (i, (t, label)) in tabs.iter().enumerate() {
            let y = 104.0 + i as f32 * 40.0;
            let selected = *t == active_tab;
            if selected {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 14.0,
                            top: y,
                            right: SIDEBAR_W - 14.0,
                            bottom: y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &tile_hover_b,
                );
            }
            let ic = if selected {
                palette.text
            } else {
                palette.text_muted
            };
            match t {
                Tab::General => icons::draw_gear(ctx, 32.0, y + 17.0, ic)?,
                Tab::Appearance => icons::draw_palette(ctx, 32.0, y + 17.0, ic)?,
                Tab::Notch => icons::draw_notch_icon(factory, ctx, 32.0, y + 17.0, ic)?,
                Tab::Overlays => {
                    icons::draw_sliders_overlay_icon(factory, ctx, 32.0, y + 17.0, ic)?
                }
                Tab::Desktop => icons::draw_tray_grid(ctx, 32.0, y + 17.0, ic)?,
                Tab::About => icons::draw_info(ctx, 32.0, y + 17.0, ic)?,
            }
            ctx.DrawText(
                &u16_vec(label),
                &tf.tile_title,
                &D2D_RECT_F {
                    left: 50.0,
                    top: y,
                    right: SIDEBAR_W - 18.0,
                    bottom: y + 34.0,
                },
                if selected { &fg_b } else { &muted_b },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        // Top close button
        icons::draw_close_x(factory, ctx, WIN_W - 25.0, 21.0, 5.0, palette.text_muted)?;

        // Right content header
        let cl = SIDEBAR_W + 24.0;
        let cr = WIN_W - 24.0;
        let heading = match active_tab {
            Tab::General => "General",
            Tab::Appearance => "Appearance",
            Tab::Notch => "Notch",
            Tab::Overlays => "Overlays",
            Tab::Desktop => "Desktop Widgets",
            Tab::About => "About Bloom",
        };
        ctx.DrawText(
            &u16_vec(heading),
            &tf.heading,
            &D2D_RECT_F {
                left: cl,
                top: 34.0,
                right: cr,
                bottom: 66.0,
            },
            &fg_b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );

        let clip = D2D_RECT_F {
            left: cl - 4.0,
            top: 74.0,
            right: cr + 4.0,
            bottom: WIN_H - 16.0,
        };
        ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        let mut y = 84.0 - scroll;
        let row_h = 46.0;

        let draw_row = |ctx: &ID2D1DeviceContext,
                        ry: f32,
                        label: &str,
                        sub: &str|
         -> windows::core::Result<()> {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cl,
                    top: ry,
                    right: cr,
                    bottom: ry + row_h - 4.0,
                },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            ctx.FillRoundedRectangle(&rr, &tile_b);
            ctx.DrawRoundedRectangle(&rr, &border_b, 1.0, None);
            ctx.DrawText(
                &u16_vec(label),
                &tf.tile_title,
                &D2D_RECT_F {
                    left: cl + 14.0,
                    top: ry + 4.0,
                    right: cr - 180.0,
                    bottom: ry + 23.0,
                },
                &fg_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            ctx.DrawText(
                &u16_vec(sub),
                &tf.tile_sub,
                &D2D_RECT_F {
                    left: cl + 14.0,
                    top: ry + 21.0,
                    right: cr - 180.0,
                    bottom: ry + 39.0,
                },
                &muted_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            Ok(())
        };

        let draw_switch =
            |ctx: &ID2D1DeviceContext, ry: f32, on: bool| -> windows::core::Result<()> {
                let l = cr - 54.0;
                let r = cr - 12.0;
                let cy = ry + 21.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: l,
                            top: cy - 10.0,
                            right: r,
                            bottom: cy + 10.0,
                        },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    if on { &accent_b } else { &border_b },
                );
                let knob_b = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )?;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: if on { r - 10.0 } else { l + 10.0 },
                            Y: cy,
                        },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    },
                    &knob_b,
                );
                Ok(())
            };

        let draw_slider =
            |ctx: &ID2D1DeviceContext, ry: f32, frac: f32| -> windows::core::Result<()> {
                let l = cr - 178.0;
                let r = cr - 12.0;
                let cy = ry + 21.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: l,
                            top: cy - 3.0,
                            right: r,
                            bottom: cy + 3.0,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &border_b,
                );
                let fill_r = l + (r - l) * frac.clamp(0.0, 1.0);
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: l,
                            top: cy - 3.0,
                            right: fill_r.max(l + 6.0),
                            bottom: cy + 3.0,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &fg_b,
                );
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: fill_r, Y: cy },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    },
                    &active_bg_b,
                );
                Ok(())
            };

        match active_tab {
            Tab::General => {
                draw_row(
                    ctx,
                    y,
                    "Launch at startup",
                    "Start Bloom when signing into Windows",
                )?;
                draw_switch(ctx, y, settings.autostart)?;
                y += row_h;
                draw_row(ctx, y, "24-hour clock", "Display 17:05 instead of 05:05 PM")?;
                draw_switch(ctx, y, settings.time_format_24h)?;
                y += row_h;
                let lb = format!("Warn at {}% battery", settings.low_battery_threshold);
                draw_row(ctx, y, "Low battery threshold", &lb)?;
                draw_slider(ctx, y, (settings.low_battery_threshold as f32 - 5.0) / 45.0)?;
                y += row_h + 26.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl,
                            top: y,
                            right: cl + 150.0,
                            bottom: y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &tile_hover_b,
                );
                ctx.DrawText(
                    &u16_vec("Reset to defaults"),
                    &tf.small_center,
                    &D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cl + 150.0,
                        bottom: y + 34.0,
                    },
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl + 162.0,
                            top: y,
                            right: cl + 292.0,
                            bottom: y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &tile_hover_b,
                );
                ctx.DrawText(
                    &u16_vec("Restart Bloom"),
                    &tf.small_center,
                    &D2D_RECT_F {
                        left: cl + 162.0,
                        top: y,
                        right: cl + 292.0,
                        bottom: y + 34.0,
                    },
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let red_btn = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.94,
                        g: 0.30,
                        b: 0.28,
                        a: 0.88,
                    },
                    None,
                )?;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl + 304.0,
                            top: y,
                            right: cl + 416.0,
                            bottom: y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &red_btn,
                );
                let white_b = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.98,
                    },
                    None,
                )?;
                ctx.DrawText(
                    &u16_vec("Quit Bloom"),
                    &tf.small_center,
                    &D2D_RECT_F {
                        left: cl + 304.0,
                        top: y,
                        right: cl + 416.0,
                        bottom: y + 34.0,
                    },
                    &white_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            Tab::Appearance => {
                draw_row(ctx, y, "Theme mode", "Match desktop or pick a custom tint")?;
                let modes = [
                    ThemeMode::Dark,
                    ThemeMode::Light,
                    ThemeMode::Adaptive,
                    ThemeMode::Custom,
                ];
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 4.0 - 12.0;
                for (i, &m) in modes.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    let selected = settings.theme_mode == m;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if selected {
                        ctx.FillRoundedRectangle(&rr, &active_bg_b);
                    }
                    ctx.DrawText(
                        &u16_vec(m.label()),
                        &tf.small_center,
                        &rr.rect,
                        if selected { &active_fg_b } else { &muted_b },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                y += row_h;

                draw_row(ctx, y, "Custom tint color", &settings.theme_color)?;
                for (i, hex) in SWATCHES.iter().enumerate() {
                    let (r, g, b) = parse_hex_rgb(hex).unwrap_or((0.0, 0.48, 1.0));
                    let sx = cr - 12.0 - (SWATCHES.len() - i) as f32 * 30.0;
                    let sb = ctx.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None)?;
                    let ell = D2D1_ELLIPSE {
                        point: Vector2 {
                            X: sx + 11.0,
                            Y: y + 22.0,
                        },
                        radiusX: 9.5,
                        radiusY: 9.5,
                    };
                    ctx.FillEllipse(&ell, &sb);
                    if settings.theme_color.eq_ignore_ascii_case(hex) {
                        ctx.DrawEllipse(&ell, &fg_b, 2.0, None);
                    }
                }
                y += row_h;

                let op_sub = format!(
                    "{}% glass opacity",
                    (settings.theme_opacity * 100.0).round() as u32
                );
                draw_row(ctx, y, "Background opacity", &op_sub)?;
                draw_slider(ctx, y, (settings.theme_opacity - 0.10) / 0.90)?;
                y += row_h;

                if matches!(settings.theme_mode, ThemeMode::Custom | ThemeMode::Adaptive) {
                    let sat_sub = format!(
                        "{}% tint saturation",
                        (settings.theme_saturation * 100.0).round() as u32
                    );
                    draw_row(ctx, y, "Color saturation", &sat_sub)?;
                    draw_slider(ctx, y, settings.theme_saturation)?;
                    y += row_h;

                    let br_sub = format!(
                        "{}% tint brightness",
                        (settings.theme_brightness * 100.0).round() as u32
                    );
                    draw_row(ctx, y, "Background brightness", &br_sub)?;
                    draw_slider(ctx, y, settings.theme_brightness)?;
                    y += row_h;
                }

                draw_row(
                    ctx,
                    y,
                    "Edge shine",
                    "Reflective rim highlight around notch",
                )?;
                draw_switch(ctx, y, settings.edge_shine_enabled)?;
                y += row_h;

                draw_row(ctx, y, "Screen Corners", "Rounded top edges")?;
                draw_switch(ctx, y, settings.corners_enabled)?;
                y += row_h;

                let sc_sub = format!("{}%", (settings.scale * 100.0).round() as u32);
                draw_row(ctx, y, "UI scale", &sc_sub)?;
                draw_slider(ctx, y, (settings.scale - 0.80) / 0.50)?;
            }
            Tab::Overlays => {
                let sec_h = 24.0;
                ctx.DrawText(
                    &u16_vec("EDGE OVERLAYS"),
                    &tf.stat,
                    &D2D_RECT_F {
                        left: cl + 4.0,
                        top: y,
                        right: cr,
                        bottom: y + 20.0,
                    },
                    &muted_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                y += sec_h;

                let draw_side_seg = |ctx: &ID2D1DeviceContext,
                                     ry: f32,
                                     cur: HudSide|
                 -> windows::core::Result<()> {
                    let seg_w = 72.0;
                    let seg_l = cr - seg_w * 2.0 - 12.0;
                    for (i, side) in [HudSide::Left, HudSide::Right].iter().enumerate() {
                        let x0 = seg_l + i as f32 * seg_w;
                        let selected = cur == *side;
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x0,
                                top: ry + 9.0,
                                right: x0 + seg_w - 4.0,
                                bottom: ry + 35.0,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        if selected {
                            ctx.FillRoundedRectangle(&rr, &active_bg_b);
                        }
                        ctx.DrawText(
                            &u16_vec(side.label()),
                            &tf.small_center,
                            &rr.rect,
                            if selected { &active_fg_b } else { &muted_b },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    Ok(())
                };

                draw_row(ctx, y, "Volume HUD", "Show vertical volume slider overlay")?;
                draw_switch(ctx, y, settings.volume_overlay_enabled)?;
                y += row_h;
                draw_row(ctx, y, "Volume position", "Screen edge for the volume HUD")?;
                draw_side_seg(ctx, y, settings.volume_overlay_position)?;
                y += row_h;
                draw_row(
                    ctx,
                    y,
                    "Volume edge hover",
                    "Reveal volume HUD on edge hover",
                )?;
                draw_switch(ctx, y, settings.volume_edge_enabled)?;
                y += row_h;

                draw_row(
                    ctx,
                    y,
                    "Brightness HUD",
                    "Show vertical brightness slider overlay",
                )?;
                draw_switch(ctx, y, settings.brightness_overlay_enabled)?;
                y += row_h;
                draw_row(
                    ctx,
                    y,
                    "Brightness position",
                    "Screen edge for the brightness HUD",
                )?;
                draw_side_seg(ctx, y, settings.brightness_overlay_position)?;
                y += row_h;
                draw_row(
                    ctx,
                    y,
                    "Brightness edge hover",
                    "Reveal brightness HUD on edge hover",
                )?;
                draw_switch(ctx, y, settings.brightness_edge_enabled)?;
            }
            Tab::Desktop => {
                ctx.DrawText(
                    &u16_vec("DESKTOP WIDGETS"),
                    &tf.stat,
                    &D2D_RECT_F {
                        left: cl + 4.0,
                        top: y,
                        right: cr,
                        bottom: y + 20.0,
                    },
                    &muted_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                y += 24.0;
                draw_row(
                    ctx,
                    y,
                    "Calendar widget",
                    "Notch-styled monthly calendar on your desktop",
                )?;
                draw_switch(ctx, y, settings.desktop_calendar_enabled)?;
                y += row_h;

                draw_row(
                    ctx,
                    y,
                    "Simple view",
                    "Show only day, date, and month in text",
                )?;
                draw_switch(ctx, y, settings.desktop_calendar_simple)?;
                y += row_h;

                let cal_pct = (settings.desktop_calendar_scale * 100.0).round() as u32;
                let cal_sub = format!("{cal_pct}% · drag bottom-right corner to resize");
                draw_row(ctx, y, "Calendar size", &cal_sub)?;
                draw_slider(
                    ctx,
                    y,
                    ((settings.desktop_calendar_scale - 0.70) / 0.90).clamp(0.0, 1.0),
                )?;
                y += row_h;

                draw_row(ctx, y, "Size presets", "Quick calendar sizing")?;
                let presets = [(80u16, "Small"), (100, "Medium"), (130, "Large")];
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 3.0 - 12.0;
                let cur_pct = (settings.desktop_calendar_scale * 100.0).round() as i32;
                for (i, &(pct, lbl)) in presets.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    let selected = (cur_pct - pct as i32).abs() <= 5;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if selected {
                        ctx.FillRoundedRectangle(&rr, &active_bg_b);
                    }
                    ctx.DrawText(
                        &u16_vec(lbl),
                        &tf.small_center,
                        &rr.rect,
                        if selected { &active_fg_b } else { &muted_b },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                y += row_h;

                let op_pct = (settings.desktop_calendar_opacity * 100.0).round() as u32;
                let op_sub = format!("{op_pct}% background opacity");
                draw_row(ctx, y, "Calendar opacity", &op_sub)?;
                draw_slider(
                    ctx,
                    y,
                    ((settings.desktop_calendar_opacity - 0.25) / 0.75).clamp(0.0, 1.0),
                )?;
                y += row_h;

                draw_row(
                    ctx,
                    y,
                    "Lock widget positions",
                    "Prevent dragging or resizing on the desktop",
                )?;
                draw_switch(ctx, y, settings.desktop_widgets_locked)?;
                y += row_h + 18.0;
                let reset_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cl + 196.0,
                        bottom: y + 34.0,
                    },
                    radiusX: 9.0,
                    radiusY: 9.0,
                };
                ctx.FillRoundedRectangle(&reset_rr, &tile_hover_b);
                ctx.DrawText(
                    &u16_vec("Reset position & size"),
                    &tf.small_center,
                    &reset_rr.rect,
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            Tab::Notch => {
                let sec_h = 24.0;
                let draw_section =
                    |ctx: &ID2D1DeviceContext, sy: f32, title: &str| -> windows::core::Result<()> {
                        ctx.DrawText(
                            &u16_vec(title),
                            &tf.stat,
                            &D2D_RECT_F {
                                left: cl + 4.0,
                                top: sy,
                                right: cr,
                                bottom: sy + 20.0,
                            },
                            &muted_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        Ok(())
                    };

                // NOTCH section
                draw_section(ctx, y, "NOTCH")?;
                y += sec_h;
                draw_row(
                    ctx,
                    y,
                    "Notch mode",
                    "Smart hides behind apps, shows on desktop",
                )?;
                let modes = [NotchMode::Smart, NotchMode::Fixed, NotchMode::Peek];
                let seg_w = 74.0;
                let seg_l = cr - seg_w * 3.0 - 12.0;
                for (i, &m) in modes.iter().enumerate() {
                    let x0 = seg_l + i as f32 * seg_w;
                    let selected = settings.notch_mode == m;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if selected {
                        ctx.FillRoundedRectangle(&rr, &active_bg_b);
                    }
                    ctx.DrawText(
                        &u16_vec(m.label()),
                        &tf.small_center,
                        &rr.rect,
                        if selected { &active_fg_b } else { &muted_b },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                y += row_h;

                let ed_sub = format!("{} ms top-edge dwell", settings.edge_delay_ms);
                draw_row(ctx, y, "Edge reveal delay", &ed_sub)?;
                draw_slider(ctx, y, settings.edge_delay_ms as f32 / 1000.0)?;
                y += row_h + 10.0;

                // PANELS section
                draw_section(ctx, y, "PANELS")?;
                y += sec_h;
                let panel_rows = [
                    (
                        "Command Center",
                        "Wi-Fi, Bluetooth, sliders & quick actions",
                        settings.command_center_enabled,
                    ),
                    (
                        "Calendar & Timer",
                        "Month calendar and Pomodoro timer",
                        settings.calendar_enabled,
                    ),
                    (
                        "System Monitor",
                        "Live CPU, RAM, disk, network and GPU",
                        settings.system_enabled,
                    ),
                    (
                        "Connected Devices",
                        "PC, Bluetooth & wired device batteries",
                        settings.devices_enabled,
                    ),
                    (
                        "Remember last panel",
                        "Re-open the last used panel on click",
                        settings.remember_panel,
                    ),
                ];
                for (lbl, sub, on) in panel_rows {
                    draw_row(ctx, y, lbl, sub)?;
                    draw_switch(ctx, y, on)?;
                    y += row_h;
                }
                if !settings.remember_panel {
                    draw_row(ctx, y, "Default panel", "Panel opened when clicking notch")?;
                    let panels = [
                        PanelKind::Calendar,
                        PanelKind::CommandCenter,
                        PanelKind::System,
                        PanelKind::Devices,
                    ];
                    let seg_w = 68.0;
                    let seg_l = cr - seg_w * 4.0 - 12.0;
                    for (i, &p) in panels.iter().enumerate() {
                        let x0 = seg_l + i as f32 * seg_w;
                        let selected = settings.default_panel == p;
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x0,
                                top: y + 9.0,
                                right: x0 + seg_w - 4.0,
                                bottom: y + 35.0,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        if selected {
                            ctx.FillRoundedRectangle(&rr, &active_bg_b);
                        }
                        ctx.DrawText(
                            &u16_vec(p.label()),
                            &tf.small_center,
                            &rr.rect,
                            if selected { &active_fg_b } else { &muted_b },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    y += row_h;
                }
                for (lbl, sub, on) in [
                    (
                        "Start week on Monday",
                        "Calendar column order",
                        settings.calendar_monday_first,
                    ),
                    (
                        "Timer completion chime",
                        "Play a soft chime when timer ends",
                        settings.timer_sound_enabled,
                    ),
                ] {
                    draw_row(ctx, y, lbl, sub)?;
                    draw_switch(ctx, y, on)?;
                    y += row_h;
                }
                y += 10.0;

                // MUSIC section
                draw_section(ctx, y, "MUSIC")?;
                y += sec_h;
                draw_row(ctx, y, "Music Mode", "Interactive live music widget")?;
                draw_switch(ctx, y, settings.music_enabled)?;
                y += row_h;
                draw_row(
                    ctx,
                    y,
                    "Compact music pill",
                    "Show live audio activity when collapsed",
                )?;
                draw_switch(ctx, y, settings.music_compact_notch)?;
                y += row_h;
                draw_row(ctx, y, "Media layout", "Classic or compact player card")?;
                let seg_w = 72.0;
                let seg_l = cr - seg_w * 2.0 - 12.0;
                for (i, layout) in [MediaLayout::Classic, MediaLayout::Compact]
                    .iter()
                    .enumerate()
                {
                    let x0 = seg_l + i as f32 * seg_w;
                    let selected = settings.media_layout == *layout;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x0,
                            top: y + 9.0,
                            right: x0 + seg_w - 4.0,
                            bottom: y + 35.0,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if selected {
                        ctx.FillRoundedRectangle(&rr, &active_bg_b);
                    }
                    ctx.DrawText(
                        &u16_vec(layout.label()),
                        &tf.small_center,
                        &rr.rect,
                        if selected { &active_fg_b } else { &muted_b },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                y += row_h;
                for (lbl, sub, on) in [
                    (
                        "Ambient glow",
                        "Color halo behind expanded album art",
                        settings.media_ambience_enabled,
                    ),
                    (
                        "Compact glow",
                        "Glow around collapsed track thumbnail",
                        settings.media_compact_glow_enabled,
                    ),
                    (
                        "Audio visualizer",
                        "5-band WASAPI equalizer bars",
                        settings.visualizer_enabled,
                    ),
                    (
                        "Album artwork",
                        "Display track cover art in media views",
                        settings.album_art_enabled,
                    ),
                ] {
                    draw_row(ctx, y, lbl, sub)?;
                    draw_switch(ctx, y, on)?;
                    y += row_h;
                }
                y += 10.0;

                // WEATHER card (matching uploaded screenshot 1)
                draw_section(ctx, y, "WEATHER")?;
                y += sec_h;
                let weather_h = 92.0
                    + if !city_results.is_empty() {
                        city_results.len() as f32 * 38.0 + 6.0
                    } else {
                        0.0
                    };
                let wcard = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cr,
                        bottom: y + weather_h,
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                };
                ctx.FillRoundedRectangle(&wcard, &tile_b);
                ctx.DrawRoundedRectangle(&wcard, &border_b, 1.0, None);
                icons::draw_weather_kind(
                    factory,
                    ctx,
                    cl + 24.0,
                    y + 24.0,
                    WeatherKind::PartlyCloudy,
                    palette.text,
                )?;
                ctx.DrawText(
                    &u16_vec("Weather Status"),
                    &tf.tile_title,
                    &D2D_RECT_F {
                        left: cl + 46.0,
                        top: y + 6.0,
                        right: cr - 130.0,
                        bottom: y + 25.0,
                    },
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let city_sub = if settings.weather_city.is_empty() {
                    format!("Auto ({DEFAULT_CITY} fallback)")
                } else {
                    settings.weather_city.clone()
                };
                ctx.DrawText(
                    &u16_vec(&city_sub),
                    &tf.tile_sub,
                    &D2D_RECT_F {
                        left: cl + 46.0,
                        top: y + 23.0,
                        right: cr - 130.0,
                        bottom: y + 41.0,
                    },
                    &muted_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // C | F segmented control
                let unit_r = cr - 64.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: unit_r - 56.0,
                            top: y + 12.0,
                            right: unit_r,
                            bottom: y + 34.0,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &tile_b,
                );
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: unit_r - 56.0,
                            top: y + 12.0,
                            right: unit_r,
                            bottom: y + 34.0,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &border_b,
                    1.0,
                    None,
                );
                let c_rect = D2D_RECT_F {
                    left: unit_r - 54.0,
                    top: y + 14.0,
                    right: unit_r - 28.0,
                    bottom: y + 32.0,
                };
                let f_rect = D2D_RECT_F {
                    left: unit_r - 28.0,
                    top: y + 14.0,
                    right: unit_r - 2.0,
                    bottom: y + 32.0,
                };
                if !settings.weather_fahrenheit {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: c_rect,
                            radiusX: 4.5,
                            radiusY: 4.5,
                        },
                        &tile_hover_b,
                    );
                } else {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: f_rect,
                            radiusX: 4.5,
                            radiusY: 4.5,
                        },
                        &tile_hover_b,
                    );
                }
                ctx.DrawText(
                    &u16_vec("C"),
                    &tf.small_center,
                    &c_rect,
                    if !settings.weather_fahrenheit {
                        &fg_b
                    } else {
                        &muted_b
                    },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &u16_vec("F"),
                    &tf.small_center,
                    &f_rect,
                    if settings.weather_fahrenheit {
                        &fg_b
                    } else {
                        &muted_b
                    },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Green weather switch matching screenshot 1
                let green_on = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.133,
                        g: 0.773,
                        b: 0.369,
                        a: 1.0,
                    },
                    None,
                )?;
                let wl = cr - 54.0;
                let wr = cr - 12.0;
                let wcy = y + 23.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: wl,
                            top: wcy - 10.0,
                            right: wr,
                            bottom: wcy + 10.0,
                        },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    if settings.weather_enabled {
                        &green_on
                    } else {
                        &border_b
                    },
                );
                let knob_b = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )?;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: if settings.weather_enabled {
                                wr - 10.0
                            } else {
                                wl + 10.0
                            },
                            Y: wcy,
                        },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    },
                    &knob_b,
                );

                // Divider + inline city search row
                ctx.DrawLine(
                    Vector2 {
                        X: cl + 12.0,
                        Y: y + 48.0,
                    },
                    Vector2 {
                        X: cr - 12.0,
                        Y: y + 48.0,
                    },
                    &div_b,
                    1.0,
                    None,
                );
                let input_top = y + 50.0;
                if city_focused {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cl + 10.0,
                                top: input_top + 4.0,
                                right: cr - 40.0,
                                bottom: input_top + 32.0,
                            },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &tile_hover_b,
                    );
                }
                let shown_city = if !city_query.is_empty() {
                    if city_focused {
                        format!("{city_query}|")
                    } else {
                        city_query.to_string()
                    }
                } else if city_focused {
                    "|".to_string()
                } else {
                    "Search city (leave empty for auto)...".to_string()
                };
                ctx.DrawText(
                    &u16_vec(&shown_city),
                    &tf.tile_title,
                    &D2D_RECT_F {
                        left: cl + 16.0,
                        top: input_top + 2.0,
                        right: cr - 44.0,
                        bottom: input_top + 34.0,
                    },
                    if !city_query.is_empty() || city_focused {
                        &fg_b
                    } else {
                        &muted_b
                    },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                icons::draw_close_x(
                    factory,
                    ctx,
                    cr - 24.0,
                    input_top + 18.0,
                    4.2,
                    palette.text_muted,
                )?;

                y += 92.0;
                if !city_results.is_empty() {
                    y += 4.0;
                    for item in city_results {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cl + 6.0,
                                top: y,
                                right: cr - 6.0,
                                bottom: y + 36.0,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        ctx.FillRoundedRectangle(&rr, &tile_hover_b);
                        ctx.DrawText(
                            &u16_vec(&item.name),
                            &tf.tile_title,
                            &D2D_RECT_F {
                                left: cl + 16.0,
                                top: y + 2.0,
                                right: cr - 18.0,
                                bottom: y + 20.0,
                            },
                            &fg_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let sub = item.display_subtitle();
                        ctx.DrawText(
                            &u16_vec(&sub),
                            &tf.tile_sub,
                            &D2D_RECT_F {
                                left: cl + 16.0,
                                top: y + 17.0,
                                right: cr - 18.0,
                                bottom: y + 34.0,
                            },
                            &muted_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        y += 38.0;
                    }
                    y += 2.0;
                }
                y += 14.0;

                // WIDGETS collapsible card (matching uploaded screenshot 2)
                draw_section(ctx, y, "WIDGETS")?;
                y += sec_h;
                let card_h = if widgets_expanded { 176.0 } else { 42.0 };
                let wg_card = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cl,
                        top: y,
                        right: cr,
                        bottom: y + card_h,
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                };
                ctx.FillRoundedRectangle(&wg_card, &tile_b);
                ctx.DrawRoundedRectangle(&wg_card, &border_b, 1.0, None);
                ctx.DrawText(
                    &u16_vec("Choose status widgets"),
                    &tf.tile_title,
                    &D2D_RECT_F {
                        left: cl + 14.0,
                        top: y,
                        right: cr - 220.0,
                        bottom: y + 42.0,
                    },
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.DrawText(
                    &u16_vec("Arrange what appears beside the clock"),
                    &tf.small_right,
                    &D2D_RECT_F {
                        left: cl + 170.0,
                        top: y,
                        right: cr - 32.0,
                        bottom: y + 42.0,
                    },
                    &muted_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                icons::draw_v_chevron(
                    factory,
                    ctx,
                    cr - 20.0,
                    y + 21.0,
                    widgets_expanded,
                    4.2,
                    palette.text_muted,
                )?;

                if widgets_expanded {
                    let draw_widget_glyph = |ctx: &ID2D1DeviceContext,
                                             w: StatusWidget,
                                             gx: f32,
                                             gy: f32|
                     -> windows::core::Result<()> {
                        let c = w.color();
                        match w {
                            StatusWidget::Weather => icons::draw_weather_kind(
                                factory,
                                ctx,
                                gx,
                                gy,
                                WeatherKind::PartlyCloudy,
                                c,
                            ),
                            StatusWidget::Battery => icons::draw_battery_saver(ctx, gx, gy, c),
                            StatusWidget::Cpu => icons::draw_cpu_icon(ctx, gx, gy, c),
                            StatusWidget::Ram => icons::draw_ram_icon(ctx, gx, gy, c),
                            StatusWidget::Disk => icons::draw_disk_icon(ctx, gx, gy, c),
                            StatusWidget::Net => icons::draw_net_icon(factory, ctx, gx, gy, c),
                        }
                    };

                    for (side_idx, (side_lbl, items)) in [
                        ("LEFT", &settings.status_widgets.left),
                        ("RIGHT", &settings.status_widgets.right),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let row_y = y + 52.0 + side_idx as f32 * 38.0;
                        ctx.DrawText(
                            &u16_vec(side_lbl),
                            &tf.stat,
                            &D2D_RECT_F {
                                left: cl + 14.0,
                                top: row_y,
                                right: cl + 66.0,
                                bottom: row_y + 28.0,
                            },
                            &muted_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if items.is_empty() {
                            ctx.DrawText(
                                &u16_vec("None (click a widget below)"),
                                &tf.tile_sub,
                                &D2D_RECT_F {
                                    left: cl + 68.0,
                                    top: row_y,
                                    right: cr - 14.0,
                                    bottom: row_y + 28.0,
                                },
                                &muted_b,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        let mut cx = cl + 68.0;
                        for (idx, &w) in items.iter().enumerate() {
                            let has_left = idx > 0;
                            let has_right = idx + 1 < items.len();
                            let w_chip = widget_chip_width(w, has_left, has_right);
                            let chip_r = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx,
                                    top: row_y,
                                    right: cx + w_chip,
                                    bottom: row_y + 28.0,
                                },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            ctx.FillRoundedRectangle(&chip_r, &tile_hover_b);
                            ctx.DrawRoundedRectangle(&chip_r, &border_b, 1.0, None);
                            draw_widget_glyph(ctx, w, cx + 14.0, row_y + 14.0)?;
                            let label_r = cx + w_chip
                                - 38.0
                                - (if has_left { 16.0 } else { 0.0 })
                                - (if has_right { 16.0 } else { 0.0 });
                            ctx.DrawText(
                                &u16_vec(w.label()),
                                &tf.tile_title,
                                &D2D_RECT_F {
                                    left: cx + 26.0,
                                    top: row_y,
                                    right: label_r,
                                    bottom: row_y + 28.0,
                                },
                                &fg_b,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let mut bx = cx + w_chip - 11.0;
                            icons::draw_close_x(
                                factory,
                                ctx,
                                bx,
                                row_y + 14.0,
                                3.4,
                                palette.text_muted,
                            )?;
                            bx -= 18.0;
                            icons::draw_swap_arrows(
                                factory,
                                ctx,
                                bx,
                                row_y + 14.0,
                                palette.text_muted,
                            )?;
                            if has_right {
                                bx -= 17.0;
                                icons::draw_chevron(
                                    factory,
                                    ctx,
                                    bx,
                                    row_y + 14.0,
                                    true,
                                    3.2,
                                    palette.text_muted,
                                )?;
                            }
                            if has_left {
                                bx -= 17.0;
                                icons::draw_chevron(
                                    factory,
                                    ctx,
                                    bx,
                                    row_y + 14.0,
                                    false,
                                    3.2,
                                    palette.text_muted,
                                )?;
                            }
                            cx += w_chip + 8.0;
                        }
                    }

                    ctx.DrawLine(
                        Vector2 {
                            X: cl + 14.0,
                            Y: y + 128.0,
                        },
                        Vector2 {
                            X: cr - 14.0,
                            Y: y + 128.0,
                        },
                        &div_b,
                        1.0,
                        None,
                    );

                    let avail = settings.status_widgets.available();
                    let pool_y = y + 138.0;
                    if avail.is_empty() {
                        ctx.DrawText(
                            &u16_vec("All widgets placed"),
                            &tf.tile_sub,
                            &D2D_RECT_F {
                                left: cl + 14.0,
                                top: pool_y,
                                right: cr - 14.0,
                                bottom: pool_y + 28.0,
                            },
                            &muted_b,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        let can_add = settings.status_widgets.left.len() < MAX_WIDGETS_PER_ZONE
                            || settings.status_widgets.right.len() < MAX_WIDGETS_PER_ZONE;
                        let mut px = cl + 14.0;
                        for w in avail {
                            let pw = widget_pool_width(w);
                            let pr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: px,
                                    top: pool_y,
                                    right: px + pw,
                                    bottom: pool_y + 28.0,
                                },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            ctx.FillRoundedRectangle(&pr, &tile_b);
                            ctx.DrawRoundedRectangle(&pr, &border_b, 1.0, None);
                            draw_widget_glyph(ctx, w, px + 14.0, pool_y + 14.0)?;
                            ctx.DrawText(
                                &u16_vec(w.label()),
                                &tf.tile_title,
                                &D2D_RECT_F {
                                    left: px + 26.0,
                                    top: pool_y,
                                    right: px + pw - 6.0,
                                    bottom: pool_y + 28.0,
                                },
                                if can_add { &fg_b } else { &muted_b },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            px += pw + 8.0;
                        }
                    }
                }

                // AGENT ALERTS section
                let card_h = 46.0 + if widgets_expanded { 136.0 } else { 0.0 };
                y += card_h + 14.0;
                draw_section(ctx, y, "AGENT ALERTS")?;
                y += sec_h;
                draw_row(
                    ctx,
                    y,
                    "Agent alerts",
                    "Antigravity (AGY), Claude Code, Codex & OpenCode",
                )?;
                draw_switch(ctx, y, settings.agent_alerts_enabled)?;
                y += row_h;
                draw_row(
                    ctx,
                    y,
                    "Alert chime",
                    "Play a soft chime when an agent finishes or asks",
                )?;
                draw_switch(ctx, y, settings.agent_sound_enabled)?;
                y += row_h;
                let hook_sub = format!(
                    "Hook: http://127.0.0.1:{}/agent",
                    crate::core::agents::AGENT_HOOK_PORT
                );
                draw_row(ctx, y, "Live preview", &hook_sub)?;
                for (lbl, rect) in [
                    (
                        "Test AGY",
                        D2D_RECT_F {
                            left: cr - 186.0,
                            top: y + 9.0,
                            right: cr - 102.0,
                            bottom: y + 35.0,
                        },
                    ),
                    (
                        "Test Claude",
                        D2D_RECT_F {
                            left: cr - 94.0,
                            top: y + 9.0,
                            right: cr - 6.0,
                            bottom: y + 35.0,
                        },
                    ),
                ] {
                    let rr = D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    ctx.FillRoundedRectangle(&rr, &tile_hover_b);
                    ctx.DrawText(
                        &u16_vec(lbl),
                        &tf.small_center,
                        &rect,
                        &fg_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Tab::About => {
                draw_row(
                    ctx,
                    y,
                    "Bloom Native",
                    "Version 3.11.0-native • 0 MB WebView2",
                )?;
                y += row_h;
                draw_row(ctx, y, "Low-power GPU", adapter_name)?;
                y += row_h;
                let path_str = BloomSettings::settings_path().to_string_lossy().to_string();
                draw_row(ctx, y, "Settings file", &path_str)?;
                let btn_y = 236.0;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl,
                            top: btn_y,
                            right: cl + 168.0,
                            bottom: btn_y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &tile_hover_b,
                );
                ctx.DrawText(
                    &u16_vec("Open settings folder"),
                    &tf.small_center,
                    &D2D_RECT_F {
                        left: cl,
                        top: btn_y,
                        right: cl + 168.0,
                        bottom: btn_y + 34.0,
                    },
                    &fg_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                let red_b = ctx.CreateSolidColorBrush(
                    &with_alpha(
                        D2D1_COLOR_F {
                            r: 0.96,
                            g: 0.34,
                            b: 0.32,
                            a: 0.90,
                        },
                        1.0,
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cl + 180.0,
                            top: btn_y,
                            right: cl + 306.0,
                            bottom: btn_y + 34.0,
                        },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    },
                    &red_b,
                );
                let white_b = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.98,
                    },
                    None,
                )?;
                ctx.DrawText(
                    &u16_vec("Quit Bloom"),
                    &tf.small_center,
                    &D2D_RECT_F {
                        left: cl + 180.0,
                        top: btn_y,
                        right: cl + 306.0,
                        bottom: btn_y + 34.0,
                    },
                    &white_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        ctx.PopAxisAlignedClip();
    }
    Ok(())
}

fn u16_vec(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GetWindowLongPtrW_INDEX) as *mut SettingsState;
    if let Some(st) = ptr.as_mut() {
        let scale = st.dpi_scale();
        match msg {
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let x = pt.x as f32 / scale;
                let y = pt.y as f32 / scale;
                if y < TITLEBAR_H && x < WIN_W - 44.0 {
                    return LRESULT(HTCAPTION as isize);
                }
                return LRESULT(HTCLIENT as isize);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                let hit = st
                    .build_hits()
                    .into_iter()
                    .find(|h| hit_contains(h.rect, x, y));
                if let Some(hit) = hit {
                    if hit.id != CtrlId::WeatherCityInput
                        && !matches!(hit.id, CtrlId::WeatherCityResult(_))
                        && st.city_focused
                    {
                        st.city_focused = false;
                        st.render();
                    }
                    match hit.id {
                        CtrlId::LowBatterySlider
                        | CtrlId::OpacitySlider
                        | CtrlId::SaturationSlider
                        | CtrlId::BrightnessSlider
                        | CtrlId::ScaleSlider
                        | CtrlId::EdgeDelaySlider
                        | CtrlId::DesktopCalendarScaleSlider
                        | CtrlId::DesktopCalendarOpacitySlider => {
                            st.dragging = Some(hit.id);
                            let _ = SetCapture(hwnd);
                            st.apply_slider(hit.id, x);
                        }
                        other => st.on_click(other),
                    }
                } else if st.city_focused {
                    st.city_focused = false;
                    st.render();
                }
                return LRESULT(0);
            }
            WM_CHAR if st.city_focused => {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    match ch {
                        '\x08' => {
                            st.city_query.pop();
                            st.schedule_city_search();
                            st.scroll = st.scroll.clamp(0.0, st.max_scroll());
                            st.render();
                        }
                        '\x1b' => {
                            st.city_focused = false;
                            st.city_results.clear();
                            st.scroll = st.scroll.clamp(0.0, st.max_scroll());
                            st.render();
                        }
                        '\r' | '\n' => {
                            if let Some(first) = st.city_results.first().cloned() {
                                st.city_query = first.name.clone();
                                st.city_results.clear();
                                st.city_focused = false;
                                st.settings.weather_city = first.name;
                                st.settings.weather_lat = Some(first.lat);
                                st.settings.weather_lon = Some(first.lon);
                                st.save_and_notify();
                                st.notify_weather_refresh();
                                st.scroll = st.scroll.clamp(0.0, st.max_scroll());
                                st.render();
                            }
                        }
                        c if !c.is_control() && st.city_query.len() < 48 => {
                            st.city_query.push(c);
                            st.schedule_city_search();
                            st.render();
                        }
                        _ => {}
                    }
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == CITY_SEARCH_TIMER_ID => {
                let _ = KillTimer(Some(hwnd), CITY_SEARCH_TIMER_ID);
                st.city_timer_active = false;
                let q = st.city_query.trim().to_string();
                if q.len() >= 2 {
                    st.pending_city_query = Some(q);
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_CITY_SEARCH,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if let Some(id) = st.dragging {
                    let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                    st.apply_slider(id, x);
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.dragging.take().is_some() {
                    let _ = ReleaseCapture();
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let max = st.max_scroll();
                if max > 0.0 {
                    let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                    let step = if delta < 0 { 42.0 } else { -42.0 };
                    st.scroll = (st.scroll + step).clamp(0.0, max);
                    st.render();
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                if st.city_timer_active {
                    let _ = KillTimer(Some(hwnd), CITY_SEARCH_TIMER_ID);
                    st.city_timer_active = false;
                }
                let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
                return LRESULT(0);
            }
            WM_DESTROY => {
                st.hwnd = HWND::default();
                return LRESULT(0);
            }
            _ => {}
        }
    }
    let _ = RECT::default();
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
