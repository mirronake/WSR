use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, UNIX_EPOCH};
use std::{env, fs, io, process, thread};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RegDeleteTreeW};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    IShellLinkW, IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_HIDE};
use windows::core::{HSTRING, Interface, Owned, PCWSTR, w};

use crate::dialog::{Look, Page, Token};
use crate::download::{Result, fetch};
use crate::lang::t;
use crate::settings::Setting;
use crate::{dialog, everything, reg, settings, update, window};

const NAME: &str = "WSR";
const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\WSR");
const WINDOWS_11: u32 = 22000;
// voidtools.com is the official source, but some providers cut it off, so the mirror goes first.
const EVERYTHING_URLS: [&str; 2] = [
    concat!(
        env!("CARGO_PKG_REPOSITORY"),
        "/releases/download/everything-1.4.1.1032/Everything-1.4.1.1032.x64-Setup.exe"
    ),
    "https://www.voidtools.com/Everything-1.4.1.1032.x64-Setup.exe",
];
const EVERYTHING_SHA256: &str = "c42efad041d4c0bb4d4ac97ae7cbe89f153ec1fe078772392e749c7f5d5282d3";

pub const UPDATE: &str = "--update";
pub const SHOW: &str = "--show";

pub fn updating() -> bool {
    crate::has_flag(UPDATE)
}

pub fn is_setup() -> bool {
    env::current_exe().is_ok_and(|exe| {
        exe.file_stem().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with("wsr-setup"))
    })
}

fn folder(variable: &str, rest: &str) -> Option<PathBuf> {
    env::var_os(variable).map(|root| Path::new(&root).join(rest))
}

pub fn data(name: &str) -> Option<PathBuf> {
    Some(folder("LOCALAPPDATA", NAME)?.join(name))
}

fn installed() -> Option<PathBuf> {
    folder("LOCALAPPDATA", "Programs\\WSR\\WSR.exe")
}

fn shortcut() -> Option<PathBuf> {
    folder("APPDATA", "Microsoft\\Windows\\Start Menu\\Programs\\WSR.lnk")
}

pub fn install() {
    if windows_build() < WINDOWS_11 {
        dialog::fail(
            t("Требуется Windows 11", "Windows 11 is required"),
            t(
                "WSR заменяет поиск в меню «Пуск» Windows 11. Более ранние версии Windows не поддерживаются.",
                "WSR replaces the search in the Windows 11 Start menu. Earlier versions of Windows are not supported.",
            ),
        );
    }
    let missing = !updating() && everything::exe().is_none();
    let text = if missing {
        t(
            "WSR заменяет стандартный поиск в меню «Пуск». Для поиска файлов используется программа Everything.\n\nПрограмма Everything на этом компьютере не установлена. Её официальный установщик (2 МБ) будет загружен и запущен автоматически. Потребуется подтвердить запрос контроля учётных записей.",
            "WSR replaces the standard Start menu search. Files are searched with Everything.\n\nEverything is not installed on this computer. Its official installer (2 MB) will be downloaded and run automatically. You will need to confirm a User Account Control prompt.",
        )
    } else {
        t(
            "WSR заменяет стандартный поиск в меню «Пуск». Для поиска файлов используется установленная программа Everything.",
            "WSR replaces the standard Start menu search. Files are searched with Everything, which is already installed.",
        )
    };
    let old = installed().filter(|exe| exe.is_file());
    let (title, yes, done) = if old.is_some() {
        (t("Обновление WSR", "WSR Update"), t("Обновить", "Update"), t("Обновление завершено", "Update complete"))
    } else {
        (t("Установка WSR", "WSR Setup"), t("Установить", "Install"), t("Установка завершена", "Setup complete"))
    };
    let ask =
        Page::new(title, text).button(yes).check(Setting::Autostart.title(), old.is_none() || Setting::Autostart.on());
    let wait = Page::new(title, t("Выполняется установка.", "Installing."));
    let answer = dialog::run((!updating()).then_some(ask), wait, move |checked, token| {
        let trouble = if missing { install_everything(token).err() } else { None };
        if !token.commit() {
            return Page::new("", "");
        }
        match deploy(if updating() { Setting::Autostart.on() } else { checked }) {
            Ok(exe) => {
                start(&exe);
                match trouble {
                    None if updating() => Page::new(done, &update::installed()),
                    None => Page::new(
                        done,
                        t(
                            "Чтобы начать поиск, нажмите клавишу Windows и введите запрос.\n\nПараметры WSR доступны по кнопке с шестерёнкой в окне поиска.",
                            "To search, press the Windows key and type your query.\n\nWSR settings are available from the gear button in the search window.",
                        ),
                    ),
                    Some(why) => {
                        let note = t(
                            "Поиск приложений и параметров уже доступен, а программу Everything можно установить позднее из окна поиска WSR.",
                            "Apps and settings are already searchable, and Everything can be installed later from the WSR search window.",
                        );
                        Page::new(
                            t("WSR установлена без Everything", "WSR is installed without Everything"),
                            &format!("{why}\n\n{note}"),
                        )
                        .look(Look::Warning)
                    }
                }
            }
            Err(why) => {
                if let Some(old) = old {
                    start(&old);
                }
                Page::new(t("Не удалось установить WSR", "WSR could not be installed"), &why.to_string())
                    .look(Look::Error)
            }
        }
    });
    if answer.failed {
        process::exit(1);
    }
}

