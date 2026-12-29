use std::iter::{from_fn, successors};

use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GW_HWNDNEXT, GetClassNameW, GetTopWindow, GetWindow, GetWindowRect, GetWindowThreadProcessId,
};
use windows::core::{Owned, PCWSTR, PWSTR, Result};

pub fn windows(class: PCWSTR) -> impl Iterator<Item = HWND> {
    let mut last = None;
    from_fn(move || {
        last = Some(unsafe { FindWindowExW(None, last, class, None) }.ok()?);
        last
    })
}

pub fn all() -> impl Iterator<Item = HWND> {
    const MOST: usize = 5000;
    let next = |&window: &HWND| unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
    successors(unsafe { GetTopWindow(None) }.ok(), next).take(MOST)
}

pub fn class(window: HWND) -> String {
    let mut name = [0u16; 64];
    let n = unsafe { GetClassNameW(window, &mut name) } as usize;
    String::from_utf16_lossy(&name[..n])
}

pub fn rect(window: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(window, &mut r) }.ok().map(|()| r)
}

pub fn cloaked(window: HWND) -> Option<bool> {
    let mut cloaked = 0u32;
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) }
        .is_ok()
        .then_some(cloaked != 0)
}

fn process(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

fn open(process: u32) -> Result<Owned<HANDLE>> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).map(|process| Owned::new(process)) }
}

pub fn exe(window: HWND) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let process = open(process(window)).ok()?;
    unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

pub fn elevated(window: HWND) -> bool {
    let id = process(window);
    if id == 0 {
        return false;
    }
    let Ok(process) = open(id) else { return true };
    let ours = unsafe { GetCurrentProcess() };
    integrity(*process).is_none_or(|theirs| integrity(ours).is_some_and(|ours| theirs > ours))
}

fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = Owned::<HANDLE>::default();
    let mut label = [0u64; 16];
    let mut size = 0;
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut *token).ok()?;
        GetTokenInformation(
            *token,
            TokenIntegrityLevel,
            Some(label.as_mut_ptr().cast()),
            size_of_val(&label) as u32,
            &mut size,
        )
        .ok()?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}
