//! The only place that decides whether something may be deleted. It runs when leftovers are
//! listed and again right before each delete. Anything uncertain is refused.

use crate::error::{AppError, AppResult, ErrorCode};
use crate::launch::program_path;
use crate::matching::{claimed_names, install_names, normalize, publisher_names, usable_names};
use crate::registry::{Hive, expand_env};
use crate::scanner::AppInfo;
use std::collections::HashSet;
use std::ffi::c_void;
use std::fmt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::core::GUID;

/// The only keys whose values may be deleted. The keys themselves never are.
pub const RUN_KEYS: [(Hive, &str); 3] = [
    (
        Hive::Hklm,
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    ),
    (
        Hive::Hklm,
        "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
    ),
    (
        Hive::Hkcu,
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
    ),
];

const RESERVED: &[&str] = &[
    "microsoft",
    "classes",
    "policies",
    "clients",
    "registeredapplications",
    "odbc",
    "wow6432node",
    "windows",
    "windowsnt",
    "packages",
    "packagecache",
    "programs",
    "temp",
];

/// A vendor folder or key that must not even be looked into.
pub fn is_reserved_vendor(name: &str) -> bool {
    let name = normalize(name);
    name.is_empty() || name.starts_with("microsoft") || RESERVED.contains(&name.as_str())
}

// ─── Paths ────────────────────────────────────────────────────────────────────

/// An absolute path on a drive letter, without "..", streams or trailing dots.
#[derive(Debug, Clone)]
pub struct LocalPath {
    /// The drive ("C:") followed by every component.
    parts: Vec<String>,
}

impl PartialEq for LocalPath {
    fn eq(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len() && self.contains(other)
    }
}

impl Eq for LocalPath {}

impl fmt::Display for LocalPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.parts.join("\\"))?;
        if self.is_root() {
            f.write_str("\\")?;
        }
        Ok(())
    }
}

impl LocalPath {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_matches('"').replace('/', "\\");
        let (drive, rest) = text.split_at_checked(2)?;
        let is_drive = drive.ends_with(':') && drive.starts_with(|c: char| c.is_ascii_alphabetic());
        if !is_drive || !rest.starts_with('\\') {
            return None;
        }
        let mut parts = vec![drive.to_string()];
        for part in rest.split('\\').filter(|part| !part.is_empty()) {
            // Windows drops trailing dots and spaces, so "Windows." would reach "Windows".
            if part.ends_with(['.', ' '])
                || part.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c))
            {
                return None;
            }
            parts.push(part.to_string());
        }
        Some(Self { parts })
    }

    /// Reads a path the way Windows would: "." and ".." are resolved and trailing dots and
    /// spaces dropped. Only for paths that get protected.
    fn parse_loosely(text: &str) -> Option<Self> {
        let mut parts = text.split('\\');
        let mut path = Self::parse(&format!("{}\\", parts.next()?))?;
        for part in parts {
            match part.trim_end_matches(' ') {
                "" | "." => {}
                ".." if path.is_root() => {}
                ".." => path = path.parent()?,
                part => {
                    path = Self::parse(&path.join(part.trim_end_matches(['.', ' '])).to_string())?
                }
            }
        }
        Some(path)
    }

    fn from_canonical(path: &Path) -> Option<Self> {
        Self::parse(path.to_str()?.strip_prefix(r"\\?\")?)
    }

    fn is_root(&self) -> bool {
        self.parts.len() == 1
    }

    pub fn leaf(&self) -> &str {
        if self.is_root() {
            ""
        } else {
            &self.parts[self.parts.len() - 1]
        }
    }

    pub fn parent(&self) -> Option<Self> {
        (!self.is_root()).then(|| Self {
            parts: self.parts[..self.parts.len() - 1].to_vec(),
        })
    }

    pub fn join(&self, name: &str) -> Self {
        let mut parts = self.parts.clone();
        parts.push(name.to_string());
        Self { parts }
    }

    /// True if `other` is this path or lies below it.
    pub fn contains(&self, other: &Self) -> bool {
        self.parts.len() <= other.parts.len()
            && self
                .parts
                .iter()
                .zip(&other.parts)
                .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
    }

    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(self.to_string())
    }

    /// The path with links and 8.3 names resolved as far as it exists.
    fn real(&self) -> Option<Self> {
        let mut existing = self.clone();
        let mut missing = Vec::new();
        loop {
            if let Ok(path) = std::fs::canonicalize(existing.to_path_buf()) {
                let mut real = Self::from_canonical(&path)?;
                real.parts.extend(missing.into_iter().rev());
                return Some(real);
            }
            let parent = existing.parent()?;
            missing.push(existing.parts.pop()?);
            existing = parent;
        }
    }

    /// The path as written and as it really is. Protection has to hold for both.
    fn forms(&self) -> Vec<Self> {
        let mut forms = vec![self.clone()];
        forms.extend(self.real().filter(|real| real != self));
        forms
    }
}

