use std::fs;
use std::panic::PanicHookInfo;
use std::path::PathBuf;
use std::time::Duration;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, TerminateProcess, WaitForSingleObject,
};
use windows::core::{Owned, PCWSTR};

use crate::dialog::Page;
use crate::lang::t;
use crate::launch::{self, How};
use crate::{dialog, settings, setup, update};

const AFTER: &str = "--after";

fn file() -> Option<PathBuf> {
    setup::data("crash.txt")
}

pub fn title() -> &'static str {
    if file().is_some_and(|f| f.is_file()) {
        t("Отправить отчёт об ошибке", "Send error report")
    } else {
        t("Сообщить о проблеме", "Report a problem")
    }
}

pub fn watch() {
    std::panic::set_hook(Box::new(panicked));
    unsafe { SetUnhandledExceptionFilter(Some(broken)) };
}

pub fn recovered() -> bool {
    let Some(pid) = crate::flag_value(AFTER).and_then(|n| n.parse().ok()) else { return false };
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(*Owned::new(process), 5000);
        }
    }
    true
}

fn panicked(info: &PanicHookInfo) {
    let place = info.location().map_or(String::new(), |l| format!("{}:{}", tail(l.file()), l.line()));
    end(&format!("{place}: {}", plain(info.payload_as_str().unwrap_or_default())));
}

unsafe extern "system" fn broken(info: *const EXCEPTION_POINTERS) -> i32 {
    unsafe {
        let record = &*(*info).ExceptionRecord;
        let (mut module, mut name) = (HMODULE::default(), [0u16; 260]);
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        let known = GetModuleHandleExW(flags, PCWSTR(record.ExceptionAddress as *const u16), &mut module).is_ok();
        let n = if known { GetModuleFileNameW(Some(module), &mut name) as usize } else { 0 };
        let name = String::from_utf16_lossy(&name[..n]);
        let offset = (record.ExceptionAddress as usize).wrapping_sub(module.0 as usize);
        end(&format!("{}+{offset:#x}: {:#010x}", name.rsplit('\\').next().unwrap_or_default(), record.ExceptionCode.0))
    }
}

fn end(what: &str) -> ! {
    const SOON: Duration = Duration::from_secs(60);
    probe!("crash: {what}");
    if let Some(file) = file() {
        let again = fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e < SOON));
        let _ = file.parent().map(fs::create_dir_all);
        let thread = std::thread::current();
        let text = format!(
            "{}\n{what}\nthread {}, {} s after start\n",
            versions(),
            thread.name().unwrap_or("-"),
            crate::since_start().as_secs()
        );
        let _ = fs::write(&file, text);
        if !again && let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .args([settings::BACKGROUND, AFTER, &std::process::id().to_string()])
                .spawn();
        }
    }
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    std::process::abort()
}

fn versions() -> String {
    format!("WSR {}, Windows {}", env!("CARGO_PKG_VERSION"), setup::windows_build())
}

fn tail(path: &str) -> String {
    let parts: Vec<_> = path.split(['\\', '/']).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

fn plain(text: &str) -> String {
    text.split(['`', '"', '\'', '\n'])
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

pub fn report() {
    dialog::alone(|| {
        let Some(repository) = update::repository() else { return };
        let crash = file().and_then(|f| fs::read_to_string(f).ok());
        let facts = crash.clone().unwrap_or_else(versions);
        let facts = facts.trim_end();
        let text = t(
            "В браузере откроется страница проекта на GitHub с заполненной формой. Сведения будут отправлены только после подтверждения на этой странице. Требуется учётная запись GitHub.\n\nВ форму будут включены следующие сведения:",
            "The project page on GitHub will open in your browser with a completed form. Nothing is sent until you submit the form on that page. A GitHub account is required.\n\nThe form will include the following information:",
        );
        let title = if crash.is_some() {
            t("Отчёт об ошибке", "Error report")
        } else {
            t("Сообщение о проблеме", "Problem report")
        };
        let page = Page::new(title, &format!("{text}\n\n{facts}")).button(t("Продолжить", "Continue"));
        if !dialog::show(&page) {
            return;
        }
        let head = crash.as_ref().and_then(|c| c.lines().nth(1)).map_or(String::new(), |what| format!("Crash: {what}"));
        let ask = t(
            "Опишите, что Вы делали перед возникновением проблемы:",
            "Describe what you were doing when the problem occurred:",
        );
        let body = format!("{ask}\n\n\n\n```\n{facts}\n```\n");
        let url = format!("{repository}/issues/new?title={}&body={}", encode(&head), encode(&body));
        if launch::open(&url, How::Open).is_ok() {
            let _ = file().map(fs::remove_file);
        }
    });
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_has_no_private_data() {
        assert_eq!(
            plain("byte index 1 is not a char boundary; it is inside 'п' (bytes 0..2) of `пароль`"),
            "byte index 1 is not a char boundary; it is inside"
        );
        assert_eq!(plain("called `Result::unwrap()` on an `Err` value: \"C:\\\\Users\\\\Me\""), "called");
        assert_eq!(
            plain("index out of bounds: the len is 3 but the index is 5"),
            "index out of bounds: the len is 3 but the index is 5"
        );
        assert_eq!(tail(r"C:\Users\Me\.cargo\registry\src\windows-0.61.3\src\lib.rs"), "src/lib.rs");
        assert_eq!(tail(r"src\view.rs"), "src/view.rs");
    }

    #[test]
    fn encodes_a_form() {
        assert_eq!(encode("a b&ж\n"), "a%20b%26%D0%B6%0A");
    }
}
