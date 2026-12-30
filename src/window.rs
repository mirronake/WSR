use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, MONITOR_DEFAULTTONEAREST, MonitorFromRect, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GetProcessHeap, HEAP_FLAGS, HeapCompact};
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::System::Threading::{GetCurrentProcess, INFINITE, SetProcessWorkingSetSize};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{ActivateKeyboardLayout, HKL, KLF_ACTIVATE, VIRTUAL_KEY, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, Result, w};

use crate::everything::{self, Request, Trouble};
use crate::gfx::{self, Canvas};
use crate::hook::{self, Typed};
use crate::icons::Icons;
use crate::start::Anchor;
use crate::theme::Theme;
use crate::view::View;
use crate::{apps, speech, taskbar, tray, update};

mod actions;
mod backdrop;
mod front;
mod handle;
mod input;
mod place;

pub use handle::*;
pub use place::{SIZE, monitor_info, mouse};

thread_local! {
    static VIEW: RefCell<View> = RefCell::new(View::new());
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static REPLIES: RefCell<Vec<(u32, Option<everything::Reply>)>> = const { RefCell::new(Vec::new()) };
    static SESSION: Cell<u32> = const { Cell::new(0) };
    static STAYING: Cell<bool> = const { Cell::new(false) };
    static LAUNCHING: Cell<Option<u32>> = const { Cell::new(None) };
    static LAST_KEY: Cell<Option<Instant>> = const { Cell::new(None) };
}

static TYPED: Mutex<Vec<(u32, Typed)>> = Mutex::new(Vec::new());
static ANCHOR: Mutex<Option<Anchor>> = Mutex::new(None);

// A nested call does nothing, so Windows calls that send messages back must stay outside the closure.
fn view<R: Default>(f: impl FnOnce(&mut View) -> R) -> R {
    VIEW.with(|v| v.try_borrow_mut().map(|mut v| f(&mut v))).unwrap_or_default()
}

fn scale() -> f32 {
    view(|v| Some(v.scale)).unwrap_or(1.0)
}

fn usable() -> bool {
    visible() && LAUNCHING.get().is_none()
}

pub fn create() -> Result<()> {
    let window = unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(Error::from_win32());
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("WSR"),
            WS_POPUP | WS_THICKFRAME,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )?
    };
    const WM_COPYGLOBALDATA: u32 = 0x0049;
    for message in [WM_COPYDATA, WM_COPYGLOBALDATA, WM_TRAY, WM_SHOW, WM_EXIT, tray::taskbar_created()] {
        let _ = unsafe { ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None) };
    }
    handle::set(window);
    backdrop::round(window);
    apps::refresh();
    const WAIT_FOR_EVERYTHING: u32 = 30_000;
    timer(TIMER_WAKE, WAIT_FOR_EVERYTHING);
    Ok(())
}

pub fn watch_updates() {
    if update::possible() {
        timer(TIMER_UPDATE, update::FIRST);
    }
}

pub fn typed(session: u32, typed: Typed) {
    TYPED.lock().unwrap().push((session, typed));
    post(WM_TYPED);
}

pub fn open(session: u32, anchor: Anchor, layout: HKL) {
    *ANCHOR.lock().unwrap() = Some(anchor);
    tell(window(), WM_OPEN, session as usize, layout.0 as isize);
}

pub fn start_gone() {
    post(WM_FRONT);
}

fn show(session: u32, anchor: Option<Anchor>, layout: HKL) {
    let window = window();
    if LAUNCHING.get().is_some() {
        hide();
    }
    SESSION.set(session);
    if visible() {
        take_typed(true);
        if visible() {
            front::take();
        }
        return;
    }
    let (r, scale) = place::place(anchor);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let look = Theme::current(backdrop::lay(window));
    backdrop::cloak(window, true);
    CANVAS.set(Canvas::new(w, h, 96.0 * scale).inspect_err(|e| probe!("canvas: {e}")).ok());
    view(|v| {
        if v.scale != scale {
            v.icons = Icons::default();
        }
        (v.theme, v.scale, v.size) = (look, scale, (w as f32 / scale, h as f32 / scale));
    });
    probe!("canvas ready");
    blink();
    if !take_typed(false) {
        search();
    }
    taskbar::hold(window, unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) });
    stop(TIMER_TRIM);
    unsafe {
        if !layout.is_invalid() {
            let _ = ActivateKeyboardLayout(layout, KLF_ACTIVATE);
        }
        let _ = SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            w,
            h,
            SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        SendMessageW(window, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(-1)));
        let _ = UpdateWindow(window);
    }
    take_typed(true);
    if !visible() {
        return;
    }
    if LAUNCHING.get().is_none() {
        backdrop::cloak(window, false);
    }
    probe!("shown at {r:?}");
    front::start();
    apps::refresh();
}