/// Resolves an existing target to its real location. Refuses it if the target itself is a link,
/// because following the link would delete somebody else's data.
pub fn resolve_target(path: &LocalPath) -> AppResult<LocalPath> {
    let refused = || AppError::protected(format!("{path} is not a plain local folder"));
    let parent = path.parent().ok_or_else(refused)?;
    let metadata = std::fs::symlink_metadata(path.to_path_buf())?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(refused());
    }
    let parent = std::fs::canonicalize(parent.to_path_buf())?;
    let parent = LocalPath::from_canonical(&parent).ok_or_else(refused)?;
    // The target is no link, so this only turns an 8.3 last component into its real name.
    let real = std::fs::canonicalize(path.to_path_buf())?;
    LocalPath::from_canonical(&real)
        .filter(|real| real.parent().as_ref() == Some(&parent))
        .ok_or_else(refused)
}

// ─── Known folders ────────────────────────────────────────────────────────────

/// Raw locations of the folders Windows and the user rely on.
pub struct KnownFolders {
    pub windows: PathBuf,
    pub users: PathBuf,
    pub profile: PathBuf,
    pub public: PathBuf,
    pub program_files: Vec<PathBuf>,
    pub common_files: Vec<PathBuf>,
    /// Roaming, Local, LocalLow and ProgramData.
    pub data_roots: Vec<PathBuf>,
    /// Desktop, Documents, Downloads, Pictures, Music and Videos.
    pub personal: Vec<PathBuf>,
    pub own: PathBuf,
}

fn known_folder(id: &GUID) -> AppResult<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None)
            .map_err(|e| AppError::other(e.to_string()))?;
        let path = text.to_string();
        CoTaskMemFree(Some(text.0 as *const c_void));
        path.map(PathBuf::from)
            .map_err(|e| AppError::other(e.to_string()))
    }
}

pub fn system_folder() -> AppResult<PathBuf> {
    known_folder(&FOLDERID_System)
}

impl KnownFolders {
    pub fn live() -> AppResult<Self> {
        let all = |ids: &[GUID]| ids.iter().map(known_folder).collect::<AppResult<Vec<_>>>();
        let exe = std::env::current_exe()?;
        let own = exe
            .parent()
            .ok_or_else(|| AppError::other("The app folder is unknown"))?;
        Ok(Self {
            windows: known_folder(&FOLDERID_Windows)?,
            users: known_folder(&FOLDERID_UserProfiles)?,
            profile: known_folder(&FOLDERID_Profile)?,
            public: known_folder(&FOLDERID_Public)?,
            program_files: all(&[FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86])?,
            common_files: all(&[FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesCommonX86])?,
            data_roots: all(&[
                FOLDERID_RoamingAppData,
                FOLDERID_LocalAppData,
                FOLDERID_LocalAppDataLow,
                FOLDERID_ProgramData,
            ])?,
            personal: all(&[
                FOLDERID_Desktop,
                FOLDERID_Documents,
                FOLDERID_Downloads,
                FOLDERID_Pictures,
                FOLDERID_Music,
                FOLDERID_Videos,
            ])?,
            own: own.to_path_buf(),
        })
    }
}

/// Folder rules derived from `KnownFolders`.
pub struct ProtectedFolders {
    /// Refused together with everything inside and above.
    sealed: Vec<LocalPath>,
    /// Refused together with everything above, while children may be allowed.
    shared: Vec<LocalPath>,
    users: Vec<LocalPath>,
    profile: Vec<LocalPath>,
    public: Vec<LocalPath>,
    pub data_roots: Vec<LocalPath>,
}

impl ProtectedFolders {
    pub fn new(known: &KnownFolders) -> AppResult<Self> {
        let required = |path: &Path| {
            path.to_str()
                .and_then(LocalPath::parse)
                .map(|p| p.forms())
                .ok_or_else(|| {
                    AppError::other(format!("Unusable system folder: {}", path.display()))
                })
        };
        // A redirected folder on a network share is skipped: network targets are refused anyway.
        let optional = |paths: &[PathBuf]| {
            paths
                .iter()
                .filter_map(|path| LocalPath::parse(path.to_str()?))
                .flat_map(|path| path.forms())
                .collect::<Vec<_>>()
        };
        let users = required(&known.users)?;
        let profile = required(&known.profile)?;
        let public = required(&known.public)?;
        let data_roots = optional(&known.data_roots);

        let mut sealed = required(&known.windows)?;
        sealed.extend(optional(&known.common_files));
        sealed.extend(optional(std::slice::from_ref(&known.own)));
        let mut shared = optional(&known.program_files);
        for root in &data_roots {
            for child in ["Microsoft", "Packages", "Temp", "Package Cache"] {
                sealed.extend(root.join(child).forms());
            }
            shared.extend(root.join("Programs").forms());
        }
        shared.extend(optional(&known.personal));
        shared.extend(
            [&data_roots, &users, &profile, &public]
                .into_iter()
                .flatten()
                .cloned(),
        );
        Ok(Self {
            sealed,
            shared,
            users,
            profile,
            public,
            data_roots,
        })
    }

