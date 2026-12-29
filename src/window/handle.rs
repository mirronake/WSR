use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindowVisible, KillTimer, PostMessageW, SetTimer, WM_APP,
};
use windows::core::{PCWSTR, w};

// Setup finds a running older version by CLASS, WM_SHOW and WM_EXIT: these values must never change.
pub const CLASS: PCWSTR = w!("WSR.Window");

pub const WM_OPEN: u32 = WM_APP + 1;
pub const WM_TYPED: u32 = WM_APP + 2;
pub const WM_REPLY: u32 = WM_APP + 3;
pub const WM_ICON: u32 = WM_APP + 4;
pub const WM_APPS: u32 = WM_APP + 5;
pub const WM_LAUNCHED: u32 = WM_APP + 6;
pub const WM_SHOW: u32 = WM_APP + 7;
pub const WM_TRAY: u32 = WM_APP + 8;
pub const WM_EXIT: u32 = WM_APP + 9;
pub const WM_FRONT: u32 = WM_APP + 10;
pub const WM_UPDATE: u32 = WM_APP + 11;

pub const TIMER_CARET: usize = 1;
pub const TIMER_GLIDE: usize = 2;
pub const TIMER_RETRY: usize = 3;
pub const TIMER_TRIM: usize = 4;
pub const TIMER_FOCUS: usize = 5;
pub const TIMER_WAKE: usize = 6;
pub const TIMER_UPDATE: usize = 7;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn set(window: HWND) {
    WINDOW.store(window.0 as isize, Ordering::Release);
}

pub fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Acquire) as *mut _)
}

pub fn visible() -> bool {
    unsafe { IsWindowVisible(window()) }.as_bool()
}

pub fn in_front() -> bool {
    unsafe { GetForegroundWindow() == window() }
}

pub fn tell(window: HWND, message: u32, wparam: usize, lparam: isize) {
    let _ = unsafe { PostMessageW(Some(window), message, WPARAM(wparam), LPARAM(lparam)) };
}

pub fn post(message: u32) {
    tell(window(), message, 0, 0);
}

pub fn timer(id: usize, ms: u32) {
    unsafe { SetTimer(Some(window()), id, ms, None) };
}

pub fn stop(id: usize) {
    let _ = unsafe { KillTimer(Some(window()), id) };
}
