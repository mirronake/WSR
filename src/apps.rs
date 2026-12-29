use std::cell::Cell;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::Result;

use crate::com::Com;
use crate::lang::t;
use crate::{query, window};

static LOADED: Mutex<Option<Vec<App>>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub id: String,
    keywords: &'static str,
}

impl App {
    pub fn is_setting(&self) -> bool {
        self.id.starts_with("ms-settings:")
    }

    pub fn kind(&self) -> &'static str {
        if self.is_setting() { t("Параметры", "Settings") } else { t("Приложение", "App") }
    }
}

pub fn refresh() {
    thread_local! { static LAST: Cell<Option<Instant>> = const { Cell::new(None) }; }
    const FRESH: Duration = Duration::from_secs(300);
    if LAST.get().is_some_and(|at| at.elapsed() < FRESH) {
        return;
    }
    LAST.set(Some(Instant::now()));
    thread::spawn(|| {
        let _com = Com::new();
        let apps = load();
        *LOADED.lock().unwrap() = Some(apps);
        window::post(window::WM_APPS);
    });
}

pub fn loaded() -> Option<Vec<App>> {
    LOADED.lock().unwrap().take()
}

fn load() -> Vec<App> {
    let mut list = installed().unwrap_or_default();
    list.extend(SETTINGS.iter().map(|&(ru, en, keywords, page)| App {
        name: t(ru, en).into(),
        id: format!("ms-settings:{page}"),
        keywords,
    }));
    list
}