    fn is_shared_root(&self, path: &LocalPath) -> bool {
        path.is_root() || self.shared.iter().any(|shared| path.contains(shared))
    }

    /// Checks a folder against Windows, the user's folders and the app's own folder.
    fn check(&self, path: &LocalPath) -> AppResult<()> {
        let inside = |roots: &[LocalPath]| roots.iter().any(|root| root.contains(path));
        let is_sealed = self
            .sealed
            .iter()
            .any(|sealed| sealed.contains(path) || path.contains(sealed));
        let is_other_user = inside(&self.users) && !inside(&self.profile) && !inside(&self.public);
        let is_public_child = path.parent().is_some_and(|p| self.public.contains(&p));
        if is_sealed || self.is_shared_root(path) || is_other_user || is_public_child {
            return Err(AppError::protected(format!("{path} is a protected folder")));
        }
        Ok(())
    }
}

// ─── The guard ────────────────────────────────────────────────────────────────

/// Everything known about the removed program and the programs that are still installed.
pub struct Guard<'a> {
    folders: &'a ProtectedFolders,
    names: HashSet<String>,
    publishers: HashSet<String>,
    /// The real location of the registered install folder, if it is safe to delete.
    install: Option<LocalPath>,
    other_names: HashSet<String>,
    other_folders: Vec<LocalPath>,
}

impl<'a> Guard<'a> {
    pub fn new(folders: &'a ProtectedFolders, removed: &AppInfo, installed: &[AppInfo]) -> Self {
        let mut publishers = publisher_names(removed.publisher.as_deref().unwrap_or_default());
        publishers.retain(|name| !is_reserved_vendor(name));
        let mut is_location_unknown = false;
        let mut other_folders = Vec::new();
        for app in installed {
            let (found, is_unknown) = program_folders(app);
            other_folders.extend(found.iter().flat_map(LocalPath::forms));
            is_location_unknown |= is_unknown;
        }
        // Entries that point at a shared root or into Windows (msiexec) own nothing there.
        other_folders.retain(|path| {
            !folders.is_shared_root(path)
                && !folders.sealed.iter().any(|sealed| sealed.contains(path))
        });
        let mut guard = Self {
            folders,
            names: usable_names(removed, installed),
            publishers,
            install: None,
            other_names: installed.iter().flat_map(claimed_names).collect(),
            other_folders,
        };
        // The install folder can be anywhere, so any program with an unknown location may share it.
        if is_location_unknown {
            return guard;
        }
        let install = removed.install_location.as_deref().and_then(install_folder);
        let install = install.and_then(|path| match resolve_target(&path) {
            Ok(real) => Some(real),
            // Startup entries may still point into a folder that is already gone.
            Err(e) if e.code == ErrorCode::NotFound => Some(path.real().unwrap_or(path)),
            Err(_) => None,
        });
        let names = install_names(removed, installed);
        guard.install = install.filter(|path| {
            names.contains(&normalize(path.leaf())) && guard.check_location(path).is_ok()
        });
        guard
    }

    pub fn matches(&self, name: &str) -> bool {
        self.names.contains(&normalize(name))
    }

    pub fn is_publisher(&self, name: &str) -> bool {
        !is_reserved_vendor(name) && self.publishers.contains(&normalize(name))
    }

    pub fn install_folder(&self) -> Option<&LocalPath> {
        self.install.as_ref()
    }

    fn check_location(&self, path: &LocalPath) -> AppResult<()> {
        self.folders.check(path)?;
        let is_shared = self
            .other_folders
            .iter()
            .any(|other| other.contains(path) || path.contains(other));
        if is_shared {
            return Err(AppError::protected(format!(
                "{path} belongs to another installed program"
            )));
        }
        Ok(())
    }

    /// Checks a resolved folder or file: it must carry the program's name, sit where the
    /// program's own data is expected, and touch nothing protected.
    pub fn check_path(&self, path: &LocalPath) -> AppResult<()> {
        let roots = &self.folders.data_roots;
        let parent = path.parent();
        let vendor_root = parent
            .as_ref()
            .filter(|vendor| self.is_publisher(vendor.leaf()))
            .and_then(LocalPath::parent);
        let is_data = self.matches(path.leaf())
            && (parent.is_some_and(|p| roots.contains(&p))
                || vendor_root.is_some_and(|p| roots.contains(&p)));
        if !is_data && self.install.as_ref() != Some(path) {
            return Err(AppError::protected(format!(
                "{path} is not known to belong to the removed program"
            )));
        }
        self.check_location(path)
    }

