use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_CLOAK, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::{s, w};

use crate::theme::{self, Backdrop};

pub fn cloak(window: HWND, on: bool) {
    set(window, DWMWA_CLOAK, &i32::from(on));
}

pub fn round(window: HWND) {
    set(window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
}

fn set<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    unsafe { DwmSetWindowAttribute(window, attribute, (&raw const *value).cast(), size_of::<T>() as u32) }.is_ok()
}

fn set_acrylic(window: HWND, on: bool) -> bool {
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        color: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Attribute {
        id: u32,
        data: *mut Accent,
        size: usize,
    }
    const ACCENT_POLICY: u32 = 19;
    const ACRYLIC: u32 = 4;
    const TINT: u32 = 0x9D1F_1F1F;
    let Some(set) = (unsafe {
        GetModuleHandleW(w!("user32.dll"))
            .ok()
            .and_then(|user32| GetProcAddress(user32, s!("SetWindowCompositionAttribute")))
    }) else {
        return false;
    };
    let set: unsafe extern "system" fn(HWND, *mut Attribute) -> i32 = unsafe { std::mem::transmute(set) };
    let (state, color) = if on { (ACRYLIC, TINT) } else { (0, 0) };
    let mut accent = Accent { state, flags: 2, color, animation: 0 };
    unsafe { set(window, &mut Attribute { id: ACCENT_POLICY, data: &mut accent, size: size_of::<Accent>() }) != 0 }
}

pub fn lay(window: HWND) -> Backdrop {
    let system = |kind| set::<DWM_SYSTEMBACKDROP_TYPE>(window, DWMWA_SYSTEMBACKDROP_TYPE, &kind);
    let light = theme::light();
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(!light));
    let backdrop = if !theme::transparency() {
        Backdrop::Nothing
    } else if !light && set_acrylic(window, true) {
        Backdrop::Dimmed
    } else if system(DWMSBT_TRANSIENTWINDOW) {
        Backdrop::Blur
    } else {
        Backdrop::Nothing
    };
    if backdrop != Backdrop::Dimmed {
        set_acrylic(window, false);
    }
    if backdrop != Backdrop::Blur {
        system(DWMSBT_NONE);
    }
    let all = if backdrop == Backdrop::Blur { -1 } else { 0 };
    let _ = unsafe {
        DwmExtendFrameIntoClientArea(
            window,
            &MARGINS { cxLeftWidth: all, cxRightWidth: all, cyTopHeight: all, cyBottomHeight: all },
        )
    };
    backdrop
}
