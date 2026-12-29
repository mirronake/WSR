use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::w;

use crate::foreign;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Host {
    Start,
    Search,
}

fn host(window: HWND) -> Option<Host> {
    if foreign::class(window) != "Windows.UI.Core.CoreWindow" {
        return None;
    }
    match foreign::exe(window)?.to_lowercase().rsplit('\\').next()? {
        "startmenuexperiencehost.exe" => Some(Host::Start),
        "searchhost.exe" => Some(Host::Search),
        _ => None,
    }
}

fn find(which: Host) -> Option<HWND> {
    foreign::windows(w!("Windows.UI.Core.CoreWindow")).find(|&window| host(window) == Some(which))
}

fn visible(which: Host) -> bool {
    find(which).and_then(foreign::cloaked) == Some(false)
}

pub fn owns(window: HWND) -> bool {
    host(window).is_some()
}

fn in_front() -> bool {
    owns(unsafe { GetForegroundWindow() })
}

pub fn shown() -> bool {
    visible(Host::Start) || visible(Host::Search)
}

pub fn open() -> bool {
    in_front() && shown()
}

pub fn only_search() -> bool {
    in_front() && visible(Host::Search) && !visible(Host::Start)
}

#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub search: Option<RECT>,
    pub front: RECT,
}

pub fn anchor(front: HWND) -> Anchor {
    let place = |which| find(which).and_then(foreign::rect);
    let open = if only_search() { Host::Search } else { Host::Start };
    Anchor {
        search: place(Host::Search).filter(|r| r.right - r.left > 200 && r.bottom - r.top > 200),
        front: place(open).or_else(|| foreign::rect(front)).unwrap_or_default(),
    }
}
