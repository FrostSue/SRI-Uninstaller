use crate::registry::{self, Hive, Hives};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum AppCategory {
    Regular,
    System,
    Steam,
    Epic,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AppSource {
    HklmX64,
    HklmX86,
    Hkcu,
}

impl AppSource {
    pub const ALL: [AppSource; 3] = [AppSource::HklmX64, AppSource::HklmX86, AppSource::Hkcu];

    pub fn hive(self) -> Hive {
        match self {
            AppSource::HklmX64 | AppSource::HklmX86 => Hive::Hklm,
            AppSource::Hkcu => Hive::Hkcu,
        }
    }

    pub fn uninstall_path(self) -> &'static str {
        match self {
            AppSource::HklmX64 | AppSource::Hkcu => {
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"
            }
            AppSource::HklmX86 => {
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"
            }
        }
    }
}

/// Identity of an installed program. The key name alone is not unique across sources.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppKey {
    pub source: AppSource,
    pub id: String,
}

impl AppKey {
    pub fn path(&self) -> String {
        format!("{}\\{}", self.source.uninstall_path(), self.id)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub id: String,
    /// Empty when the entry has no DisplayName. Such entries are hidden from the list but still
    /// count as installed programs when deciding what may be deleted.
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub install_date: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub estimated_size_kb: Option<u32>,
    pub source: AppSource,
    pub category: AppCategory,
    pub icon_path: Option<String>,
}

impl AppInfo {
    pub fn key(&self) -> AppKey {
        AppKey {
            source: self.source,
            id: self.id.clone(),
        }
    }
}

/// Every Uninstall entry that could be read, plus the first error hit on the way.
pub struct Inventory {
    pub entries: Vec<AppInfo>,
    pub error: Option<io::Error>,
}

pub fn read_inventory(hives: &Hives) -> Inventory {
    let mut entries = Vec::new();
    let mut error = None;
    for source in AppSource::ALL {
        let root = hives.root(source.hive());
        let ids = match registry::subkeys(root, source.uninstall_path()) {
            Ok(ids) => ids,
            Err(e) if registry::is_missing(&e) => continue,
            Err(e) => {
                error.get_or_insert(e);
                continue;
            }
        };
        for id in ids {
            // A name that is not valid Unicode cannot be reopened, so "missing" proves nothing.
            let readable = !id.contains('\u{FFFD}');
            match read_entry(hives, &AppKey { source, id }) {
                Ok(entry) => entries.push(entry),
                Err(e) if readable && registry::is_missing(&e) => {}
                Err(e) => {
                    error.get_or_insert(e);
                }
            }
        }
    }
    Inventory { entries, error }
}

pub fn read_entry(hives: &Hives, app: &AppKey) -> io::Result<AppInfo> {
    let key = registry::open(hives.root(app.source.hive()), &app.path())?;
    let text = |name: &str| match registry::read_string(&key, name) {
        Ok(value) => Ok(value),
        Err(e) if registry::is_missing(&e) => Ok(None),
        Err(e) => Err(e),
    };
    let name = text("DisplayName")?.unwrap_or_default();
    let publisher = text("Publisher")?;
    let uninstall_string = text("UninstallString")?;
    Ok(AppInfo {
        id: app.id.clone(),
        version: text("DisplayVersion")?,
        install_location: text("InstallLocation")?,
        install_date: text("InstallDate")?,
        quiet_uninstall_string: text("QuietUninstallString")?,
        estimated_size_kb: registry::read_dword(&key, "EstimatedSize"),
        source: app.source,
        category: categorize(&name, &publisher, &uninstall_string),
        icon_path: text("DisplayIcon")?,
        name,
        publisher,
        uninstall_string,
    })
}

pub fn scan_installed_apps(hives: &Hives) -> Vec<AppInfo> {
    let inventory = read_inventory(hives);
    if let Some(error) = inventory.error {
        log::warn!("some Uninstall entries could not be read: {error}");
    }
    let mut apps = inventory.entries;
    apps.retain(|app| !app.name.is_empty());
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps
}
fn categorize(name: &str, publisher: &Option<String>, uninstall: &Option<String>) -> AppCategory {
    let nl = name.to_lowercase();
    let pl = publisher.as_deref().unwrap_or("").to_lowercase();
    let ul = uninstall.as_deref().unwrap_or("").to_lowercase();

    // Steam
    if ul.contains("steam://uninstall") || (ul.contains("steam") && ul.contains("uninstall")) {
        return AppCategory::Steam;
    }

    // Epic Games
    if pl.contains("epic games") || ul.contains("epicgameslauncher") || ul.contains("epic games") {
        return AppCategory::Epic;
    }

    // Visual Studio internal MSI packages (always named vs_xxxx)
    if nl.starts_with("vs_") {
        return AppCategory::System;
    }

    // Windows update KB articles
    if nl.starts_with("update for windows")
        || nl.starts_with("security update")
        || nl.starts_with("hotfix for")
        || nl.starts_with("cumulative update")
        || nl.starts_with("definition update")
        || nl.starts_with("service pack for")
    {
        return AppCategory::System;
    }

    // Python sub-components (keep the main Python X.Y.Z install as Regular)
    if nl.starts_with("python ") {
        let python_sub: &[&str] = &[
            "add to path",
            "core interpreter",
            "development librar",
            "documentation (",
            "pip bootstrap",
            "standard library",
            "tcl/tk support",
            "test suite",
            "executables (",
        ];
        for pat in python_sub {
            if nl.contains(pat) {
                return AppCategory::System;
            }
        }
    }

    // NVIDIA driver: publisher is NVIDIA and name ends with a bare version number (locale-independent)
    if pl.contains("nvidia") || nl.starts_with("nvidia ") {
        let last = nl.split_whitespace().last().unwrap_or("");
        if last.contains('.') && last.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return AppCategory::System;
        }
    }