    /// Allows only SOFTWARE[\WOW6432Node]\<product> and SOFTWARE[\WOW6432Node]\<vendor>\<product>.
    pub fn check_key(&self, path: &str) -> AppResult<()> {
        let mut parts: Vec<&str> = path.split('\\').collect();
        let starts_with = |parts: &[&str], name: &str| {
            parts.first().is_some_and(|p| p.eq_ignore_ascii_case(name))
        };
        let in_software = starts_with(&parts, "SOFTWARE");
        parts.remove(0);
        if starts_with(&parts, "WOW6432Node") {
            parts.remove(0);
        }
        let allowed = in_software
            && match parts[..] {
                [product] => {
                    !RESERVED.contains(&normalize(product).as_str()) && self.matches(product)
                }
                [vendor, product] => self.is_publisher(vendor) && self.matches(product),
                _ => false,
            };
        if allowed {
            Ok(())
        } else {
            Err(AppError::protected(format!("{path} is a protected key")))
        }
    }

    /// Refuses a folder or key if anything inside is named after an installed program.
    pub fn check_contents(&self, path: &str, names: &[String]) -> AppResult<()> {
        if names
            .iter()
            .any(|name| self.other_names.contains(&normalize(name)))
        {
            return Err(AppError::protected(format!(
                "{path} is shared with another installed program"
            )));
        }
        Ok(())
    }

    /// Checks a startup value by its name or by the program it starts.
    pub fn check_run_value(
        &self,
        hive: Hive,
        key: &str,
        name: &str,
        command: Option<&str>,
    ) -> AppResult<()> {
        let refused = || AppError::protected(format!("{name} is not a known startup entry"));
        let is_run_key = RUN_KEYS
            .iter()
            .any(|(h, k)| *h == hive && k.eq_ignore_ascii_case(key));
        if !is_run_key || name.is_empty() {
            return Err(refused());
        }
        let programs = command
            .and_then(program_path)
            .and_then(|path| LocalPath::parse(&path))
            .map(|path| path.forms())
            .unwrap_or_default();
        let inside = |paths: &[LocalPath], roots: &[LocalPath]| {
            paths.iter().any(|p| roots.iter().any(|r| r.contains(p)))
        };
        let mentioned: Vec<LocalPath> = mentioned_paths(command.unwrap_or_default(), false)
            .iter()
            .flat_map(LocalPath::forms)
            .collect();
        let is_own = self.matches(name) || inside(&programs, self.install.as_slice());
        if !is_own || inside(&mentioned, &self.other_folders) {
            return Err(refused());
        }
        Ok(())
    }
}

fn install_folder(text: &str) -> Option<LocalPath> {
    LocalPath::parse(&expand_env(text))
}

/// Folders an installed program is known to use, and whether its own location is unknown.
fn program_folders(app: &AppInfo) -> (Vec<LocalPath>, bool) {
    let install = app.install_location.as_deref().unwrap_or_default();
    let mut folders = mentioned_paths(install, true);
    let is_unknown = folders.is_empty() && may_be_local(&expand_env(install));
    for command in [
        &app.icon_path,
        &app.uninstall_string,
        &app.quiet_uninstall_string,
    ] {
        folders.extend(mentioned_paths(
            command.as_deref().unwrap_or_default(),
            false,
        ));
    }
    (folders, is_unknown)
}

/// True for text that looks like a path and is not on a network share.
fn may_be_local(text: &str) -> bool {
    let text = text.trim().trim_matches('"').replace('/', "\\");
    let is_network = match text.strip_prefix(r"\\") {
        Some(rest) => match rest.strip_prefix(r"?\").or(rest.strip_prefix(r".\")) {
            Some(device) => device.to_ascii_uppercase().starts_with("UNC\\"),
            None => true,
        },
        None => false,
    };
    !is_network && text.contains([':', '\\', '%'])
}

