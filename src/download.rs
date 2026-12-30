use std::error::Error;
use std::fs::File;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows::Win32::Networking::WinInet::DeleteUrlCacheEntryW;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::core::HSTRING;

use crate::lang::t;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub fn download(url: &str, to: &Path) -> Result<()> {
    let url = HSTRING::from(url);
    unsafe {
        let _ = DeleteUrlCacheEntryW(&url);
        URLDownloadToFileW(None, &url, &HSTRING::from(to), 0, None)?;
    }
    Ok(())
}

pub fn fetch(urls: &[&str], to: &Path, sha256: &str) -> Result<File> {
    let mut last = Err("no address".into());
    for url in urls {
        last = verified(url, to, sha256);
        if last.is_ok() {
            break;
        }
    }
    last
}

fn verified(url: &str, to: &Path, sha256: &str) -> Result<File> {
    download(url, to)?;
    let mut file = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(to)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if digest(&bytes).is_some_and(|sum| hex(&sum) == sha256) {
        return Ok(file);
    }
    Err(t(
        "Контрольная сумма загруженного файла не соответствует официальной. Файл не был запущен.",
        "The checksum of the downloaded file does not match the official one. The file was not run.",
    )
    .into())
}

pub fn digest(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut sum = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut sum) }.is_ok().then_some(sum)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;

    #[test]
    fn falls_back_until_the_file_is_right() {
        let dir = env::temp_dir().join(format!("wsr-test-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let [wrong, right, to] = ["wrong", "right", "to"].map(|name| dir.join(name));
        fs::write(&wrong, "a page instead of the file").unwrap();
        fs::write(&right, "abc").unwrap();
        let url = |name| format!("file:///{}/{name}", dir.display().to_string().replace('\\', "/"));
        let (missing, wrong, right) = (url("missing"), url("wrong"), url("right"));
        let sum = hex(&digest(b"abc").unwrap());
        assert!(fetch(&[&missing, &wrong], &to, &sum).is_err());
        assert!(fetch(&[&missing, &wrong, &right], &to, &sum).is_ok());
        assert_eq!(fs::read(&to).unwrap(), b"abc");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sha256_of_a_known_string() {
        assert_eq!(hex(&digest(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
