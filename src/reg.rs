use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR};

fn read<T: Copy>(root: HKEY, key: PCWSTR, name: PCWSTR, kind: REG_ROUTINE_FLAGS, mut value: T) -> Option<T> {
    let mut size = size_of::<T>() as u32;
    let result = unsafe { RegGetValueW(root, key, name, kind, None, Some((&raw mut value).cast()), Some(&mut size)) };
    result.is_ok().then_some(value)
}

pub fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    read(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, 0)
}

pub fn set_number(key: PCWSTR, name: PCWSTR, value: u32) {
    let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_DWORD.0, Some((&raw const value).cast()), 4) };
}

pub fn bytes<const N: usize>(key: PCWSTR, name: PCWSTR) -> Option<[u8; N]> {
    read(HKEY_CURRENT_USER, key, name, RRF_RT_REG_BINARY, [0; N])
}

pub fn text(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let value = read(root, key, name, RRF_RT_REG_SZ, [0u16; 1024])?;
    value.split(|&unit| unit == 0).next().map(String::from_utf16_lossy)
}

pub fn set_text(key: PCWSTR, name: PCWSTR, value: &str) {
    let (value, size) = (HSTRING::from(value), (value.encode_utf16().count() as u32 + 1) * 2);
    let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr().cast()), size) };
}

pub fn remove(key: PCWSTR, name: PCWSTR) {
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) };
}
