//! Persistent notch-styled desktop widgets that sit strictly on the desktop
//! wallpaper (behind all application windows) and share the Island's low-power
//! Direct2D/DirectComposition device.

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT,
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
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, GetWindowLongPtrW, LoadCursorW, PostMessageW, RegisterClassW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu,
    GWLP_USERDATA, HWND_BOTTOM, HWND_NOTOPMOST, IDC_ARROW, IDC_SIZENWSE, MA_NOACTIVATE, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNA, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::core::settings::{with_alpha, BloomSettings};
use crate::render::gpu::{DCompSurface, TextFormats};
use crate::render::icons;
use crate::ui::island_ui::{days_in_month, first_weekday_monday, month_name, read_local_date};

pub const WM_APP_DESKTOP_WIDGET_MOVED: u32 = WM_APP + 30;
pub const WM_APP_DESKTOP_WIDGET_LOCK_TOGGLE: u32 = WM_APP + 31;
pub const WM_APP_DESKTOP_WIDGET_RESET: u32 = WM_APP + 32;
pub const WM_APP_DESKTOP_CALENDAR_HIDE: u32 = WM_APP + 33;
pub const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 34;
pub const WM_APP_DESKTOP_WIDGET_RESIZED: u32 = WM_APP + 35;
pub const WM_APP_DESKTOP_CALENDAR_SIMPLE_TOGGLE: u32 = WM_APP + 36;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WIN_W_DIP: f32 = 264.0;
const WIN_H_DIP: f32 = 266.0;
const SIMPLE_W_DIP: f32 = 216.0;
const SIMPLE_H_DIP: f32 = 116.0;
const CARD_PAD: f32 = 4.0;
const CARD_RADIUS: f32 = 22.0;

