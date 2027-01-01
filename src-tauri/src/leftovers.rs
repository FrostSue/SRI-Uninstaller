//! Finds and deletes what a removed program left behind. Every decision is made by `safety`.

use crate::error::{AppError, AppResult, ErrorCode};
use crate::registry::{self, Hive, Hives};
use crate::safety::{
    Guard, KnownFolders, LocalPath, ProtectedFolders, RUN_KEYS, is_reserved_vendor, resolve_target,
};
use crate::scanner::{AppInfo, AppKey, read_inventory};
use std::fs;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Folder(LocalPath),
    File(LocalPath),
    Key {
        hive: Hive,
        path: String,
    },
    /// A single value. The key that holds it is never deleted.
    Value {
        hive: Hive,
        key: String,
        name: String,
    },
}

impl Target {
    pub fn kind(&self) -> &'static str {
        match self {
            Target::Folder(_) => "folder",
            Target::File(_) => "file",
            Target::Key { .. } => "registry_key",
            Target::Value { .. } => "registry_value",
        }
    }

    pub fn display_path(&self) -> String {
        match self {
            Target::Folder(path) | Target::File(path) => path.to_string(),
            Target::Key { hive, path } => format!("{}\\{path}", hive.label()),
            Target::Value { hive, key, name } => format!("{}\\{key}\\{name}", hive.label()),
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Target::Folder(_) => "Program folder",
            Target::File(_) => "Program file",
            Target::Key { .. } => "Program registry key",
            Target::Value { .. } => "Startup entry",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Leftover {
    pub target: Target,
    pub description: &'static str,
}

/// Only a missing Uninstall key proves removal. Any other answer blocks.
pub fn ensure_removed(hives: &Hives, app: &AppKey) -> AppResult<()> {
    match registry::open(hives.root(app.source.hive()), &app.path()) {
        Ok(_) => Err(AppError::new(
            ErrorCode::StillInstalled,
            "The program is still installed",
        )),
        Err(e) if registry::is_missing(&e) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// An unreadable entry may be the owner of what would be deleted, so it is an error here.
fn installed_programs(hives: &Hives) -> AppResult<Vec<AppInfo>> {
    let inventory = read_inventory(hives);
    match inventory.error {
        Some(error) => Err(error.into()),
        None => Ok(inventory.entries),
    }
}

/// Re-reads the target and passes it through the guard. Returns it with its real location.
fn verify(hives: &Hives, guard: &Guard, target: &Target) -> AppResult<Target> {
    match target {
        Target::Folder(path) | Target::File(path) => {
            let real = resolve_target(path)?;
            guard.check_path(&real)?;
            let is_folder = fs::symlink_metadata(real.to_path_buf())?.is_dir();
            let verified = if is_folder {
                guard.check_contents(&real.to_string(), &folder_contents(&real)?)?;
                Target::Folder(real)
            } else {
                Target::File(real)
            };
            if verified.kind() != target.kind() {
                return Err(AppError::protected(format!("{path} has changed")));
            }
            Ok(verified)
        }
        Target::Key { hive, path } => {
            guard.check_key(path)?;
            guard.check_contents(path, &registry::descendants(hives.root(*hive), path)?)?;
            Ok(target.clone())
        }
        Target::Value { hive, key, name } => {
            let opened = registry::open(hives.root(*hive), key)?;
            let command = registry::read_string(&opened, name)?;
            guard.check_run_value(*hive, key, name, command.as_deref())?;
            Ok(target.clone())
        }
    }
}

pub fn scan(hives: &Hives, known: &KnownFolders, removed: &AppInfo) -> AppResult<Vec<Leftover>> {
    ensure_removed(hives, &removed.key())?;
    let folders = ProtectedFolders::new(known)?;
    let guard = Guard::new(&folders, removed, &installed_programs(hives)?);

    let mut candidates = folder_candidates(&guard, &folders);
    candidates.extend(key_candidates(hives, &guard)?);
    candidates.extend(value_candidates(hives)?);

    let mut found: Vec<Leftover> = Vec::new();
    for candidate in candidates {
        let Ok(target) = verify(hives, &guard, &candidate) else {
            continue;
        };
        if found.iter().all(|item| item.target != target) {
            let description = target.description();
            found.push(Leftover {
                target,
                description,
            });
        }
    }
    Ok(found)
}

fn folder_candidates(guard: &Guard, folders: &ProtectedFolders) -> Vec<Target> {
    let mut found: Vec<Target> = guard
        .install_folder()
        .cloned()
        .into_iter()
        .map(Target::Folder)
        .collect();
    for root in &folders.data_roots {
        found.extend(matching_children(guard, root));
        for (name, is_folder) in children(root) {
            if is_folder && guard.is_publisher(&name) {
                found.extend(matching_children(guard, &root.join(&name)));
            }
        }
    }
    found
}

fn matching_children(guard: &Guard, folder: &LocalPath) -> Vec<Target> {
    children(folder)
        .into_iter()
        .filter(|(name, _)| guard.matches(name))
        .map(|(name, is_folder)| {
            let path = folder.join(&name);
            if is_folder {
                Target::Folder(path)
            } else {
                Target::File(path)
            }
        })
        .collect()
}

/// Names of the direct children and whether each is a folder. Links count as neither.
fn children(folder: &LocalPath) -> Vec<(String, bool)> {
    let Ok(entries) = fs::read_dir(folder.to_path_buf()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            let name = entry.file_name().into_string().ok()?;
            (kind.is_dir() || kind.is_file()).then_some((name, kind.is_dir()))
        })
        .collect()
}

/// Names of everything below a folder, without following links. Fails if a part is unreadable.
fn folder_contents(folder: &LocalPath) -> AppResult<Vec<String>> {
    let unknown = |e: std::io::Error| match AppError::from(e) {
        // "Not found" means gone to the callers, but here it means the folder is not fully known.
        e if e.code == ErrorCode::NotFound => AppError::other(e.message),
        e => e,
    };
    let mut names = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).map_err(unknown)? {
            let entry = entry.map_err(unknown)?;
            if entry.file_type().map_err(unknown)?.is_dir() {
                pending.push(entry.path());
            }
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

/// A missing key has no children. Any other failure would make the scan look clean.
fn subkeys(hives: &Hives, hive: Hive, path: &str) -> AppResult<Vec<String>> {
    match registry::subkeys(hives.root(hive), path) {
        Ok(names) => Ok(names),
        Err(e) if registry::is_missing(&e) => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn key_candidates(hives: &Hives, guard: &Guard) -> AppResult<Vec<Target>> {
    let mut found = Vec::new();
    for hive in [Hive::Hklm, Hive::Hkcu] {
        for base in ["SOFTWARE", "SOFTWARE\\WOW6432Node"] {
            for name in subkeys(hives, hive, base)? {
                let path = format!("{base}\\{name}");
                if guard.is_publisher(&name) && !is_reserved_vendor(&name) {
                    let products = subkeys(hives, hive, &path)?;
                    found.extend(products.iter().filter(|p| guard.matches(p)).map(|product| {
                        Target::Key {
                            hive,
                            path: format!("{path}\\{product}"),
                        }
                    }));
                }
                if guard.matches(&name) {
                    found.push(Target::Key { hive, path });
                }
            }
        }
    }
    Ok(found)
}

fn value_candidates(hives: &Hives) -> AppResult<Vec<Target>> {
    let mut found = Vec::new();
    for (hive, key) in RUN_KEYS {
        let names = match registry::value_names(hives.root(hive), key) {
            Ok(names) => names,
            Err(e) if registry::is_missing(&e) => continue,
            Err(e) => return Err(e.into()),
        };
        found.extend(names.into_iter().map(|name| Target::Value {
            hive,
            key: key.into(),
            name,
        }));
    }
    Ok(found)
}

/// Deletes one leftover after repeating every check. A target that is already gone is a success.
pub fn delete(
    hives: &Hives,
    known: &KnownFolders,
    removed: &AppInfo,
    target: &Target,
) -> AppResult<()> {
    ensure_removed(hives, &removed.key())?;
    let folders = ProtectedFolders::new(known)?;
    let guard = Guard::new(&folders, removed, &installed_programs(hives)?);
    let is_gone = |result: &AppResult<Target>| {
        result
            .as_ref()
            .is_err_and(|e| e.code == ErrorCode::NotFound)
    };
    let verified = verify(hives, &guard, target);
    if is_gone(&verified) {
        return Ok(());
    }
    let result = match &verified? {
        Target::Folder(path) => fs::remove_dir_all(path.to_path_buf()),
        Target::File(path) => fs::remove_file(path.to_path_buf()),
        Target::Key { hive, path } => registry::delete_tree(hives.root(*hive), path),
        Target::Value { hive, key, name } => registry::delete_value(hives.root(*hive), key, name),
    };
    match result {
        Err(_) if is_gone(&verify(hives, &guard, target)) => Ok(()),
        result => Ok(result?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::testing::app;
    use crate::registry::testing::TestHive;
    use crate::safety::testing::known_folders;
    use crate::scanner::AppSource;
    use crate::testing::TempDir;
    use std::path::PathBuf;

    const RUN: &str = RUN_KEYS[2].1;

    struct Pc {
        hive: TestHive,
        disk: TempDir,
    }

    impl Pc {
        fn new() -> Self {
            Self {
                hive: TestHive::new(),
                disk: TempDir::new(),
            }
        }

        fn known(&self) -> KnownFolders {
            known_folders(self.disk.path())
        }

        fn at(&self, path: &str) -> PathBuf {
            self.disk.path().join(path)
        }

        fn folder(&self, path: &str) -> PathBuf {
            let path = self.at(path);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("data.txt"), "x").unwrap();
            path
        }

        fn install(&self, source: AppSource, id: &str, values: &[(&str, &str)]) {
            let path = format!("{}\\{id}", source.uninstall_path());
            self.hive.create(source.hive(), &path);
            for (name, data) in values {
                self.hive.set(source.hive(), &path, name, data);
            }
        }

        fn scan(&self, removed: &AppInfo) -> AppResult<Vec<Target>> {
            let found = scan(&self.hive.hives(), &self.known(), removed)?;
            Ok(found.into_iter().map(|item| item.target).collect())
        }

        fn scan_paths(&self, removed: &AppInfo) -> Vec<String> {
            let disk = format!("{}\\", self.disk.path().display());
            let mut paths: Vec<String> = self
                .scan(removed)
                .unwrap()
                .iter()
                .map(|target| target.display_path().replace(&disk, ""))
                .collect();
            paths.sort();
            paths
        }

        fn delete(&self, removed: &AppInfo, target: &Target) -> AppResult<()> {
            delete(&self.hive.hives(), &self.known(), removed, target)
        }

        fn run_values(&self) -> Vec<String> {
            registry::value_names(self.hive.hives().root(Hive::Hkcu), RUN).unwrap()
        }
    }

    fn code<T: std::fmt::Debug>(result: AppResult<T>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn everything_of_the_program_is_found_and_deleted_and_nothing_else() {
        let pc = Pc::new();
        let mut removed = app("Foobar 1.2", "Acme Inc.");
        removed.install_location = Some(pc.at("Program Files\\Foobar").display().to_string());
        pc.folder("Program Files\\Foobar");
        pc.folder("Users\\me\\AppData\\Roaming\\Foobar\\deep");
        pc.folder("Users\\me\\AppData\\Local\\Acme\\Foobar");
        pc.folder("Users\\me\\AppData\\Local\\Acme\\Widget");
        pc.folder("Users\\me\\AppData\\Local\\Foobar Studio");
        pc.folder("ProgramData\\Acme");
        for path in [
            "SOFTWARE\\Foobar\\Settings",
            "SOFTWARE\\Acme\\Foobar",
            "SOFTWARE\\Acme\\Widget",
            "SOFTWARE\\Microsoft\\Foobar",
            "SOFTWARE\\Classes\\Foobar",
            "SOFTWARE\\WOW6432Node\\Foobar",
        ] {
            pc.hive.create(Hive::Hklm, path);
        }
        pc.hive.set(Hive::Hkcu, RUN, "Foobar", "x.exe");
        pc.hive.set(Hive::Hkcu, RUN, "OneDrive", "C:\\o.exe");

        assert_eq!(
            pc.scan_paths(&removed),
            [
                format!("HKEY_CURRENT_USER\\{RUN}\\Foobar").as_str(),
                "HKEY_LOCAL_MACHINE\\SOFTWARE\\Acme\\Foobar",
                "HKEY_LOCAL_MACHINE\\SOFTWARE\\Foobar",
                "HKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\Foobar",
                "Program Files\\Foobar",
                "Users\\me\\AppData\\Local\\Acme\\Foobar",
                "Users\\me\\AppData\\Roaming\\Foobar",
            ]
        );
        for target in pc.scan(&removed).unwrap() {
            pc.delete(&removed, &target).unwrap();
            pc.delete(&removed, &target).expect("gone counts as done");
        }
        assert!(pc.scan(&removed).unwrap().is_empty());
        assert_eq!(pc.run_values(), ["OneDrive"]);
        assert!(pc.hive.exists(Hive::Hklm, "SOFTWARE\\Acme\\Widget"));
        assert!(pc.hive.exists(Hive::Hklm, "SOFTWARE\\Microsoft\\Foobar"));
        assert!(pc.hive.exists(Hive::Hklm, "SOFTWARE\\Classes\\Foobar"));
        for path in [
            "Users\\me\\AppData\\Local\\Acme\\Widget",
            "Users\\me\\AppData\\Local\\Foobar Studio",
            "ProgramData\\Acme",
        ] {
            assert!(pc.at(path).join("data.txt").exists(), "{path}");
        }
    }

    #[test]
    fn shared_vendor_data_is_never_offered() {
        let cases: &[(&str, &str, &str)] = &[
            ("Firefox Setup", "Mozilla Corporation", "Mozilla"),
            ("Edge Helper", "Microsoft Corporation", "Microsoft"),
            (
                "Microsoft Corporation",
                "Microsoft Corporation",
                "Microsoft",
            ),
            ("Git", "Git", "Logitech"),
            ("..", "..", "Anything"),
            ("", "", "Anything"),
        ];
        for (name, publisher, vendor) in cases {
            let pc = Pc::new();
            pc.folder(&format!("Users\\me\\AppData\\Roaming\\{vendor}\\Profiles"));
            pc.folder(&format!("ProgramData\\{vendor}"));
            pc.hive
                .create(Hive::Hklm, &format!("SOFTWARE\\{vendor}\\Shared"));
            pc.hive.set(Hive::Hkcu, RUN, vendor, "C:\\v.exe");
            let mut removed = app(name, publisher);
            removed.id = "Removed".into();
            let paths = pc.scan_paths(&removed);
            assert!(paths.is_empty(), "{name:?}: {paths:?}");
        }
    }

    #[test]
    fn a_program_named_like_its_publisher_loses_only_its_install_folder() {
        for publisher in ["Logitech", "Logitech Inc."] {
            let pc = Pc::new();
            let mut removed = app("Logitech", publisher);
            pc.folder("ProgramData\\Logitech\\OtherProduct");
            pc.hive
                .create(Hive::Hklm, "SOFTWARE\\Logitech\\OtherProduct");
            assert!(pc.scan(&removed).unwrap().is_empty(), "{publisher}");

            let install = pc.folder("Users\\me\\AppData\\Local\\Programs\\Logitech");
            removed.install_location = Some(install.display().to_string());
            assert_eq!(
                pc.scan_paths(&removed),
                ["Users\\me\\AppData\\Local\\Programs\\Logitech"]
            );
            pc.install(AppSource::Hkcu, "New", &[("Publisher", "Logitech")]);
            assert!(pc.scan(&removed).unwrap().is_empty(), "{publisher}");
        }
    }

    #[test]
    fn data_of_an_installed_program_inside_a_leftover_protects_it() {
        for inner in ["Barbaz", "Products\\Barbaz"] {
            let pc = Pc::new();
            let removed = app("Foobar", "");
            let data = pc.folder("Users\\me\\AppData\\Roaming\\Foobar");
            pc.hive.create(Hive::Hklm, "SOFTWARE\\Foobar");
            let targets = pc.scan(&removed).unwrap();
            assert_eq!(targets.len(), 2);

            pc.folder(&format!("Users\\me\\AppData\\Roaming\\Foobar\\{inner}"));
            pc.hive
                .create(Hive::Hklm, &format!("SOFTWARE\\Foobar\\{inner}"));
            pc.install(AppSource::Hkcu, "B", &[("DisplayName", "Barbaz 2.0")]);
            assert!(pc.scan(&removed).unwrap().is_empty(), "{inner}");
            for target in targets {
                assert_eq!(code(pc.delete(&removed, &target)), ErrorCode::Protected);
            }
            assert!(data.join(inner).join("data.txt").exists());
        }
    }

    #[test]
    fn a_games_folder_is_never_offered() {
        let pc = Pc::new();
        let games = pc.folder("Games");
        pc.folder("Games\\Portable");
        let mut removed = app("Foobar", "");
        removed.install_location = Some(games.display().to_string());
        assert!(pc.scan(&removed).unwrap().is_empty());
    }

    #[test]
    fn an_installed_program_blocks_scan_and_delete() {
        let pc = Pc::new();
        let removed = app("Foobar", "");
        pc.hive.create(Hive::Hklm, "SOFTWARE\\Foobar");
        let target = pc.scan(&removed).unwrap().remove(0);
        pc.install(AppSource::HklmX64, "Foobar", &[]);
        assert_eq!(code(pc.scan(&removed)), ErrorCode::StillInstalled);
        assert_eq!(
            code(pc.delete(&removed, &target)),
            ErrorCode::StillInstalled
        );
        assert!(pc.hive.exists(Hive::Hklm, "SOFTWARE\\Foobar"));
    }

    #[test]
    fn the_other_edition_keeps_its_uninstall_key_and_data() {
        let pc = Pc::new();
        let mut removed = app("Foobar", "");
        removed.source = AppSource::HklmX86;
        pc.install(AppSource::HklmX64, "Foobar", &[("DisplayName", "Foobar")]);
        pc.hive.create(Hive::Hklm, "SOFTWARE\\Foobar");
        pc.hive.set(Hive::Hkcu, RUN, "Foobar", "x.exe");
        assert!(pc.scan(&removed).unwrap().is_empty());
    }

    #[test]
    fn another_edition_or_companion_keeps_the_shared_data() {
        let pc = Pc::new();
        pc.install(
            AppSource::Hkcu,
            "Cursor",
            &[("DisplayName", "Cursor (User)")],
        );
        pc.install(
            AppSource::Hkcu,
            "Launcher",
            &[("DisplayName", "Python Launcher")],
        );
        pc.folder("Users\\me\\AppData\\Roaming\\Cursor");
        pc.hive.create(Hive::Hklm, "SOFTWARE\\Python\\PyLauncher");
        pc.hive
            .create(Hive::Hkcu, "SOFTWARE\\Python\\ContinuumAnalytics");
        for name in ["Cursor", "Python 3.12.1 (64-bit)"] {
            assert!(pc.scan(&app(name, "")).unwrap().is_empty(), "{name}");
        }
    }

    #[test]
    fn a_program_installed_after_the_scan_protects_its_data() {
        let pc = Pc::new();
        let removed = app("Foobar", "");
        let data = pc.folder("Users\\me\\AppData\\Local\\Foobar");
        let target = pc.scan(&removed).unwrap().remove(0);
        let location = data.display().to_string();
        pc.install(AppSource::Hkcu, "New", &[("InstallLocation", &location)]);
        assert_eq!(code(pc.delete(&removed, &target)), ErrorCode::Protected);
        assert!(data.exists());
    }

    #[test]
    fn forged_targets_are_refused_by_delete() {
        let pc = Pc::new();
        let removed = app("Foobar", "Acme");
        pc.folder("Windows");
        pc.folder("Users\\me\\AppData\\Local");
        pc.hive.set(Hive::Hkcu, RUN, "Other", "C:\\o.exe");
        pc.hive.create(Hive::Hklm, "SOFTWARE\\Acme\\Widget");
        let local = |path: &str| LocalPath::parse(pc.at(path).to_str().unwrap()).unwrap();
        let key = |hive, path: &str| Target::Key {
            hive,
            path: path.into(),
        };
        for target in [
            Target::Folder(local("Windows")),
            Target::Folder(local("Users\\me\\AppData\\Local")),
            Target::File(local("Windows\\data.txt")),
            key(Hive::Hkcu, RUN),
            key(Hive::Hkcu, ""),
            key(Hive::Hklm, "SOFTWARE"),
            key(Hive::Hklm, "SOFTWARE\\Acme"),
            Target::Value {
                hive: Hive::Hkcu,
                key: RUN.into(),
                name: "Other".into(),
            },
        ] {
            assert_eq!(
                code(pc.delete(&removed, &target)),
                ErrorCode::Protected,
                "{target:?}"
            );
        }
        assert_eq!(pc.run_values(), ["Other"]);
        assert!(pc.at("Windows\\data.txt").exists());
    }

    #[test]
    fn a_file_in_use_is_reported_and_kept() {
        use std::os::windows::fs::OpenOptionsExt;
        let pc = Pc::new();
        let removed = app("Foobar", "");
        let data = pc.folder("ProgramData\\Foobar");
        let target = pc.scan(&removed).unwrap().remove(0);
        let _open = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(data.join("data.txt"))
            .unwrap();
        assert_eq!(code(pc.delete(&removed, &target)), ErrorCode::InUse);
        assert!(data.exists());
    }

    #[test]
    fn a_key_with_a_link_inside_is_neither_offered_nor_deleted() {
        let pc = Pc::new();
        let removed = app("Foobar", "");
        pc.hive.create(Hive::Hkcu, "SOFTWARE\\Foobar\\Settings");
        let target = pc.scan(&removed).unwrap().remove(0);
        pc.hive.create(Hive::Hkcu, "SOFTWARE\\Victim\\Child");
        let link = "SOFTWARE\\Foobar\\Settings\\link";
        pc.hive.link(Hive::Hkcu, link, "SOFTWARE\\Victim");

        assert!(pc.scan(&removed).unwrap().is_empty());
        assert_eq!(code(pc.delete(&removed, &target)), ErrorCode::Protected);
        assert!(pc.hive.exists(Hive::Hkcu, "SOFTWARE\\Victim\\Child"));
        assert!(pc.hive.exists(Hive::Hkcu, "SOFTWARE\\Foobar\\Settings"));
    }

    fn junction(link: PathBuf, target: &PathBuf) {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, target])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn an_install_folder_that_is_a_junction_is_not_followed() {
        let pc = Pc::new();
        let data = pc.folder("Data\\Foobar");
        pc.folder("Program Files");
        let link = pc.at("Program Files\\Foobar");
        junction(link.clone(), &data);
        let mut removed = app("Foobar", "");
        removed.install_location = Some(link.display().to_string());
        assert!(pc.scan(&removed).unwrap().is_empty());
        let target = Target::Folder(LocalPath::parse(data.to_str().unwrap()).unwrap());
        assert_eq!(code(pc.delete(&removed, &target)), ErrorCode::Protected);
        assert!(data.join("data.txt").exists());
    }

    #[test]
    fn a_junction_inside_a_leftover_is_unlinked_not_followed() {
        let pc = Pc::new();
        let removed = app("Foobar", "");
        let kept = pc.folder("Elsewhere");
        let data = pc.folder("ProgramData\\Foobar");
        junction(data.join("link"), &kept);
        let target = pc.scan(&removed).unwrap().remove(0);
        pc.delete(&removed, &target).unwrap();
        assert!(!data.exists());
        assert!(kept.join("data.txt").exists());
    }
}
