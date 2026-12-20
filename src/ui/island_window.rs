//! Borderless, transparent, always-on-top Win32 Island window wired to Bloom's
//! complete backend, native Settings window, tray icon, Smart/Fixed/Peek modes,
//! inline Wi-Fi password focus, VSync `DwmFlush()` animation, and 0% idle sleep.

use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, GetMonitorInfoW, MonitorFromPoint, SetWindowRgn, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowLongW, GetWindowRect, KillTimer,
    LoadCursorW, LoadIconW, PeekMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, TrackPopupMenu, TranslateMessage,
    GWLP_USERDATA, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, MA_NOACTIVATE, MF_STRING,
    MSG, PM_REMOVE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CHAR, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use crate::core::agents::AgentKind;
use crate::core::backend::{BackendCommand, BackendEvent, BackendHandle, WM_APP_BACKEND_EVENT};
use crate::core::settings::{BloomSettings, NotchMode, PanelKind};
use crate::render::gpu::GpuRenderer;
use crate::ui::corners::ScreenCorners;
use crate::ui::desktop_widgets::{
    DesktopWidgetManager, WM_APP_DESKTOP_CALENDAR_HIDE, WM_APP_DESKTOP_CALENDAR_SIMPLE_TOGGLE,
    WM_APP_DESKTOP_WIDGET_LOCK_TOGGLE, WM_APP_DESKTOP_WIDGET_MOVED, WM_APP_DESKTOP_WIDGET_RESET,
    WM_APP_DESKTOP_WIDGET_RESIZED, WM_APP_OPEN_SETTINGS,
};
use crate::ui::hud_overlay::{
    EdgeHudManager, WM_APP_HUD_SET_BRIGHTNESS, WM_APP_HUD_SET_VOLUME, WM_APP_HUD_SYNC_TIMER,
    WM_APP_HUD_TOGGLE_MUTE,
};
use crate::ui::island_ui::{IslandUi, UiAction, ViewMode, WINDOW_HEIGHT_DIP, WINDOW_WIDTH_DIP};
use crate::ui::settings_window::{
    SettingsWindow, WM_APP_CITY_SEARCH, WM_APP_OPEN_FOLDER, WM_APP_SETTINGS_CHANGED,
    WM_APP_SETTINGS_QUIT, WM_APP_SETTINGS_RESTART, WM_APP_TEST_AGENT_ALERT, WM_APP_WEATHER_REFRESH,
};

const CLOCK_TIMER_ID: usize = 2;
const SMART_HIDE_TIMER_ID: usize = 3;
const POMODORO_TIMER_ID: usize = 4;
const EDGE_DELAY_TIMER_ID: usize = 5;
const HUD_AUTO_HIDE_TIMER_ID: usize = 6;
const PEEK_EVENT_TIMER_ID: usize = 7;
const AGENT_EXPIRY_TIMER_ID: usize = 8;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_TRAY_ICON: u32 = WM_APP + 10;
const TRAY_ICON_ID: u32 = 1;

const MENU_SETTINGS: u32 = 1000;
const MENU_TOGGLE_EXPAND: u32 = 1001;
const MENU_RESTART: u32 = 1002;
const MENU_QUIT: u32 = 1003;

struct WindowState {
    hwnd: HWND,
    renderer: GpuRenderer,
    ui: IslandUi,
    backend: BackendHandle,
    settings_win: Option<SettingsWindow>,
    corners: ScreenCorners,
    hud_overlays: EdgeHudManager,
    desktop_widgets: DesktopWidgetManager,
    dpi: f32,
    fullscreen: bool,
    corner_left_covered: bool,
    corner_right_covered: bool,
    any_app_visible: bool,
    seen_initial_volume: bool,
    seen_initial_brightness: bool,
    hud_timer_active: bool,
    peek_timer_active: bool,
    agent_timer_active: bool,
    tracking_leave: bool,
    region_is_expanded_for_anim: bool,
    needs_immediate_render: bool,
    pomodoro_timer_active: bool,
    smart_hide_timer_active: bool,
    edge_delay_timer_active: bool,
    keyboard_focus_active: bool,
    tray_added: bool,
    last_region: Option<(i32, i32, i32, i32)>,
    last_expanded_sent: bool,
    last_system_polling: bool,
    last_hover_metrics: Option<Instant>,
}

