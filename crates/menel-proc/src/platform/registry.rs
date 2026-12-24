//! Windows: the per-user environment `Path` and `REG_SZ` values under `HKCU`.

use std::io;

use ::windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, LPARAM, WIN32_ERROR, WPARAM,
};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use ::windows::core::PCWSTR;

/// How long the `WM_SETTINGCHANGE` broadcast waits for each top-level window, in milliseconds.
/// A broadcast applies the timeout per window, so slow but responsive windows add up and a long
/// timeout stalls setup and uninstall. Explorer, which hands the new `Path` to the processes it
/// starts, normally answers in a few milliseconds.
const BROADCAST_TIMEOUT_MS: u32 = 300;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn os_err(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code.0 as i32)
}

/// See [`crate::platform::user_path`].
pub(super) fn user_path() -> io::Result<Option<String>> {
    user_string("Environment", "Path")
}

/// The text of `name` under `subkey` of `HKCU`, without expanding `%VAR%`; `Ok(None)` when the
/// key or the value does not exist.
pub(super) fn user_string(subkey: &str, name: &str) -> io::Result<Option<String>> {
    let sub = wide(subkey);
    let name = wide(name);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut bytes = 0u32;
    // SAFETY: both names are NUL-terminated UTF-16 that outlive the call; with no data buffer the
    // call only stores the required size in `bytes`.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags,
            None,
            None,
            Some(&mut bytes),
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc.is_err() {
        return Err(os_err(rc));
    }
    // The value can grow between the two calls; retry with the size the system reports.
    for _ in 0..4 {
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: `buf` holds `size` writable bytes and the names are NUL-terminated UTF-16.
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                PCWSTR(name.as_ptr()),
                flags,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if rc == ERROR_MORE_DATA {
            bytes = size;
            continue;
        }
        if rc.is_err() {
            return Err(os_err(rc));
        }
        let units = (size as usize / 2).min(buf.len());
        let text = &buf[..units];
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        return Ok(Some(String::from_utf16_lossy(&text[..end])));
    }
    Err(os_err(ERROR_MORE_DATA))
}

/// Writes `name` under the open `key` as `kind` with the UTF-16 text of `value` and a final NUL.
fn set_value(key: HKEY, name: &str, kind: REG_VALUE_TYPE, value: &str) -> io::Result<()> {
    let name = wide(name);
    let data: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
    // SAFETY: `key` is open with `KEY_SET_VALUE`; `name` is NUL-terminated UTF-16 and `data`
    // is a byte slice that outlives the call.
    let rc = unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, kind, Some(&data)) };
    if rc.is_err() { Err(os_err(rc)) } else { Ok(()) }
}

/// Opens `subkey` of `HKCU` for writing; `Ok(None)` when it does not exist.
fn open_for_write(subkey: &str) -> io::Result<Option<HKEY>> {
    let sub = wide(subkey);
    let mut key = HKEY::default();
    // SAFETY: `sub` is NUL-terminated UTF-16 that outlives the call and `key` is a valid output.
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else if rc.is_err() {
        Err(os_err(rc))
    } else {
        Ok(Some(key))
    }
}

fn write_and_close(key: HKEY, name: &str, kind: REG_VALUE_TYPE, value: &str) -> io::Result<()> {
    let written = set_value(key, name, kind, value);
    // SAFETY: `key` was opened by `open_for_write` and is closed exactly once, here.
    let _ = unsafe { RegCloseKey(key) };
    written
}

/// See [`crate::platform::set_user_path`].
pub(super) fn set_user_path(value: &str) -> io::Result<()> {
    let key = open_for_write("Environment")?.ok_or_else(|| os_err(ERROR_FILE_NOT_FOUND))?;
    write_and_close(key, "Path", REG_EXPAND_SZ, value)?;
    let area = wide("Environment");
    // SAFETY: `area` is NUL-terminated UTF-16 that outlives the call, which blocks until every
    // top-level window handled the message or its timeout passed.
    let _ = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            BROADCAST_TIMEOUT_MS,
            None,
        )
    };
    Ok(())
}

/// See [`crate::platform::set_user_string_if_key_exists`].
pub(super) fn set_user_string_if_key_exists(
    subkey: &str,
    name: &str,
    value: &str,
) -> io::Result<bool> {
    match open_for_write(subkey)? {
        None => Ok(false),
        Some(key) => write_and_close(key, name, REG_SZ, value).map(|()| true),
    }
}

// These only read, or touch keys that do not exist: the Windows tests run on the author's real
// machine through WSL interop.
#[cfg(test)]
mod tests {
    #[test]
    fn user_path_reads() {
        assert!(super::user_path().is_ok());
    }

    #[test]
    fn a_missing_key_reads_as_none() {
        let key = format!(r"Software\menel-test-does-not-exist-{}", std::process::id());
        assert_eq!(super::user_string(&key, "X").unwrap(), None);
    }

    #[test]
    fn missing_key_is_not_created() {
        let key = format!(r"Software\menel-test-does-not-exist-{}", std::process::id());
        assert!(!super::set_user_string_if_key_exists(&key, "X", "1").unwrap());
    }
}
