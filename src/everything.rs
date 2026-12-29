use std::cell::Cell;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, io};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA, WM_USER,
};
use windows::core::{PCWSTR, Result, w};

use crate::{foreign, reg};

const CLASSES: [PCWSTR; 2] = [w!("EVERYTHING_TASKBAR_NOTIFICATION"), w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)")];
const NAMED: &str = "EVERYTHING_TASKBAR_NOTIFICATION_(";
const COPYDATA_QUERY2W: usize = 18;
const WM_IPC: u32 = WM_USER;
const IPC_IS_DB_LOADED: usize = 401;

const REQUEST_NAME: u32 = 0x1;
const REQUEST_PATH: u32 = 0x2;
const REQUEST_SIZE: u32 = 0x10;
const REQUEST_MODIFIED: u32 = 0x40;
const REQUEST_RUN_COUNT: u32 = 0x400;
const REQUEST: u32 = REQUEST_NAME | REQUEST_PATH | REQUEST_SIZE | REQUEST_MODIFIED | REQUEST_RUN_COUNT;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Sort {
    Name = 1,
    SizeDesc = 6,
    ModifiedDesc = 14,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub parent: String,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<u64>,
    pub runs: u32,
}

impl Item {
    pub fn path(&self) -> String {
        if self.parent.is_empty() {
            self.name.clone()
        } else {
            format!("{}\\{}", self.parent.trim_end_matches('\\'), self.name)
        }
    }
}

pub struct Request {
    pub id: u32,
    pub search: String,
    pub sort: Sort,
    pub offset: u32,
    pub max: u32,
}

pub struct Reply {
    pub total: u32,
    pub offset: u32,
    pub items: Vec<Item>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    NotRunning,
    Loading,
    Silent,
    Lite,
}

fn window() -> Option<HWND> {
    CLASSES.iter().find_map(|class| unsafe { FindWindowW(*class, None) }.ok()).or_else(named)
}

fn named() -> Option<HWND> {
    foreign::all().find(|&window| foreign::class(window).starts_with(NAMED))
}

pub fn running() -> bool {
    window().is_some()
}

fn message(window: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<usize> {
    let mut result = 0;
    let ok = unsafe {
        SendMessageTimeoutW(window, msg, WPARAM(wparam), LPARAM(lparam), SMTO_ABORTIFHUNG, 300, Some(&mut result))
    };
    (ok.0 != 0).then_some(result)
}

pub fn send(reply: HWND, r: &Request) -> std::result::Result<(), Trouble> {
    let window = window().ok_or(Trouble::NotRunning)?;
    let head = [reply.0 as usize as u32, r.id, 0, r.offset, r.max, REQUEST, r.sort as u32];
    let mut data = head.map(u32::to_le_bytes).concat();
    data.extend(r.search.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    let copy = COPYDATASTRUCT { dwData: COPYDATA_QUERY2W, cbData: data.len() as u32, lpData: data.as_mut_ptr().cast() };
    match message(window, WM_COPYDATA, reply.0 as usize, (&raw const copy) as isize) {
        Some(0) => Err(Trouble::Lite),
        Some(_) if message(window, WM_IPC, IPC_IS_DB_LOADED, 0) == Some(0) => Err(Trouble::Loading),
        Some(_) => Ok(()),
        None => Err(Trouble::Silent),
    }
}

pub fn receive(lparam: LPARAM) -> (u32, Option<Reply>) {
    let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    let data = if copy.lpData.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize) }
    };
    (copy.dwData as u32, parse(data))
}