impl WindowState {
    fn dpi_scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5) * self.ui.settings.scale.clamp(0.80, 1.30)
    }

    fn sync_hud_timer(&mut self) {
        if let Some(ms) = self.hud_overlays.next_hide_ms() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), HUD_AUTO_HIDE_TIMER_ID, ms, None);
            }
            self.hud_timer_active = true;
        } else if self.hud_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), HUD_AUTO_HIDE_TIMER_ID);
            }
            self.hud_timer_active = false;
        }
    }

    fn arm_peek_timer(&mut self, ms: u32) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), PEEK_EVENT_TIMER_ID, ms.max(200), None);
        }
        self.peek_timer_active = true;
    }

    fn sync_agent_timer(&mut self) {
        if let Some(ms) = self.ui.next_agent_expiry_ms() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), AGENT_EXPIRY_TIMER_ID, ms + 25, None);
            }
            self.agent_timer_active = true;
        } else if self.agent_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), AGENT_EXPIRY_TIMER_ID);
            }
            self.agent_timer_active = false;
        }
    }

    fn apply_region(&mut self, region: (i32, i32, i32, i32)) {
        if self.last_region == Some(region) {
            return;
        }
        self.last_region = Some(region);
        let (left, top, right, bottom) = region;
        unsafe {
            let hrgn = CreateRectRgn(left, top, right, bottom);
            if !hrgn.is_invalid() && SetWindowRgn(self.hwnd, Some(hrgn), false) == 0 {
                let _ = DeleteObject(hrgn.into());
            }
        }
    }

    fn apply_settled_region(&mut self) {
        self.region_is_expanded_for_anim = false;
        let region = self.ui.settled_region_px(self.dpi_scale());
        self.apply_region(region);
        self.sync_hook_geometry();
    }

    fn apply_animation_region(&mut self) {
        let region = self.ui.animation_region_px(self.dpi_scale());
        self.region_is_expanded_for_anim = true;
        self.apply_region(region);
        self.sync_hook_geometry();
    }

    fn sync_hook_geometry(&self) {
        let scale = self.dpi_scale();
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut wr);
        }
        let mon = primary_monitor_rect();
        let center_x = (mon.left + mon.right) / 2;
        let hot_half_w = (96.0 * scale).round() as i32;
        let hotzone = (
            center_x - hot_half_w,
            mon.top,
            center_x + hot_half_w,
            mon.top + (8.0 * scale).round() as i32,
        );
        let (_, lx, rx, _, h) = self.ui.target_notch_span_dip();
        let island_screen = RECT {
            left: wr.left + (lx * scale).floor() as i32,
            top: wr.top,
            right: wr.left + (rx * scale).ceil() as i32,
            bottom: wr.top + (h * scale).ceil() as i32,
        };
        self.backend.update_hook_geometry(hotzone, island_screen);
    }

    fn sync_keyboard_focus(&mut self) {
        let want = self.ui.is_text_input_active();
        if want == self.keyboard_focus_active {
            return;
        }
        self.keyboard_focus_active = want;
        unsafe {
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let next_ex = if want {
                ex & !WS_EX_NOACTIVATE.0
            } else {
                ex | WS_EX_NOACTIVATE.0
            };
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, next_ex as i32);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
            );
            if want {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }

    fn sync_backend_flags(&mut self) {
        let exp = self.ui.is_expanded();
        if exp != self.last_expanded_sent {
            self.last_expanded_sent = exp;
            self.backend.send(BackendCommand::SetExpanded(exp));
        }
        let sys_poll = self.ui.system_panel_open();
        if sys_poll != self.last_system_polling {
            self.last_system_polling = sys_poll;
            self.backend
                .send(BackendCommand::SetSystemPolling(sys_poll));
        }
        self.sync_keyboard_focus();
    }

    fn sync_pomodoro_timer(&mut self) {
        let should_run = self.ui.timer_is_running();
        if should_run && !self.pomodoro_timer_active {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), POMODORO_TIMER_ID, 1000, None);
            }
            self.pomodoro_timer_active = true;
        } else if !should_run && self.pomodoro_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), POMODORO_TIMER_ID);
            }
            self.pomodoro_timer_active = false;
        }
    }

    fn cancel_smart_hide_timer(&mut self) {
        if self.smart_hide_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), SMART_HIDE_TIMER_ID);
            }
            self.smart_hide_timer_active = false;
        }
    }

    fn arm_smart_hide_timer(&mut self) {
        if !self.smart_hide_timer_active {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), SMART_HIDE_TIMER_ID, 350, None);
            }
            self.smart_hide_timer_active = true;
        }
    }

    fn cancel_edge_delay_timer(&mut self) {
        if self.edge_delay_timer_active {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), EDGE_DELAY_TIMER_ID);
            }
            self.edge_delay_timer_active = false;
        }
    }

    fn arm_edge_delay_timer(&mut self, delay_ms: u32) {
        self.cancel_edge_delay_timer();
        unsafe {
            let _ = SetTimer(Some(self.hwnd), EDGE_DELAY_TIMER_ID, delay_ms.max(10), None);
        }
        self.edge_delay_timer_active = true;
    }

    fn render_now(&mut self) {
        let _ = self.renderer.render(&self.ui);
        self.needs_immediate_render = false;
    }

    fn begin_transition(&mut self) {
        self.apply_animation_region();
        self.sync_backend_flags();
        self.needs_immediate_render = true;
    }

    fn schedule_clock_timer(&self) {
        let ms = IslandUi::ms_until_next_minute();
        unsafe {
            let _ = SetTimer(Some(self.hwnd), CLOCK_TIMER_ID, ms, None);
        }
    }

    fn add_tray_icon(&mut self) {
        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_APP_TRAY_ICON,
                hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                ..Default::default()
            };
            let tip: Vec<u16> = "Bloom".encode_utf16().collect();
            for (dst, src) in nid.szTip.iter_mut().zip(tip.iter()) {
                *dst = *src;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                self.tray_added = true;
            }
        }
    }

    fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        self.tray_added = false;
    }

    fn open_settings(&mut self) {
        SettingsWindow::open_or_focus(
            &mut self.settings_win,
            self.hwnd,
            self.renderer.surface(),
            self.ui.settings.clone(),
            self.renderer.adapter_name().to_string(),
        );
    }

    fn dispatch_action(&mut self, action: UiAction) {
        match action {
            UiAction::ToggleWifi => {
                self.backend
                    .send(BackendCommand::SetWifi(self.ui.wifi_enabled()));
            }
            UiAction::OpenWifiPanel => {
                if self.ui.wifi_enabled() {
                    self.backend.send(BackendCommand::WifiRefresh);
                    self.backend.send(BackendCommand::WifiScan);
                }
                self.begin_transition();
            }
            UiAction::WifiScan => self.backend.send(BackendCommand::WifiScan),
            UiAction::WifiConnect { ssid, password } => {
                self.backend
                    .send(BackendCommand::WifiConnect { ssid, password });
                self.sync_keyboard_focus();
                self.needs_immediate_render = true;
            }
            UiAction::WifiDisconnect => self.backend.send(BackendCommand::WifiDisconnect),
            UiAction::WifiForget(ssid) => self.backend.send(BackendCommand::WifiForget(ssid)),
            UiAction::OpenWifiSettings => {
                self.backend
                    .send(BackendCommand::OpenSettingsUri("ms-settings:network-wifi"));
            }
            UiAction::ToggleBluetooth => {
                self.backend
                    .send(BackendCommand::SetBluetooth(self.ui.bluetooth_enabled()));
            }
            UiAction::OpenBluetoothPanel => {
                if self.ui.bluetooth_enabled() {
                    self.backend.send(BackendCommand::BtRefresh);
                }
                self.begin_transition();
            }
            UiAction::BtRefresh => self.backend.send(BackendCommand::BtRefresh),
            UiAction::BtSetConnected { id, connected } => {
                self.backend
                    .send(BackendCommand::BtSetConnected { id, connected });
                self.needs_immediate_render = true;
            }
            UiAction::BtUnpair(id) => self.backend.send(BackendCommand::BtUnpair(id)),
            UiAction::OpenBluetoothSettings => {
                self.backend
                    .send(BackendCommand::OpenSettingsUri("ms-settings:bluetooth"));
            }
            UiAction::OpenDevicesPanel => {
                self.backend.send(BackendCommand::DevicesRefresh);
                self.begin_transition();
            }
            UiAction::OpenSystemPanel => {
                self.backend.send(BackendCommand::SetSystemPolling(true));
                self.begin_transition();
            }
            UiAction::CycleNotchMode => {
                let _ = self.ui.settings.save();
                if let Some(ref mut win) = self.settings_win {
                    if win.is_alive() {
                        win.sync_external(self.ui.settings.clone());
                    }
                }
                self.begin_transition();
            }
            UiAction::ToggleMute => self.backend.send(BackendCommand::ToggleMute),
            UiAction::SetVolume(pct) => {
                self.backend
                    .send(BackendCommand::SetVolume(pct as f32 / 100.0));
            }
            UiAction::SetBrightness(pct) => {
                self.backend.send(BackendCommand::SetBrightness(pct));
            }
            UiAction::OpenDnd => {
                self.backend
                    .send(BackendCommand::OpenSettingsUri("ms-settings:notifications"));
            }
            UiAction::OpenBatterySaver => {
                self.backend
                    .send(BackendCommand::OpenSettingsUri("ms-settings:batterysaver"));
            }
            UiAction::OpenSystemTray => self.backend.send(BackendCommand::OpenSystemTray),
            UiAction::OpenNotifications => {
                self.backend.send(BackendCommand::OpenNotificationCenter);
            }
            UiAction::OpenBloomSettings => self.open_settings(),
            UiAction::RestartApp => self.restart_app(),
            UiAction::PanelChanged(panel) => {
                if self.ui.settings.remember_panel {
                    let _ = self.ui.settings.save();
                }
                if panel == PanelKind::Devices {
                    self.backend.send(BackendCommand::DevicesRefresh);
                }
                self.begin_transition();
            }
            UiAction::Collapse | UiAction::BackToCommandCenter => {
                self.begin_transition();
            }
            UiAction::TimerToggle | UiAction::TimerReset | UiAction::TimerPreset(_) => {
                self.sync_pomodoro_timer();
                self.begin_transition();
            }
            UiAction::MediaPrev => self.backend.send(BackendCommand::MediaPrevious),
            UiAction::MediaPlayPause => self.backend.send(BackendCommand::MediaPlayPause),
            UiAction::MediaNext => self.backend.send(BackendCommand::MediaNext),
            UiAction::MediaSeek(pos_ms) => self.backend.send(BackendCommand::MediaSeek(pos_ms)),
        }
    }

    fn drain_backend_events(&mut self) {
        let mut dirty = false;
        let mut animating_trigger = false;
        let mut agent_changed = false;
        while let Some(ev) = self.backend.try_recv() {
            if matches!(ev, BackendEvent::AgentAlert(_)) {
                agent_changed = true;
            }
            match ev {
                BackendEvent::EdgeHover(true) => {
                    self.cancel_smart_hide_timer();
                    if self.ui.is_hidden() && self.ui.settings.edge_delay_ms > 0 {
                        self.arm_edge_delay_timer(self.ui.settings.edge_delay_ms);
                        continue;
                    }
                }
                BackendEvent::EdgeHover(false) => {
                    self.cancel_edge_delay_timer();
                    if !self.ui.is_expanded()
                        && !self.ui.is_dragging()
                        && self.ui.should_be_visible()
                    {
                        self.arm_smart_hide_timer();
                        continue;
                    }
                }
                BackendEvent::CitySearchResults(results) => {
                    if let Some(ref mut win) = self.settings_win {
                        if win.is_alive() {
                            win.set_city_results(results);
                        }
                    }
                    continue;
                }
                BackendEvent::Weather(ref data) => {
                    let temp_changed = self
                        .ui
                        .settings
                        .weather_cached_temp_c
                        .map(|t| (t - data.temp_c).abs() >= 0.2)
                        .unwrap_or(true);
                    let cond_str = data.kind.as_str();
                    let cond_changed = self.ui.settings.weather_cached_condition != cond_str;
                    let city_was_empty = self.ui.settings.weather_city.is_empty();
                    if temp_changed || cond_changed || (city_was_empty && !data.city.is_empty()) {
                        self.ui.settings.weather_cached_temp_c = Some(data.temp_c);
                        self.ui.settings.weather_cached_condition = cond_str.to_string();
                        if city_was_empty && !data.city.is_empty() {
                            self.ui.settings.weather_city = data.city.clone();
                        }
                        let _ = self.ui.settings.save();
                        if city_was_empty {
                            if let Some(ref mut win) = self.settings_win {
                                if win.is_alive() {
                                    win.sync_external(self.ui.settings.clone());
                                }
                            }
                        }
                    }
                }
                BackendEvent::Volume { volume, is_muted } => {
                    if !self.seen_initial_volume {
                        self.seen_initial_volume = true;
                        self.hud_overlays.seed_volume(volume, is_muted);
                    } else {
                        self.hud_overlays.on_volume_change(
                            self.renderer.surface(),
                            volume,
                            is_muted,
                            self.dpi,
                        );
                        self.sync_hud_timer();
                    }
                }
                BackendEvent::Brightness(val) => {
                    if !self.seen_initial_brightness {
                        self.seen_initial_brightness = true;
                        self.hud_overlays.seed_brightness(val);
                    } else {
                        self.hud_overlays.on_brightness_change(
                            self.renderer.surface(),
                            val,
                            self.dpi,
                        );
                        self.sync_hud_timer();
                    }
                }
                BackendEvent::HudEdgeHover { left, right } => {
                    self.hud_overlays
                        .on_edge_hover(self.renderer.surface(), left, right, self.dpi);
                    self.sync_hud_timer();
                    continue;
                }
                BackendEvent::SettingsFileChanged => {
                    self.reload_settings();
                    if let Some(ref mut win) = self.settings_win {
                        if win.is_alive() {
                            win.sync_external(self.ui.settings.clone());
                        }
                    }
                    continue;
                }
                BackendEvent::NotchOverlap {
                    fullscreen,
                    corner_left_covered,
                    corner_right_covered,
                    any_app_visible,
                    ..
                } => {
                    let fs_changed = self.fullscreen != fullscreen;
                    self.fullscreen = fullscreen;
                    self.corner_left_covered = corner_left_covered;
                    self.corner_right_covered = corner_right_covered;
                    self.any_app_visible = any_app_visible;
                    self.corners.sync(
                        self.ui.settings.corners_enabled,
                        self.fullscreen || self.corner_left_covered,
                        self.fullscreen || self.corner_right_covered,
                        self.any_app_visible,
                        self.dpi,
                    );
                    if fs_changed {
                        self.hud_overlays.sync_settings(
                            &self.ui.settings,
                            self.fullscreen,
                            self.dpi,
                        );
                    }
                    self.desktop_widgets.update_z_order(self.any_app_visible);
                }
                BackendEvent::AgentAlert(ref ev)
                    if self.ui.settings.agent_alerts_enabled
                        && self.ui.settings.agent_sound_enabled
                        && ev.state.is_toast() =>
                {
                    play_sweet_jingle();
                }
                _ => {}
            }
            let is_peek_trigger = matches!(ev, BackendEvent::Media(_) | BackendEvent::Battery(_))
                && self.ui.settings.notch_mode == NotchMode::Peek;
            let is_anim_ev = matches!(
                ev,
                BackendEvent::NotchOverlap { .. }
                    | BackendEvent::EdgeHover(_)
                    | BackendEvent::OutsideClick
                    | BackendEvent::Media(_)
            );
            if self.ui.apply_backend_event(ev) {
                dirty = true;
                if is_anim_ev || self.ui.is_animating() {
                    animating_trigger = true;
                }
                if is_peek_trigger {
                    self.arm_peek_timer(3100);
                }
            }
        }
        if self.ui.prune_agents() {
            dirty = true;
            animating_trigger = true;
            agent_changed = true;
        }
        if animating_trigger {
            self.begin_transition();
        } else if dirty && !self.ui.is_hidden() {
            self.needs_immediate_render = true;
        }
        if agent_changed {
            self.sync_agent_timer();
        }
    }

    fn reposition_and_resize(&mut self, dpi: f32) {
        self.dpi = dpi.max(48.0);
        let scale = self.dpi_scale();
        let width_px = (WINDOW_WIDTH_DIP * scale).round() as i32;
        let height_px = (WINDOW_HEIGHT_DIP * scale).round() as i32;
        let (x, y) = primary_top_center(width_px);

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                width_px,
                height_px,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
        let _ = self.renderer.resize(
            width_px as u32,
            height_px as u32,
            self.dpi * self.ui.settings.scale,
        );
        self.last_region = None;
        if self.ui.is_animating() {
            self.apply_animation_region();
        } else {
            self.apply_settled_region();
        }
        self.render_now();
        self.corners.reposition(self.dpi);
        self.hud_overlays
            .sync_settings(&self.ui.settings, self.fullscreen, self.dpi);
        self.desktop_widgets.sync(
            self.hwnd,
            self.renderer.surface(),
            &self.ui.settings,
            self.any_app_visible,
            self.dpi,
        );
    }

    fn refresh_weather(&mut self) {
        if !self.ui.settings.weather_enabled {
            return;
        }
        let city = if self.ui.settings.weather_city.trim().is_empty() {
            None
        } else {
            Some(self.ui.settings.weather_city.clone())
        };
        self.backend.send(BackendCommand::RefreshWeather {
            lat: self.ui.settings.weather_lat,
            lon: self.ui.settings.weather_lon,
            city,
        });
    }

    fn reload_settings(&mut self) {
        let fresh = BloomSettings::load();
        let scale_changed = (fresh.scale - self.ui.settings.scale).abs() > 0.005;
        if fresh.autostart != self.ui.settings.autostart {
            crate::core::settings::sync_autostart_registry(fresh.autostart);
        }
        self.ui.apply_settings(fresh);
        self.corners.sync(
            self.ui.settings.corners_enabled,
            self.fullscreen || self.corner_left_covered,
            self.fullscreen || self.corner_right_covered,
            self.any_app_visible,
            self.dpi,
        );
        self.hud_overlays
            .sync_settings(&self.ui.settings, self.fullscreen, self.dpi);
        self.desktop_widgets.sync(
            self.hwnd,
            self.renderer.surface(),
            &self.ui.settings,
            self.any_app_visible,
            self.dpi,
        );
        if scale_changed {
            self.reposition_and_resize(self.dpi);
        } else {
            self.begin_transition();
        }
    }

    fn show_context_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let toggle_label = if self.ui.is_expanded() {
                w!("Collapse Notch")
            } else {
                w!("Expand Notch")
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS as usize, w!("Open Settings"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_EXPAND as usize, toggle_label);
            let _ = AppendMenuW(menu, MF_STRING, MENU_RESTART as usize, w!("Restart Bloom"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, w!("Quit Bloom"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match selected.0 as u32 {
                MENU_SETTINGS => self.open_settings(),
                MENU_TOGGLE_EXPAND if self.ui.toggle_expanded() => {
                    self.begin_transition();
                }
                MENU_RESTART => self.restart_app(),
                MENU_QUIT => self.shutdown_and_quit(),
                _ => {}
            }
        }
    }

    fn restart_app(&mut self) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
        self.shutdown_and_quit();
    }

    fn shutdown_and_quit(&mut self) {
        self.cancel_smart_hide_timer();
        self.cancel_edge_delay_timer();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), CLOCK_TIMER_ID);
            if self.pomodoro_timer_active {
                let _ = KillTimer(Some(self.hwnd), POMODORO_TIMER_ID);
                self.pomodoro_timer_active = false;
            }
            if self.hud_timer_active {
                let _ = KillTimer(Some(self.hwnd), HUD_AUTO_HIDE_TIMER_ID);
                self.hud_timer_active = false;
            }
            if self.peek_timer_active {
                let _ = KillTimer(Some(self.hwnd), PEEK_EVENT_TIMER_ID);
                self.peek_timer_active = false;
            }
            if self.agent_timer_active {
                let _ = KillTimer(Some(self.hwnd), AGENT_EXPIRY_TIMER_ID);
                self.agent_timer_active = false;
            }
        }
        self.desktop_widgets.destroy();
        self.hud_overlays.destroy();
        SettingsWindow::close_and_drop(&mut self.settings_win);
        self.remove_tray_icon();
        self.backend.shutdown();
        unsafe {
            PostQuitMessage(0);
        }
    }
}