fn hide() {
    if !visible() {
        return;
    }
    taskbar::release();
    let _ = unsafe { ShowWindow(window(), SW_HIDE) };
    [TIMER_CARET, TIMER_GLIDE, TIMER_RETRY, TIMER_FOCUS].into_iter().for_each(stop);
    timer(TIMER_TRIM, 3000);
    front::stop();
    LAUNCHING.set(None);
    CANVAS.set(None);
    TYPED.lock().unwrap().retain(|(session, _)| *session > SESSION.get());
    view(View::forget);
    gfx::forget();
    speech::forget();
    hook::closed(SESSION.get());
    probe!("hidden");
}

fn repaint() {
    let _ = unsafe { InvalidateRect(Some(window()), None, false) };
}

fn blink() {
    LAST_KEY.set(Some(Instant::now()));
    view(|v| v.caret_on = true);
    let period = unsafe { GetCaretBlinkTime() };
    if period != INFINITE && period != 0 {
        timer(TIMER_CARET, period);
    }
}

fn tick() {
    const BLINKS: Duration = Duration::from_secs(5);
    let idle = LAST_KEY.get().is_some_and(|at| at.elapsed() > BLINKS);
    view(|v| v.caret_on = idle || !v.caret_on);
    if idle {
        stop(TIMER_CARET);
    }
    repaint();
}

fn send(request: Option<Request>) {
    let Some(r) = request else { return };
    if let Err(trouble) = everything::send(window(), &r) {
        probe!("everything: {trouble:?}");
        let trouble = if trouble == Trouble::NotRunning && everything::wake() { Trouble::Loading } else { trouble };
        view(|v| v.fail(r.id, trouble));
        timer(TIMER_RETRY, if matches!(trouble, Trouble::NotRunning | Trouble::Loading) { 700 } else { 2000 });
        repaint();
    }
}

fn search() {
    let request = view(View::search);
    repaint();
    send(request);
}

fn send_more() {
    send(view(View::more));
}

fn retry() {
    if view(|v| v.menu_open()) {
        return;
    }
    stop(TIMER_RETRY);
    if view(|v| v.trouble.is_some()) {
        let request = view(View::again);
        repaint();
        send(request);
    }
}

fn take_reply(lparam: LPARAM) {
    let reply = everything::receive(lparam);
    REPLIES.with_borrow_mut(|q| q.push(reply));
    post(WM_REPLY);
}

fn show_replies() {
    for (id, reply) in REPLIES.take() {
        match reply {
            Some(reply) => send(view(|v| v.receive(id, reply))),
            None => view(|v| v.fail(id, Trouble::Silent)),
        }
    }
    if !view(|v| v.waiting) {
        repaint();
    }
    if let Some(how) = view(View::take_later) {
        actions::open(how);
    }
}

fn take_apps() {
    let Some(apps) = apps::loaded() else { return };
    probe!("apps: {}", apps.len());
    view(|v| v.set_apps(apps));
    repaint();
    if !visible() {
        timer(TIMER_TRIM, 1500);
    }
}

fn take_typed(keys: bool) -> bool {
    let next = || {
        if LAUNCHING.get().is_some() {
            return None;
        }
        let mut queue = TYPED.lock().unwrap();
        let at = queue.iter().position(|(session, _)| *session == SESSION.get())?;
        let ready = match queue[at].1 {
            Typed::Key(_) => keys,
            Typed::Replay(..) => in_front(),
            _ => true,
        };
        ready.then(|| queue.remove(at).1)
    };
    let mut changed = false;
    while let Some(typed) = next() {
        match typed {
            Typed::Text(text) => {
                view(|v| v.edit.insert(&text));
                changed = true;
            }
            Typed::Paste => changed |= input::paste(),
            Typed::Replay(vk, scan) => front::press(vk, scan),
            Typed::Key(vk) => {
                if changed {
                    search();
                    changed = false;
                }
                input::key(vk);
            }
        }
    }
    if changed {
        search();
    }
    changed
}

fn system<T>(what: SYSTEM_PARAMETERS_INFO_ACTION, value: &mut T) {
    let _ = unsafe { SystemParametersInfoW(what, 0, Some((&raw mut *value).cast()), Default::default()) };
}

fn animations() -> bool {
    let mut on = BOOL(1);
    system(SPI_GETCLIENTAREAANIMATION, &mut on);
    on.as_bool()
}

fn glide(smooth: bool) {
    if view(|v| v.glide(smooth)) {
        timer(TIMER_GLIDE, 10);
    } else {
        stop(TIMER_GLIDE);
    }
    repaint();
    send_more();
}