/// Every drive path found anywhere in `text`, with a file replaced by its folder. This is a
/// generous guess that may only be used to protect folders, never to allow a delete.
fn mentioned_paths(text: &str, is_single_path: bool) -> Vec<LocalPath> {
    const FILE_ENDINGS: [&str; 16] = [
        ".exe", ".com", ".bat", ".cmd", ".dll", ".msi", ".ocx", ".cpl", ".vbs", ".js", ".ps1",
        ".jar", ".ico", ".lnk", ".hta", ".scr",
    ];
    let text = expand_env(text).replace('/', "\\");
    let starts: Vec<usize> = text
        .match_indices(":\\")
        .filter(|(colon, _)| text[..*colon].ends_with(|c: char| c.is_ascii_alphabetic()))
        .map(|(colon, _)| colon - 1)
        .collect();
    let mut found = Vec::new();
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(text.len());
        let path = &text[start..end];
        let path = path
            .split(|c: char| c.is_control() || "<>\"|?*".contains(c))
            .next()
            .unwrap_or_default();
        let lower = path.to_ascii_lowercase();
        let files: Vec<LocalPath> = FILE_ENDINGS
            .iter()
            .flat_map(|ending| lower.match_indices(ending))
            .map(|(at, ending)| at + ending.len())
            .filter(|&end| !path[end..].starts_with(|c: char| c.is_alphanumeric()))
            .filter_map(|end| LocalPath::parse_loosely(&path[..end])?.parent())
            .collect();
        if files.is_empty() && !is_single_path && !text[..start].ends_with('"') {
            // Without quotes, arguments may follow the path after any of these.
            let ends = path.match_indices([' ', ',', ';', '&']);
            found.extend(ends.filter_map(|(end, _)| LocalPath::parse_loosely(&path[..end])));
        }
        if files.is_empty() || is_single_path {
            found.extend(LocalPath::parse_loosely(path));
        }
        found.extend(files);
    }
    found
}
#[cfg(test)]
pub mod testing {
    use super::*;

