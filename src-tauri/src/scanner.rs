use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AppCategory {
    Regular,
    System,
    Steam,
    Epic,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AppSource {
    HklmX64,
    HklmX86,
    Hkcu,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppInfo {
    pub id: String,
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

#[cfg(windows)]
pub fn scan_installed_apps() -> Result<Vec<AppInfo>> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;

    const UNINSTALL_PATH: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    const UNINSTALL_PATH_X86: &str =
        "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

    let mut apps = Vec::new();

    let roots: &[(HKEY, &str, AppSource)] = &[
        (HKEY_LOCAL_MACHINE, UNINSTALL_PATH, AppSource::HklmX64),
        (HKEY_LOCAL_MACHINE, UNINSTALL_PATH_X86, AppSource::HklmX86),
        (HKEY_CURRENT_USER, UNINSTALL_PATH, AppSource::Hkcu),
    ];

    for (root_hkey, path, source) in roots {
        let path_wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = HKEY::default();

        let res = unsafe {
            RegOpenKeyExW(
                *root_hkey,
                PCWSTR(path_wide.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };

        if res.is_err() {
            continue;
        }

        let mut index = 0u32;
        loop {
            let mut name_buf = vec![0u16; 256];
            let mut name_len = name_buf.len() as u32;

            let enum_res = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(windows::core::PWSTR::null()),
                    None,
                    None,
                )
            };

            if enum_res.is_err() {
                break;
            }

            let subkey_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let subkey_path = format!("{}\\{}", path, subkey_name);
            let subkey_path_wide: Vec<u16> = subkey_path
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let mut subkey = HKEY::default();
            let open_res = unsafe {
                RegOpenKeyExW(
                    *root_hkey,
                    PCWSTR(subkey_path_wide.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut subkey,
                )
            };

            if open_res.is_ok() {
                let name = read_reg_string(subkey, "DisplayName");
                if let Some(display_name) = name {
                    if !display_name.is_empty() {
                        let publisher = read_reg_string(subkey, "Publisher");
                        let uninstall_string = read_reg_string(subkey, "UninstallString");
                        let category = categorize(&display_name, &publisher, &uninstall_string);
                        let icon_path = read_reg_string(subkey, "DisplayIcon");

                        apps.push(AppInfo {
                            id: subkey_name.clone(),
                            name: display_name,
                            version: read_reg_string(subkey, "DisplayVersion"),
                            publisher,
                            install_location: read_reg_string(subkey, "InstallLocation"),
                            install_date: read_reg_string(subkey, "InstallDate"),
                            uninstall_string,
                            quiet_uninstall_string: read_reg_string(subkey, "QuietUninstallString"),
                            estimated_size_kb: read_reg_dword(subkey, "EstimatedSize"),
                            source: source.clone(),
                            category,
                            icon_path,
                        });
                    }
                }
                unsafe {
                    let _ = RegCloseKey(subkey);
                }
            }

            index += 1;
        }

        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.id == b.id);

    Ok(apps)
}

#[cfg(windows)]
fn read_reg_string(hkey: windows::Win32::System::Registry::HKEY, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;

    let value_wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data_type = REG_VALUE_TYPE::default();
    let mut data_size = 0u32;

    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_wide.as_ptr()),
            None,
            Some(&mut data_type),
            None,
            Some(&mut data_size),
        )
    };

    if res.is_err() || data_size == 0 {
        return None;
    }

    let mut buf = vec![0u8; data_size as usize];
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_wide.as_ptr()),
            None,
            Some(&mut data_type),
            Some(buf.as_mut_ptr()),
            Some(&mut data_size),
        )
    };

    if res.is_err() {
        return None;
    }

    let u16_slice =
        unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, data_size as usize / 2) };

    let s = String::from_utf16_lossy(u16_slice);
    let s = s.trim_end_matches('\0').to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(windows)]
fn read_reg_dword(hkey: windows::Win32::System::Registry::HKEY, value: &str) -> Option<u32> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;

    let value_wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data_type = REG_VALUE_TYPE::default();
    let mut data: u32 = 0;
    let mut data_size = std::mem::size_of::<u32>() as u32;

    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_wide.as_ptr()),
            None,
            Some(&mut data_type),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut data_size),
        )
    };

    if res.is_ok() { Some(data) } else { None }
}

#[cfg(not(windows))]
pub fn scan_installed_apps() -> Result<Vec<AppInfo>> {
    Ok(vec![])
}
