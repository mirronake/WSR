use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

use super::handle::{self, TIMER_FOCUS, WM_FRONT, window};
use super::place::{monitor_info, mouse};
use crate::{foreign, hook, start};

const PAUSE: u32 = 40;
const LAST_TRY: u32 = 22;

pub const HOTKEY: i32 = 1;
// An unassigned key: whoever receives a hotkey may take the foreground.
const HOTKEY_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

thread_local! {
    static TRIES: Cell<u32> = const { Cell::new(0) };
    static REFUSED: Cell<u32> = const { Cell::new(0) };
    static UNSETTLED: Cell<u32> = const { Cell::new(0) };
    static STEP: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub fn start() {
    TRIES.set(0);
    REFUSED.set(0);
    UNSETTLED.set(2);
    take();
}

pub fn stop() {
    UNSETTLED.set(0);
    leave_step();
    let _ = unsafe { UnregisterHotKey(Some(window()), HOTKEY) };
}

fn ask() -> bool {
    let _ = unsafe { SetForegroundWindow(window()) };
    handle::in_front()
}

pub fn press(vk: VIRTUAL_KEY, scan: u16) {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, dwExtraInfo: hook::OWN, ..Default::default() },
        },
    };
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

pub fn take() {
    handle::timer(TIMER_FOCUS, PAUSE);
    if start::open() {
        const AGAIN: u32 = 6;
        if TRIES.get() == 0 && hook::previous_elevated() && step_over() {
            probe!("stepping over an administrator's window");
        } else if TRIES.get().is_multiple_of(AGAIN) {
            probe!("closing Start");
            press(VK_ESCAPE, 0);
        }
        return;
    }
    if ask() {
        probe!("front: at once");
        return;
    }
    unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32) };
    if ask() {
        probe!("front: after empty mouse input");
        return;
    }
    unsafe {
        let _ = UnregisterHotKey(Some(window()), HOTKEY);
        if RegisterHotKey(Some(window()), HOTKEY, MOD_NOREPEAT, u32::from(HOTKEY_KEY.0)).is_ok() {
            press(HOTKEY_KEY, 0);
        }
    }
}

fn idle_mouse() -> Option<POINT> {
    mouse().filter(|_| !hook::held(VK_LBUTTON))
}

fn click_self(scale: f32) {
    let (Some(r), Some(mouse)) = (foreign::rect(window()), idle_mouse()) else { return };
    let at = POINT { x: r.right - (60.0 * scale) as i32, y: r.top + (36.0 * scale) as i32 };
    if unsafe { WindowFromPoint(at) } == window() {
        click(at, mouse);
        probe!("clicked own window");
    }
}

fn click(at: POINT, was: POINT) {
    let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN]
        .map(|m| unsafe { GetSystemMetrics(m) });
    let share = |v: i32, from: i32, size: i32| ((i64::from(v - from) * 65536 + 32768) / i64::from(size.max(1))) as i32;
    let mouse = |p: POINT, flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: share(p.x, x, w),
                dy: share(p.y, y, h),
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | flags,
                dwExtraInfo: hook::OWN,
                ..Default::default()
            },
        },
    };
    let none = MOUSE_EVENT_FLAGS(0);
    unsafe {
        SendInput(
            &[mouse(at, none), mouse(at, MOUSEEVENTF_LEFTDOWN), mouse(at, MOUSEEVENTF_LEFTUP), mouse(was, none)],
            size_of::<INPUT>() as i32,
        )
    };
}

fn step_over() -> bool {
    const SIDE: i32 = 8;
    let (Some(r), Some(mouse)) = (foreign::rect(window()), idle_mouse()) else { return false };
    let Some(info) = monitor_info(unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) }) else { return false };
    let Ok(step) = create_step() else { return false };
    leave_step();
    STEP.set(Some(step));
    let RECT { left, top, right, bottom } = info.rcWork;
    for (x, y) in [(right - SIDE, top), (left, top), (right - SIDE, bottom - SIDE), (left, bottom - SIDE)] {
        let middle = POINT { x: x + SIDE / 2, y: y + SIDE / 2 };
        let free = unsafe {
            SetWindowPos(step, Some(HWND_TOPMOST), x, y, SIDE, SIDE, SWP_SHOWWINDOW | SWP_NOACTIVATE).is_ok()
                && WindowFromPoint(middle) == step
        };
        if free {
            click(middle, mouse);
            return true;
        }
    }
    leave_step();
    false
}

fn create_step() -> Result<HWND> {
    unsafe extern "system" fn proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_ACTIVATE && wparam.0 & 0xFFFF != WA_INACTIVE as usize {
            handle::post(WM_FRONT);
        }
        unsafe { DefWindowProcW(window, msg, wparam, lparam) }
    }
    const CLASS: PCWSTR = w!("WSR.Step");
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: module,
            lpszClassName: CLASS,
            ..Default::default()
        });
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let step = CreateWindowExW(style, CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
        let _ = SetLayeredWindowAttributes(step, COLORREF(0), 1, LWA_ALPHA);
        Ok(step)
    }
}

fn leave_step() {
    if let Some(step) = STEP.take() {
        let _ = unsafe { DestroyWindow(step) };
    }
}

pub fn own_click() -> bool {
    unsafe { GetMessageExtraInfo() }.0 as usize == hook::OWN
}

pub fn by_hotkey(wanted: bool, scale: f32) {
    let _ = unsafe { UnregisterHotKey(Some(window()), HOTKEY) };
    if !wanted {
        return;
    }
    let done = ask();
    probe!("front: after own hotkey: {done}");
    if !done {
        REFUSED.set(REFUSED.get() + 1);
        match REFUSED.get() {
            1 => unsafe { SwitchToThisWindow(window(), true) },
            2 | 6 => click_self(scale),
            _ => {}
        }
    }
}

pub fn focused(session: u32) {
    if UNSETTLED.get() > 0 {
        return handle::timer(TIMER_FOCUS, PAUSE);
    }
    probe!("settled after {} tries", TRIES.get());
    leave_step();
    hook::focused(session);
}

pub fn lost() -> bool {
    if UNSETTLED.get() > 0 && !hook::held(VK_LBUTTON) {
        probe!("focus was taken back");
        handle::post(WM_FRONT);
        return false;
    }
    true
}

pub fn check(session: u32) -> bool {
    let tries = TRIES.get() + 1;
    TRIES.set(tries);
    handle::stop(TIMER_FOCUS);
    if !handle::in_front() {
        if tries > LAST_TRY {
            return false;
        }
        take();
    } else if UNSETTLED.get() > 0 {
        if !start::shown() || tries > LAST_TRY {
            UNSETTLED.set(UNSETTLED.get() - 1);
        }
        focused(session);
    }
    true
}
