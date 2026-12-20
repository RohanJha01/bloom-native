//! Native Win32 + Direct2D/DirectComposition edge HUD overlays for Volume and
//! Brightness, sharing the Island's low-power D3D11/D2D/DComp device.

use std::time::{Duration, Instant};

use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1PathGeometry, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWLP_USERDATA, HWND_TOPMOST,
    IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WM_APP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::Matrix3x2;

use crate::core::settings::{with_alpha, BloomSettings, HudSide};
use crate::core::spring::Spring;
use crate::render::gpu::{DCompSurface, TextFormats};
use crate::render::icons;

pub const WM_APP_HUD_SET_VOLUME: u32 = WM_APP + 20;
pub const WM_APP_HUD_TOGGLE_MUTE: u32 = WM_APP + 21;
pub const WM_APP_HUD_SET_BRIGHTNESS: u32 = WM_APP + 22;
pub const WM_APP_HUD_SYNC_TIMER: u32 = WM_APP + 23;
const WM_MOUSELEAVE: u32 = 0x02A3;

const HUD_WIN_W_DIP: f32 = 58.0;
const HUD_CARD_W_DIP: f32 = 42.0;
const HUD_WIN_H_DIP: f32 = 226.0;
const FLARE_DIP: f32 = 13.0;
const INNER_RADIUS_DIP: f32 = 18.0;
const TRACK_TOP_DIP: f32 = 30.0;
const TRACK_BOTTOM_DIP: f32 = 166.0;
const TRACK_WIDTH_DIP: f32 = 6.0;
const AUTO_HIDE_AFTER: Duration = Duration::from_millis(1600);
const PCT_FLASH_DURATION: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudKind {
    Volume,
    Brightness,
}

struct HudWindowState {
    kind: HudKind,
    island_hwnd: isize,
    surface: Option<DCompSurface>,
    hwnd: HWND,
    side: HudSide,
    offset_dip: f32,
    dpi: f32,
    ui_scale: f32,
    value: f32, // 0.0..=1.0
    muted: bool,
    show_t: Spring,
    fill_t: Spring,
    hovered: bool,
    dragging: bool,
    tracking_leave: bool,
    visible: bool,
    hide_at: Option<Instant>,
    flash_pct_until: Option<Instant>,
    settings: BloomSettings,
}

impl HudWindowState {
    fn new(kind: HudKind, island_hwnd: HWND, side: HudSide, settings: BloomSettings) -> Self {
        Self {
            kind,
            island_hwnd: island_hwnd.0 as isize,
            surface: None,
            hwnd: HWND::default(),
            side,
            offset_dip: 0.0,
            dpi: 96.0,
            ui_scale: settings.scale.clamp(0.80, 1.30),
            value: 0.5,
            muted: false,
            show_t: Spring::new(0.0, 420.0, 32.0).with_epsilon(0.004, 0.004),
            fill_t: Spring::new(0.5, 320.0, 32.0).with_epsilon(0.002, 0.002),
            hovered: false,
            dragging: false,
            tracking_leave: false,
            visible: false,
            hide_at: None,
            flash_pct_until: None,
            settings,
        }
    }

