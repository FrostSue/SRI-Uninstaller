//! Thin registry access. Every function takes a root handle plus a relative path, so tests can
//! run against a private hive instead of the live registry.

use std::io;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    WIN32_ERROR,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

const DELETE: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0001_0000);

const MAX_KEY_NAME: usize = 256;
const MAX_VALUE_NAME: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    Hklm,
    Hkcu,
}

impl Hive {
    pub fn label(self) -> &'static str {
        match self {
            Hive::Hklm => "HKEY_LOCAL_MACHINE",
            Hive::Hkcu => "HKEY_CURRENT_USER",
        }
    }
}

/// The two registry roots the app works on.
#[derive(Clone, Copy)]
pub struct Hives {
    hklm: HKEY,
    hkcu: HKEY,
}

impl Hives {
    pub fn live() -> Self {
        Self {
            hklm: HKEY_LOCAL_MACHINE,
            hkcu: HKEY_CURRENT_USER,
        }
    }

    pub fn root(&self, hive: Hive) -> HKEY {
        match hive {
            Hive::Hklm => self.hklm,
            Hive::Hkcu => self.hkcu,
        }
    }
}

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code.0 == 0 {
        Ok(())
    } else {
        Err(os_error(code))
    }
}

fn os_error(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code.0 as i32)
}

pub fn is_missing(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND.0 as i32)
}

/// A NUL would silently cut the name short and address a different key or value.
fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(os_error(ERROR_INVALID_PARAMETER));
    }
    Ok(text.encode_utf16().chain([0]).collect())
}

/// An empty path would address the root handle itself.
fn wide_path(path: &str) -> io::Result<Vec<u16>> {
    if path.split('\\').any(str::is_empty) {
        return Err(os_error(ERROR_INVALID_PARAMETER));
    }
    wide(path)
}

fn open_with(root: HKEY, path: &str, options: u32, access: REG_SAM_FLAGS) -> io::Result<Key> {
    let path = wide_path(path)?;
    let mut key = HKEY::default();
    check(unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path.as_ptr()),
            Some(options),
            access | KEY_WOW64_64KEY,
            &mut key,
        )
    })?;
    Ok(Key(key))
}

pub fn open(root: HKEY, path: &str) -> io::Result<Key> {
    open_with(root, path, 0, KEY_READ)
}

pub fn subkeys(root: HKEY, path: &str) -> io::Result<Vec<String>> {
    let key = open(root, path)?;
    enumerate(MAX_KEY_NAME, |index, name, len| unsafe {
        RegEnumKeyExW(key.0, index, Some(name), len, None, None, None, None)
    })
}

pub fn value_names(root: HKEY, path: &str) -> io::Result<Vec<String>> {
    let key = open(root, path)?;
    enumerate(MAX_VALUE_NAME, |index, name, len| unsafe {
        RegEnumValueW(key.0, index, Some(name), len, None, None, None, None)
    })
}

fn enumerate(
    capacity: usize,
    next: impl Fn(u32, PWSTR, &mut u32) -> WIN32_ERROR,
) -> io::Result<Vec<String>> {
    let mut buffer = vec![0u16; capacity];
    let mut names = Vec::new();
    for index in 0.. {
        let mut len = capacity as u32;
        match next(index, PWSTR(buffer.as_mut_ptr()), &mut len) {
            ERROR_NO_MORE_ITEMS => break,
            code => check(code)?,
        }
        names.push(String::from_utf16_lossy(&buffer[..len as usize]));
    }
    Ok(names)
}

fn read_raw(key: &Key, name: &str) -> io::Result<(REG_VALUE_TYPE, Vec<u8>)> {
    let name = wide(name)?;
    let mut buffer = vec![0u8; 512];
    loop {
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = buffer.len() as u32;
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(buffer.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if code == ERROR_MORE_DATA {
            buffer.resize((size as usize).max(buffer.len() * 2), 0);
            continue;
        }
        check(code)?;
        buffer.truncate(size as usize);
        return Ok((kind, buffer));
    }
}

/// Reads a text value. `Ok(None)` means the value exists but holds no usable text.
pub fn read_string(key: &Key, name: &str) -> io::Result<Option<String>> {
    let (kind, data) = read_raw(key, name)?;
    if kind != REG_SZ && kind != REG_EXPAND_SZ {
        return Ok(None);
    }
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    let text = String::from_utf16_lossy(&units);
    let text = if kind == REG_EXPAND_SZ {
        expand_env(&text)
    } else {
        text
    };
    Ok(Some(text).filter(|t| !t.is_empty()))
}

pub fn read_dword(key: &Key, name: &str) -> Option<u32> {
    let (kind, data) = read_raw(key, name).ok()?;
    (kind == REG_DWORD)
        .then(|| data.try_into().ok().map(u32::from_le_bytes))
        .flatten()
}

pub fn expand_env(text: &str) -> String {
    let Ok(source) = wide(text) else {
        return text.to_string();
    };
    unsafe {
        let needed = ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), None);
        let mut buffer = vec![0u16; needed as usize];
        let written = ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(&mut buffer));
        if written == 0 || written > needed {
            return text.to_string();
        }
        String::from_utf16_lossy(&buffer[..written as usize - 1])
    }
}