fn installed() -> Result<Vec<App>> {
    let mut list = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut next = [None];
        while items.Next(&mut next, None).is_ok()
            && let Some(item) = next[0].take()
        {
            let (Ok(name), Ok(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let low = name.to_lowercase();
            if id.starts_with("http")
                || low.starts_with("uninstall")
                || low.starts_with("удалить ")
                || low.starts_with("деинсталл")
            {
                continue;
            }
            list.push(App { name, id: format!("shell:AppsFolder\\{id}"), keywords: "" });
        }
    }
    Ok(list)
}

fn text(item: &IShellItem, kind: SIGDN) -> Result<String> {
    unsafe {
        let raw = item.GetDisplayName(kind)?;
        let out = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(out?)
    }
}

pub fn find(list: &[App], text: &str, launches: impl Fn(&str) -> u32) -> Vec<usize> {
    let phrase = text.trim().to_lowercase();
    if phrase.is_empty() {
        return Vec::new();
    }
    let swapped = query::other_layout(&phrase);
    let mut found: Vec<(i32, usize, usize)> = Vec::new();
    for (i, app) in list.iter().enumerate() {
        let name = app.name.to_lowercase();
        let best = score(&name, app.keywords, &phrase)
            .max(swapped.as_deref().map_or(0, |s| score(&name, app.keywords, s) - 3));
        if best > 0 {
            let weight = if app.is_setting() { -12 } else { (launches(&app.id).min(10) * 2) as i32 };
            found.push((-(best + weight), app.name.chars().count(), i));
        }
    }
    found.sort_unstable();
    found.into_iter().map(|(_, _, i)| i).collect()
}

fn score(name: &str, keywords: &str, phrase: &str) -> i32 {
    let known = |word: &str| keywords.split(' ').any(|k| k.starts_with(word));
    let by_keywords = phrase.chars().count() >= 3 && phrase.split_whitespace().all(known);
    score_name(name, phrase).max(if by_keywords { 55 } else { 0 })
}

fn score_name(name: &str, phrase: &str) -> i32 {
    if name == phrase {
        return 100;
    }
    if name.starts_with(phrase) {
        return 90;
    }
    let parts: Vec<&str> =
        name.split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#').filter(|w| !w.is_empty()).collect();
    if parts.iter().any(|w| w.starts_with(phrase)) {
        return 78;
    }
    if phrase.split_whitespace().all(|q| parts.iter().any(|w| w.starts_with(q))) {
        return 72;
    }
    let initials: String = parts.iter().filter_map(|w| w.chars().next()).collect();
    let long = phrase.chars().count();
    if long >= 2 && initials.starts_with(phrase) {
        return 64;
    }
    if long >= 3 && name.contains(phrase) { 45 } else { 0 }
}

const SETTINGS: [(&str, &str, &str, &str); 44] = [
    (
        "Дисплей",
        "Display",
        "display экран монитор разрешение масштаб hdr яркость resolution scale brightness",
        "display",
    ),
    ("Ночной свет", "Night light", "night light синий", "nightlight"),
    ("Звук", "Sound", "sound громкость микрофон динамики volume microphone audio", "sound"),
    ("Микшер громкости", "Volume mixer", "volume mixer громкость", "apps-volume"),
    ("Уведомления", "Notifications", "notifications не беспокоить focus", "notifications"),
    ("Питание и батарея", "Power & battery", "power battery сон аккумулятор sleep energy", "powersleep"),
    ("Память устройства", "Storage", "storage диск место очистка disk space cleanup", "storagesense"),
    ("Многозадачность", "Multitasking", "multitasking snap прикрепление рабочие столы desktops", "multitasking"),
    ("Активация", "Activation", "activation лицензия ключ license", "activation"),
    ("Устранение неполадок", "Troubleshoot", "troubleshoot починить", "troubleshoot"),
    ("Восстановление", "Recovery", "recovery сброс reset", "recovery"),
    ("Удалённый рабочий стол", "Remote Desktop", "remote desktop rdp", "remotedesktop"),
    ("Буфер обмена", "Clipboard", "clipboard копирование история", "clipboard"),
    ("О системе", "About", "about имя компьютера версия windows характеристики specs rename", "about"),
    ("Bluetooth и устройства", "Bluetooth & devices", "bluetooth блютуз наушники устройства devices", "bluetooth"),
    ("Принтеры и сканеры", "Printers & scanners", "printers принтер сканер печать", "printers"),
    ("Мышь", "Mouse", "mouse курсор указатель скорость pointer", "mousetouchpad"),
    ("Сенсорная панель", "Touchpad", "touchpad тачпад", "devices-touchpad"),
    ("Автозапуск устройств", "AutoPlay", "autoplay флешка usb", "autoplay"),
    ("Сеть и интернет", "Network & internet", "network internet сеть интернет ip", "network"),
    ("Wi-Fi", "Wi-Fi", "wifi вайфай беспроводная wireless", "network-wifi"),
    ("Ethernet", "Ethernet", "ethernet кабель ip dns", "network-ethernet"),
    ("VPN", "VPN", "vpn впн", "network-vpn"),
    ("Прокси-сервер", "Proxy", "proxy прокси", "network-proxy"),
    ("Мобильный хот-спот", "Mobile hotspot", "hotspot раздача точка доступа", "network-mobilehotspot"),
    ("Фон рабочего стола", "Background", "background обои wallpaper фон", "personalization-background"),
    ("Цвета", "Colors", "colors тема тёмная светлая акцент dark light accent theme", "colors"),
    ("Темы", "Themes", "themes оформление", "themes"),
    ("Экран блокировки", "Lock screen", "lock screen заставка", "lockscreen"),
    ("Пуск", "Start", "start меню menu", "personalization-start"),
    ("Панель задач", "Taskbar", "taskbar трей tray", "taskbar"),
    ("Шрифты", "Fonts", "fonts шрифт", "fonts"),
    ("Установленные приложения", "Installed apps", "installed apps удалить программы uninstall remove", "appsfeatures"),
    ("Приложения по умолчанию", "Default apps", "default apps браузер browser", "defaultapps"),
    ("Автозагрузка", "Startup apps", "startup автозапуск запуск", "startupapps"),
    ("Дополнительные компоненты", "Optional features", "optional features компоненты", "optionalfeatures"),
    ("Учётная запись", "Your info", "account аккаунт профиль", "yourinfo"),
    ("Варианты входа", "Sign-in options", "sign-in пароль пин hello password pin", "signinoptions"),
    ("Дата и время", "Date & time", "date time часы часовой пояс clock timezone", "dateandtime"),
    (
        "Язык и регион",
        "Language & region",
        "language region язык раскладка клавиатура keyboard layout",
        "regionlanguage",
    ),
    ("Игровой режим", "Game Mode", "game mode игры", "gaming-gamemode"),
    ("Специальные возможности", "Accessibility", "accessibility экранная лупа magnifier narrator", "easeofaccess"),
    ("Конфиденциальность", "Privacy & security", "privacy security камера camera разрешения permissions", "privacy"),
    ("Центр обновления Windows", "Windows Update", "windows update обновление обновления апдейт", "windowsupdate"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<App> {
        names.iter().map(|n| App { name: (*n).into(), id: format!("shell:AppsFolder\\{n}"), keywords: "" }).collect()
    }

    fn best(names: &[&str], text: &str) -> Vec<String> {
        let list = list(names);
        find(&list, text, |_| 0).into_iter().map(|i| list[i].name.clone()).collect()
    }

    #[test]
    fn the_start_of_a_name_wins() {
        assert_eq!(best(&["Proton Pass", "Paint", "Copilot"], "p"), ["Paint", "Proton Pass"]);
        assert_eq!(best(&["Visual Studio Code", "Visual Studio Installer"], "vsc"), ["Visual Studio Code"]);
        assert_eq!(best(&["Visual Studio Code", "Codex"], "vis code"), ["Visual Studio Code"]);
    }

    #[test]
    fn the_wrong_layout_still_finds() {
        assert_eq!(best(&["OBS Studio", "Steam"], "щиы"), ["OBS Studio"]);
        assert_eq!(best(&["OBS Studio", "Steam"], "ыеуфь"), ["Steam"]);
    }

    #[test]
    fn what_is_opened_often_goes_up() {
        let list = list(&["Steam", "Steam Tools"]);
        assert_eq!(find(&list, "ste", |id| if id.ends_with("Tools") { 9 } else { 0 }), [1, 0]);
    }

    #[test]
    fn a_setting_is_found_by_its_other_name() {
        let list = [App {
            name: "Ночной свет".into(), id: "ms-settings:nightlight".into(), keywords: "night light"
        }];
        assert_eq!(find(&list, "night lig", |_| 0), [0]);
        assert!(find(&list, "night owl", |_| 0).is_empty());
    }
}