fn parse(data: &[u8]) -> Option<Reply> {
    let mut head = Reader(data);
    let (total, count, offset, flags, _sort) = (head.u32()?, head.u32()?, head.u32()?, head.u32()?, head.u32()?);
    let mut items = Vec::with_capacity((count as usize).min(data.len() / 8));
    for _ in 0..count {
        let (item_flags, at) = (head.u32()?, head.u32()?);
        let mut r = Reader(data.get(at as usize..)?);
        let name = if flags & REQUEST_NAME != 0 { r.text()? } else { String::new() };
        let parent = if flags & REQUEST_PATH != 0 { r.text()? } else { String::new() };
        let size = if flags & REQUEST_SIZE != 0 { r.u64()? } else { u64::MAX };
        let modified = if flags & REQUEST_MODIFIED != 0 { r.u64()? } else { 0 };
        let runs = if flags & REQUEST_RUN_COUNT != 0 { r.u32()? } else { 0 };
        items.push(Item {
            name,
            parent,
            folder: item_flags & 1 != 0,
            size: (size != u64::MAX).then_some(size),
            modified: (modified != 0 && modified != u64::MAX).then_some(modified),
            runs,
        });
    }
    Some(Reply { total, offset, items })
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn u32(&mut self) -> Option<u32> {
        self.0.split_off(..4)?.try_into().ok().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.0.split_off(..8)?.try_into().ok().map(u64::from_le_bytes)
    }

    fn text(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let text = self.0.split_off(..len.checked_mul(2)?)?;
        self.0.split_off(..2)?;
        let units = text.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit));
        Some(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect())
    }
}

pub fn exe() -> Option<PathBuf> {
    running_exe().or_else(registered_exe).or_else(usual_exe)
}

fn usual_exe() -> Option<PathBuf> {
    const PLACES: [(&str, &str); 10] = [
        ("ProgramFiles", "Everything"),
        ("ProgramFiles", "Everything 1.5a"),
        ("ProgramFiles(x86)", "Everything"),
        ("ProgramFiles(x86)", "Everything 1.5a"),
        ("LOCALAPPDATA", "Programs\\Everything"),
        ("SCOOP", "apps\\everything\\current"),
        ("USERPROFILE", "scoop\\apps\\everything\\current"),
        ("SCOOP_GLOBAL", "apps\\everything\\current"),
        ("ProgramData", "scoop\\apps\\everything\\current"),
        ("ProgramData", "chocolatey\\lib\\Everything.portable\\tools"),
    ];
    PLACES
        .into_iter()
        .filter_map(|(root, dir)| env::var_os(root).map(|root| PathBuf::from(root).join(dir)))
        .flat_map(|dir| ["Everything.exe", "Everything64.exe"].map(|name| dir.join(name)))
        .find(|path| path.is_file())
}

fn registered_exe() -> Option<PathBuf> {
    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Everything");
    let places = [
        (HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Services\\Everything"), w!("ImagePath")),
        (HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Services\\Everything (1.5a)"), w!("ImagePath")),
        (HKEY_LOCAL_MACHINE, RUN, w!("Everything")),
        (HKEY_CURRENT_USER, RUN, w!("Everything")),
        (HKEY_LOCAL_MACHINE, RUN, w!("Everything 1.5a")),
        (HKEY_CURRENT_USER, RUN, w!("Everything 1.5a")),
        (HKEY_LOCAL_MACHINE, UNINSTALL, w!("UninstallString")),
        (HKEY_CURRENT_USER, UNINSTALL, w!("UninstallString")),
    ];
    places
        .into_iter()
        .find_map(|(root, key, value)| from_command(&reg::text(root, key, value)?).filter(|path| path.is_file()))
}

fn from_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let program = Path::new(match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => &command[..command.to_ascii_lowercase().find(".exe")? + 4],
    });
    let own = program.file_name()?.to_str()?.to_ascii_lowercase().starts_with("everything");
    program.is_absolute().then(|| if own { program.to_owned() } else { program.with_file_name("Everything.exe") })
}

fn running_exe() -> Option<PathBuf> {
    foreign::exe(window()?).map(PathBuf::from)
}

pub fn config() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|root| Path::new(&root).join("Everything\\Everything.ini"))
}

pub fn hide_icon(config: &Path) -> io::Result<()> {
    config.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(config, without_icon(&fs::read_to_string(config).unwrap_or_default()))
}