/// True if the key itself is a registry symbolic link, whose target would be hit by a delete.
pub fn is_link(root: HKEY, path: &str) -> io::Result<bool> {
    let key = open_with(root, path, REG_OPTION_OPEN_LINK.0, KEY_QUERY_VALUE)?;
    match read_raw(&key, "SymbolicLinkValue") {
        Ok((kind, _)) => Ok(kind == REG_LINK),
        Err(e) if is_missing(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Deletes a key and everything below it. The key must have a parent below the root handle.
pub fn delete_tree(root: HKEY, path: &str) -> io::Result<()> {
    let (parent, leaf) = path
        .rsplit_once('\\')
        .ok_or_else(|| os_error(ERROR_INVALID_PARAMETER))?;
    let leaf = wide_path(leaf)?;
    let access = DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE;
    let parent = open_with(root, parent, 0, access)?;
    check(unsafe { RegDeleteTreeW(parent.0, PCWSTR(leaf.as_ptr())) })
}

pub fn delete_value(root: HKEY, path: &str, name: &str) -> io::Result<()> {
    let name = wide(name)?;
    let key = open_with(root, path, 0, KEY_SET_VALUE)?;
    check(unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) })
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::testing::TempDir;

    /// A private hive backed by a temp file. Nothing in it is visible in the real registry.
    pub struct TestHive {
        hklm: Key,
        hkcu: Key,
        _root: Key,
        _dir: TempDir,
    }

    impl TestHive {
        pub fn new() -> Self {
            let dir = TempDir::new();
            let file = wide(dir.path().join("hive.dat").to_str().unwrap()).unwrap();
            let mut root = HKEY::default();
            check(unsafe {
                RegLoadAppKeyW(
                    PCWSTR(file.as_ptr()),
                    &mut root,
                    KEY_ALL_ACCESS.0,
                    REG_PROCESS_APPKEY,
                    None,
                )
            })
            .unwrap();
            let root = Key(root);
            Self {
                hklm: create(root.0, "HKLM"),
                hkcu: create(root.0, "HKCU"),
                _root: root,
                _dir: dir,
            }
        }

        pub fn hives(&self) -> Hives {
            Hives {
                hklm: self.hklm.0,
                hkcu: self.hkcu.0,
            }
        }

        pub fn create(&self, hive: Hive, path: &str) {
            create(self.hives().root(hive), path);
        }

        pub fn set(&self, hive: Hive, path: &str, name: &str, data: &str) {
            self.set_typed(hive, path, name, data, REG_SZ);
        }

        pub fn set_typed(
            &self,
            hive: Hive,
            path: &str,
            name: &str,
            data: &str,
            kind: REG_VALUE_TYPE,
        ) {
            let key = create(self.hives().root(hive), path);
            let bytes: Vec<u8> = wide(data)
                .unwrap()
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect();
            let name = wide(name).unwrap();
            check(unsafe {
                RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, kind, Some(&bytes))
            })
            .unwrap();
        }

        pub fn exists(&self, hive: Hive, path: &str) -> bool {
            open(self.hives().root(hive), path).is_ok()
        }
    }

    fn create(root: HKEY, path: &str) -> Key {
        let path = wide_path(path).unwrap();
        let mut key = HKEY::default();
        check(unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(path.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_ALL_ACCESS,
                None,
                &mut key,
                None,
            )
        })
        .unwrap();
        Key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TestHive;
    use super::*;

    #[test]
    fn deleting_a_value_keeps_its_siblings() {
        let hive = TestHive::new();
        let root = hive.hives().root(Hive::Hkcu);
        hive.set(Hive::Hkcu, "Run", "Mine", "a");
        hive.set(Hive::Hkcu, "Run", "Other", "b");
        delete_value(root, "Run", "Mine").unwrap();
        assert_eq!(value_names(root, "Run").unwrap(), ["Other"]);
        assert!(is_missing(&delete_value(root, "Run", "Mine").unwrap_err()));
    }

    #[test]
    fn deleting_a_tree_keeps_its_siblings() {
        let hive = TestHive::new();
        let root = hive.hives().root(Hive::Hklm);
        hive.create(Hive::Hklm, "SOFTWARE\\Vendor\\Mine\\Deep");
        hive.create(Hive::Hklm, "SOFTWARE\\Vendor\\Other");
        delete_tree(root, "SOFTWARE\\Vendor\\Mine").unwrap();
        assert_eq!(subkeys(root, "SOFTWARE\\Vendor").unwrap(), ["Other"]);
    }

    #[test]
    fn empty_or_cut_names_are_never_addressed() {
        let hive = TestHive::new();
        let root = hive.hives().root(Hive::Hklm);
        hive.create(Hive::Hklm, "SOFTWARE\\Keep");
        for path in [
            "",
            "SOFTWARE",
            "\\",
            "SOFTWARE\\",
            "\\SOFTWARE",
            "SOFTWARE\\\\Keep",
            "SOFTWARE\\Keep\0x",
        ] {
            assert!(delete_tree(root, path).is_err(), "{path:?}");
        }
        assert!(hive.exists(Hive::Hklm, "SOFTWARE\\Keep"));
    }

    #[test]
    fn expandable_strings_are_expanded_and_other_types_are_not_text() {
        let hive = TestHive::new();
        let root = hive.hives().root(Hive::Hklm);
        hive.set_typed(Hive::Hklm, "K", "x", "%SystemRoot%\\a", REG_EXPAND_SZ);
        hive.set_typed(Hive::Hklm, "K", "bin", "abc", REG_BINARY);
        hive.set(Hive::Hklm, "K", "long", &"z".repeat(3000));
        let key = open(root, "K").unwrap();
        let expanded = read_string(&key, "x").unwrap().unwrap();
        assert!(expanded.ends_with("\\a") && !expanded.contains('%'));
        assert_eq!(read_string(&key, "bin").unwrap(), None);
        assert_eq!(read_string(&key, "long").unwrap().unwrap().len(), 3000);
        assert!(is_missing(&read_string(&key, "none").unwrap_err()));
    }
}