    fn scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5) * self.ui_scale.clamp(0.80, 1.30)
    }

    fn is_enabled(&self) -> bool {
        match self.kind {
            HudKind::Volume => self.settings.volume_overlay_enabled,
            HudKind::Brightness => self.settings.brightness_overlay_enabled,
        }
    }

    fn edge_hover_enabled(&self) -> bool {
        match self.kind {
            HudKind::Volume => {
                self.settings.volume_overlay_enabled && self.settings.volume_edge_enabled
            }
            HudKind::Brightness => {
                self.settings.brightness_overlay_enabled && self.settings.brightness_edge_enabled
            }
        }
    }

    fn ensure_window(&mut self, parent: &DCompSurface, dpi: f32) -> Result<()> {
        self.dpi = dpi.max(48.0);
        if !self.hwnd.0.is_null() && self.surface.is_some() {
            return Ok(());
        }
        unsafe {
            let hinstance = GetModuleHandleW(None)?;
            let class_name = w!("BloomNativeHud");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(hud_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let s = self.scale();
            let w_px = (HUD_WIN_W_DIP * s).round() as i32;
            let h_px = (HUD_WIN_H_DIP * s).round() as i32;
            let (x, y) = hud_position(self.side, self.offset_dip, w_px, h_px, s);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                class_name,
                w!("Bloom HUD"),
                WS_POPUP,
                x,
                y,
                w_px,
                h_px,
                None,
                None,
                Some(hinstance.into()),
                None,
            )?;

            let surface = DCompSurface::new_shared(
                parent,
                hwnd,
                w_px as u32,
                h_px as u32,
                self.dpi * self.ui_scale,
            )?;
            self.hwnd = hwnd;
            self.surface = Some(surface);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (self as *mut Self) as isize);
        }
        Ok(())
    }

    fn reposition(&mut self, dpi: f32) {
        self.dpi = dpi.max(48.0);
        self.ui_scale = self.settings.scale.clamp(0.80, 1.30);
        if self.hwnd.0.is_null() {
            return;
        }
        let s = self.scale();
        let w_px = (HUD_WIN_W_DIP * s).round() as i32;
        let h_px = (HUD_WIN_H_DIP * s).round() as i32;
        let (x, y) = hud_position(self.side, self.offset_dip, w_px, h_px, s);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                w_px,
                h_px,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
        if let Some(ref mut surf) = self.surface {
            let _ = surf.resize(w_px as u32, h_px as u32, self.dpi * self.ui_scale);
        }
    }

    fn reveal(&mut self, parent: &DCompSurface, dpi: f32, flash_pct: bool) {
        if !self.is_enabled() {
            return;
        }
        if self.ensure_window(parent, dpi).is_err() {
            return;
        }
        self.reposition(dpi);
        if !self.visible {
            self.visible = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
            }
        }
        self.show_t.set_target(1.0);
        if flash_pct {
            self.flash_pct_until = Some(Instant::now() + PCT_FLASH_DURATION);
        }
        if !self.hovered && !self.dragging {
            self.hide_at = Some(Instant::now() + AUTO_HIDE_AFTER);
        } else {
            self.hide_at = None;
        }
    }

    fn start_hide(&mut self) {
        self.hide_at = None;
        self.show_t.set_target(0.0);
    }

    fn is_animating(&self) -> bool {
        !self.show_t.is_settled()
            || !self.fill_t.is_settled()
            || (self.visible && self.show_t.target() > 0.5 && self.show_t.value() < 0.999)
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        let mut active = false;
        active |= self.show_t.step(dt_secs);
        active |= self.fill_t.step(dt_secs);
        if let Some(flash) = self.flash_pct_until {
            if Instant::now() >= flash {
                self.flash_pct_until = None;
                active = true;
            }
        }
        if self.visible {
            self.render();
            if self.show_t.is_settled()
                && self.show_t.value() <= 0.01
                && self.show_t.target() == 0.0
            {
                self.visible = false;
                self.flash_pct_until = None;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
        }
        active
    }

    fn render(&mut self) {
        let Some(ref mut surface) = self.surface else {
            return;
        };
        let side = self.side;
        let kind = self.kind;
        let show_t = self.show_t.value().clamp(0.0, 1.0);
        let fill_frac = self.fill_t.value().clamp(0.0, 1.0);
        let muted = self.muted;
        let val_pct = (self.value.clamp(0.0, 1.0) * 100.0).round() as u32;
        let show_pct =
            kind == HudKind::Volume && self.flash_pct_until.is_some_and(|t| Instant::now() < t);
        let settings = self.settings.clone();
        let _ = surface.render_with(|factory, ctx, tf| {
            draw_hud(
                factory, ctx, tf, kind, side, show_t, fill_frac, val_pct, muted, show_pct,
                &settings,
            )
        });
    }

    fn value_from_y(&self, y_dip: f32) -> f32 {
        ((TRACK_BOTTOM_DIP - y_dip) / (TRACK_BOTTOM_DIP - TRACK_TOP_DIP)).clamp(0.0, 1.0)
    }

    fn post_value(&mut self, frac: f32) {
        let clamped = frac.clamp(0.0, 1.0);
        self.value = clamped;
        self.fill_t.set_target(clamped);
        if self.kind == HudKind::Volume && clamped > 0.005 {
            self.muted = false;
        }
        self.flash_pct_until = if self.kind == HudKind::Volume {
            Some(Instant::now() + PCT_FLASH_DURATION)
        } else {
            None
        };
        let pct = (clamped * 100.0).round() as usize;
        let msg = match self.kind {
            HudKind::Volume => WM_APP_HUD_SET_VOLUME,
            HudKind::Brightness => WM_APP_HUD_SET_BRIGHTNESS,
        };
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.island_hwnd as *mut _)),
                msg,
                WPARAM(pct),
                LPARAM(0),
            );
        }
        self.render();
    }

    fn destroy(&mut self) {
        self.surface = None;
        if !self.hwnd.0.is_null() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
        self.visible = false;
    }
}

