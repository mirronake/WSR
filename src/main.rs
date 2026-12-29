#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

macro_rules! probe {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            eprintln!("[{:>8.1}] {}", $crate::since_start().as_secs_f64() * 1000.0, format!($($arg)*));
        }
    };
}

mod apps;
mod clipboard;
mod com;
mod crash;
mod dialog;
mod download;
mod edit;
mod everything;
mod foreign;
mod format;
mod gfx;
mod hook;
mod icons;
mod lang;
mod launch;
mod menu;
mod query;
mod reg;
mod settings;
mod setup;
mod speech;
mod start;
mod taskbar;
mod theme;
mod tray;
mod update;
mod view;
mod window;

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, FindWindowW, GetMessageW, MSG, TranslateMessage,
};
use windows::core::w;

fn since_start() -> Duration {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed()
}

fn has_flag(flag: &str) -> bool {
    std::env::args().any(|a| a == flag)
}

fn flag_value(flag: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != flag).nth(1)
}

fn main() {
    since_start();
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    crash::watch();
    if has_flag("--uninstall") {
        return setup::uninstall();
    }
    if setup::is_setup() {
        return setup::install();
    }
    let recovered = crash::recovered();
    let turn = unsafe { CreateMutexW(None, false, w!("Local\\WSR.Start")) };
    if let Ok(turn) = turn {
        unsafe { WaitForSingleObject(turn, 5000) };
    }
    let background = has_flag(settings::BACKGROUND);
    if let Ok(running) = unsafe { FindWindowW(window::CLASS, None) } {
        if !background {
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            window::tell(running, window::WM_SHOW, 0, 0);
        }
        return;
    }
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    window::create().expect("window");
    if let Ok(turn) = turn {
        let _ = unsafe { ReleaseMutex(turn) };
    }
    tray::add();
    if recovered && update::repository().is_some() {
        tray::tell_crash();
    }
    hook::watch();
    window::watch_updates();
    if !background {
        window::post(window::WM_SHOW);
    }
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
