use std::error::Error;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::UNIX_EPOCH;

use windows::Win32::Foundation::STATUS_SUCCESS;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS,
    BCRYPT_KEY_HANDLE, BCryptImportKeyPair, BCryptVerifySignature,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::{Owned, PCWSTR, w};

use crate::com::Com;
use crate::download::{digest, download, verified};
use crate::settings::{self, Setting};
use crate::{reg, setup, window};

const PUBLIC_KEY: &str = include_str!("../assets/update.pub");
const FILE: &str = "WSR-Setup.exe";
const CHECKED: PCWSTR = w!("UpdateChecked");

const HOURS_BETWEEN_CHECKS: u32 = 24;
pub const FIRST: u32 = 5 * 60_000;
pub const QUIET: u32 = 60_000;
const LATER: u32 = 60 * 60_000;

struct Ready {
    setup: PathBuf,
    _guard: File,
}

static NEXT: Mutex<Option<Ready>> = Mutex::new(None);

pub fn repository() -> Option<&'static str> {
    Some(env!("CARGO_PKG_REPOSITORY").trim_end_matches('/')).filter(|r| !r.is_empty())
}

pub fn possible() -> bool {
    repository().is_some() && bytes(PUBLIC_KEY).is_some()
}

pub fn tick() -> u32 {
    if let Some(next) = &*NEXT.lock().unwrap() {
        if !window::visible() && Setting::Update.on() && idle() >= QUIET {
            probe!("installing the update");
            let _ = Command::new(&next.setup).arg(setup::UPDATE).spawn();
            return LATER;
        }
        return QUIET;
    }
    if due() {
        reg::set_number(settings::KEY, CHECKED, hours());
        thread::spawn(|| {
            let _com = Com::new();
            match fetch() {
                Ok(Some(new)) => {
                    *NEXT.lock().unwrap() = Some(new);
                    window::post(window::WM_UPDATE);
                }
                Ok(None) => probe!("update: none"),
                Err(why) => probe!("update: {why}"),
            }
        });
    }
    LATER
}

fn idle() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { if GetLastInputInfo(&mut last).as_bool() { GetTickCount().wrapping_sub(last.dwTime) } else { 0 } }
}

fn hours() -> u32 {
    UNIX_EPOCH.elapsed().map_or(0, |d| (d.as_secs() / 3600) as u32)
}

fn due() -> bool {
    let last = reg::number(settings::KEY, CHECKED);
    possible() && Setting::Update.on() && last.is_none_or(|last| hours().abs_diff(last) >= HOURS_BETWEEN_CHECKS)
}

fn fetch() -> Result<Option<Ready>, Box<dyn Error>> {
    let repository = repository().ok_or("no repository")?;
    let dir = setup::data("update").ok_or("LOCALAPPDATA")?;
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    let list = dir.join("latest.txt");
    download(&format!("{repository}/releases/latest/download/latest.txt"), &list)?;
    let latest = Latest::read(&fs::read_to_string(&list)?, PUBLIC_KEY).ok_or("latest.txt: wrong signature")?;
    if !newer(&latest.version, env!("CARGO_PKG_VERSION")) {
        let _ = fs::remove_dir_all(&dir);
        return Ok(None);
    }
    let setup = dir.join(FILE);
    download(&format!("{repository}/releases/download/v{}/{FILE}", latest.version), &setup)?;
    let guard = verified(&setup, &latest.sha256)?.ok_or("wrong checksum")?;
    Ok(Some(Ready { setup, _guard: guard }))
}

struct Latest {
    version: String,
    sha256: String,
}

impl Latest {
    fn read(text: &str, key: &str) -> Option<Self> {
        let mut lines = text.lines().map(str::trim);
        let (version, sha256, signature) = (lines.next()?, lines.next()?, bytes(lines.next()?)?);
        numbers(version)?;
        signed(format!("WSR {version} {sha256}").as_bytes(), &signature, &bytes(key)?)
            .then(|| Self { version: version.into(), sha256: sha256.into() })
    }
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let all: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    all.try_into().ok()
}

fn newer(theirs: &str, ours: &str) -> bool {
    matches!((numbers(theirs), numbers(ours)), (Some(a), Some(b)) if a > b)
}

fn bytes(hex: &str) -> Option<[u8; 64]> {
    let hex = hex.trim();
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
        return None;
    }
    let byte = |i| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    (0..hex.len()).step_by(2).map(byte).collect::<Option<Vec<_>>>()?.try_into().ok()
}

fn signed(text: &[u8], signature: &[u8; 64], key: &[u8; 64]) -> bool {
    let Some(sum) = digest(text) else { return false };
    let blob = [&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes()[..], &32u32.to_le_bytes(), key].concat();
    let mut key = Owned::<BCRYPT_KEY_HANDLE>::default();
    unsafe {
        BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut *key, &blob, 0)
            == STATUS_SUCCESS
            && BCryptVerifySignature(*key, None, &sum, signature, BCRYPT_FLAGS(0)) == STATUS_SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = include_str!("../assets/test/update.pub");
    const LATEST: &str = include_str!("../assets/test/latest.txt");

    #[test]
    fn accepts_only_its_own_signature() {
        let latest = Latest::read(LATEST, KEY).unwrap();
        assert_eq!((latest.version.as_str(), latest.sha256.len()), ("9.8.7", 64));
        assert!(Latest::read(&LATEST.replace("9.8.7", "9.8.8"), KEY).is_none());
        assert!(Latest::read(&LATEST.replacen(&latest.sha256[..4], "0000", 1), KEY).is_none());
        let other = format!("{}{}", &KEY.trim()[64..], &KEY.trim()[..64]);
        assert!(Latest::read(LATEST, &other).is_none());
        assert!(Latest::read(LATEST, "").is_none());
        assert!(Latest::read("", KEY).is_none());
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.0"));
        assert!(!newer("0.1.0", "0.1.0") && !newer("0.0.9", "0.1.0"));
        assert!(!newer("1.0", "0.1.0") && !newer("1.0.0-beta", "0.1.0") && !newer("../x", "0.1.0"));
    }
}