pub struct EdgeHudManager {
    volume: Box<HudWindowState>,
    brightness: Box<HudWindowState>,
    fullscreen: bool,
}

impl EdgeHudManager {
    pub fn new(island_hwnd: HWND, settings: &BloomSettings) -> Self {
        Self {
            volume: Box::new(HudWindowState::new(
                HudKind::Volume,
                island_hwnd,
                settings.volume_overlay_position,
                settings.clone(),
            )),
            brightness: Box::new(HudWindowState::new(
                HudKind::Brightness,
                island_hwnd,
                settings.brightness_overlay_position,
                settings.clone(),
            )),
            fullscreen: false,
        }
    }

    pub fn sync_settings(&mut self, settings: &BloomSettings, fullscreen: bool, dpi: f32) {
        self.fullscreen = fullscreen;
        let same_side = settings.volume_overlay_position == settings.brightness_overlay_position;
        let (vol_off, br_off) = if same_side {
            (-(HUD_WIN_H_DIP * 0.5 + 2.0), HUD_WIN_H_DIP * 0.5 + 2.0)
        } else {
            (0.0, 0.0)
        };

        self.volume.settings = settings.clone();
        self.volume.side = settings.volume_overlay_position;
        self.volume.offset_dip = vol_off;
        self.volume.reposition(dpi);
        if (!settings.volume_overlay_enabled || fullscreen) && self.volume.visible {
            self.volume.start_hide();
        }

        self.brightness.settings = settings.clone();
        self.brightness.side = settings.brightness_overlay_position;
        self.brightness.offset_dip = br_off;
        self.brightness.reposition(dpi);
        if (!settings.brightness_overlay_enabled || fullscreen) && self.brightness.visible {
            self.brightness.start_hide();
        }
    }

    pub fn seed_volume(&mut self, volume: f32, is_muted: bool) {
        let v = volume.clamp(0.0, 1.0);
        self.volume.value = v;
        self.volume.muted = is_muted;
        self.volume.fill_t.snap(if is_muted { 0.0 } else { v });
    }

    pub fn seed_brightness(&mut self, brightness_pct: u32) {
        let v = (brightness_pct.min(100) as f32) / 100.0;
        self.brightness.value = v;
        self.brightness.fill_t.snap(v);
    }

    pub fn on_volume_change(
        &mut self,
        parent: &DCompSurface,
        volume: f32,
        is_muted: bool,
        dpi: f32,
    ) {
        let v = volume.clamp(0.0, 1.0);
        self.volume.value = v;
        self.volume.muted = is_muted;
        self.volume
            .fill_t
            .set_target(if is_muted { 0.0 } else { v });
        if !self.fullscreen && self.volume.is_enabled() {
            self.volume.reveal(parent, dpi, true);
        }
    }

