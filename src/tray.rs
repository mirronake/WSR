use std::sync::OnceLock;

use windows::Win32::Foundation::LPARAM;
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONHIDE, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NIN_SELECT, NINF_KEY,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW,
    LoadImageW, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, RegisterWindowMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenuEx, WM_CONTEXTMENU,
};
use windows::core::{HSTRING, Owned, PCSTR, PCWSTR, w};

use crate::lang::t;
use crate::settings::Setting;
use crate::{crash, theme, update, window};

const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

thread_local! { static ICON: HICON = icon(unsafe { GetSystemMetrics(SM_CXSMICON) }); }

pub fn icon(size: i32) -> HICON {
    unsafe {
        let own = GetModuleHandleW(None).and_then(|m| {
            LoadImageW(Some(m.into()), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
        });
        own.map(|h| HICON(h.0)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    }
}

fn data() -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window::window(),
        uID: 1,
        ..Default::default()
    }
}

fn write(to: &mut [u16], text: &str) {
    to.iter_mut().zip(text.encode_utf16().chain([0])).for_each(|(to, from)| *to = from);
}

pub fn add() {
    if Setting::Icon.on() {
        show();
    }
}

fn show() {
    let mut data = data();
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = window::WM_TRAY;
    data.hIcon = ICON.with(|&icon| icon);
    write(&mut data.szTip, t("WSR: поиск в меню «Пуск»", "WSR: Start menu search"));
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

pub fn tell_crash() {
    show();
    let mut data = data();
    data.uFlags = NIF_INFO | NIF_SHOWTIP;
    data.dwInfoFlags = NIIF_WARNING | NIIF_RESPECT_QUIET_TIME;
    write(&mut data.szInfoTitle, t("Работа WSR восстановлена после ошибки", "WSR has recovered from an error"));
    write(
        &mut data.szInfo,
        t(
            "Чтобы просмотреть и отправить отчёт, нажмите это уведомление.",
            "To review and send a report, select this notification.",
        ),
    );
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn remove() {
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data()) };
}

fn restore() {
    if !Setting::Icon.on() {
        remove();
    }
}

pub fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

#[derive(Clone, Copy)]
enum Command {
    Open,
    Toggle(Setting),
    CheckUpdate,
    Report,
    Quit,
}

type Entry = Option<(Command, &'static str, bool)>;

fn entries() -> Vec<Entry> {
    let hide = t(
        "Скрыть значок (восстанавливается в параметрах окна поиска)",
        "Hide icon (can be restored in the search window settings)",
    );
    let mut all = vec![Some((Command::Open, t("Открыть поиск", "Open search"), false)), None];
    all.extend(Setting::all().filter(|s| *s != Setting::Icon).map(|s| Some((Command::Toggle(s), s.title(), s.on()))));
    all.extend([Some((Command::Toggle(Setting::Icon), hide, false)), None]);
    if update::repository().is_some() {
        all.push(Some((Command::CheckUpdate, update::title(), false)));
        all.push(Some((Command::Report, crash::title(), false)));
    }
    all.push(Some((Command::Quit, t("Завершить работу WSR", "Exit WSR"), false)));
    all
}

fn choose(entries: &[Entry]) -> Option<Command> {
    dark_menus(!theme::light());
    let at = window::mouse().unwrap_or_default();
    unsafe {
        let _ = SetForegroundWindow(window::window());
        let menu = Owned::new(CreatePopupMenu().ok()?);
        for (i, entry) in entries.iter().enumerate() {
            let _ = match entry {
                Some((_, text, on)) => {
                    let checked = if *on { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(*menu, MF_STRING | checked, i + 1, &HSTRING::from(*text))
                }
                None => AppendMenuW(*menu, MF_SEPARATOR, 0, None),
            };
        }
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN;
        let picked = window::staying(|| TrackPopupMenuEx(*menu, flags.0, at.x, at.y, window::window(), None));
        let (command, ..) = entries.get(usize::try_from(picked.0).ok()?.checked_sub(1)?)?.as_ref()?;
        Some(*command)
    }
}

pub fn event(lparam: LPARAM) {
    match lparam.0 as u32 & 0xFFFF {
        NIN_BALLOONUSERCLICK => {
            restore();
            crash::report();
        }
        NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE => restore(),
        NIN_SELECT | NIN_KEYSELECT => window::post(window::WM_SHOW),
        WM_CONTEXTMENU => match choose(&entries()) {
            Some(Command::Open) => window::post(window::WM_SHOW),
            Some(Command::Toggle(Setting::Icon)) if !Setting::Icon.on() => remove(),
            Some(Command::Toggle(setting)) => setting.toggle(),
            Some(Command::CheckUpdate) => update::check(),
            Some(Command::Report) => crash::report(),
            Some(Command::Quit) => window::post(window::WM_EXIT),
            None => {}
        },
        _ => {}
    }
}

fn dark_menus(dark: bool) {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    unsafe {
        let Ok(uxtheme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let by_number = |n: usize| GetProcAddress(uxtheme, PCSTR(std::ptr::without_provenance(n)));
        if let (Some(set_mode), Some(flush)) = (by_number(SET_PREFERRED_APP_MODE), by_number(FLUSH_MENU_THEMES)) {
            let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: extern "system" fn() = std::mem::transmute(flush);
            set_mode(if dark { FORCE_DARK } else { FORCE_LIGHT });
            flush();
        }
    }
}
