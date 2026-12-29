use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{LANG_CHINESE, LANG_JAPANESE, LANG_KOREAN};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, KillTimer, MSG,
    OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_KEYDOWN, WM_SYSKEYDOWN, WM_TIMER,
};

use crate::{edit, foreign, lang, settings, start, window};

pub const OWN: usize = 0x57_53_52;

pub enum Typed {
    Text(String),
    Key(VIRTUAL_KEY),
    Replay(VIRTUAL_KEY, u16),
    Paste,
}

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static TAKEN: RefCell<[bool; 256]> = const { RefCell::new([false; 256]) };
    static OPENING: Cell<Option<Instant>> = const { Cell::new(None) };
    static SESSION: Cell<u32> = const { Cell::new(0) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

static THREAD: AtomicU32 = AtomicU32::new(0);
const CLOSED: u32 = WM_APP;
const FOCUSED: u32 = WM_APP + 1;
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);

fn opening() -> bool {
    const LIMIT: Duration = Duration::from_millis(1200);
    OPENING.get().is_some_and(|since| since.elapsed() < LIMIT)
}

fn begin() -> u32 {
    OPENING.set(Some(Instant::now()));
    SESSION.set(SESSION.get() + 1);
    SESSION.get()
}

pub fn watch() {
    std::thread::Builder::new().name("keys".into()).stack_size(256 * 1024).spawn(work).expect("keyboard thread");
}

fn work() {
    let mut msg = MSG::default();
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        PREVIOUS.store(GetForegroundWindow().0 as isize, Ordering::Release);
        listen();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_TIMER if msg.wParam.0 == TIMER.get() => {
                    let _ = KillTimer(None, TIMER.replace(0));
                    check();
                }
                CLOSED | FOCUSED => answered(msg.message, msg.wParam.0 as u32),
                _ => drop(DispatchMessageW(&msg)),
            }
        }
    }
}

fn listen() {
    for (from, to) in
        [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)]
    {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hook = unsafe { SetWinEventHook(from, to, None, Some(event), 0, 0, flags) };
        probe!("listening {from:#x}: {}", !hook.is_invalid());
    }
}

fn tell(message: u32, session: u32) {
    let _ = unsafe { PostThreadMessageW(THREAD.load(Ordering::Acquire), message, WPARAM(session as usize), LPARAM(0)) };
}

pub fn closed(session: u32) {
    tell(CLOSED, session);
}

pub fn focused(session: u32) {
    tell(FOCUSED, session);
}

fn answered(message: u32, session: u32) {
    if opening() && session != SESSION.get() {
        return;
    }
    OPENING.set(None);
    if message == FOCUSED || !start::open() {
        remove();
    }
}

fn check_in(ms: u32) {
    TIMER.set(unsafe { SetTimer(None, TIMER.get(), ms, None) });
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, kind: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    let (activated, start) = (kind == EVENT_SYSTEM_FOREGROUND, start::owns(window));
    if activated && !start {
        PREVIOUS.store(window.0 as isize, Ordering::Release);
    }
    if !settings::replaces() {
        return remove();
    }
    if !activated && !start {
        return;
    }
    probe!("window event {kind:#x}, start {start}");
    if start && (activated || start::open()) {
        install();
        if activated {
            check_in(500);
        }
    } else if opening() {
        window::start_gone();
    } else {
        remove();
    }
    if HOOK.get().is_some() && !opening() && start::only_search() {
        check_in(30);
    }
}

pub fn previous_elevated() -> bool {
    foreign::elevated(HWND(PREVIOUS.load(Ordering::Acquire) as *mut _))
}

// On an empty desktop Start stays the foreground window after closing and no event arrives, so visibility decides.
fn check() {
    if opening() {
        return;
    }
    if !start::open() {
        return remove();
    }
    if settings::replaces() && start::only_search() {
        probe!("search is open on its own");
        let front = unsafe { GetForegroundWindow() };
        window::open(begin(), start::anchor(front), layout(front));
    }
}

fn install() {
    if HOOK.get().is_some() {
        return;
    }
    TAKEN.set([false; 256]);
    let hook = unsafe {
        GetModuleHandleW(None).and_then(|m| SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(m.into()), 0))
    };
    probe!("hook on: {}", hook.is_ok());
    HOOK.set(hook.ok());
}

