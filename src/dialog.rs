use std::process;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOG_FLAGS, TASKDIALOG_NOTIFICATIONS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_ERROR_ICON,
    TDCBF_CANCEL_BUTTON, TDCBF_CLOSE_BUTTON, TDF_CALLBACK_TIMER, TDF_SHOW_MARQUEE_PROGRESS_BAR, TDF_USE_HICON_MAIN,
    TDF_VERIFICATION_FLAG_CHECKED, TDM_CLICK_BUTTON, TDM_SET_PROGRESS_BAR_MARQUEE, TDN_CREATED, TDN_TIMER,
    TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, SendMessageW};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, w};

use crate::com::Com;
use crate::{setup, tray};

const YES: i32 = 100;

pub fn tell(title: &str, text: &str) {
    ask(title, text, None, None, false);
}

pub fn warn(title: &str, text: &str) {
    ask(title, text, None, None, true);
}

pub fn fail(title: &str, text: &str) -> ! {
    warn(title, text);
    process::exit(1)
}

pub fn agree(title: &str, text: &str, yes: &str) -> bool {
    ask(title, text, Some(yes), None, false).is_some()
}

pub fn offer(title: &str, text: &str, yes: &str, check: (&str, bool)) -> Option<bool> {
    ask(title, text, Some(yes), Some(check), false)
}

fn quiet() -> bool {
    setup::updating() || crate::has_flag("--quiet")
}

fn frame(title: &HSTRING, text: &HSTRING, error: bool, flags: TASKDIALOG_FLAGS) -> TASKDIALOGCONFIG {
    TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: if error { flags } else { flags | TDF_USE_HICON_MAIN },
        pszWindowTitle: w!("WSR"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        Anonymous1: if error {
            TASKDIALOGCONFIG_0 { pszMainIcon: TD_ERROR_ICON }
        } else {
            TASKDIALOGCONFIG_0 { hMainIcon: tray::icon(48) }
        },
        ..Default::default()
    }
}

fn ask(title: &str, text: &str, yes: Option<&str>, check: Option<(&str, bool)>, error: bool) -> Option<bool> {
    let (check_text, on) = check.unwrap_or_default();
    if quiet() {
        return Some(on);
    }
    let [title, text, check_text] = [title, text, check_text].map(HSTRING::from);
    let yes = yes.map(HSTRING::from);
    let buttons: Vec<TASKDIALOG_BUTTON> =
        yes.iter().map(|y| TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: PCWSTR(y.as_ptr()) }).collect();
    let flags = if on { TDF_VERIFICATION_FLAG_CHECKED } else { Default::default() };
    let config = TASKDIALOGCONFIG {
        dwCommonButtons: if yes.is_some() { TDCBF_CANCEL_BUTTON } else { TDCBF_CLOSE_BUTTON },
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        pszVerificationText: if check.is_some() { PCWSTR(check_text.as_ptr()) } else { PCWSTR::null() },
        ..frame(&title, &text, error, flags)
    };
    let (mut picked, mut checked) = (0, BOOL(0));
    let _ = unsafe { TaskDialogIndirect(&config, Some(&mut picked), None, Some(&mut checked)) };
    (picked == YES).then(|| checked.as_bool())
}

pub fn progress<T: Send + 'static>(title: &str, text: &str, job: fn() -> T) -> Option<T> {
    if quiet() {
        return Some(job());
    }
    let work = thread::spawn(move || {
        let _com = Com::new();
        job()
    });
    let [title, text] = [title, text].map(HSTRING::from);
    let config = TASKDIALOGCONFIG {
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pfCallback: Some(tick::<T>),
        lpCallbackData: (&raw const work) as isize,
        ..frame(&title, &text, false, TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER)
    };
    let _ = unsafe { TaskDialogIndirect(&config, None, None, None) };
    if work.is_finished() { work.join().ok() } else { None }
}

unsafe extern "system" fn tick<T>(
    window: HWND,
    message: TASKDIALOG_NOTIFICATIONS,
    _: WPARAM,
    _: LPARAM,
    work: isize,
) -> HRESULT {
    let work = unsafe { &*(work as *const JoinHandle<T>) };
    let send = |message: i32, wparam: usize| {
        unsafe { SendMessageW(window, message as u32, Some(WPARAM(wparam)), Some(LPARAM(0))) };
    };
    if message == TDN_CREATED {
        send(TDM_SET_PROGRESS_BAR_MARQUEE.0, 1);
    } else if message == TDN_TIMER && work.is_finished() {
        send(TDM_CLICK_BUTTON.0, IDCANCEL.0 as usize);
    }
    S_OK
}