pub fn run_island_window() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let settings_path = BloomSettings::settings_path();
        let needs_migration_save = std::fs::read_to_string(&settings_path)
            .map(|raw| !raw.contains("bloom-notch-panel-order-v2"))
            .unwrap_or(true);
        let settings = BloomSettings::load();
        if needs_migration_save {
            let _ = settings.save();
        }
        crate::core::settings::sync_autostart_registry(settings.autostart);
        let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class_name = w!("BloomNativeIsland");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let initial_width = WINDOW_WIDTH_DIP.round() as i32;
        let initial_height = WINDOW_HEIGHT_DIP.round() as i32;
        let (x, y) = primary_top_center(initial_width);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Bloom"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            initial_width,
            initial_height,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 {
                96.0
            } else {
                d as f32
            }
        };
        let ui_scale = settings.scale.clamp(0.80, 1.30);
        let scale = (dpi / 96.0) * ui_scale;
        let width_px = (WINDOW_WIDTH_DIP * scale).round() as i32;
        let height_px = (WINDOW_HEIGHT_DIP * scale).round() as i32;
        let (x, y) = primary_top_center(width_px);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width_px,
            height_px,
            SWP_NOACTIVATE,
        );

        let renderer = GpuRenderer::new(hwnd, width_px as u32, height_px as u32, dpi * ui_scale)
            .map_err(|e| format!("GpuRenderer init failed: {e}"))?;
        let hud_overlays = EdgeHudManager::new(hwnd, &settings);
        let mut desktop_widgets = DesktopWidgetManager::new();
        desktop_widgets.sync(hwnd, renderer.surface(), &settings, false, dpi);
        let mut corners = ScreenCorners::new();
        corners.sync(settings.corners_enabled, false, false, false, dpi);
        let ui = IslandUi::new(settings);
        let backend = BackendHandle::start(hwnd, primary_monitor_rect());

        let state = Box::new(WindowState {
            hwnd,
            renderer,
            ui,
            backend,
            settings_win: None,
            corners,
            hud_overlays,
            desktop_widgets,
            dpi,
            fullscreen: false,
            corner_left_covered: false,
            corner_right_covered: false,
            any_app_visible: false,
            seen_initial_volume: false,
            seen_initial_brightness: false,
            hud_timer_active: false,
            peek_timer_active: false,
            agent_timer_active: false,
            tracking_leave: false,
            region_is_expanded_for_anim: false,
            needs_immediate_render: false,
            pomodoro_timer_active: false,
            smart_hide_timer_active: false,
            edge_delay_timer_active: false,
            keyboard_focus_active: false,
            tray_added: false,
            last_region: None,
            last_expanded_sent: false,
            last_system_polling: false,
            last_hover_metrics: None,
        });
        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        {
            let init_state = &mut *state_ptr;
            init_state
                .hud_overlays
                .sync_settings(&init_state.ui.settings, false, dpi);
            init_state.add_tray_icon();
            init_state.apply_settled_region();
            init_state.drain_backend_events();
            init_state.render_now();
            init_state.schedule_clock_timer();
            init_state.refresh_weather();
        }

        let mut msg = MSG::default();
        let mut was_active = false;
        let mut last_tick = Instant::now();
        let mut quit = false;

        while !quit {
            let st = &mut *state_ptr;
            let active_loop = st.ui.is_animating()
                || st.ui.is_visualizer_active()
                || st.ui.is_agent_animating()
                || st.needs_immediate_render
                || st.hud_overlays.is_animating();
            if active_loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }

                let now = Instant::now();
                let dt = if was_active {
                    now.duration_since(last_tick).as_secs_f32()
                } else {
                    1.0 / 120.0
                };
                last_tick = now;

                let still_animating = st.ui.tick(dt);
                let hud_still_animating = st.hud_overlays.tick(dt);
                if !st.ui.is_hidden() || st.ui.is_animating() || st.needs_immediate_render {
                    st.render_now();
                }

                if still_animating
                    || hud_still_animating
                    || st.ui.is_visualizer_active()
                    || st.ui.is_agent_animating()
                {
                    was_active = true;
                    let _ = DwmFlush();
                } else {
                    was_active = false;
                    if st.region_is_expanded_for_anim || st.ui.is_hidden() {
                        st.apply_settled_region();
                    }
                }
            } else {
                was_active = false;
                let ok = GetMessageW(&mut msg, None, 0, 0);
                if !ok.as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let final_state = &mut *state_ptr;
        final_state.desktop_widgets.destroy();
        final_state.hud_overlays.destroy();
        SettingsWindow::close_and_drop(&mut final_state.settings_win);
        final_state.remove_tray_icon();
        final_state.backend.shutdown();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(state_ptr));
        Ok(())
    }
}