    /// A fake Windows layout below `drive`.
    pub fn known_folders(drive: &Path) -> KnownFolders {
        let at = |path: &str| drive.join(path);
        let home = |path: &str| at("Users\\me").join(path);
        KnownFolders {
            windows: at("Windows"),
            users: at("Users"),
            profile: at("Users\\me"),
            public: at("Users\\Public"),
            program_files: vec![at("Program Files"), at("Program Files (x86)")],
            common_files: vec![
                at("Program Files\\Common Files"),
                at("Program Files (x86)\\Common Files"),
            ],
            data_roots: vec![
                home("AppData\\Roaming"),
                home("AppData\\Local"),
                home("AppData\\LocalLow"),
                at("ProgramData"),
            ],
            personal: [
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Music",
                "Videos",
            ]
            .map(home)
            .to_vec(),
            own: at("Program Files\\SRI Uninstaller"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::known_folders;
    use super::*;
    use crate::matching::testing::app;
    use crate::testing::TempDir;
    use std::fs;

    fn folders() -> ProtectedFolders {
        ProtectedFolders::new(&known_folders(Path::new(r"C:\"))).unwrap()
    }

    fn local(path: &str) -> LocalPath {
        LocalPath::parse(path).unwrap_or_else(|| panic!("{path} should parse"))
    }

    fn at(name: &str, install: &str) -> AppInfo {
        AppInfo {
            install_location: Some(install.into()),
            ..app(name, "")
        }
    }

    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn only_plain_local_paths_parse() {
        for path in [
            "",
            "   ",
            "Foo",
            r"\Foo",
            r"C:Foo",
            "C:",
            r"\\server\share\Foo",
            r"\\?\C:\Foo",
            r"\\.\C:\Foo",
            r"C:\Foo\..\Windows",
            r"C:\Foo\..",
            r"C:\.",
            r"C:\Windows.",
            r"C:\Windows \Foo",
            r"C:\Foo\. ",
            r"C:\Foo:stream",
            r"C:\Foo*",
            "C:\\Foo\0",
            r"%ProgramFiles%\Foo",
        ] {
            assert!(LocalPath::parse(path).is_none(), "{path:?}");
        }
        for (path, expected) in [
            (r#" "C:\Foo Bar\" "#, r"C:\Foo Bar"),
            ("C:/Foo//Bar/", r"C:\Foo\Bar"),
            (r"D:\", r"D:\"),
        ] {
            assert_eq!(local(path).to_string(), expected);
        }
        assert!(local(r"c:\foo") == local(r"C:\FOO"));
        assert!(!local(r"C:\Foo").contains(&local(r"C:\Foobar")));
    }

    #[test]
    fn protected_folders_are_refused() {
        let folders = folders();
        for path in [
            r"C:\",
            r"D:\",
            r"C:\Windows",
            r"c:\WINDOWS\System32\Foobar",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\Program Files\Common Files",
            r"C:\Program Files\Common Files\Foobar",
            r"C:\Program Files\SRI Uninstaller",
            r"C:\Program Files\SRI Uninstaller\Foobar",
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft",
            r"C:\ProgramData\Microsoft\Foobar",
            r"C:\ProgramData\Package Cache",
            r"C:\Users",
            r"C:\Users\me",
            r"C:\Users\other",
            r"C:\Users\other\AppData\Local\Foobar",
            r"C:\Users\Public",
            r"C:\Users\Public\Foobar",
            r"C:\Users\me\AppData",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local",
            r"C:\Users\me\AppData\LocalLow",
            r"C:\Users\me\AppData\Local\Microsoft",
            r"C:\Users\me\AppData\Local\Packages",
            r"C:\Users\me\AppData\Local\Temp",
            r"C:\Users\me\AppData\Local\Programs",
            r"C:\Users\me\Desktop",
            r"C:\Users\me\Documents",
            r"C:\Users\me\Downloads",
            r"C:\Users\me\Pictures",
            r"C:\Users\me\Music",
            r"C:\Users\me\Videos",
        ] {
            let error = folders.check(&local(path)).expect_err(path);
            assert_eq!(error.code, ErrorCode::Protected, "{path}");
        }
        for path in [
            r"C:\Program Files\Foobar",
            r"C:\Users\me\AppData\Local\Foobar",
            r"C:\Users\me\AppData\Local\Programs\Foobar",
            r"C:\ProgramData\Foobar",
            r"D:\Games\Foobar",
        ] {
            assert!(folders.check(&local(path)).is_ok(), "{path}");
        }
    }

    #[test]
    fn redirected_personal_folders_and_their_parents_are_refused() {
        let mut known = known_folders(Path::new(r"C:\"));
        known.personal = vec![r"D:\Mine\Documents".into(), r"\\nas\home\Desktop".into()];
        let folders = ProtectedFolders::new(&known).unwrap();
        for path in [r"D:\Mine", r"D:\Mine\Documents"] {
            assert!(folders.check(&local(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn install_folder_needs_the_name_and_no_other_program() {
        let folders = folders();
        let portable = |icon: &str| AppInfo {
            icon_path: Some(icon.into()),
            ..app("Neighbour", "")
        };
        let uninstaller = AppInfo {
            uninstall_string: Some(r"C:\Program Files\Foobar\sub\un.exe /S".into()),
            ..app("Neighbour", "")
        };
        let cases: &[(&str, &[AppInfo], bool)] = &[
            (r"C:\Program Files\Foobar", &[], true),
            (r"D:\Games\Foobar\", &[], true),
            // The folder is not named after the program
            (r"D:\Games", &[], false),
            (r"D:\", &[], false),
            (r"C:\Program Files", &[], false),
            (r"C:\Program Files\Foobar 2", &[], false),
            (r"C:\Program Files\Foobar\bin", &[], false),
            (r"C:\Windows\Foobar", &[], false),
            (r"\\server\share\Foobar", &[], false),
            (r"C:\x\..\Foobar", &[], false),
            ("Foobar", &[], false),
            // Equal to, containing or inside another program's folder
            (r"D:\Games\Foobar", &[at("N", r"d:\games\foobar")], false),
            (
                r"D:\Games\Foobar",
                &[at("N", r"D:\Games\Foobar\Mod")],
                false,
            ),
            (r"D:\Games\Foobar", &[at("N", r"D:\Games")], false),
            (r"D:\Games\Foobar", &[at("N", r"D:\Games\Foobar 2")], true),
            (
                r"D:\Games\Foobar",
                &[portable(r#""D:\Games\Foobar\x.exe",0"#)],
                false,
            ),
            (
                r"D:\Games\Foobar",
                &[portable(r"D:\Games\Foobar\x.ico,-5")],
                false,
            ),
            (r"C:\Program Files\Foobar", &[uninstaller], false),
            // A neighbour registered at a shared root owns nothing in particular
            (
                r"C:\Program Files\Foobar",
                &[at("N", r"C:\Program Files")],
                true,
            ),
        ];
        for (install, installed, allowed) in cases {
            let guard = Guard::new(&folders, &at("Foobar", install), installed);
            assert_eq!(guard.install.is_some(), *allowed, "{install}");
            if let Some(path) = LocalPath::parse(install) {
                assert_eq!(guard.check_path(&path).is_ok(), *allowed, "{install}");
            }
        }
    }

    #[test]
    fn a_neighbour_protects_its_folder_however_it_is_written() {
        let folders = folders();
        let removed = at("Foobar", r"D:\Games\Foobar");
        let is_offered = |neighbour: AppInfo| {
            let guard = Guard::new(&folders, &removed, &[neighbour]);
            guard.install.is_some()
        };
        for command in [
            r"D:\Games\Foobar\un.bat /S",
            r"D:\Games\Foobar\un /S",
            "D:/Games/Foobar/un.exe",
            r"\\?\D:\Games\Foobar\x.exe",
            r"rundll32.exe D:\Games\Foobar\un.dll,Entry",
            r"rundll32.exe C:\Windows\a.dll,Entry D:\Games\Foobar\un.inf",
            r#"cmd.exe /c "D:\Games\Foobar\un.bat""#,
            r"cmd.exe /c rd /s D:\Games\Foobar & echo done",
            r#"msiexec /x a.msi DIR="D:\Games\Foobar""#,
            r#""D:\Games\Foobar\un.exe"#,
        ] {
            let uninstall = AppInfo {
                uninstall_string: Some(command.into()),
                ..app("Neighbour", "")
            };
            assert!(!is_offered(uninstall), "{command}");
            let icon = AppInfo {
                icon_path: Some(command.into()),
                ..app("Neighbour", "")
            };
            assert!(!is_offered(icon), "{command}");
        }
        for (install, offered) in [
            (r"\\?\D:\Games\Foobar", false),
            (r"D:\Games\Foobar\.", false),
            (r"D:\Games\Other\..\Foobar", false),
            (r"D:\Games\Foobar. ", false),
            (r"D:\Games\Foobar\un.exe", false),
            // Not understood, so it could be the same folder
            (r"\Games\Foobar", false),
            (r"D:Foobar", false),
            (r"\\?\Volume{0}\Games\Foobar", false),
            (r"%SRI_UNKNOWN%\Foobar", false),
            (r"\\server\share\Foobar", true),
            (r"\\?\UNC\server\share\Foobar", true),
            (r"D:\Games\Foobar 2", true),
            ("unknown", true),
            (" ", true),
        ] {
            assert_eq!(is_offered(at("Neighbour", install)), offered, "{install}");
        }
    }

    #[test]
    fn data_folders_need_an_exact_name_in_an_expected_place() {
        let folders = folders();
        let firefox = Guard::new(&folders, &app("Firefox", "Mozilla Corporation"), &[]);
        let roaming = r"C:\Users\me\AppData\Roaming";
        for (path, allowed) in [
            (r"Firefox", true),
            (r"Mozilla\Firefox", true),
            (r"Mozilla", false),
            (r"Firefoxy", false),
            (r"Fire", false),
            (r"Mozilla\Thunderbird", false),
            (r"Other\Firefox", false),
            (r"Microsoft\Firefox", false),
            (r"Mozilla\Firefox\Profiles", false),
        ] {
            let path = local(roaming).join(path);
            let path = local(&path.to_string());
            assert_eq!(firefox.check_path(&path).is_ok(), allowed, "{path}");
        }
        let outside = local(r"C:\Program Files\Firefox");
        assert!(firefox.check_path(&outside).is_err());

        let git = Guard::new(&folders, &app("Git", "Git"), &[]);
        let logitech = local(roaming).join("Logitech");
        assert!(git.check_path(&logitech).is_err());
    }

    #[test]
    fn registry_keys_follow_the_allow_list() {
        let folders = folders();
        let guard = Guard::new(&folders, &app("Foobar", "Acme Inc."), &[]);
        for (path, allowed) in [
            (r"SOFTWARE\Foobar", true),
            (r"Software\foo bar", true),
            (r"SOFTWARE\WOW6432Node\Foobar", true),
            (r"SOFTWARE\Acme\Foobar", true),
            (r"SOFTWARE\WOW6432Node\Acme\Foobar", true),
            ("", false),
            ("SOFTWARE", false),
            (r"SOFTWARE\", false),
            (r"SOFTWARE\\Foobar", false),
            (r"SOFTWARE\Acme\", false),
            (r"SOFTWARE\Acme", false),
            (r"SOFTWARE\WOW6432Node", false),
            (r"SOFTWARE\WOW6432Node\WOW6432Node\Foobar", false),
            (r"SOFTWARE\Microsoft", false),
            (r"SOFTWARE\Microsoft\Foobar", false),
            (r"SOFTWARE\Classes\Foobar", false),
            (r"SOFTWARE\Policies\Foobar", false),
            (r"SOFTWARE\Clients\Foobar", false),
            (r"SOFTWARE\ODBC\Foobar", false),
            (r"SOFTWARE\RegisteredApplications", false),
            (r"SOFTWARE\Acme\Foobar\Settings", false),
            (r"SOFTWARE\Acme\Foobar2", false),
            (r"SOFTWARE\..", false),
            (r"SYSTEM\Foobar", false),
            (r"SYSTEM\CurrentControlSet", false),
            (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", false),
        ] {
            assert_eq!(guard.check_key(path).is_ok(), allowed, "{path:?}");
        }
    }

    #[test]
    fn microsoft_is_never_a_vendor_to_look_into() {
        let folders = folders();
        for publisher in [
            "Microsoft",
            "Microsoft Corporation",
            "Microsoft Corporations",
        ] {
            let guard = Guard::new(&folders, &app("Foobar", publisher), &[]);
            for vendor in ["Microsoft", "Microsoft Corporation", publisher] {
                assert!(!guard.is_publisher(vendor));
                assert!(
                    guard
                        .check_key(&format!("SOFTWARE\\{vendor}\\Foobar"))
                        .is_err()
                );
                assert!(guard.check_key(&format!("SOFTWARE\\{vendor}")).is_err());
            }
        }
    }

    #[test]
    fn keys_of_installed_programs_are_refused() {
        let folders = folders();
        let removed = AppInfo {
            source: crate::scanner::AppSource::HklmX86,
            ..app("Foobar", "")
        };
        let guard = Guard::new(&folders, &removed, &[app("Foobar", "")]);
        assert!(guard.check_key(r"SOFTWARE\Foobar").is_err());

        let guard = Guard::new(&folders, &app("Foobar", ""), &[app("Barbaz 2.0", "")]);
        let check = |name: &str| guard.check_contents(r"SOFTWARE\Foobar", &[name.into()]);
        assert!(check("Settings").is_ok());
        assert!(check("Barbaz").is_err());
    }

    #[test]
    fn startup_values_match_by_name_or_program() {
        let folders = folders();
        let neighbour = at("Neighbour", r"C:\Program Files\Neighbour");
        let removed = at("Foobar", r"C:\Program Files\Foobar");
        let guard = Guard::new(&folders, &removed, &[neighbour]);
        let (hive, run) = RUN_KEYS[2];
        let own = Some(r#""C:\Program Files\Foobar\bin\x.exe" -min"#);
        let own_unquoted = Some(r"C:\Program Files\foobar\x.exe -min");
        let other = Some(r"C:\Program Files\Neighbour\n.exe");
        for (key, name, command, allowed) in [
            (run, "Foobar", None, true),
            (run, "Foobar", own, true),
            (run, "Tray", own, true),
            (run, "Tray", own_unquoted, true),
            (run, "Foobar", other, false),
            (run, "Tray", other, false),
            (
                run,
                "Foobar",
                Some(r#"cmd /c "C:\Program Files\Neighbour\n.bat""#),
                false,
            ),
            (run, "FoobarHelper", None, false),
            (run, "Foo", None, false),
            (run, "", own, false),
            (run, "Tray", Some(r"C:\Program Files\Foobar2\x.exe"), false),
            (
                run,
                "Tray",
                Some(r"C:\Program Files\Foobar\..\x.exe"),
                false,
            ),
            (r"SOFTWARE\Foobar", "Foobar", own, false),
            (RUN_KEYS[1].1, "Foobar", own, false),
        ] {
            let result = guard.check_run_value(hive, key, name, command);
            assert_eq!(result.is_ok(), allowed, "{key} {name} {command:?}");
        }

        // An install folder that is not the program's own proves nothing about what is inside.
        let games = Guard::new(&folders, &at("Foobar", r"D:\Games"), &[]);
        let command = Some(r"D:\Games\Other\x.exe");
        assert!(games.check_run_value(hive, run, "Tray", command).is_err());
    }

    #[test]
    fn short_names_resolve_before_the_check() {
        let known = KnownFolders::live().unwrap();
        let folders = ProtectedFolders::new(&known).unwrap();
        for path in [r"C:\PROGRA~1", r"C:\PROGRA~2", r"C:\PROGRA~3"] {
            // 8.3 names can be switched off, then the path does not exist.
            match resolve_target(&local(path)) {
                Ok(real) => {
                    assert!(!real.to_string().contains('~'));
                    assert!(folders.check(&real).is_err(), "{path} -> {real}");
                }
                Err(error) => assert_eq!(error.code, ErrorCode::NotFound),
            }
        }
    }

    #[test]
    fn a_junction_target_is_refused_and_never_followed() {
        let temp = TempDir::new();
        let data = temp.path().join("data");
        let link = temp.path().join("Foobar");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("keep.txt"), "x").unwrap();
        junction(&link, &data);

        let link = local(link.to_str().unwrap());
        assert_eq!(
            resolve_target(&link).unwrap_err().code,
            ErrorCode::Protected
        );
        // Below a junction the real location is what gets checked.
        fs::create_dir(data.join("Foobar")).unwrap();
        let real = resolve_target(&link.join("Foobar")).unwrap();
        assert_eq!(real, local(data.join("Foobar").to_str().unwrap()));
        assert_eq!(
            resolve_target(&link.join("none")).unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn a_program_registered_through_a_junction_protects_the_real_folder() {
        let temp = TempDir::new();
        let real = temp.path().join("disk\\Foobar");
        fs::create_dir_all(&real).unwrap();
        let link = temp.path().join("link");
        junction(&link, &real);

        let folders = ProtectedFolders::new(&known_folders(&temp.path().join("drive"))).unwrap();
        let real = real.to_str().unwrap();
        let removed = at("Foobar", real);
        let path = resolve_target(&local(real)).unwrap();
        assert!(
            Guard::new(&folders, &removed, &[])
                .check_path(&path)
                .is_ok()
        );
        let other = at("Neighbour", link.to_str().unwrap());
        assert!(
            Guard::new(&folders, &removed, &[other])
                .check_path(&path)
                .is_err()
        );
    }
}