    pub fn on_brightness_change(&mut self, parent: &DCompSurface, brightness_pct: u32, dpi: f32) {
        let v = (brightness_pct.min(100) as f32) / 100.0;
        self.brightness.value = v;
        self.brightness.fill_t.set_target(v);
        if !self.fullscreen && self.brightness.is_enabled() {
            self.brightness.reveal(parent, dpi, false);
        }
    }

    pub fn on_edge_hover(&mut self, parent: &DCompSurface, left: bool, right: bool, dpi: f32) {
        if self.fullscreen {
            return;
        }
        for hud in [&mut self.volume, &mut self.brightness] {
            let side_active = match hud.side {
                HudSide::Left => left,
                HudSide::Right => right,
            };
            if side_active && hud.edge_hover_enabled() {
                hud.reveal(parent, dpi, false);
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        self.volume.is_animating() || self.brightness.is_animating()
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let a = self.volume.tick(dt_secs);
        let b = self.brightness.tick(dt_secs);
        a || b
    }

    pub fn check_timers(&mut self) -> bool {
        let now = Instant::now();
        let mut started = false;
        for hud in [&mut self.volume, &mut self.brightness] {
            if let Some(flash) = hud.flash_pct_until {
                if now >= flash {
                    hud.flash_pct_until = None;
                    if hud.visible {
                        hud.render();
                    }
                }
            }
            if let Some(deadline) = hud.hide_at {
                if now >= deadline && !hud.hovered && !hud.dragging {
                    hud.start_hide();
                    started = true;
                }
            }
        }
        started
    }

    pub fn next_hide_ms(&self) -> Option<u32> {
        let now = Instant::now();
        [self.volume.hide_at, self.brightness.hide_at]
            .into_iter()
            .flatten()
            .chain(
                [self.volume.flash_pct_until, self.brightness.flash_pct_until]
                    .into_iter()
                    .flatten(),
            )
            .map(|t| t.saturating_duration_since(now).as_millis() as u32)
            .min()
            .map(|ms| ms.max(30))
    }

    pub fn destroy(&mut self) {
        self.volume.destroy();
        self.brightness.destroy();
    }
}

impl Drop for EdgeHudManager {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn hud_position(side: HudSide, offset_dip: f32, w_px: i32, h_px: i32, scale: f32) -> (i32, i32) {
    let mon = unsafe {
        let m = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(m, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    };
    let x = match side {
        HudSide::Left => mon.left,
        HudSide::Right => mon.right - w_px,
    };
    let cy = (mon.top + mon.bottom) / 2 + (offset_dip * scale).round() as i32;
    (x, cy - h_px / 2)
}

fn build_edge_hud_path(
    factory: &ID2D1Factory1,
    side: HudSide,
    card_w: f32,
) -> Result<ID2D1PathGeometry> {
    let f = FLARE_DIP;
    let r = INNER_RADIUS_DIP.min(card_w * 0.45);
    let h = HUD_WIN_H_DIP;
    let y0 = f;
    let y1 = h - f;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        match side {
            HudSide::Left => {
                sink.BeginFigure(
                    windows_numerics::Vector2 { X: 0.0, Y: 0.0 },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: windows_numerics::Vector2 {
                        X: 0.0,
                        Y: f * 0.55,
                    },
                    point2: windows_numerics::Vector2 { X: f * 0.45, Y: y0 },
                    point3: windows_numerics::Vector2 { X: r, Y: y0 },
                });
                sink.AddLine(windows_numerics::Vector2 {
                    X: card_w - r,
                    Y: y0,
                });
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: windows_numerics::Vector2 {
                        X: card_w,
                        Y: y0 + r,
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.AddLine(windows_numerics::Vector2 {
                    X: card_w,
                    Y: y1 - r,
                });
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: windows_numerics::Vector2 {
                        X: card_w - r,
                        Y: y1,
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.AddLine(windows_numerics::Vector2 { X: r, Y: y1 });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: windows_numerics::Vector2 { X: f * 0.45, Y: y1 },
                    point2: windows_numerics::Vector2 {
                        X: 0.0,
                        Y: h - f * 0.55,
                    },
                    point3: windows_numerics::Vector2 { X: 0.0, Y: h },
                });
            }
            HudSide::Right => {
                let wx = HUD_WIN_W_DIP;
                let lx = wx - card_w;
                sink.BeginFigure(
                    windows_numerics::Vector2 { X: wx, Y: 0.0 },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: windows_numerics::Vector2 { X: wx, Y: f * 0.55 },
                    point2: windows_numerics::Vector2 {
                        X: wx - f * 0.45,
                        Y: y0,
                    },
                    point3: windows_numerics::Vector2 { X: wx - r, Y: y0 },
                });
                sink.AddLine(windows_numerics::Vector2 { X: lx + r, Y: y0 });
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: windows_numerics::Vector2 { X: lx, Y: y0 + r },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.AddLine(windows_numerics::Vector2 { X: lx, Y: y1 - r });
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: windows_numerics::Vector2 { X: lx + r, Y: y1 },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.AddLine(windows_numerics::Vector2 { X: wx - r, Y: y1 });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: windows_numerics::Vector2 {
                        X: wx - f * 0.45,
                        Y: y1,
                    },
                    point2: windows_numerics::Vector2 {
                        X: wx,
                        Y: h - f * 0.55,
                    },
                    point3: windows_numerics::Vector2 { X: wx, Y: h },
                });
            }
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geom.into())
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_hud(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    tf: &TextFormats,
    kind: HudKind,
    side: HudSide,
    show_t: f32,
    fill_frac: f32,
    val_pct: u32,
    muted: bool,
    show_pct: bool,
    settings: &BloomSettings,
) -> Result<()> {
    let palette = settings.resolve_palette();
    let slide = (1.0 - show_t) * HUD_CARD_W_DIP;
    let dx = match side {
        HudSide::Left => -slide,
        HudSide::Right => slide,
    };
    let card_cx = match side {
        HudSide::Left => HUD_CARD_W_DIP * 0.5,
        HudSide::Right => HUD_WIN_W_DIP - HUD_CARD_W_DIP * 0.5,
    };
    let (br, bg, bb) = palette.bg_rgb;

    unsafe {
        ctx.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));
        if show_t <= 0.01 {
            return Ok(());
        }
        ctx.SetTransform(&Matrix3x2::translation(dx, 0.0));