fn admin() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

fn start(exe: &Path) {
    let through_explorer = data("start.lnk")
        .filter(|link| admin() && !updating() && make_shortcut(exe, settings::BACKGROUND, link).is_ok());
    let _ = if let Some(link) = through_explorer {
        Command::new("explorer.exe").arg(link).spawn()
    } else {
        Command::new(exe).arg(settings::BACKGROUND).spawn()
    };
}

pub fn windows_build() -> u32 {
    let number =
        reg::text(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), w!("CurrentBuildNumber"));
    number.and_then(|n| n.parse().ok()).unwrap_or(u32::MAX)
}

fn retry(mut action: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let result = action();
        if result.is_ok() || Instant::now() > end {
            return result;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

fn deploy(autostart: bool) -> Result<PathBuf> {
    let exe = installed().ok_or("LOCALAPPDATA")?;
    let dir = exe.parent().ok_or("LOCALAPPDATA")?;
    quit_running();
    fs::create_dir_all(dir)?;
    let new = exe.with_extension("new");
    // fs::copy would carry over the "downloaded from the internet" mark.
    fs::write(&new, fs::read(env::current_exe()?)?)?;
    if let Err(why) = retry(|| fs::rename(&new, &exe)) {
        let _ = fs::remove_file(&new);
        return Err(why.into());
    }
    let text = |name, value: &str| reg::set_text(UNINSTALL, name, value);
    let number = |name, value| reg::set_number(UNINSTALL, name, value);
    text(w!("DisplayName"), NAME);
    text(w!("DisplayVersion"), env!("CARGO_PKG_VERSION"));
    text(w!("Publisher"), env!("CARGO_PKG_AUTHORS"));
    text(w!("Comments"), env!("CARGO_PKG_DESCRIPTION"));
    if let Some(repository) = update::repository() {
        text(w!("URLInfoAbout"), repository);
        text(w!("HelpLink"), &format!("{repository}/issues"));
        text(w!("URLUpdateInfo"), &format!("{repository}/releases"));
    }
    text(w!("DisplayIcon"), &exe.display().to_string());
    text(w!("InstallLocation"), &dir.display().to_string());
    text(w!("UninstallString"), &format!("\"{}\" --uninstall", exe.display()));
    text(w!("QuietUninstallString"), &format!("\"{}\" --uninstall --quiet", exe.display()));
    number(w!("EstimatedSize"), fs::metadata(&exe).map_or(0, |m| (m.len() / 1024) as u32));
    number(w!("NoModify"), 1);
    number(w!("NoRepair"), 1);
    settings::set_autostart(autostart.then_some(&exe));
    if let Some(link) = shortcut().filter(|link| !updating() || link.exists()) {
        make_shortcut(&exe, "", &link)?;
    }
    Ok(exe)
}

pub fn uninstall() {
    let text = t(
        "Стандартный поиск в меню «Пуск» будет восстановлен. Программа Everything останется на компьютере, при необходимости её можно удалить отдельно.",
        "The standard Start menu search will be restored. Everything will remain on this computer and can be removed separately.",
    );
    let ask = Page::new(t("Удаление WSR", "Uninstall WSR"), text).button(t("Удалить", "Uninstall"));
    if !dialog::show(&ask) {
        return;
    }
    quit_running();
    settings::set_autostart(None);
    let _ = shortcut().map(fs::remove_file);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, settings::KEY);
    }
    let _ = folder("LOCALAPPDATA", NAME).map(fs::remove_dir_all);
    let Some(exe) = installed() else { return };
    let Some(dir) = exe.parent() else { return };
    if env::current_exe().is_ok_and(|me| me.parent() == Some(dir))
        && let Some(cmd) = folder("SystemRoot", "System32\\cmd.exe")
    {
        let line = format!("/d /c \"ping -n 3 127.0.0.1 >nul & del \"{}\" & rd \"{}\"\"", exe.display(), dir.display());
        let _ = Command::new(cmd).raw_arg(line).current_dir(env::temp_dir()).creation_flags(CREATE_NO_WINDOW.0).spawn();
    } else {
        if exe.is_file() {
            let _ = retry(|| fs::remove_file(&exe));
        }
        let _ = fs::remove_dir(dir);
    }
}