const MENU_TOGGLE_LOCK: u32 = 2001;
const MENU_RESET_POS: u32 = 2002;
const MENU_HIDE_CAL: u32 = 2003;
const MENU_OPEN_SETTINGS: u32 = 2004;
const MENU_SIZE_SMALL: u32 = 2005;
const MENU_SIZE_MEDIUM: u32 = 2006;
const MENU_SIZE_LARGE: u32 = 2007;
const MENU_TOGGLE_SIMPLE: u32 = 2008;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CalHit {
    PrevMonth,
    NextMonth,
    Today,
    ResizeHandle,
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

struct DesktopCalendarState {
    hwnd: HWND,
    island_hwnd: isize,
    surface: DCompSurface,
    settings: BloomSettings,
    dpi: f32,
    today: (i32, u32, u32),
    cal_year: i32,
    cal_month: u32,
    pos_x: i32,
    pos_y: i32,
    desktop_z_bottom: bool,
    hovered_hit: Option<CalHit>,
    hovered_widget: bool,
    tracking_leave: bool,
    dragging: bool,
    drag_start_cursor: POINT,
    drag_start_win: (i32, i32),
    resizing: bool,
    resize_start_cursor: POINT,
    resize_start_scale: f32,
    pending_saved_pos: Option<(i32, i32)>,
    pending_saved_scale: Option<f32>,
}

impl DesktopCalendarState {
    fn base_scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5) * self.settings.scale.clamp(0.80, 1.30)
    }

    fn scale(&self) -> f32 {
        self.base_scale() * self.settings.desktop_calendar_scale.clamp(0.70, 1.60)
    }

    fn render_dpi(&self) -> f32 {
        self.dpi
            * self.settings.scale.clamp(0.80, 1.30)
            * self.settings.desktop_calendar_scale.clamp(0.70, 1.60)
    }

    fn dims_dip(&self) -> (f32, f32) {
        if self.settings.desktop_calendar_simple {
            (SIMPLE_W_DIP, SIMPLE_H_DIP)
        } else {
            (WIN_W_DIP, WIN_H_DIP)
        }
    }

    fn size_px(&self) -> (i32, i32) {
        let s = self.scale();
        let (w_dip, h_dip) = self.dims_dip();
        ((w_dip * s).round() as i32, (h_dip * s).round() as i32)
    }

    fn default_pos(&self) -> (i32, i32) {
        let work = primary_work_area();
        let (w_px, _) = self.size_px();
        let s = self.scale();
        let x = (work.right - w_px - (24.0 * s).round() as i32).max(work.left);
        let y = work.top + (56.0 * s).round() as i32;
        (x, y)
    }

    fn clamp_pos(&self, x: i32, y: i32) -> (i32, i32) {
        let work = primary_work_area();
        let (w_px, h_px) = self.size_px();
        let max_x = (work.right - w_px).max(work.left);
        let max_y = (work.bottom - h_px).max(work.top);
        (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
    }

    fn apply_position_and_z(&mut self, any_app_visible: bool, force: bool) {
        let z_changed = any_app_visible != self.desktop_z_bottom;
        self.desktop_z_bottom = any_app_visible;
        let (w_px, h_px) = self.size_px();
        let (x, y) = self.clamp_pos(self.pos_x, self.pos_y);
        self.pos_x = x;
        self.pos_y = y;
        let z_after = if any_app_visible {
            HWND_BOTTOM
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            if force {
                let _ = SetWindowPos(self.hwnd, Some(z_after), x, y, w_px, h_px, SWP_NOACTIVATE);
            } else if z_changed {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(z_after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn prev_month(&mut self) {
        if self.cal_month == 1 {
            self.cal_month = 12;
            self.cal_year -= 1;
        } else {
            self.cal_month -= 1;
        }
        self.render();
    }

    fn next_month(&mut self) {
        if self.cal_month == 12 {
            self.cal_month = 1;
            self.cal_year += 1;
        } else {
            self.cal_month += 1;
        }
        self.render();
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<CalHit> {
        let (w_dip, h_dip) = self.dims_dip();
        if !self.settings.desktop_calendar_simple {
            let cr = w_dip - CARD_PAD - 16.0;
            let prev_r = D2D_RECT_F {
                left: cr - 44.0,
                top: CARD_PAD + 12.0,
                right: cr - 22.0,
                bottom: CARD_PAD + 36.0,
            };
            let next_r = D2D_RECT_F {
                left: cr - 22.0,
                top: CARD_PAD + 12.0,
                right: cr + 2.0,
                bottom: CARD_PAD + 36.0,
            };
            if contains(prev_r, x, y) {
                return Some(CalHit::PrevMonth);
            }
            if contains(next_r, x, y) {
                return Some(CalHit::NextMonth);
            }
            if (self.cal_year, self.cal_month) != (self.today.0, self.today.1) {
                let today_r = D2D_RECT_F {
                    left: cr - 92.0,
                    top: CARD_PAD + 14.0,
                    right: cr - 48.0,
                    bottom: CARD_PAD + 34.0,
                };
                if contains(today_r, x, y) {
                    return Some(CalHit::Today);
                }
            }
        }
        if !self.settings.desktop_widgets_locked {
            let resize_r = D2D_RECT_F {
                left: w_dip - CARD_PAD - 20.0,
                top: h_dip - CARD_PAD - 20.0,
                right: w_dip - CARD_PAD,
                bottom: h_dip - CARD_PAD,
            };
            if contains(resize_r, x, y) {
                return Some(CalHit::ResizeHandle);
            }
        }
        None
    }

    fn render(&mut self) {
        let settings = self.settings.clone();
        let today = self.today;
        let year = self.cal_year;
        let month = self.cal_month;
        let hovered = self.hovered_hit;
        let hovered_widget = self.hovered_widget;
        let resizing = self.resizing;
        let _ = self.surface.render_with(|factory, ctx, tf| {
            draw_calendar_widget(
                factory,
                ctx,
                tf,
                &settings,
                today,
                year,
                month,
                hovered,
                hovered_widget,
                resizing,
            )
        });
    }

    fn show_context_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let lock_label = if self.settings.desktop_widgets_locked {
                w!("Unlock Position")
            } else {
                w!("Lock Position")
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_LOCK as usize, lock_label);

            let flag = |active: bool| {
                if active {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                }
            };
            let _ = AppendMenuW(
                menu,
                flag(self.settings.desktop_calendar_simple),
                MENU_TOGGLE_SIMPLE as usize,
                w!("Simple View (Day && Date)"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let cur_s = self.settings.desktop_calendar_scale;
            let is_small = cur_s < 0.90;
            let is_large = cur_s > 1.15;
            let is_med = !is_small && !is_large;
            let _ = AppendMenuW(
                menu,
                flag(is_small),
                MENU_SIZE_SMALL as usize,
                w!("Size: Small (80%)"),
            );
            let _ = AppendMenuW(
                menu,
                flag(is_med),
                MENU_SIZE_MEDIUM as usize,
                w!("Size: Medium (100%)"),
            );
            let _ = AppendMenuW(
                menu,
                flag(is_large),
                MENU_SIZE_LARGE as usize,
                w!("Size: Large (130%)"),
            );

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_RESET_POS as usize,
                w!("Reset Position && Size"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_HIDE_CAL as usize,
                w!("Hide Calendar Widget"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_SETTINGS as usize,
                w!("Open Bloom Settings"),
            );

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

            let msg = match selected.0 as u32 {
                MENU_TOGGLE_LOCK => WM_APP_DESKTOP_WIDGET_LOCK_TOGGLE,
                MENU_TOGGLE_SIMPLE => WM_APP_DESKTOP_CALENDAR_SIMPLE_TOGGLE,
                MENU_SIZE_SMALL => {
                    self.pending_saved_scale = Some(0.80);
                    WM_APP_DESKTOP_WIDGET_RESIZED
                }
                MENU_SIZE_MEDIUM => {
                    self.pending_saved_scale = Some(1.00);
                    WM_APP_DESKTOP_WIDGET_RESIZED
                }
                MENU_SIZE_LARGE => {
                    self.pending_saved_scale = Some(1.30);
                    WM_APP_DESKTOP_WIDGET_RESIZED
                }
                MENU_RESET_POS => WM_APP_DESKTOP_WIDGET_RESET,
                MENU_HIDE_CAL => WM_APP_DESKTOP_CALENDAR_HIDE,
                MENU_OPEN_SETTINGS => WM_APP_OPEN_SETTINGS,
                _ => return,
            };
            let _ = PostMessageW(
                Some(HWND(self.island_hwnd as *mut _)),
                msg,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub struct DesktopWidgetManager {
    calendar: Option<Box<DesktopCalendarState>>,
}

impl Default for DesktopWidgetManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopWidgetManager {
    pub fn new() -> Self {
        Self { calendar: None }
    }

    pub fn sync(
        &mut self,
        island_hwnd: HWND,
        parent_surface: &DCompSurface,
        settings: &BloomSettings,
        any_app_visible: bool,
        dpi: f32,
    ) {
        if !settings.desktop_calendar_enabled {
            self.destroy_calendar();
            return;
        }

        if let Some(ref mut cal) = self.calendar {
            let scale_changed = (cal.dpi - dpi).abs() > 0.1
                || (cal.settings.scale - settings.scale).abs() > 0.005
                || (cal.settings.desktop_calendar_scale - settings.desktop_calendar_scale).abs()
                    > 0.005
                || cal.settings.desktop_calendar_simple != settings.desktop_calendar_simple;
            let pos_reset = settings.desktop_calendar_x.is_none()
                && settings.desktop_calendar_y.is_none()
                && (cal.settings.desktop_calendar_x.is_some()
                    || cal.settings.desktop_calendar_y.is_some());
            cal.settings = settings.clone();
            cal.dpi = dpi.max(48.0);
            if pos_reset {
                let (dx, dy) = cal.default_pos();
                cal.pos_x = dx;
                cal.pos_y = dy;
            } else if let (Some(x), Some(y)) =
                (settings.desktop_calendar_x, settings.desktop_calendar_y)
            {
                cal.pos_x = x;
                cal.pos_y = y;
            }
            if scale_changed {
                let (w_px, h_px) = cal.size_px();
                let _ = cal
                    .surface
                    .resize(w_px as u32, h_px as u32, cal.render_dpi());
            }
            cal.apply_position_and_z(any_app_visible, scale_changed || pos_reset);
            cal.render();
            return;
        }

        if let Ok(mut cal) = create_calendar_widget(island_hwnd, parent_surface, settings, dpi) {
            cal.apply_position_and_z(any_app_visible, true);
            cal.render();
            unsafe {
                let _ = ShowWindow(cal.hwnd, SW_SHOWNA);
            }
            self.calendar = Some(cal);
        }
    }

    pub fn update_z_order(&mut self, any_app_visible: bool) {
        if let Some(ref mut cal) = self.calendar {
            cal.apply_position_and_z(any_app_visible, false);
        }
    }

    pub fn refresh_date(&mut self) {
        if let Some(ref mut cal) = self.calendar {
            let today = read_local_date();
            if today != cal.today {
                let was_current = (cal.cal_year, cal.cal_month) == (cal.today.0, cal.today.1);
                cal.today = today;
                if was_current {
                    cal.cal_year = today.0;
                    cal.cal_month = today.1;
                }
                cal.render();
            }
        }
    }

    pub fn take_saved_calendar_pos(&mut self) -> Option<(i32, i32)> {
        self.calendar
            .as_mut()
            .and_then(|c| c.pending_saved_pos.take())
    }

    pub fn take_saved_calendar_scale(&mut self) -> Option<f32> {
        self.calendar
            .as_mut()
            .and_then(|c| c.pending_saved_scale.take())
    }

    fn destroy_calendar(&mut self) {
        if let Some(cal) = self.calendar.take() {
            if !cal.hwnd.0.is_null() {
                unsafe {
                    SetWindowLongPtrW(cal.hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(cal.hwnd);
                }
            }
        }
    }

    pub fn destroy(&mut self) {
        self.destroy_calendar();
    }
}

impl Drop for DesktopWidgetManager {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn create_calendar_widget(
    island_hwnd: HWND,
    parent_surface: &DCompSurface,
    settings: &BloomSettings,
    dpi: f32,
) -> Result<Box<DesktopCalendarState>, String> {
    let dpi = dpi.max(48.0);
    let ui_scale = settings.scale.clamp(0.80, 1.30);
    let cal_scale = settings.desktop_calendar_scale.clamp(0.70, 1.60);
    let scale = (dpi / 96.0) * ui_scale * cal_scale;
    let (w_dip, h_dip) = if settings.desktop_calendar_simple {
        (SIMPLE_W_DIP, SIMPLE_H_DIP)
    } else {
        (WIN_W_DIP, WIN_H_DIP)
    };
    let w_px = (w_dip * scale).round() as i32;
    let h_px = (h_dip * scale).round() as i32;
    let work = primary_work_area();
    let default_x = (work.right - w_px - (24.0 * scale).round() as i32).max(work.left);
    let default_y = work.top + (56.0 * scale).round() as i32;
    let pos_x = settings.desktop_calendar_x.unwrap_or(default_x);
    let pos_y = settings.desktop_calendar_y.unwrap_or(default_y);

    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class_name = w!("BloomDesktopWidget");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(desktop_widget_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Bloom Calendar Widget"),
            WS_POPUP,
            pos_x,
            pos_y,
            w_px,
            h_px,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| e.to_string())?;

        let surface = DCompSurface::new_shared(
            parent_surface,
            hwnd,
            w_px as u32,
            h_px as u32,
            dpi * ui_scale * cal_scale,
        )
        .map_err(|e| e.to_string())?;

        let today = read_local_date();
        let mut state = Box::new(DesktopCalendarState {
            hwnd,
            island_hwnd: island_hwnd.0 as isize,
            surface,
            settings: settings.clone(),
            dpi,
            today,
            cal_year: today.0,
            cal_month: today.1,
            pos_x,
            pos_y,
            desktop_z_bottom: false,
            hovered_hit: None,
            hovered_widget: false,
            tracking_leave: false,
            dragging: false,
            drag_start_cursor: POINT::default(),
            drag_start_win: (pos_x, pos_y),
            resizing: false,
            resize_start_cursor: POINT::default(),
            resize_start_scale: cal_scale,
            pending_saved_pos: None,
            pending_saved_scale: None,
        });
        let raw_ptr = (&mut *state) as *mut DesktopCalendarState;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
        Ok(state)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_calendar_widget(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    tf: &TextFormats,
    settings: &BloomSettings,
    today: (i32, u32, u32),
    year: i32,
    month: u32,
    hovered: Option<CalHit>,
    hovered_widget: bool,
    resizing: bool,
) -> windows::core::Result<()> {
    let palette = settings.resolve_palette();
    let (br, bg, bb) = palette.bg_rgb;
    let (w_dip, h_dip) = if settings.desktop_calendar_simple {
        (SIMPLE_W_DIP, SIMPLE_H_DIP)
    } else {
        (WIN_W_DIP, WIN_H_DIP)
    };
    let card_r = D2D_RECT_F {
        left: CARD_PAD,
        top: CARD_PAD,
        right: w_dip - CARD_PAD,
        bottom: h_dip - CARD_PAD,
    };
    let card_rr = D2D1_ROUNDED_RECT {
        rect: card_r,
        radiusX: CARD_RADIUS,
        radiusY: CARD_RADIUS,
    };

    unsafe {
        ctx.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        // Soft ambient shadow matching the notch aesthetic
        for (pad, alpha) in [(2.2f32, 0.06f32), (1.0, 0.10)] {
            let shadow_b = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: alpha,
                },
                None,
            )?;
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: card_r.left - pad,
                        top: card_r.top - pad * 0.4 + 1.5,
                        right: card_r.right + pad,
                        bottom: card_r.bottom + pad + 1.5,
                    },
                    radiusX: CARD_RADIUS + pad,
                    radiusY: CARD_RADIUS + pad,
                },
                &shadow_b,
            );
        }

        // Glass background
        let bg_b = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: br,
                g: bg,
                b: bb,
                a: settings.desktop_calendar_opacity.clamp(0.25, 1.0),
            },
            None,
        )?;
        ctx.FillRoundedRectangle(&card_rr, &bg_b);

        if settings.edge_shine_enabled {
            let (rr, rg, rb) = palette.rim_light;
            let rim_b = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: rr,
                    g: rg,
                    b: rb,
                    a: 0.14,
                },
                None,
            )?;
            ctx.DrawRoundedRectangle(&card_rr, &rim_b, 1.0, None);
        }

        let fg_b = ctx.CreateSolidColorBrush(&palette.text, None)?;
        let muted_b = ctx.CreateSolidColorBrush(&palette.text_muted, None)?;
        let hover_b = ctx.CreateSolidColorBrush(&palette.tile_hover, None)?;
        let active_bg_b = ctx.CreateSolidColorBrush(&palette.active_bg, None)?;
        let active_fg_b = ctx.CreateSolidColorBrush(&palette.active_fg, None)?;
        let div_b = ctx.CreateSolidColorBrush(&palette.divider, None)?;

        let cl = card_r.left + 16.0;
        let cr = card_r.right - 16.0;

        if settings.desktop_calendar_simple {
            let dow_mon = {
                let first = first_weekday_monday(today.0, today.1);
                (first + today.2.saturating_sub(1)) % 7
            };
            let weekday = match dow_mon {
                0 => "MONDAY",
                1 => "TUESDAY",
                2 => "WEDNESDAY",
                3 => "THURSDAY",
                4 => "FRIDAY",
                5 => "SATURDAY",
                _ => "SUNDAY",
            };
            let accent_b = ctx.CreateSolidColorBrush(&palette.accent, None)?;
            let day_u16: Vec<u16> = today.2.to_string().encode_utf16().collect();
            let wd_u16: Vec<u16> = weekday.encode_utf16().collect();
            let mo_u16: Vec<u16> = month_name(today.1).encode_utf16().collect();

            // Left: big date number
            ctx.DrawText(
                &day_u16,
                &tf.timer_big,
                &D2D_RECT_F {
                    left: cl,
                    top: card_r.top + 8.0,
                    right: cl + 76.0,
                    bottom: card_r.bottom - 8.0,
                },
                &fg_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            // Right: weekday + month
            let tx_l = cl + 82.0;
            ctx.DrawText(
                &wd_u16,
                &tf.small,
                &D2D_RECT_F {
                    left: tx_l,
                    top: card_r.top + 28.0,
                    right: cr,
                    bottom: card_r.top + 52.0,
                },
                &accent_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            ctx.DrawText(
                &mo_u16,
                &tf.heading,
                &D2D_RECT_F {
                    left: tx_l,
                    top: card_r.top + 48.0,
                    right: cr,
                    bottom: card_r.top + 78.0,
                },
                &fg_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if (hovered_widget || resizing) && !settings.desktop_widgets_locked {
                let grip_alpha = if resizing || hovered == Some(CalHit::ResizeHandle) {
                    0.78
                } else {
                    0.34
                };
                let grip_b =
                    ctx.CreateSolidColorBrush(&with_alpha(palette.text, grip_alpha), None)?;
                ctx.DrawLine(
                    windows_numerics::Vector2 {
                        X: card_r.right - 15.0,
                        Y: card_r.bottom - 7.5,
                    },
                    windows_numerics::Vector2 {
                        X: card_r.right - 7.5,
                        Y: card_r.bottom - 15.0,
                    },
                    &grip_b,
                    1.25,
                    None,
                );
                ctx.DrawLine(
                    windows_numerics::Vector2 {
                        X: card_r.right - 10.5,
                        Y: card_r.bottom - 7.5,
                    },
                    windows_numerics::Vector2 {
                        X: card_r.right - 7.5,
                        Y: card_r.bottom - 10.5,
                    },
                    &grip_b,
                    1.25,
                    None,
                );
            }
            return Ok(());
        }

        // Header: Month Year + optional Today pill + < > navigation
        let title: Vec<u16> = format!("{} {}", month_name(month), year)
            .encode_utf16()
            .collect();
        let show_today = (year, month) != (today.0, today.1);
        ctx.DrawText(
            &title,
            &tf.cal_month,
            &D2D_RECT_F {
                left: cl,
                top: card_r.top + 10.0,
                right: if show_today { cr - 92.0 } else { cr - 46.0 },
                bottom: card_r.top + 38.0,
            },
            &fg_b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );

        if show_today {
            let today_r = D2D_RECT_F {
                left: cr - 92.0,
                top: card_r.top + 14.0,
                right: cr - 48.0,
                bottom: card_r.top + 34.0,
            };
            let rr = D2D1_ROUNDED_RECT {
                rect: today_r,
                radiusX: 7.0,
                radiusY: 7.0,
            };
            let tile_bg_b = ctx.CreateSolidColorBrush(&palette.tile_bg, None)?;
            ctx.FillRoundedRectangle(
                &rr,
                if hovered == Some(CalHit::Today) {
                    &hover_b
                } else {
                    &tile_bg_b
                },
            );
            let txt: Vec<u16> = "Today".encode_utf16().collect();
            ctx.DrawText(
                &txt,
                &tf.small_center,
                &today_r,
                &fg_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        for (hit, cx, is_right) in [
            (CalHit::PrevMonth, cr - 33.0, false),
            (CalHit::NextMonth, cr - 11.0, true),
        ] {
            if hovered == Some(hit) {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 10.0,
                            top: card_r.top + 14.0,
                            right: cx + 10.0,
                            bottom: card_r.top + 34.0,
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
                cx,
                card_r.top + 24.0,
                is_right,
                3.8,
                if hovered == Some(hit) {
                    palette.text
                } else {
                    palette.text_muted
                },
            )?;
        }

        ctx.DrawLine(
            windows_numerics::Vector2 {
                X: cl,
                Y: card_r.top + 43.0,
            },
            windows_numerics::Vector2 {
                X: cr,
                Y: card_r.top + 43.0,
            },
            &div_b,
            1.0,
            None,
        );

        // Weekday row
        let cell_w = (cr - cl) / 7.0;
        let dow_y = card_r.top + 50.0;
        let labels = if settings.calendar_monday_first {
            ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
        } else {
            ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
        };
        for (i, label) in labels.iter().enumerate() {
            let x = cl + i as f32 * cell_w;
            let u16_lbl: Vec<u16> = label.encode_utf16().collect();
            ctx.DrawText(
                &u16_lbl,
                &tf.cal_dow,
                &D2D_RECT_F {
                    left: x,
                    top: dow_y,
                    right: x + cell_w,
                    bottom: dow_y + 20.0,
                },
                &muted_b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        // Day grid (6 rows)
        let first_mon = first_weekday_monday(year, month) as usize;
        let start_col = if settings.calendar_monday_first {
            first_mon
        } else {
            (first_mon + 1) % 7
        };
        let total_days = days_in_month(year, month);
        let grid_top = card_r.top + 74.0;
        let row_h = 28.5;
        let dim_fg = ctx.CreateSolidColorBrush(&with_alpha(palette.text, 0.90), None)?;

        for day in 1..=total_days {
            let idx = start_col + (day - 1) as usize;
            let row = idx / 7;
            let col = idx % 7;
            let cell_r = D2D_RECT_F {
                left: cl + col as f32 * cell_w,
                top: grid_top + row as f32 * row_h,
                right: cl + (col + 1) as f32 * cell_w,
                bottom: grid_top + (row + 1) as f32 * row_h,
            };
            let is_today = year == today.0 && month == today.1 && day == today.2;
            if is_today {
                let cx = (cell_r.left + cell_r.right) * 0.5;
                let cy = (cell_r.top + cell_r.bottom) * 0.5;
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 12.5,
                            top: cy - 11.5,
                            right: cx + 12.5,
                            bottom: cy + 11.5,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    },
                    &active_bg_b,
                );
            }
            let d_txt: Vec<u16> = day.to_string().encode_utf16().collect();
            ctx.DrawText(
                &d_txt,
                &tf.cal_day,
                &cell_r,
                if is_today { &active_fg_b } else { &dim_fg },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if (hovered_widget || resizing) && !settings.desktop_widgets_locked {
            let grip_alpha = if resizing || hovered == Some(CalHit::ResizeHandle) {
                0.78
            } else {
                0.34
            };
            let grip_b = ctx.CreateSolidColorBrush(&with_alpha(palette.text, grip_alpha), None)?;
            ctx.DrawLine(
                windows_numerics::Vector2 {
                    X: card_r.right - 15.0,
                    Y: card_r.bottom - 7.5,
                },
                windows_numerics::Vector2 {
                    X: card_r.right - 7.5,
                    Y: card_r.bottom - 15.0,
                },
                &grip_b,
                1.25,
                None,
            );
            ctx.DrawLine(
                windows_numerics::Vector2 {
                    X: card_r.right - 10.5,
                    Y: card_r.bottom - 7.5,
                },
                windows_numerics::Vector2 {
                    X: card_r.right - 7.5,
                    Y: card_r.bottom - 10.5,
                },
                &grip_b,
                1.25,
                None,
            );
        }
    }
    Ok(())
}

fn primary_work_area() -> RECT {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

unsafe extern "system" fn desktop_widget_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopCalendarState;
    if let Some(st) = ptr.as_mut() {
        let s = st.scale();
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR
                if !st.settings.desktop_widgets_locked
                    && (st.resizing || st.hovered_hit == Some(CalHit::ResizeHandle)) =>
            {
                if let Ok(cur) = LoadCursorW(None, IDC_SIZENWSE) {
                    SetCursor(Some(cur));
                    return LRESULT(1);
                }
            }
            WM_MOUSEMOVE => {
                let mut needs_render = false;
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
                if !st.hovered_widget {
                    st.hovered_widget = true;
                    needs_render = true;
                }
                if st.resizing {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let dx = (pt.x - st.resize_start_cursor.x) as f32;
                        let dy = (pt.y - st.resize_start_cursor.y) as f32;
                        let base_px = WIN_W_DIP * st.base_scale();
                        let new_scale = (st.resize_start_scale
                            + ((dx + dy) * 0.5) / base_px.max(1.0))
                        .clamp(0.70, 1.60);
                        if (new_scale - st.settings.desktop_calendar_scale).abs() >= 0.005 {
                            st.settings.desktop_calendar_scale = new_scale;
                            let (w_px, h_px) = st.size_px();
                            let (cx, cy) = st.clamp_pos(st.pos_x, st.pos_y);
                            st.pos_x = cx;
                            st.pos_y = cy;
                            let _ = st.surface.resize(w_px as u32, h_px as u32, st.render_dpi());
                            let z_after = if st.desktop_z_bottom {
                                HWND_BOTTOM
                            } else {
                                HWND_NOTOPMOST
                            };
                            let _ = SetWindowPos(
                                hwnd,
                                Some(z_after),
                                cx,
                                cy,
                                w_px,
                                h_px,
                                SWP_NOACTIVATE,
                            );
                            st.render();
                        }
                    }
                    return LRESULT(0);
                }
                if st.dragging {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let nx = st.drag_start_win.0 + (pt.x - st.drag_start_cursor.x);
                        let ny = st.drag_start_win.1 + (pt.y - st.drag_start_cursor.y);
                        let (cx, cy) = st.clamp_pos(nx, ny);
                        st.pos_x = cx;
                        st.pos_y = cy;
                        let z_after = if st.desktop_z_bottom {
                            HWND_BOTTOM
                        } else {
                            HWND_NOTOPMOST
                        };
                        let _ = SetWindowPos(
                            hwnd,
                            Some(z_after),
                            cx,
                            cy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                    return LRESULT(0);
                }
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                let next_hit = st.hit_test(x, y);
                if next_hit != st.hovered_hit {
                    st.hovered_hit = next_hit;
                    needs_render = true;
                }
                if needs_render {
                    st.render();
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                st.tracking_leave = false;
                let had_hover = st.hovered_widget || st.hovered_hit.is_some();
                st.hovered_widget = false;
                st.hovered_hit = None;
                if had_hover {
                    st.render();
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                match st.hit_test(x, y) {
                    Some(CalHit::PrevMonth) => st.prev_month(),
                    Some(CalHit::NextMonth) => st.next_month(),
                    Some(CalHit::Today) => {
                        st.cal_year = st.today.0;
                        st.cal_month = st.today.1;
                        st.render();
                    }
                    Some(CalHit::ResizeHandle) if !st.settings.desktop_widgets_locked => {
                        let mut pt = POINT::default();
                        if GetCursorPos(&mut pt).is_ok() {
                            st.resizing = true;
                            st.resize_start_cursor = pt;
                            st.resize_start_scale = st.settings.desktop_calendar_scale;
                            let _ = SetCapture(hwnd);
                            st.render();
                        }
                    }
                    None if !st.settings.desktop_widgets_locked => {
                        let mut pt = POINT::default();
                        if GetCursorPos(&mut pt).is_ok() {
                            st.dragging = true;
                            st.drag_start_cursor = pt;
                            st.drag_start_win = (st.pos_x, st.pos_y);
                            let _ = SetCapture(hwnd);
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.resizing {
                    st.resizing = false;
                    let _ = ReleaseCapture();
                    st.pending_saved_scale = Some(st.settings.desktop_calendar_scale);
                    st.pending_saved_pos = Some((st.pos_x, st.pos_y));
                    st.render();
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_DESKTOP_WIDGET_RESIZED,
                        WPARAM(0),
                        LPARAM(0),
                    );
                    return LRESULT(0);
                }
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    st.pending_saved_pos = Some((st.pos_x, st.pos_y));
                    let _ = PostMessageW(
                        Some(HWND(st.island_hwnd as *mut _)),
                        WM_APP_DESKTOP_WIDGET_MOVED,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                if delta < 0 {
                    st.next_month();
                } else if delta > 0 {
                    st.prev_month();
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                st.show_context_menu();
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
