//! Anti-aliased top-left and top-right rounded screen corner overlays matching
//! Bloom's `bloom-corners-enabled` (`38×38` DIP, `M 0 0 L 36 0 C 18 0, 0 18, 0 36 Z`).
//! Rendered once via `UpdateLayeredWindow` (0% idle CPU/GPU) and destroyed when disabled.

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetWindowPos, ShowWindow,
    UpdateLayeredWindow, HWND_BOTTOM, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_HIDE, SW_SHOWNA, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP,
};

const CORNER_DIP: f32 = 38.0;
const CURVE_RADIUS: f32 = 36.0;

fn cubic_point(t: f32, p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

/// Evaluates `M 0 0 L 36 0 C 18 0, 0 18, 0 36 Z` for a point in `0..38` DIP space.
fn inside_top_left_corner(x: f32, y: f32) -> bool {
    if !(0.0..=CORVE_MAX).contains(&x) || !(0.0..=CORVE_MAX).contains(&y) {
        return false;
    }
    if x >= CURVE_RADIUS || y >= CURVE_RADIUS {
        return false;
    }
    // P_x(t) = cubic(t, 36, 18, 0, 0) decreases monotonically as t goes 0 -> 1.
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        let px = cubic_point(mid, CURVE_RADIUS, 18.0, 0.0, 0.0);
        if px > x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let t = (lo + hi) * 0.5;
    let py = cubic_point(t, 0.0, 0.0, 18.0, CURVE_RADIUS);
    y <= py
}

const CORVE_MAX: f32 = CORNER_DIP;

/// Generates a 4×4 supersampled premultiplied BGRA bitmap for a rounded corner.
pub fn build_corner_bitmap(size_px: u32, top_right: bool) -> Vec<u8> {
    let n = size_px.max(1) as usize;
    let mut out = vec![0u8; n * n * 4];
    let inv_size = CORNER_DIP / n as f32;
    let sub = 4usize;
    let inv_sub = 1.0 / sub as f32;
    let total_samples = (sub * sub) as f32;

    for py in 0..n {
        for px in 0..n {
            let mut hits = 0u32;
            for sy in 0..sub {
                let dy = (py as f32 + (sy as f32 + 0.5) * inv_sub) * inv_size;
                for sx in 0..sub {
                    let raw_x = (px as f32 + (sx as f32 + 0.5) * inv_sub) * inv_size;
                    let dx = if top_right { CORNER_DIP - raw_x } else { raw_x };
                    if inside_top_left_corner(dx, dy) {
                        hits += 1;
                    }
                }
            }
            let alpha = ((hits as f32 / total_samples) * 255.0).round() as u8;
            // Pure black is already premultiplied: (0, 0, 0, alpha).
            out[(py * n + px) * 4 + 3] = alpha;
        }
    }
    out
}

pub struct ScreenCorners {
    left_hwnd: Option<HWND>,
    right_hwnd: Option<HWND>,
    size_px: u32,
    left_visible: bool,
    right_visible: bool,
    desktop_z_bottom: bool,
}

impl Default for ScreenCorners {
    fn default() -> Self {
        Self::new()
    }
}

impl ScreenCorners {
    pub fn new() -> Self {
        Self {
            left_hwnd: None,
            right_hwnd: None,
            size_px: 0,
            left_visible: false,
            right_visible: false,
            desktop_z_bottom: false,
        }
    }

    pub fn sync(
        &mut self,
        enabled: bool,
        hide_left: bool,
        hide_right: bool,
        any_app_visible: bool,
        dpi: f32,
    ) {
        if !enabled {
            self.destroy_windows();
            return;
        }
        let target_size = (CORNER_DIP * (dpi / 96.0).max(0.5)).round().max(16.0) as u32;
        if self.left_hwnd.is_none() || self.right_hwnd.is_none() || self.size_px != target_size {
            self.destroy_windows();
            self.create_and_paint(target_size);
        }

        let show_left = !hide_left;
        let show_right = !hide_right;
        let z_changed = any_app_visible != self.desktop_z_bottom;
        let z_after = if any_app_visible {
            HWND_BOTTOM
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            if let Some(h) = self.left_hwnd {
                if show_left {
                    if z_changed || !self.left_visible {
                        let _ = SetWindowPos(
                            h,
                            Some(z_after),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                    if !self.left_visible {
                        let _ = ShowWindow(h, SW_SHOWNA);
                    }
                } else if self.left_visible {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            if let Some(h) = self.right_hwnd {
                if show_right {
                    if z_changed || !self.right_visible {
                        let _ = SetWindowPos(
                            h,
                            Some(z_after),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                    if !self.right_visible {
                        let _ = ShowWindow(h, SW_SHOWNA);
                    }
                } else if self.right_visible {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
        self.left_visible = show_left;
        self.right_visible = show_right;
        self.desktop_z_bottom = any_app_visible;
    }

    pub fn reposition(&mut self, dpi: f32) {
        if self.left_hwnd.is_none() && self.right_hwnd.is_none() {
            return;
        }
        let hide_left = !self.left_visible;
        let hide_right = !self.right_visible;
        let any_app = self.desktop_z_bottom;
        self.destroy_windows();
        self.sync(true, hide_left, hide_right, any_app, dpi);
    }

    fn create_and_paint(&mut self, size_px: u32) {
        let mon = primary_monitor_rect();
        let class_name = w!("BloomNativeCorner");
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else {
                return;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(corner_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let make_win = |x: i32, y: i32, top_right: bool| -> Option<HWND> {
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                    class_name,
                    w!("Bloom Corner"),
                    WS_POPUP,
                    x,
                    y,
                    size_px as i32,
                    size_px as i32,
                    None,
                    None,
                    Some(hinstance.into()),
                    None,
                )
                .ok()?;
                let pixels = build_corner_bitmap(size_px, top_right);
                paint_layered_bitmap(hwnd, x, y, size_px, &pixels);
                Some(hwnd)
            };

            self.left_hwnd = make_win(mon.left, mon.top, false);
            self.right_hwnd = make_win(mon.right - size_px as i32, mon.top, true);
            self.size_px = size_px;
            self.left_visible = false;
            self.right_visible = false;
            self.desktop_z_bottom = false;
        }
    }

    fn destroy_windows(&mut self) {
        unsafe {
            if let Some(h) = self.left_hwnd.take() {
                let _ = DestroyWindow(h);
            }
            if let Some(h) = self.right_hwnd.take() {
                let _ = DestroyWindow(h);
            }
        }
        self.left_visible = false;
        self.right_visible = false;
        self.desktop_z_bottom = false;
        self.size_px = 0;
    }
}

impl Drop for ScreenCorners {
    fn drop(&mut self) {
        self.destroy_windows();
    }
}

fn primary_monitor_rect() -> RECT {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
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

unsafe extern "system" fn corner_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn paint_layered_bitmap(hwnd: HWND, x: i32, y: i32, size_px: u32, bgra: &[u8]) {
    let screen_dc = GetDC(None);
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size_px as i32,
            biHeight: -(size_px as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    if let Ok(hbmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
        if !bits_ptr.is_null() {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits_ptr.cast::<u8>(), bgra.len());
            let old = SelectObject(mem_dc, hbmp.into());
            let dst = POINT { x, y };
            let src = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: size_px as i32,
                cy: size_px as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen_dc),
                Some(&dst),
                Some(&sz),
                Some(mem_dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
        }
        let _ = DeleteObject(hbmp.into());
    }
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_bitmap_has_opaque_outer_and_transparent_inner() {
        let left = build_corner_bitmap(38, false);
        assert_eq!(left[3], 255); // top-left corner pixel (0, 0)
        assert_eq!(left[(37 * 38 + 37) * 4 + 3], 0); // bottom-right pixel (37, 37)

        let right = build_corner_bitmap(38, true);
        assert_eq!(right[37 * 4 + 3], 255); // top-right corner pixel (37, 0)
        assert_eq!(right[(37 * 38) * 4 + 3], 0); // bottom-left pixel (0, 37)
    }
}
