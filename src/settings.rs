use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::core::{PCWSTR, w};

use crate::lang::t;
use crate::{reg, tray, update};

pub const KEY: PCWSTR = w!("Software\\WSR");
const REPLACE_START: PCWSTR = w!("ReplaceStart");
const TRAY_ICON: PCWSTR = w!("TrayIcon");
const UPDATE: PCWSTR = w!("Update");

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NAME: PCWSTR = w!("WSR");
pub const BACKGROUND: &str = "--background";

static REPLACE: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(read(REPLACE_START)));

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Setting {
    Replace,
    Autostart,
    Icon,
    Update,
}

impl Setting {
    pub fn all() -> impl Iterator<Item = Setting> {
        [Self::Replace, Self::Autostart, Self::Icon, Self::Update]
            .into_iter()
            .filter(|&s| s != Self::Update || update::possible())
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Replace => t("Использовать WSR для поиска в меню «Пуск»", "Use WSR for Start menu search"),
            Self::Autostart => t("Запускать WSR при входе в систему", "Start WSR at sign-in"),
            Self::Icon => t("Показывать значок в области уведомлений", "Show icon in the notification area"),
            Self::Update => t("Устанавливать обновления автоматически", "Install updates automatically"),
        }
    }

    pub fn on(self) -> bool {
        match self {
            Self::Replace => replaces(),
            Self::Autostart => autostart(),
            Self::Icon => reg::number(KEY, TRAY_ICON) == Some(1),
            Self::Update => read(UPDATE),
        }
    }

    pub fn toggle(self) {
        let on = !self.on();
        match self {
            Self::Replace => {
                REPLACE.store(on, Ordering::Relaxed);
                write(REPLACE_START, on);
            }
            Self::Autostart => {
                let exe = std::env::current_exe().ok().filter(|_| on);
                set_autostart(exe.as_deref());
            }
            Self::Icon => {
                write(TRAY_ICON, on);
                if on { tray::add() } else { tray::remove() }
            }
            Self::Update => write(UPDATE, on),
        }
    }
}

fn read(name: PCWSTR) -> bool {
    reg::number(KEY, name) != Some(0)
}

fn write(name: PCWSTR, on: bool) {
    reg::set_number(KEY, name, u32::from(on));
}

pub fn replaces() -> bool {
    REPLACE.load(Ordering::Relaxed)
}

fn autostart() -> bool {
    let off = reg::bytes::<12>(APPROVED, NAME).is_some_and(|state| state[0] & 1 == 1);
    !off && reg::text(HKEY_CURRENT_USER, RUN, NAME).is_some()
}

pub fn set_autostart(exe: Option<&Path>) {
    reg::remove(APPROVED, NAME);
    match exe {
        Some(exe) => reg::set_text(RUN, NAME, &format!("\"{}\" {BACKGROUND}", exe.display())),
        None => reg::remove(RUN, NAME),
    }
}
