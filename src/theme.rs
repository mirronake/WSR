use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
use windows::core::{PCWSTR, w};

use crate::reg;

pub type Color = [f32; 4];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backdrop {
    Nothing,
    Blur,
    Dimmed,
}

#[derive(Clone, Copy, Default)]
pub struct Theme {
    pub light: bool,
    pub base: Color,
    pub body: Color,
    pub seam: Color,
    pub field: Color,
    pub field_edge: Color,
    pub hairline: Color,
    pub hover: Color,
    pub selected: Color,
    pub chip: Color,
    pub panel: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub on_accent: Color,
}

fn setting(name: PCWSTR) -> Option<bool> {
    reg::number(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), name).map(|n| n != 0)
}

pub fn transparency() -> bool {
    let mut power = SYSTEM_POWER_STATUS::default();
    let saving = unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1;
    setting(w!("EnableTransparency")).unwrap_or(true) && !saving && !high_contrast()
}

fn high_contrast() -> bool {
    let mut now = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let known = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, now.cbSize, Some((&raw mut now).cast()), Default::default())
    };
    known.is_ok() && now.dwFlags.contains(HCF_HIGHCONTRASTON)
}

pub fn text_scale() -> f32 {
    UISettings::new().and_then(|s| s.TextScaleFactor()).map_or(1.0, |v| (v as f32).clamp(1.0, 2.25))
}

pub fn light() -> bool {
    setting(w!("SystemUsesLightTheme")).unwrap_or(false)
}

fn brightness([r, g, b, _]: Color) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

impl Theme {
    pub fn current(backdrop: Backdrop) -> Self {
        if high_contrast() { Self::contrast() } else { Self::new(light(), backdrop) }
    }

    fn contrast() -> Self {
        let color = |index, a: f32| {
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, a]
        };
        let (window, text) = (color(COLOR_WINDOW, 1.0), color(COLOR_WINDOWTEXT, 1.0));
        Self {
            light: brightness(window) > 0.5,
            base: window,
            body: [0.0; 4],
            seam: text,
            field: window,
            field_edge: text,
            hairline: text,
            hover: color(COLOR_HIGHLIGHT, 0.18),
            selected: color(COLOR_HIGHLIGHT, 0.36),
            chip: color(COLOR_WINDOWTEXT, 0.12),
            panel: window,
            text,
            muted: text,
            accent: color(COLOR_HIGHLIGHT, 1.0),
            on_accent: color(COLOR_HIGHLIGHTTEXT, 1.0),
        }
    }

    pub fn new(light: bool, backdrop: Backdrop) -> Self {
        let kind = if light { UIColorType::AccentDark1 } else { UIColorType::AccentLight2 };
        let accent = UISettings::new().and_then(|s| s.GetColorValue(kind)).map_or([0.30, 0.76, 1.0, 1.0], |c| {
            [f32::from(c.R) / 255.0, f32::from(c.G) / 255.0, f32::from(c.B) / 255.0, 1.0]
        });
        let bright = brightness(accent) > 0.45;
        let ink = |a: f32| if light { [0.0, 0.0, 0.0, a] } else { [1.0, 1.0, 1.0, a] };
        let gray = |v: f32, a: f32| [v, v, v, a];
        Self {
            light,
            base: match (light, backdrop) {
                (true, Backdrop::Nothing) => gray(0.953, 1.0),
                (false, Backdrop::Nothing) => gray(0.125, 1.0),
                (true, _) => gray(0.978, 0.705),
                (false, Backdrop::Blur) => gray(0.105, 0.86),
                (false, Backdrop::Dimmed) => [0.0; 4],
            },
            body: gray(1.0, if light { 0.263 } else { 0.04 }),
            seam: gray(0.0, if light { 0.058 } else { 0.10 }),
            field: if light { gray(1.0, 1.0) } else { gray(0.118, 0.70) },
            field_edge: ink(if light { 0.15 } else { 0.093 }),
            hairline: ink(0.08),
            hover: ink(0.045),
            selected: ink(if light { 0.065 } else { 0.085 }),
            chip: ink(if light { 0.05 } else { 0.07 }),
            panel: match (light, backdrop) {
                (true, Backdrop::Nothing) => gray(0.985, 1.0),
                (false, Backdrop::Nothing) => gray(0.173, 1.0),
                (true, _) => gray(0.99, 0.83),
                (false, Backdrop::Blur) => gray(0.165, 0.88),
                (false, Backdrop::Dimmed) => gray(1.0, 0.055),
            },
            text: ink(if light { 0.90 } else { 1.0 }),
            muted: ink(if light { 0.62 } else { 0.66 }),
            accent,
            on_accent: if bright { [0.0, 0.0, 0.0, 0.92] } else { [1.0; 4] },
        }
    }
}
