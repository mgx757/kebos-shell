//! The Windows shell catalog: Program Files, the Git for Windows key and the WSL
//! distributions, all from the registry, so detection never starts a process.
use crate::platform::ShellCatalog;
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
    System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_READ, RRF_RT_REG_SZ,
    },
};

pub struct SystemShells;

fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// A string value, read with the type check and termination of `RegGetValueW`.
fn string_value(root: HKEY, key: &str, value: &str) -> Option<OsString> {
    let (key, value) = (wide(key), wide(value));
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: `key` and `value` are NUL-terminated; `buffer` is writable for
    // `bytes` bytes; the type out-pointer may be null.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let length = (bytes as usize / 2).min(buffer.len());
    let text = &buffer[..length];
    let end = text.iter().position(|&c| c == 0).unwrap_or(length);
    Some(OsString::from_wide(&text[..end]))
}

/// The names of the keys directly under `key`.
fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    let key = wide(key);
    let mut opened: HKEY = null_mut();
    // SAFETY: `key` is NUL-terminated and the out-pointer is writable.
    let status = unsafe {
        RegOpenKeyExW(
            root,
            key.as_ptr(),
            0,
            KEY_READ | KEY_ENUMERATE_SUB_KEYS,
            &mut opened,
        )
    };
    if status != ERROR_SUCCESS {
        return vec![];
    }
    let mut names = Vec::new();
    for index in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        // SAFETY: `opened` is an open key; `name` is writable for `length`
        // characters; every optional out-pointer is null.
        let status = unsafe {
            RegEnumKeyExW(
                opened,
                index,
                name.as_mut_ptr(),
                &mut length,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS || status != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&name[..length as usize]));
    }
    // SAFETY: opened above and closed once, here.
    unsafe { RegCloseKey(opened) };
    names
}

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

impl ShellCatalog for SystemShells {
    fn env(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn machine_program_files(&self) -> Option<PathBuf> {
        string_value(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion",
            "ProgramFilesDir",
        )
        .map(PathBuf::from)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn subfolders(&self, path: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(path)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn git_install_path(&self) -> Option<PathBuf> {
        string_value(HKEY_LOCAL_MACHINE, r"SOFTWARE\GitForWindows", "InstallPath")
            .map(PathBuf::from)
    }

    fn wsl_distributions(&self) -> Vec<String> {
        subkeys(HKEY_CURRENT_USER, LXSS)
            .into_iter()
            .filter_map(|key| {
                string_value(
                    HKEY_CURRENT_USER,
                    &format!(r"{LXSS}\{key}"),
                    "DistributionName",
                )
            })
            .map(|name| name.to_string_lossy().into_owned())
            .collect()
    }
}
