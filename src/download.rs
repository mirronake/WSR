use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::core::{HSTRING, Result};

pub fn download(url: &str, to: &Path) -> Result<()> {
    unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to), 0, None) }
}

pub fn verified(path: &Path, sha256: &str) -> io::Result<Option<File>> {
    let mut file = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(digest(&bytes).is_some_and(|sum| hex(&sum) == sha256).then_some(file))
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
    #[test]
    fn sha256_of_a_known_string() {
        assert_eq!(
            super::hex(&super::digest(b"abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
