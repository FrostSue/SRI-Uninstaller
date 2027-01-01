//! Thin registry access. Every function takes a root handle plus a relative path, so tests can
//! run against a private hive instead of the live registry.

use std::io;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_KEY_DELETED, ERROR_MORE_DATA,
    ERROR_NO_MORE_ITEMS, ERROR_STOPPED_ON_SYMLINK, NTSTATUS, RtlNtStatusToDosError, WIN32_ERROR,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

// The documented delete functions take a name and resolve it again, which can follow a link.
// This one deletes exactly the key behind the handle.
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtDeleteKey(key: HKEY) -> NTSTATUS;
}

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
    child_names(&open(root, path)?)
}

fn child_names(key: &Key) -> io::Result<Vec<String>> {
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

/// Opens a key without following registry links. A link anywhere in the path is an error.
fn open_plain(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> io::Result<Key> {
    let (parent, leaf) = match path.rsplit_once('\\') {
        Some((parent, leaf)) => (Some(open_plain(root, parent, KEY_READ)?), leaf),
        None => (None, path),
    };
    let root = parent.as_ref().map_or(root, |key| key.0);
    let key = open_with(root, leaf, REG_OPTION_OPEN_LINK.0, KEY_READ | access)?;
    match read_raw(&key, "SymbolicLinkValue") {
        Ok((REG_LINK, _)) => Err(os_error(ERROR_STOPPED_ON_SYMLINK)),
        Ok(_) => Ok(key),
        Err(e) if is_missing(&e) => Ok(key),
        Err(e) => Err(e),
    }
}

/// Names of all keys below `path`. Fails if any of them is a link or cannot be read.
pub fn descendants(root: HKEY, path: &str) -> io::Result<Vec<String>> {
    fn collect(key: &Key, names: &mut Vec<String>) -> io::Result<()> {
        for name in child_names(key)? {
            // "Missing" means gone to the callers, but here it means the tree is not fully known.
            let child = open_plain(key.0, &name, KEY_READ).map_err(|e| {
                if is_missing(&e) {
                    os_error(ERROR_KEY_DELETED)
                } else {
                    e
                }
            })?;
            collect(&child, names)?;
            names.push(name);
        }
        Ok(())
    }
    let mut names = Vec::new();
    collect(&open_plain(root, path, KEY_READ)?, &mut names)?;
    Ok(names)
}

/// Deletes a key and everything below it. Nothing is deleted if there is a link in the tree.
/// The key must have a parent below the root handle.
pub fn delete_tree(root: HKEY, path: &str) -> io::Result<()> {
    fn delete(key: Key) -> io::Result<()> {
        for name in child_names(&key)? {
            match open_plain(key.0, &name, DELETE) {
                Ok(child) => delete(child)?,
                Err(e) if is_missing(&e) => {}
                Err(e) => return Err(e),
            }
        }
        let status = unsafe { NtDeleteKey(key.0) };
        check(WIN32_ERROR(unsafe { RtlNtStatusToDosError(status) }))
    }
    if !path.contains('\\') {
        return Err(os_error(ERROR_INVALID_PARAMETER));
    }
    descendants(root, path)?;
    delete(open_plain(root, path, DELETE)?)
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

        /// Creates a link that is real but leads nowhere: a private hive cannot be reached by name.
        pub fn link(&self, hive: Hive, path: &str, target: &str) {
            link(self.hives().root(hive), path, target);
        }
        pub fn exists(&self, hive: Hive, path: &str) -> bool {
            open(self.hives().root(hive), path).is_ok()
        }
    }

    /// A uniquely named key in the live HKCU\Software, for tests that need links to work.
    /// Removed on drop together with the links in it, never with what they lead to.
    pub struct ScratchKey {
        pub root: HKEY,
        key: Option<Key>,
    }

    impl ScratchKey {
        pub fn new() -> Self {
            let dir = TempDir::new();
            let name = dir.path().file_name().unwrap().to_str().unwrap();
            let key = create(HKEY_CURRENT_USER, &format!("Software\\{name}"));
            Self {
                root: key.0,
                key: Some(key),
            }
        }

        pub fn create(&self, path: &str) {
            create(self.root, path);
        }

        pub fn link(&self, path: &str, target: &str) {
            link(self.root, path, target);
        }

        pub fn exists(&self, path: &str) -> bool {
            open(self.root, path).is_ok()
        }
    }

    impl Drop for ScratchKey {
        fn drop(&mut self) {
            fn remove(key: Key) {
                for name in child_names(&key).unwrap_or_default() {
                    let access = KEY_READ | DELETE;
                    if let Ok(child) = open_with(key.0, &name, REG_OPTION_OPEN_LINK.0, access) {
                        remove(child);
                    }
                }
                let _ = unsafe { NtDeleteKey(key.0) };
            }
            if let Some(key) = self.key.take() {
                remove(key);
            }
        }
    }

    fn link(root: HKEY, path: &str, target: &str) {
        create(root, path.rsplit_once('\\').unwrap().0);
        let path = wide_path(path).unwrap();
        let mut key = HKEY::default();
        check(unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(path.as_ptr()),
                None,
                None,
                REG_OPTION_CREATE_LINK,
                KEY_ALL_ACCESS,
                None,
                &mut key,
                None,
            )
        })
        .unwrap();
        let key = Key(key);
        let target = object_name(&create(root, target));
        let bytes: Vec<u8> = target.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        let name = wide("SymbolicLinkValue").unwrap();
        check(unsafe {
            RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_LINK, Some(&bytes))
        })
        .unwrap();
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryKey(
            key: HKEY,
            class: i32,
            data: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> NTSTATUS;
    }

    /// The full kernel name of a key, which is what a link has to contain.
    fn object_name(key: &Key) -> Vec<u16> {
        const KEY_NAME_INFORMATION: i32 = 3;
        let mut data = vec![0u8; 2048];
        let mut needed = 0;
        let status = unsafe {
            NtQueryKey(
                key.0,
                KEY_NAME_INFORMATION,
                data.as_mut_ptr(),
                data.len() as u32,
                &mut needed,
            )
        };
        status.ok().unwrap();
        let size = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let (units, _) = data[4..4 + size].as_chunks::<2>();
        units.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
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
    use super::testing::{ScratchKey, TestHive};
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
    fn a_link_below_a_key_keeps_the_whole_tree_and_the_linked_key() {
        let scratch = ScratchKey::new();
        scratch.create("Victim\\Child");
        scratch.create("Mine\\Foobar\\a\\deep");
        scratch.link("Mine\\Foobar\\z\\link", "Victim");
        assert!(scratch.exists("Mine\\Foobar\\z\\link\\Child"));

        for path in [
            "Mine\\Foobar",
            "Mine\\Foobar\\z\\link",
            "Mine\\Foobar\\z\\link\\Child",
        ] {
            let error = delete_tree(scratch.root, path).unwrap_err();
            assert_eq!(
                error.raw_os_error(),
                Some(ERROR_STOPPED_ON_SYMLINK.0 as i32),
                "{path}"
            );
        }
        assert!(scratch.exists("Victim\\Child"));
        assert!(scratch.exists("Mine\\Foobar\\a\\deep"));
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
