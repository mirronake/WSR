use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use windows::Win32::UI::Shell::{
    ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::setup;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Open,
    Admin,
    Properties,
}

pub fn open(target: &str, how: How) -> Result<()> {
    let file = HSTRING::from(target);
    let on_disk = target.get(1..3) == Some(":\\") || target.starts_with("\\\\");
    let folder = target.rsplit_once('\\').filter(|_| on_disk);
    let dir = folder.map(|(dir, _)| HSTRING::from(format!("{dir}\\")));
    let (mask, verb) = match how {
        // SEE_MASK_FLAG_NO_UI would also suppress the "How do you want to open this file?" dialog.
        How::Open => (0, PCWSTR::null()),
        How::Admin => (SEE_MASK_FLAG_NO_UI, w!("runas")),
        How::Properties => (SEE_MASK_INVOKEIDLIST, w!("properties")),
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | mask,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn show_in_folder(path: &str) -> Result<()> {
    let mut list = std::ptr::null_mut();
    unsafe {
        SHParseDisplayName(&HSTRING::from(path), None, &mut list, 0, None)?;
        let result = SHOpenFolderAndSelectItems(list, None, 0);
        ILFree(Some(list));
        result
    }
}

fn file() -> Option<PathBuf> {
    setup::data("launches.txt")
}

#[derive(Default)]
pub struct Launches(HashMap<String, u32>);

impl Launches {
    pub fn read() -> Self {
        let text = file().and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
        let count = |line: &str| line.split_once('\t').and_then(|(n, id)| Some((id.to_owned(), n.parse().ok()?)));
        Self(text.lines().filter_map(count).collect())
    }

    pub fn count(&self, id: &str) -> u32 {
        self.0.get(id).copied().unwrap_or(0)
    }

    pub fn top(&self) -> Vec<&str> {
        let mut all: Vec<_> = self.0.iter().map(|(id, n)| (Reverse(n), id.as_str())).collect();
        all.sort_unstable();
        all.into_iter().map(|(_, id)| id).collect()
    }

    pub fn add(&mut self, id: &str) {
        *self.0.entry(id.to_owned()).or_default() += 1;
        let Some(file) = file() else { return };
        let _ = file.parent().map(fs::create_dir_all);
        let _ = fs::write(file, self.0.iter().map(|(id, n)| format!("{n}\t{id}\n")).collect::<String>());
    }
}