        let path = build_edge_hud_path(factory, side, HUD_CARD_W_DIP)?;
        let bg_b = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: br,
                g: bg,
                b: bb,
                a: palette.expanded_alpha * show_t,
            },
            None,
        )?;
        ctx.FillGeometry(&path, &bg_b, None);

        if settings.edge_shine_enabled {
            let rim = palette.rim_light;
            let rim_b = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: rim.0,
                    g: rim.1,
                    b: rim.2,
                    a: 0.14 * show_t,
                },
                None,
            )?;
            ctx.DrawGeometry(&path, &rim_b, 1.0, None);
        }

        // Slider track
        let track_b = ctx.CreateSolidColorBrush(&with_alpha(palette.tile_border, show_t), None)?;
        let fg_b = ctx.CreateSolidColorBrush(&with_alpha(palette.text, show_t), None)?;
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: card_cx - TRACK_WIDTH_DIP * 0.5,
                    top: TRACK_TOP_DIP,
                    right: card_cx + TRACK_WIDTH_DIP * 0.5,
                    bottom: TRACK_BOTTOM_DIP,
                },
                radiusX: TRACK_WIDTH_DIP * 0.5,
                radiusY: TRACK_WIDTH_DIP * 0.5,
            },
            &track_b,
        );
        let fill_h = (TRACK_BOTTOM_DIP - TRACK_TOP_DIP) * fill_frac;
        if fill_h > 1.0 {
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: card_cx - TRACK_WIDTH_DIP * 0.5,
                        top: (TRACK_BOTTOM_DIP - fill_h).max(TRACK_TOP_DIP),
                        right: card_cx + TRACK_WIDTH_DIP * 0.5,
                        bottom: TRACK_BOTTOM_DIP,
                    },
                    radiusX: TRACK_WIDTH_DIP * 0.5,
                    radiusY: TRACK_WIDTH_DIP * 0.5,
                },
                &fg_b,
            );
        }

        // Bottom icon / percentage flash
        let icon_y = 188.0;
        let icon_c = with_alpha(palette.text, show_t);
        match kind {
            HudKind::Volume => {
                if show_pct {
                    let txt: Vec<u16> = format!("{}%", if muted { 0 } else { val_pct })
                        .encode_utf16()
                        .collect();
                    ctx.DrawText(
                        &txt,
                        &tf.small_center,
                        &D2D_RECT_F {
                            left: card_cx - 19.0,
                            top: icon_y - 10.0,
                            right: card_cx + 19.0,
                            bottom: icon_y + 10.0,
                        },
                        &fg_b,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                } else {
                    icons::draw_volume_icon(factory, ctx, card_cx, icon_y, muted, icon_c)?;
                }
            }
            HudKind::Brightness => {
                let angle_rad = fill_frac * std::f32::consts::PI;
                let sun_b = ctx.CreateSolidColorBrush(&icon_c, None)?;
                ctx.DrawEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: windows_numerics::Vector2 {
                            X: card_cx,
                            Y: icon_y,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &sun_b,
                    1.35,
                    None,
                );
                for i in 0..8 {
                    let a = angle_rad + (i as f32) * std::f32::consts::FRAC_PI_4;
                    let (s, c) = a.sin_cos();
                    ctx.DrawLine(
                        windows_numerics::Vector2 {
                            X: card_cx + c * 4.8,
                            Y: icon_y + s * 4.8,
                        },
                        windows_numerics::Vector2 {
                            X: card_cx + c * 6.8,
                            Y: icon_y + s * 6.8,
                        },
                        &sun_b,
                        1.35,
                        None,
                    );
                }
            }
        }

        ctx.SetTransform(&Matrix3x2::identity());
    }
    Ok(())
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudWindowState;
    if let Some(st) = ptr.as_mut() {
        let s = st.scale();
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                if !st.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        st.tracking_leave = true;
                    }
                }
                st.hovered = true;
                st.hide_at = None;
                if st.dragging {
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                    st.post_value(st.value_from_y(y));
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                st.tracking_leave = false;
                st.hovered = false;
                if !st.dragging && st.visible {
                    st.hide_at = Some(Instant::now() + AUTO_HIDE_AFTER);
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_HUD_SYNC_TIMER,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                if (TRACK_TOP_DIP - 8.0..=TRACK_BOTTOM_DIP + 8.0).contains(&y) {
                    st.dragging = true;
                    st.hide_at = None;
                    let _ = SetCapture(hwnd);
                    st.post_value(st.value_from_y(y));
                } else if y > TRACK_BOTTOM_DIP + 8.0 && st.kind == HudKind::Volume {
                    st.muted = !st.muted;
                    st.fill_t.set_target(if st.muted { 0.0 } else { st.value });
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_HUD_TOGGLE_MUTE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                    st.render();
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    if !st.hovered {
                        st.hide_at = Some(Instant::now() + AUTO_HIDE_AFTER);
                        let _ = PostMessageW(
                            Some(HWND(st.island_hwnd as *mut _)),
                            WM_APP_HUD_SYNC_TIMER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                let step = if delta > 0 { 0.05 } else { -0.05 };
                st.post_value((st.value + step).clamp(0.0, 1.0));
                if !st.hovered && !st.dragging {
                    st.hide_at = Some(Instant::now() + AUTO_HIDE_AFTER);
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_HUD_SYNC_TIMER,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