fn pointer_dip(lparam: LPARAM, dpi_scale: f32) -> (f32, f32) {
    let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
    let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = dpi_scale.max(0.5);
    (x_px / scale, y_px / scale)
}

fn primary_monitor_rect() -> RECT {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    }
}

fn primary_top_center(window_width_px: i32) -> (i32, i32) {
    let mon = primary_monitor_rect();
    let mon_w = mon.right - mon.left;
    (mon.left + (mon_w - window_width_px) / 2, mon.top)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowState;
    if let Some(state) = ptr.as_mut() {
        match msg {
            WM_APP_BACKEND_EVENT => {
                state.drain_backend_events();
                return LRESULT(0);
            }
            WM_APP_SETTINGS_CHANGED => {
                state.reload_settings();
                return LRESULT(0);
            }
            WM_APP_WEATHER_REFRESH => {
                state.refresh_weather();
                return LRESULT(0);
            }
            WM_APP_CITY_SEARCH => {
                let query = state
                    .settings_win
                    .as_mut()
                    .and_then(|w| w.take_pending_city_query());
                if let Some(q) = query {
                    state.backend.send(BackendCommand::SearchCities(q));
                }
                return LRESULT(0);
            }
            WM_APP_OPEN_FOLDER => {
                state
                    .backend
                    .send(BackendCommand::OpenFolder(BloomSettings::settings_dir()));
                return LRESULT(0);
            }
            WM_APP_SETTINGS_QUIT => {
                state.shutdown_and_quit();
                return LRESULT(0);
            }
            WM_APP_SETTINGS_RESTART => {
                state.restart_app();
                return LRESULT(0);
            }
            WM_APP_TEST_AGENT_ALERT => {
                let kind = if wparam.0 == 1 {
                    AgentKind::Claude
                } else {
                    AgentKind::Antigravity
                };
                state.backend.send(BackendCommand::SimulateAgentAlert(kind));
                return LRESULT(0);
            }
            WM_APP_OPEN_SETTINGS => {
                state.open_settings();
                return LRESULT(0);
            }
            WM_APP_DESKTOP_WIDGET_MOVED => {
                if let Some((x, y)) = state.desktop_widgets.take_saved_calendar_pos() {
                    state.ui.settings.desktop_calendar_x = Some(x);
                    state.ui.settings.desktop_calendar_y = Some(y);
                    let _ = state.ui.settings.save();
                }
                return LRESULT(0);
            }
            WM_APP_DESKTOP_WIDGET_RESIZED => {
                let mut changed = false;
                if let Some(scale) = state.desktop_widgets.take_saved_calendar_scale() {
                    state.ui.settings.desktop_calendar_scale = scale.clamp(0.70, 1.60);
                    changed = true;
                }
                if let Some((x, y)) = state.desktop_widgets.take_saved_calendar_pos() {
                    state.ui.settings.desktop_calendar_x = Some(x);
                    state.ui.settings.desktop_calendar_y = Some(y);
                    changed = true;
                }
                if changed {
                    let _ = state.ui.settings.save();
                    state.desktop_widgets.sync(
                        state.hwnd,
                        state.renderer.surface(),
                        &state.ui.settings,
                        state.any_app_visible,
                        state.dpi,
                    );
                    if let Some(ref mut win) = state.settings_win {
                        if win.is_alive() {
                            win.sync_external(state.ui.settings.clone());
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_APP_DESKTOP_WIDGET_LOCK_TOGGLE => {
                state.ui.settings.desktop_widgets_locked =
                    !state.ui.settings.desktop_widgets_locked;
                let _ = state.ui.settings.save();
                state.desktop_widgets.sync(
                    state.hwnd,
                    state.renderer.surface(),
                    &state.ui.settings,
                    state.any_app_visible,
                    state.dpi,
                );
                if let Some(ref mut win) = state.settings_win {
                    if win.is_alive() {
                        win.sync_external(state.ui.settings.clone());
                    }
                }
                return LRESULT(0);
            }
            WM_APP_DESKTOP_WIDGET_RESET => {
                state.ui.settings.desktop_calendar_x = None;
                state.ui.settings.desktop_calendar_y = None;
                state.ui.settings.desktop_calendar_scale = 1.0;
                state.ui.settings.desktop_calendar_opacity = 0.90;
                let _ = state.ui.settings.save();
                state.desktop_widgets.sync(
                    state.hwnd,
                    state.renderer.surface(),
                    &state.ui.settings,
                    state.any_app_visible,
                    state.dpi,
                );
                if let Some(ref mut win) = state.settings_win {
                    if win.is_alive() {
                        win.sync_external(state.ui.settings.clone());
                    }
                }
                return LRESULT(0);
            }
            WM_APP_DESKTOP_CALENDAR_SIMPLE_TOGGLE => {
                state.ui.settings.desktop_calendar_simple =
                    !state.ui.settings.desktop_calendar_simple;
                let _ = state.ui.settings.save();
                state.desktop_widgets.sync(
                    state.hwnd,
                    state.renderer.surface(),
                    &state.ui.settings,
                    state.any_app_visible,
                    state.dpi,
                );
                if let Some(ref mut win) = state.settings_win {
                    if win.is_alive() {
                        win.sync_external(state.ui.settings.clone());
                    }
                }
                return LRESULT(0);
            }
            WM_APP_DESKTOP_CALENDAR_HIDE => {
                state.ui.settings.desktop_calendar_enabled = false;
                let _ = state.ui.settings.save();
                state.desktop_widgets.sync(
                    state.hwnd,
                    state.renderer.surface(),
                    &state.ui.settings,
                    state.any_app_visible,
                    state.dpi,
                );
                if let Some(ref mut win) = state.settings_win {
                    if win.is_alive() {
                        win.sync_external(state.ui.settings.clone());
                    }
                }
                return LRESULT(0);
            }
            WM_APP_HUD_SET_VOLUME => {
                let pct = (wparam.0 as u32).min(100);
                state
                    .backend
                    .send(BackendCommand::SetVolume(pct as f32 / 100.0));
                state.sync_hud_timer();
                return LRESULT(0);
            }
            WM_APP_HUD_TOGGLE_MUTE => {
                state.backend.send(BackendCommand::ToggleMute);
                state.sync_hud_timer();
                return LRESULT(0);
            }
            WM_APP_HUD_SET_BRIGHTNESS => {
                let pct = (wparam.0 as u32).min(100);
                state.backend.send(BackendCommand::SetBrightness(pct));
                state.sync_hud_timer();
                return LRESULT(0);
            }
            WM_APP_HUD_SYNC_TIMER => {
                state.sync_hud_timer();
                return LRESULT(0);
            }
            WM_APP_TRAY_ICON => {
                let mouse_msg = (lparam.0 & 0xFFFF) as u32;
                if mouse_msg == WM_LBUTTONUP {
                    state.open_settings();
                } else if mouse_msg == WM_RBUTTONUP {
                    state.show_context_menu();
                }
                return LRESULT(0);
            }
            WM_MOUSEACTIVATE => {
                return if state.ui.is_text_input_active() {
                    LRESULT(1) // MA_ACTIVATE
                } else {
                    LRESULT(MA_NOACTIVATE as isize)
                };
            }
            WM_KEYDOWN => {
                let (dirty, action) = state.ui.on_key_down(wparam.0 as u16);
                if let Some(a) = action {
                    state.dispatch_action(a);
                    return LRESULT(0);
                } else if dirty {
                    state.needs_immediate_render = true;
                    return LRESULT(0);
                }
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    let (dirty, action) = state.ui.on_char(ch);
                    state.sync_keyboard_focus();
                    if let Some(a) = action {
                        state.dispatch_action(a);
                    } else if dirty {
                        state.needs_immediate_render = true;
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if !state.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        state.tracking_leave = true;
                    }
                }
                let (x_dip, y_dip) = pointer_dip(lparam, state.dpi_scale());
                if state.ui.is_dragging() {
                    let (dirty, action) = state.ui.on_mouse_move(x_dip, y_dip);
                    if let Some(a) = action {
                        state.dispatch_action(a);
                    }
                    if dirty {
                        state.needs_immediate_render = true;
                    }
                    return LRESULT(0);
                }

                let over_pill = state.ui.hit_test_dip(x_dip, y_dip);
                if over_pill {
                    state.cancel_smart_hide_timer();
                }
                if state.ui.set_hovered(over_pill) {
                    if over_pill {
                        if state.ui.is_collapsed_hovered()
                            && state.ui.settings.status_widgets.uses_system_metrics()
                        {
                            let should_sample = state
                                .last_hover_metrics
                                .map(|t| t.elapsed() >= std::time::Duration::from_secs(2))
                                .unwrap_or(true);
                            if should_sample {
                                state.last_hover_metrics = Some(Instant::now());
                                state.backend.send(BackendCommand::SampleMetricsOnce);
                            }
                        }
                    } else if (state.ui.is_overlapped()
                        || state.ui.settings.notch_mode == crate::core::settings::NotchMode::Peek)
                        && !state.ui.is_expanded()
                    {
                        state.arm_smart_hide_timer();
                    }
                    state.begin_transition();
                }
                let (hit_dirty, _) = state.ui.on_mouse_move(x_dip, y_dip);
                if hit_dirty {
                    state.needs_immediate_render = true;
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                state.tracking_leave = false;
                if state.ui.is_dragging() {
                    return LRESULT(0);
                }
                let changed = state.ui.set_hovered(false);
                if (state.ui.is_overlapped()
                    || state.ui.settings.notch_mode == crate::core::settings::NotchMode::Peek)
                    && !state.ui.is_expanded()
                {
                    state.arm_smart_hide_timer();
                }
                if changed {
                    state.begin_transition();
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let (x_dip, y_dip) = pointer_dip(lparam, state.dpi_scale());
                let (dirty, action) = state.ui.on_mouse_down(x_dip, y_dip);
                if state.ui.is_dragging() {
                    let _ = SetCapture(hwnd);
                }
                if let Some(a) = action {
                    state.dispatch_action(a);
                }
                if dirty {
                    state.needs_immediate_render = true;
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let was_dragging = state.ui.is_dragging();
                if was_dragging {
                    let _ = ReleaseCapture();
                }
                let (x_dip, y_dip) = pointer_dip(lparam, state.dpi_scale());
                let (changed, action) = state.ui.on_mouse_up(x_dip, y_dip);
                state.sync_keyboard_focus();
                if let Some(a) = action {
                    state.dispatch_action(a);
                } else if changed && !was_dragging {
                    if state.ui.current_view() == ViewMode::Panel(PanelKind::Devices) {
                        state.backend.send(BackendCommand::DevicesRefresh);
                    }
                    state.begin_transition();
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL if state.ui.is_expanded() => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                let (dirty, panel_changed) = state.ui.on_scroll(delta);
                if let Some(p) = panel_changed {
                    state.dispatch_action(UiAction::PanelChanged(p));
                } else if dirty {
                    state.needs_immediate_render = true;
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let (x_dip, y_dip) = pointer_dip(lparam, state.dpi_scale());
                if state.ui.hit_test_dip(x_dip, y_dip) {
                    state.show_context_menu();
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == CLOCK_TIMER_ID => {
                if state.ui.refresh_clock() && !state.ui.is_hidden() {
                    state.render_now();
                }
                state.desktop_widgets.refresh_date();
                state.schedule_clock_timer();
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == SMART_HIDE_TIMER_ID => {
                state.cancel_smart_hide_timer();
                if !state.ui.is_expanded() && !state.ui.is_dragging() {
                    let mut changed = state.ui.apply_backend_event(BackendEvent::EdgeHover(false));
                    changed |= state.ui.set_hovered(false);
                    if changed {
                        state.begin_transition();
                    }
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == EDGE_DELAY_TIMER_ID => {
                state.cancel_edge_delay_timer();
                if state.ui.apply_backend_event(BackendEvent::EdgeHover(true)) {
                    state.begin_transition();
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == HUD_AUTO_HIDE_TIMER_ID => {
                if state.hud_overlays.check_timers() {
                    state.needs_immediate_render = true;
                }
                state.sync_hud_timer();
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == PEEK_EVENT_TIMER_ID => {
                let _ = KillTimer(Some(hwnd), PEEK_EVENT_TIMER_ID);
                state.peek_timer_active = false;
                if state.ui.check_event_peek_expired() {
                    state.begin_transition();
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == AGENT_EXPIRY_TIMER_ID => {
                let changed = state.ui.prune_agents();
                state.sync_agent_timer();
                if changed {
                    state.begin_transition();
                }
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == POMODORO_TIMER_ID => {
                let (dirty, finished) = state.ui.tick_pomodoro();
                if finished && state.ui.settings.timer_sound_enabled {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                        windows::Win32::UI::WindowsAndMessaging::MB_OK,
                    );
                }
                if dirty {
                    state.sync_pomodoro_timer();
                    if !state.ui.is_hidden() {
                        state.needs_immediate_render = true;
                    }
                }
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    state.reposition_and_resize(new_dpi);
                }
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE => {
                let dpi = {
                    let d = GetDpiForWindow(hwnd);
                    if d == 0 {
                        state.dpi
                    } else {
                        d as f32
                    }
                };
                state.reposition_and_resize(dpi);
                return LRESULT(0);
            }
            WM_DESTROY => {
                state.shutdown_and_quit();
                return LRESULT(0);
            }
            _ => {}
        }
    } else if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn play_sweet_jingle() {
    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u8, hmod: isize, fdw_sound: u32) -> i32;
    }
    const SND_MEMORY: u32 = 0x0004;
    const SND_ASYNC: u32 = 0x0001;
    const SND_NODEFAULT: u32 = 0x0002;

    static WAV: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wav = WAV.get_or_init(build_sweet_chime_wav);
    unsafe {
        let _ = PlaySoundW(wav.as_ptr(), 0, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

fn build_sweet_chime_wav() -> Vec<u8> {
    let sample_rate = 44_100u32;
    let total_secs = 0.58f32;
    let num_samples = (sample_rate as f32 * total_secs) as usize;
    let notes: [(f32, f32, f32); 3] = [
        (0.00, 1046.5, 0.20), // C6
        (0.09, 1318.5, 0.18), // E6
        (0.18, 1568.0, 0.16), // G6
    ];

    let data_bytes = (num_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let mut s = 0.0f32;
        for &(start, freq, amp) in &notes {
            if t >= start {
                let dt = t - start;
                let attack = (dt / 0.008).min(1.0);
                let decay = (-dt * 7.5).exp();
                let env = attack * decay;
                let tone = (2.0 * std::f32::consts::PI * freq * dt).sin()
                    + 0.22 * (4.0 * std::f32::consts::PI * freq * dt).sin();
                s += tone * env * amp;
            }
        }
        let sample = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}