    // System components by name
    let sys_name: &[&str] = &[
        // Windows SDK / Runtime / WinRT
        "windows sdk",
        "windows app sdk",
        "windows kits",
        "winrt",
        "windows runtime",
        "universal crt",
        // .NET
        "microsoft .net",
        ".net framework",
        ".net runtime",
        ".net desktop runtime",
        ".net core runtime",
        "asp.net core",
        "dotnet runtime",
        // Visual C++
        "microsoft visual c++",
        "visual c++ ",
        "vc_redist",
        "c++ redistributable",
        "vcredist",
        // DirectX
        "directx",
        "direct3d",
        // Windows Security / Defender
        "windows defender",
        "microsoft security",
        "windows malicious software",
        // Core Windows
        "microsoft windows",
        "windows driver kit",
        // XML / SQL / DB
        "microsoft xml",
        "msxml",
        "microsoft report viewer",
        "microsoft sql server",
        "sql server native",
        "microsoft access database engine",
        "microsoft oledb",
        "microsoft odbc",
        // Visual Studio build artifacts
        "visual studio build tools",
        "windows performance toolkit",
        // Realtek
        "realtek high definition audio",
        "realtek ethernet",
        "realtek card reader",
        "realtek hd audio",
        "realtek pcie",
        // Intel system components
        "intel(r) management engine",
        "intel management engine",
        "intel(r) trusted execution",
        "intel trusted execution",
        "intel(r) dynamic platform",
        "intel dynamic platform",
        "intel serial io",
        "intel(r) serial io",
        "intel(r) processor diagnostics",
        "intel(r) chipset device",
        "intel chipset device",
        "intel(r) rapid storage",
        "intel rapid storage",
        "intel(r) optane",
        "intel optane",
        "intel(r) wireless bluetooth",
        "intel wireless bluetooth",
        "intel(r) wi-fi driver",
        "intel wi-fi driver",
        "intel(r) ethernet connection",
        // AMD system components (not user-facing Adrenalin)
        "amd chipset driver",
        "amd psp driver",
        "amd pci driver",
        // NVIDIA system components
        "nvidia physx system",
        "nvidia hd audio driver",
        "nvidia usb-c driver",
        "nvidia frameview",
        "nvidia install application",
        // Windows Extension SDKs and Certification Kits
        "windows desktop extension sdk",
        "windows iot extension sdk",
        "windows mobile extension sdk",
        "windows team extension sdk",
        "windows software development kit",
        "windows app certification kit",
        // Windows deployment / kit tools
        "winappdeploy",
        "kits configuration installer",
        // Microsoft Edge WebView2 (runtime, not the browser itself)
        "microsoft edge webview2",
        "webview2 runtime",
        // Microsoft GameInput (input device driver component)
        "microsoft gameinput",
        // Visual Studio Setup internal components
        "visual studio setup",
        // OEM system tools
        "hp support assistant",
        "hp sure sense",
        "dell supportassist",
        "dell update",
        "dell command update",
        "lenovo system update",
        "lenovo vantage service",
        "asus armoury crate service",
        "acer care center",
        "acer quick access",
        // Apple / misc system services
        "apple mobile device support",
        "apple software update",
        "bonjour",
        "python launcher",
        "microsoft application error reporting",
        "windows live",
    ];
    for pat in sys_name {
        if nl.contains(pat) {
            return AppCategory::System;
        }
    }

    // Microsoft publisher + system-sounding name
    if pl.contains("microsoft") {
        let ms_sys: &[&str] = &[
            "redistributable",
            " runtime",
            " sdk ",
            " tools",
            " pack",
            "framework",
            "component",
            "driver",
            "update",
            "policy",
            "service pack",
            " api ",
            "module",
        ];
        for pat in ms_sys {
            if nl.contains(pat) {
                return AppCategory::System;
            }
        }
    }

    AppCategory::Regular
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::testing::TestHive;

    #[test]
    fn same_id_in_every_source_stays_separate() {
        let hive = TestHive::new();
        for source in AppSource::ALL {
            let path = format!("{}\\Foo", source.uninstall_path());
            hive.set(source.hive(), &path, "DisplayName", &format!("{source:?}"));
        }
        hive.create(
            Hive::Hklm,
            &format!("{}\\Nameless", AppSource::HklmX64.uninstall_path()),
        );
        let apps = scan_installed_apps(&hive.hives());
        let names: Vec<_> = apps.iter().map(|a| (a.id.as_str(), &*a.name)).collect();
        assert_eq!(
            names,
            [("Foo", "Hkcu"), ("Foo", "HklmX64"), ("Foo", "HklmX86")]
        );
        assert_eq!(read_inventory(&hive.hives()).entries.len(), 4);
    }
}