fn remove() {
    if let Some(hook) = HOOK.take() {
        let _ = unsafe { UnhookWindowsHookEx(hook) };
        probe!("hook off");
    }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { *(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if key.dwExtraInfo != OWN {
            let theirs = unsafe { CallNextHookEx(None, code, wparam, lparam) };
            let ours = theirs.0 == 0 && take(VIRTUAL_KEY(key.vkCode as u16), key.scanCode as u16, down);
            return if ours { LRESULT(1) } else { theirs };
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

fn take(vk: VIRTUAL_KEY, scan: u16, down: bool) -> bool {
    let slot = usize::from(vk.0 & 0xFF);
    if !down {
        return TAKEN.with_borrow_mut(|t| std::mem::take(&mut t[slot]));
    }
    let front = unsafe { GetForegroundWindow() };
    let opening = opening();
    if !opening && !start::owns(front) {
        return false;
    }
    let (ctrl, alt) = (held(VK_CONTROL), held(VK_MENU));
    if held(VK_LWIN) || held(VK_RWIN) || (alt && !ctrl) {
        return false;
    }
    let layout = layout(front);
    let typed = if ctrl && !alt {
        // Closing Start with Esc while Ctrl and Shift are held would open Task Manager.
        if vk != VK_V || held(VK_SHIFT) {
            return false;
        }
        Typed::Paste
    } else {
        match character(vk, scan, ctrl && alt, layout) {
            Some(text) if text == " " && !opening => return false,
            None if !opening || is_modifier(vk) => return false,
            _ if composes(layout) && vk != VK_PACKET => Typed::Replay(vk, scan),
            Some(text) => Typed::Text(text),
            None => Typed::Key(vk),
        }
    };
    TAKEN.with_borrow_mut(|t| t[slot] = true);
    if opening {
        window::typed(SESSION.get(), typed);
    } else {
        let session = begin();
        window::typed(session, typed);
        window::open(session, start::anchor(front), layout);
    }
    true
}

fn is_modifier(vk: VIRTUAL_KEY) -> bool {
    const KEYS: [VIRTUAL_KEY; 9] =
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_APPS, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL];
    const SIDES: [VIRTUAL_KEY; 6] = [VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU];
    KEYS.contains(&vk) || SIDES.contains(&vk)
}

fn composes(layout: HKL) -> bool {
    [LANG_CHINESE, LANG_JAPANESE, LANG_KOREAN].contains(&lang::primary(layout.0 as usize))
}

fn character(vk: VIRTUAL_KEY, scan: u16, altgr: bool, layout: HKL) -> Option<String> {
    if vk == VK_PACKET {
        return edit::glue(scan);
    }
    let mut state = [0u8; 256];
    if held(VK_SHIFT) {
        state[VK_SHIFT.0 as usize] = 0x80;
    }
    if unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0 {
        state[VK_CAPITAL.0 as usize] = 1;
    }
    if altgr {
        state[VK_CONTROL.0 as usize] = 0x80;
        state[VK_MENU.0 as usize] = 0x80;
    }
    let mut buf = [0u16; 8];
    const KEEP_STATE: u32 = 4;
    let n = unsafe { ToUnicodeEx(u32::from(vk.0), u32::from(scan), &state, &mut buf, KEEP_STATE, Some(layout)) };
    let text = String::from_utf16(buf.get(..usize::try_from(n).ok()?)?).ok()?;
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn layout(window: HWND) -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(window, None)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_sent_by_a_program_is_taken_as_is() {
        let sent = |unit| character(VK_PACKET, unit, false, HKL::default());
        assert_eq!(sent(0x0436).as_deref(), Some("ж"));
        let pair: Vec<u16> = "🔍".encode_utf16().collect();
        assert_eq!((sent(pair[0]).as_deref(), sent(pair[1]).as_deref()), (Some(""), Some("🔍")));
        assert_eq!(sent(0x0D), None);
    }

    #[test]
    fn knows_layouts_that_compose_words() {
        let layout = |id: usize| composes(HKL(id as *mut _));
        assert!(layout(0x0804_0804) && layout(0xE001_0411) && layout(0x0412_0412));
        assert!(!layout(0x0409_0409) && !layout(0x0419_0419) && !layout(0xF0A8_0422));
    }
}
