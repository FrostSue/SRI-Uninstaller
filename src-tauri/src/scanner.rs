use serde::{Deserialize, Serialize};
use anyhow::Result;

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
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AppSource {
    HklmX64,
    HklmX86,
    Hkcu,
}

#[cfg(windows)]
pub fn scan_installed_apps() -> Result<Vec<AppInfo>> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;

    const UNINSTALL_PATH: &str =
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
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
            let subkey_path_wide: Vec<u16> =
                subkey_path.encode_utf16().chain(std::iter::once(0)).collect();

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
                        apps.push(AppInfo {
                            id: subkey_name.clone(),
                            name: display_name,
                            version: read_reg_string(subkey, "DisplayVersion"),
                            publisher: read_reg_string(subkey, "Publisher"),
                            install_location: read_reg_string(subkey, "InstallLocation"),
                            install_date: read_reg_string(subkey, "InstallDate"),
                            uninstall_string: read_reg_string(subkey, "UninstallString"),
                            quiet_uninstall_string: read_reg_string(
                                subkey,
                                "QuietUninstallString",
                            ),
                            estimated_size_kb: read_reg_dword(subkey, "EstimatedSize"),
                            source: source.clone(),
                        });
                    }
                }
                unsafe { let _ = RegCloseKey(subkey); }
            }

            index += 1;
        }

        unsafe { let _ = RegCloseKey(hkey); }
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

    let u16_slice = unsafe {
        std::slice::from_raw_parts(buf.as_ptr() as *const u16, data_size as usize / 2)
    };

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
