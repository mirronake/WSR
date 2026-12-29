use std::sync::OnceLock;

use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::SystemServices::LANG_RUSSIAN;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};

pub fn primary(language: usize) -> u32 {
    language as u32 & 0x3FF
}

pub fn russian() -> bool {
    static RUSSIAN: OnceLock<bool> = OnceLock::new();
    *RUSSIAN.get_or_init(|| {
        let mut layouts = [HKL::default(); 32];
        let (ui, _) = unsafe { (GetUserDefaultUILanguage(), GetKeyboardLayoutList(Some(&mut layouts))) };
        primary(ui.into()) == LANG_RUSSIAN || layouts.iter().any(|l| primary(l.0 as usize) == LANG_RUSSIAN)
    })
}

pub fn t(ru: &'static str, en: &'static str) -> &'static str {
    if russian() { ru } else { en }
}
