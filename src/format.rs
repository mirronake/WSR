use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use crate::lang::t;

pub fn number(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(t("\u{202F}", ","));
        }
        out.push(c);
    }
    out
}

pub fn bytes(n: u64) -> String {
    let units = [t("Б", "B"), t("КБ", "KB"), t("МБ", "MB"), t("ГБ", "GB"), t("ТБ", "TB")];
    let (mut one, mut unit) = (1, 0);
    while n / one >= 1000 && unit < units.len() - 1 {
        one *= 1024;
        unit += 1;
    }
    let tenths = (n * 10 + one / 2) / one;
    if unit == 0 || tenths >= 1000 {
        format!("{} {}", (n + one / 2) / one, units[unit])
    } else {
        format!("{}{}{} {}", tenths / 10, t(",", "."), tenths % 10, units[unit])
    }
}

fn local(time: u64) -> Option<SYSTEMTIME> {
    let file = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut utc, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut out).ok()?;
    }
    Some(out)
}

pub fn when(time: Option<u64>) -> String {
    const RU: [&str; 12] = ["янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let Some(d) = time.and_then(local) else { return String::new() };
    let today = unsafe { GetLocalTime() };
    let month = usize::from(d.wMonth.clamp(1, 12)) - 1;
    if (d.wYear, d.wMonth, d.wDay) == (today.wYear, today.wMonth, today.wDay) {
        format!("{}:{:02}", d.wHour, d.wMinute)
    } else if d.wYear == today.wYear {
        format!("{} {}", d.wDay, t(RU[month], EN[month]))
    } else {
        format!("{:02}.{:02}.{}", d.wDay, d.wMonth, d.wYear)
    }
}

pub fn now() -> u64 {
    let t = unsafe { GetSystemTimeAsFileTime() };
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_sizes() {
        for (size, text) in [
            (999, t("999 Б", "999 B")),
            (1000, t("1,0 КБ", "1.0 KB")),
            (1536, t("1,5 КБ", "1.5 KB")),
            (102_349, t("100 КБ", "100 KB")),
            (5 << 30, t("5,0 ГБ", "5.0 GB")),
        ] {
            assert_eq!(bytes(size), text);
        }
    }
}
