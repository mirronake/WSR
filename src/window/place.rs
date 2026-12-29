use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::start::Anchor;
use crate::{taskbar, theme};

// The size of the Windows 11 search panel in points and its margins inside its own window.
pub const SIZE: (f32, f32) = (830.0, 864.0);
const SIDE: f32 = 14.0;
const TOP: f32 = 14.0;
const BOTTOM: f32 = 12.0;

pub fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some(info)
}

pub fn mouse() -> Option<POINT> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.is_ok().then_some(at)
}

pub fn place(anchor: Option<Anchor>) -> (RECT, f32) {
    let middle = |r: RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let point = anchor.map(|a| middle(a.front)).or_else(mouse).unwrap_or_default();
    let (mut dpi, mut dpi_y) = (96, 96);
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) };
    let (work, scale) = (monitor_info(monitor).unwrap_or_default().rcWork, dpi as f32 / 96.0);
    let px = |v: f32| (v * scale).round() as i32;
    let gap = px(12.0);
    let search = anchor.and_then(|a| a.search);
    let text = theme::text_scale();
    let w = px(SIZE.0 * text).min(work.right - work.left - gap * 2);
    let h = px(SIZE.1 * text).min(work.bottom - work.top - gap * 2);
    let above_taskbar = |left| RECT { left, top: work.bottom - gap - h, right: left + w, bottom: work.bottom - gap };
    if text > 1.0 {
        const NARROW: f32 = 720.0;
        let middle = search.map_or((work.left + work.right) / 2, |r| (r.left + r.right) / 2);
        let left = (middle - w / 2).clamp(work.left + gap, work.right - gap - w);
        return (above_taskbar(left), (scale * text).min(w as f32 / NARROW).max(scale));
    }
    if let Some(r) = search {
        let r = RECT {
            left: r.left + px(SIDE),
            top: r.top + px(TOP),
            right: r.right - px(SIDE),
            bottom: r.bottom - px(BOTTOM),
        };
        let inside = r.left >= work.left && r.right <= work.right && r.top >= work.top && r.bottom <= work.bottom;
        if inside && r.right - r.left >= px(560.0) && r.bottom - r.top >= px(420.0) {
            return (r, scale);
        }
    }
    let left = if taskbar::on_the_left() { work.left + gap } else { work.left + (work.right - work.left - w) / 2 };
    (above_taskbar(left), scale)
}