fn quit_running() {
    let end = Instant::now() + Duration::from_secs(5);
    while let Ok(found) = unsafe { FindWindowW(window::CLASS, None) } {
        window::tell(found, window::WM_EXIT, 0, 0);
        if Instant::now() > end {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn make_shortcut(exe: &Path, arguments: &str, link: &Path) -> windows::core::Result<()> {
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(exe))?;
        shell.SetArguments(&HSTRING::from(arguments))?;
        shell.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
    }
}

pub fn offer_everything() {
    dialog::alone(|| {
        let ask = Page::new(
            t("Программа Everything не установлена", "Everything is not installed"),
            t(
                "Официальный установщик Everything (2 МБ) будет загружен и запущен автоматически. Потребуется подтвердить запрос контроля учётных записей.",
                "The official Everything installer (2 MB) will be downloaded and run automatically. You will need to confirm a User Account Control prompt.",
            ),
        )
        .button(t("Установить", "Install"));
        let wait = Page::new(
            t("Установка Everything", "Installing Everything"),
            t("Выполняется загрузка и установка.", "Downloading and installing."),
        );
        dialog::run(Some(ask), wait, |_, token| match install_everything(token) {
            Ok(()) => Page::new(
                t("Программа Everything установлена", "Everything is installed"),
                t("Поиск файлов в WSR теперь доступен.", "File search in WSR is now available."),
            ),
            Err(why) => {
                Page::new(t("Не удалось установить Everything", "Everything could not be installed"), &why.to_string())
                    .look(Look::Error)
            }
        });
    });
}

fn install_everything(token: &Token) -> Result<()> {
    let stamp = UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("wsr-{}-{stamp}", process::id()));
    fs::create_dir(&dir)?;
    let result = fetch_and_run(&dir.join("Everything-Setup.exe"), token);
    let _ = fs::remove_dir_all(&dir);
    result
}

fn fetch_and_run(file: &Path, token: &Token) -> Result<()> {
    let _guard = fetch(&EVERYTHING_URLS, file, EVERYTHING_SHA256).map_err(|why| {
        format!("{} {why}", t("Не удалось загрузить программу Everything.", "Everything could not be downloaded."))
    })?;
    if !token.commit() {
        return Ok(());
    }
    let config = everything::config().filter(|config| !config.exists());
    run_installer(file)?;
    if let Some(config) = config {
        let _ = everything::hide_icon(&config);
    }
    let exe = everything::exe().ok_or(t(
        "Программа установки Everything завершила работу, но программа не обнаружена.",
        "The Everything installer finished, but the program was not found.",
    ))?;
    if !admin() || !is_setup() {
        everything::start(&exe);
    }
    Ok(())
}

fn run_installer(file: &Path) -> Result<()> {
    let file = HSTRING::from(file);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: w!("/S"),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| {
            t(
                "Не получено разрешение на установку программы Everything.",
                "Permission to install Everything was not granted.",
            )
        })?;
        let process = Owned::new(info.hProcess);
        WaitForSingleObject(*process, INFINITE);
        let mut code = 0;
        let _ = GetExitCodeProcess(*process, &mut code);
        if code == 0 {
            Ok(())
        } else {
            let text = t(
                "Программа установки Everything завершилась с кодом ошибки",
                "The Everything installer exited with error code",
            );
            Err(format!("{text} {code}").into())
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_windows_build() {
        assert!((10_000..100_000).contains(&super::windows_build()));
    }
}
