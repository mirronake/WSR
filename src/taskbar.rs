use std::cell::Cell;
use std::os::windows::io::AsRawHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_OVER, BLENDFUNCTION, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, HDC,
    HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::GetThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWLP_HWNDPARENT, GetAncestor,
    GetWindow, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, IsWindowVisible, MSG,
    MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, SET_WINDOW_POS_FLAGS,
    SW_SHOWNA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WINDOW_EX_STYLE, WM_NULL, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::w;

use crate::window::{monitor_info, mouse};
use crate::{foreign, hook, reg};

struct Holder {
    stop: Arc<AtomicBool>,
    thread: u32,
}

thread_local! { static HOLDER: Cell<Option<Holder>> = const { Cell::new(None) }; }

pub fn on_the_left() -> bool {
    reg::number(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"), w!("TaskbarAl")) == Some(0)
}

pub fn hold(window: HWND, monitor: HMONITOR) {
    release();
    let Some(under) = full_screen(monitor, window) else { return };
    let Some(bar) = bar(monitor) else { return };
    let (stop, handles) = (Arc::new(AtomicBool::new(false)), [bar, under].map(|window| window.0 as isize));
    let stopped = stop.clone();
    let work = move || {
        let [bar, under] = handles.map(|window| HWND(window as *mut _));
        keep(bar, under, &stopped);
    };
    let Ok(thread) = thread::Builder::new().name("taskbar".into()).stack_size(128 * 1024).spawn(work) else { return };
    let thread = unsafe { GetThreadId(HANDLE(thread.as_raw_handle())) };
    HOLDER.set(Some(Holder { stop, thread }));
}

pub fn release() {
    if let Some(Holder { stop, thread }) = HOLDER.take() {
        stop.store(true, Ordering::Relaxed);
        let _ = unsafe { PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

fn bar(monitor: HMONITOR) -> Option<HWND> {
    [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")]
        .into_iter()
        .flat_map(foreign::windows)
        .find(|&bar| unsafe { MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) } == monitor)
}

fn full_screen(monitor: HMONITOR, ours: HWND) -> Option<HWND> {
    let all = monitor_info(monitor)?.rcMonitor;
    foreign::all().find(|&window| window != ours && covers(window, &all))
}

fn higher(one: HWND, other: HWND) -> bool {
    foreign::all().find(|&window| window == one || window == other) != Some(other)
}

fn covers(window: HWND, all: &RECT) -> bool {
    let full = |r: RECT| r.left <= all.left && r.top <= all.top && r.right >= all.right && r.bottom >= all.bottom;
    unsafe { IsWindowVisible(window) }.as_bool()
        && foreign::rect(window).is_some_and(full)
        && !has(window, WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
        && foreign::cloaked(window) != Some(true)
        && !["Progman", "WorkerW", "Windows.UI.Core.CoreWindow"].contains(&foreign::class(window).as_str())
}

fn has(window: HWND, style: WINDOW_EX_STYLE) -> bool {
    unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & style.0 != 0 }
}

fn top_at(point: POINT) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) }
}

// An owner always stays right below its window, which keeps the taskbar above a full-screen app.
fn keep(bar: HWND, under: HWND, stop: &AtomicBool) {
    let Some(at) = foreign::rect(bar) else { return };
    let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST;
    let created =
        unsafe { CreateWindowExW(style, w!("Static"), None, WS_POPUP, at.left, at.top, 1, 1, None, None, None, None) };
    let Ok(helper) = created else { return };
    let mut pictured = picture(helper, bar, &at);
    let _ = unsafe { ShowWindow(helper, SW_SHOWNA) };
    let start = Instant::now();
    let mut lifted = start;
    while !stop.load(Ordering::Relaxed) && unsafe { IsWindow(Some(helper)) }.as_bool() {
        if !on_top(helper, bar, under) {
            lifted = Instant::now();
        }
        if pictured && (lifted.elapsed() > Duration::from_millis(60) || start.elapsed() > Duration::from_millis(450)) {
            pictured = false;
            set_picture(helper, &at, None);
        }
        if start.elapsed() < Duration::from_millis(500) {
            thread::sleep(Duration::from_millis(1));
        } else {
            unsafe { MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT) };
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }
    let _ = unsafe { DestroyWindow(helper) };
    put_back(bar, under);
    probe!("taskbar: released");
}

fn put(window: HWND, after: HWND, flags: SET_WINDOW_POS_FLAGS) {
    let _ = unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | flags) };
}

fn on_top(helper: HWND, bar: HWND, under: HWND) -> bool {
    let owned = || unsafe { GetWindow(helper, GW_OWNER) }.ok() == Some(bar);
    if !owned() {
        unsafe { SetWindowLongPtrW(helper, GWLP_HWNDPARENT, bar.0 as isize) };
    }
    if !owned() {
        return false;
    }
    let done = higher(bar, under);
    if !done {
        for place in [HWND_NOTOPMOST, HWND_TOPMOST] {
            put(helper, place, SWP_NOACTIVATE);
        }
        probe!("taskbar: lifted, visible {}", higher(bar, under));
    }
    done
}

fn put_back(bar: HWND, under: HWND) {
    let clicked = hook::held(VK_LBUTTON) && mouse().is_some_and(|at| top_at(at) == bar);
    if !clicked && !has(bar, WS_EX_TOPMOST) {
        put(bar, under, SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

fn picture(helper: HWND, bar: HWND, at: &RECT) -> bool {
    if top_at(POINT { x: at.left + 8, y: at.bottom - 8 }) != bar {
        return false;
    }
    let (wide, high) = (at.right - at.left, at.bottom - at.top);
    unsafe {
        let screen = GetDC(None);
        let copy = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, wide, high);
        let old = SelectObject(copy, bitmap.into());
        let done = BitBlt(copy, 0, 0, wide, high, Some(screen), at.left, at.top, SRCCOPY).is_ok()
            && set_picture(helper, at, Some(copy));
        SelectObject(copy, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(copy);
        ReleaseDC(None, screen);
        done
    }
}

fn set_picture(helper: HWND, at: &RECT, picture: Option<HDC>) -> bool {
    let place = POINT { x: at.left, y: at.top };
    let (size, alpha) = match picture {
        Some(_) => (SIZE { cx: at.right - at.left, cy: at.bottom - at.top }, 255),
        None => (SIZE { cx: 1, cy: 1 }, 0),
    };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: alpha, ..Default::default() };
    unsafe {
        let empty = CreateCompatibleDC(None);
        let done = UpdateLayeredWindow(
            helper,
            None,
            Some(&place),
            Some(&size),
            Some(picture.unwrap_or(empty)),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = DeleteDC(empty);
        done.is_ok()
    }
}