pub fn staying<R>(job: impl FnOnce() -> R) -> R {
    STAYING.set(true);
    let done = job();
    STAYING.set(false);
    if visible() && !in_front() {
        hide();
    }
    done
}

fn trim() {
    stop(TIMER_TRIM);
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            HeapCompact(heap, HEAP_FLAGS(0));
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn draw(canvas: &Canvas) {
    view(|v| canvas.frame(v.theme.base, |p| v.paint(p)));
}

fn paint(window: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(window, &mut ps) };
    CANVAS.with_borrow(|canvas| {
        if let Some(canvas) = canvas {
            draw(canvas);
            canvas.copy_to(dc);
        }
    });
    let _ = unsafe { EndPaint(window, &ps) };
    if view(View::follow) {
        repaint();
    }
}

unsafe extern "system" fn wndproc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    answer(window, msg, wparam, lparam).unwrap_or_else(|| unsafe { DefWindowProcW(window, msg, wparam, lparam) })
}

fn answer(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => {}
        WM_NCPAINT => {}
        // DWM turns the blur off for inactive windows.
        WM_NCACTIVATE => return Some(unsafe { DefWindowProcW(window, msg, WPARAM(1), LPARAM(-1)) }),
        WM_NCHITTEST => return Some(LRESULT(HTCLIENT as isize)),
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_PAINT => {
            paint(window);
            if visible() {
                speech::say(window, || view(|v| v.spoken()));
            }
        }
        WM_GETOBJECT => return speech::describe(window, wparam, lparam),
        WM_SETCURSOR if visible() => {
            input::cursor();
            return Some(LRESULT(1));
        }

        WM_OPEN => {
            let anchor = *ANCHOR.lock().unwrap();
            show(wparam.0 as u32, anchor, HKL(lparam.0 as *mut _));
        }
        WM_SHOW => show(SESSION.get(), None, HKL::default()),
        WM_TYPED if visible() => drop(take_typed(true)),
        WM_COPYDATA => {
            take_reply(lparam);
            return Some(LRESULT(1));
        }
        WM_REPLY => show_replies(),
        WM_ICON => repaint(),
        WM_APPS => take_apps(),
        WM_LAUNCHED if LAUNCHING.get() == Some(wparam.0 as u32) => hide(),
        WM_UPDATE => timer(TIMER_UPDATE, update::QUIET),
        WM_TRAY => tray::event(lparam),

        WM_FRONT if usable() && !in_front() => front::take(),
        WM_HOTKEY if wparam.0 == front::HOTKEY as usize => front::by_hotkey(usable(), scale()),
        WM_SETFOCUS => {
            front::focused(SESSION.get());
            post(WM_TYPED);
        }
        WM_ACTIVATE => {
            let deactivated = wparam.0 & 0xFFFF == WA_INACTIVE as usize;
            if deactivated && !STAYING.get() && usable() && front::lost() {
                hide();
            }
        }

        WM_TIMER => match wparam.0 {
            TIMER_CARET => tick(),
            TIMER_GLIDE => glide(true),
            TIMER_RETRY => retry(),
            TIMER_TRIM => trim(),
            TIMER_FOCUS => {
                if !front::check(SESSION.get()) {
                    hide();
                }
            }
            TIMER_WAKE => {
                stop(TIMER_WAKE);
                if !everything::running() {
                    everything::wake();
                }
            }
            TIMER_UPDATE => timer(TIMER_UPDATE, update::tick()),
            _ => {}
        },

        WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR if !usable() => {}
        WM_KEYDOWN => input::key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_SYSKEYDOWN => {
            let vk = VIRTUAL_KEY(wparam.0 as u16);
            input::key(vk);
            if vk != VK_RETURN {
                return None;
            }
        }
        WM_CHAR => input::character(wparam.0 as u16),
        WM_IME_STARTCOMPOSITION => {
            input::compose();
            return None;
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP if front::own_click() => {}
        WM_MOUSEMOVE => input::mouse_move(lparam, wparam.0 as u32 & MK_LBUTTON.0 != 0),
        WM_MOUSELEAVE => input::mouse_leave(),
        WM_LBUTTONDOWN => input::mouse_down(lparam),
        WM_LBUTTONUP => input::mouse_up(lparam),
        WM_RBUTTONUP => input::right_click(lparam),
        WM_MOUSEWHEEL => input::wheel((wparam.0 >> 16) as i16, lparam),

        WM_CLOSE => hide(),
        WM_EXIT => drop(unsafe { DestroyWindow(window) }),
        WM_DESTROY => {
            tray::remove();
            unsafe { PostQuitMessage(0) };
        }
        _ if msg == tray::taskbar_created() => tray::add(),
        _ => return None,
    }
    Some(LRESULT(0))
}