fn without_icon(config: &str) -> String {
    let rest = config.lines().filter(|line| *line != "[Everything]" && !line.starts_with("show_tray_icon="));
    ["[Everything]", "show_tray_icon=0"].into_iter().chain(rest).map(|line| format!("{line}\r\n")).collect()
}

pub fn start(exe: &Path) -> bool {
    Command::new(exe).arg("-startup").spawn().is_ok()
}

pub fn open(exe: &Path, search: &str) -> Result<()> {
    let mut command = Command::new(exe);
    if let Some(name) = instance() {
        command.args(["-instance", &name]);
    }
    if !search.is_empty() {
        command.raw_arg(search_argument(search));
    }
    command.spawn()?;
    Ok(())
}

fn instance() -> Option<String> {
    foreign::class(window()?).strip_prefix(NAMED)?.strip_suffix(')').map(str::to_owned)
}

fn search_argument(search: &str) -> String {
    format!("-s \"{}\"", search.replace('"', "\"\"\""))
}

pub fn wake() -> bool {
    thread_local! {
        static LAST: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
    }
    const STARTS: Duration = Duration::from_secs(12);
    const AGAIN: Duration = Duration::from_secs(60);
    if let Some((at, started)) = LAST.get()
        && at.elapsed() < AGAIN
    {
        return started && at.elapsed() < STARTS;
    }
    let started = exe().is_some_and(|exe| start(&exe));
    probe!("starting Everything: {started}");
    LAST.set(Some((Instant::now(), started)));
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply() -> Vec<u8> {
        let mut d = Vec::new();
        for v in [7u32, 1, 0, REQUEST, 14, 1, 28] {
            d.extend(v.to_le_bytes());
        }
        for s in ["Папка", "C:\\x"] {
            d.extend((s.encode_utf16().count() as u32).to_le_bytes());
            d.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        d.extend(u64::MAX.to_le_bytes());
        d.extend(5u64.to_le_bytes());
        d.extend(3u32.to_le_bytes());
        d
    }

    #[test]
    fn finds_the_program_in_a_command() {
        let find = |command| from_command(command).map(|p| p.to_str().unwrap().to_owned());
        assert_eq!(
            find(r#""D:\Мои программы\Everything.exe" -svc"#).as_deref(),
            Some(r"D:\Мои программы\Everything.exe")
        );
        assert_eq!(find(r"D:\Soft Ware\Everything64.EXE -startup").as_deref(), Some(r"D:\Soft Ware\Everything64.EXE"));
        assert_eq!(find(r"D:\Ev\Uninstall.exe").as_deref(), Some(r"D:\Ev\Everything.exe"));
        assert_eq!(find("MsiExec.exe /X{B5F500BB}"), None);
        assert_eq!(find(""), None);
    }

    #[test]
    fn hides_the_icon_and_keeps_other_settings() {
        let hidden = "[Everything]\r\nshow_tray_icon=0\r\n";
        assert_eq!(without_icon(""), hidden);
        assert_eq!(
            without_icon("[Everything]\r\nrun_in_background=1\r\nshow_tray_icon=1\r\n"),
            format!("{hidden}run_in_background=1\r\n")
        );
    }

    #[test]
    fn quotes_the_search_for_the_command_line() {
        assert_eq!(search_argument("foo bar"), r#"-s "foo bar""#);
        assert_eq!(
            search_argument(r#"*.docx content:"chicken noodle""#),
            r#"-s "*.docx content:"""chicken noodle"""""#
        );
    }

    #[test]
    fn parses_a_reply() {
        let r = parse(&reply()).unwrap();
        assert_eq!((r.total, r.items.len()), (7, 1));
        let item = &r.items[0];
        assert_eq!(
            (item.path().as_str(), item.folder, item.size, item.modified, item.runs),
            ("C:\\x\\Папка", true, None, Some(5), 3)
        );
    }

    #[test]
    fn a_cut_reply_is_refused() {
        let full = reply();
        for n in 0..full.len() {
            assert!(parse(&full[..n]).is_none(), "{n}");
        }
    }
}
