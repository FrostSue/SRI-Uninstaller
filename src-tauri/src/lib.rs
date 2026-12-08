mod scanner;

use serde::{Deserialize, Serialize};
use scanner::{scan_installed_apps, AppInfo};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverItem {
    pub kind: String,       // "registry" | "folder" | "file"
    pub path: String,       // display path shown to user
    pub reg_root: String,   // "HKLM" or "HKCU"  (empty for files)
    pub reg_subkey: String, // subkey without root (empty for files)
    pub description: String,
}

// ─── Tauri commands ───────────────────────────────────────────────────────────

#[tauri::command]
fn get_installed_apps() -> Result<Vec<AppInfo>, String> {
    scan_installed_apps().map_err(|e| e.to_string())
}

/// Returns a base64 data URL for the given icon path (DisplayIcon registry value).
/// Supports .ico files and Windows executables/.dll via GDI extraction.
#[tauri::command]
fn get_icon_data(icon_path: String) -> Option<String> {
    if icon_path.trim().is_empty() {
        return None;
    }
    // Strip icon index suffix: "C:\path\app.exe,0" -> "C:\path\app.exe"
    let path = icon_path.split(',').next()?.trim().trim_matches('"').to_string();
    if path.is_empty() {
        return None;
    }

    // .ico files: read bytes and return as x-icon data URL
    if path.to_lowercase().ends_with(".ico") {
        return std::fs::read(&path).ok().map(|b| {
            format!("data:image/x-icon;base64,{}", b64_encode(&b))
        });
    }

    // .exe / .dll: GDI-based icon extraction on Windows
    #[cfg(windows)]
    {
        unsafe { extract_icon_gdi(&path) }
    }
    #[cfg(not(windows))]
    None
}

/// Runs an uninstall command. `use_quiet` selects the quiet/silent string when available.
#[tauri::command]
fn run_uninstall(
    uninstall_string: String,
    quiet_uninstall_string: Option<String>,
    use_quiet: bool,
) -> Result<(), String> {
    let cmd = if use_quiet {
        quiet_uninstall_string
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(uninstall_string)
    } else {
        uninstall_string
    };
    let cmd = cmd.trim().to_string();
    if cmd.is_empty() {
        return Err("No uninstall command found".into());
    }

    // Bare URL scheme (e.g. steam://uninstall/123)
    let is_bare_url = !cmd.starts_with('"')
        && !cmd.starts_with('/')
        && !cmd.contains('\\')
        && cmd.contains("://");

    if is_bare_url {
        #[cfg(windows)]
        return shell_open_url(&cmd);
        #[cfg(not(windows))]
        return Err("URL schemes not supported on this platform".into());
    }

    let (exe, args) = parse_cmd(&cmd)?;
    std::process::Command::new(&exe)
        .args(&args)
        .spawn()
        .map_err(|e| format!("Failed to launch uninstaller: {e}"))?;
    Ok(())
}

/// Scans for leftover registry keys and install folders after an uninstall.
#[tauri::command]
fn scan_leftovers(
    app_id: String,
    app_name: String,
    install_location: Option<String>,
    publisher: Option<String>,
) -> Vec<LeftoverItem> {
    let _ = app_name; // may use later
    let mut results = Vec::new();

    #[cfg(windows)]
    {
        // Uninstall registry keys
        let uninstall_subkeys = [
            format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}", app_id),
            format!("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}", app_id),
        ];
        for subkey in &uninstall_subkeys {
            if reg_key_exists(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, subkey) {
                results.push(LeftoverItem {
                    kind: "registry".into(),
                    path: format!("HKEY_LOCAL_MACHINE\\{}", subkey),
                    reg_root: "HKLM".into(),
                    reg_subkey: subkey.clone(),
                    description: "Uninstall registry entry".into(),
                });
            }
        }
        let hkcu_subkey = format!(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
            app_id
        );
        if reg_key_exists(windows::Win32::System::Registry::HKEY_CURRENT_USER, &hkcu_subkey) {
            results.push(LeftoverItem {
                kind: "registry".into(),
                path: format!("HKEY_CURRENT_USER\\{}", hkcu_subkey),
                reg_root: "HKCU".into(),
                reg_subkey: hkcu_subkey,
                description: "Uninstall registry entry (current user)".into(),
            });
        }

        // Publisher SOFTWARE key — skip major system publishers to avoid showing dangerous paths
        if let Some(pub_name) = &publisher {
            let clean: String = pub_name.chars().filter(|c| !c.is_control()).collect();
            let clean = clean.trim();
            let cl = clean.to_lowercase();
            let is_system_vendor = cl.contains("microsoft") || cl.contains("apple")
                || cl.contains("google") || cl.contains("oracle")
                || cl.contains("intel") || cl.contains("amd")
                || cl.contains("nvidia") || cl.contains("realtek");
            if !clean.is_empty() && clean.len() < 100 && !is_system_vendor {
                let pub_subkey = format!("SOFTWARE\\{}", clean);
                for (root_label, root_hkey) in &[
                    ("HKLM", windows::Win32::System::Registry::HKEY_LOCAL_MACHINE),
                    ("HKCU", windows::Win32::System::Registry::HKEY_CURRENT_USER),
                ] {
                    if reg_key_exists(*root_hkey, &pub_subkey) {
                        results.push(LeftoverItem {
                            kind: "registry".into(),
                            path: format!("HKEY_{}\\{}", root_label, pub_subkey),
                            reg_root: root_label.to_string(),
                            reg_subkey: pub_subkey.clone(),
                            description: format!("Publisher registry key: {}", clean),
                        });
                        break;
                    }
                }
            }
        }
    }

    // Check if install directory still exists
    if let Some(loc) = &install_location {
        let loc = loc.trim();
        let loc_lower = loc.to_lowercase();
        let is_sys_dir = loc_lower.contains("\\windows\\")
            || loc_lower.contains("\\system32")
            || loc_lower == "c:\\windows";
        if !loc.is_empty() && !is_sys_dir && std::path::Path::new(loc).exists() {
            results.push(LeftoverItem {
                kind: "folder".into(),
                path: loc.to_string(),
                reg_root: String::new(),
                reg_subkey: String::new(),
                description: "Installation folder still exists".into(),
            });
        }
    }

    results
}

/// Deletes a single leftover item (registry key tree or folder).
#[tauri::command]
fn delete_leftover(kind: String, reg_root: String, reg_subkey: String, path: String) -> Result<(), String> {
    match kind.as_str() {
        "registry" => {
            #[cfg(windows)]
            {
                delete_registry_key_tree(&reg_root, &reg_subkey)
                    .map_err(|e| format!("{e}\n\nNote: Deleting HKLM keys requires running as Administrator."))
            }
            #[cfg(not(windows))]
            Err("Registry operations not supported on this platform".into())
        }
        "folder" => std::fs::remove_dir_all(&path)
            .map_err(|e| format!("Failed to delete folder '{path}': {e}")),
        "file" => std::fs::remove_file(&path)
            .map_err(|e| format!("Failed to delete file '{path}': {e}")),
        _ => Err(format!("Unknown leftover type: {kind}")),
    }
}

// ─── helpers ──────────────────────────────────────────────────────────────────

fn parse_cmd(cmd: &str) -> Result<(String, Vec<String>), String> {
    let cmd = cmd.trim();
    if cmd.starts_with('"') {
        if let Some(end) = cmd[1..].find('"') {
            let exe = cmd[1..end + 1].to_string();
            let rest = cmd[end + 2..].trim();
            return Ok((exe, shell_split(rest)));
        }
    }
    if let Some(sp) = cmd.find(' ') {
        return Ok((cmd[..sp].to_string(), shell_split(&cmd[sp + 1..])));
    }
    Ok((cmd.to_string(), vec![]))
}

fn shell_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !cur.is_empty() {
                    out.push(cur.clone());
                    cur.clear();
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(windows)]
fn shell_open_url(url: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    let url_wide: Vec<u16> = url.encode_utf16().chain([0u16]).collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    unsafe {
        ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(url_wide.as_ptr()), None, None, SW_SHOW);
    }
    Ok(())
}

/// Returns true if the given subkey exists under the specified registry root.
#[cfg(windows)]
fn reg_key_exists(root: windows::Win32::System::Registry::HKEY, subkey: &str) -> bool {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    let path_wide: Vec<u16> = subkey.encode_utf16().chain([0u16]).collect();
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(root, PCWSTR(path_wide.as_ptr()), Some(0), KEY_READ, &mut hkey).is_ok()
    };
    if ok {
        unsafe { let _ = RegCloseKey(hkey); }
    }
    ok
}

/// Recursively deletes a registry key tree.
#[cfg(windows)]
fn delete_registry_key_tree(root: &str, subkey: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    let hroot = match root {
        "HKLM" => HKEY_LOCAL_MACHINE,
        "HKCU" => HKEY_CURRENT_USER,
        _ => return Err(format!("Unknown registry root: {root}")),
    };
    let path_wide: Vec<u16> = subkey.encode_utf16().chain([0u16]).collect();
    unsafe { RegDeleteTreeW(hroot, PCWSTR(path_wide.as_ptr())) }
        .ok()
        .map_err(|e| format!("RegDeleteTreeW failed: {e}"))
}

#[cfg(windows)]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn extract_icon_gdi(path: &str) -> Option<String> {
    use std::mem;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
        GetDC, ReleaseDC, SelectObject, GetDIBits,
        BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HGDIOBJ, RGBQUAD,
    };
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL};

    let wide: Vec<u16> = path.encode_utf16().chain([0u16]).collect();
    let size: i32 = 24;

    let mut shfi: SHFILEINFOW = mem::zeroed();
    let r = SHGetFileInfoW(
        PCWSTR(wide.as_ptr()),
        windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
        Some(&mut shfi),
        mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_SMALLICON,
    );
    if r == 0 {
        return None;
    }
    let hicon = shfi.hIcon;
    if hicon.is_invalid() {
        return None;
    }

    let hdc_screen = GetDC(None);
    let hdc = CreateCompatibleDC(Some(hdc_screen));
    let hbm = CreateCompatibleBitmap(hdc_screen, size, size);
    let old = SelectObject(hdc, HGDIOBJ(hbm.0));

    let _ = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_NORMAL);

    let bmi_header = BITMAPINFOHEADER {
        biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size,
        biHeight: -size,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: 0,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let mut bmi = BITMAPINFO {
        bmiHeader: bmi_header,
        bmiColors: [RGBQUAD::default()],
    };

    let mut pixels = vec![0u8; (size * size * 4) as usize];
    GetDIBits(
        hdc,
        hbm,
        0,
        size as u32,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );

    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(hbm.0));
    let _ = DeleteDC(hdc);
    ReleaseDC(None, hdc_screen);
    let _ = DestroyIcon(hicon);

    // GDI gives BGRA; convert to RGBA and ensure visible alpha
    for px in pixels.chunks_mut(4) {
        px.swap(0, 2);
        if px[3] == 0 && (px[0] | px[1] | px[2]) != 0 {
            px[3] = 255;
        }
    }

    // Encode as PNG
    let mut png_buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_buf, size as u32, size as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(&pixels).ok()?;
    }

    Some(format!("data:image/png;base64,{}", b64_encode(&png_buf)))
}

// ─── Restart as administrator ─────────────────────────────────────────────────

#[tauri::command]
fn restart_as_admin(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_str = exe.to_str().ok_or("Invalid exe path")?;
        unsafe {
            let _ = ShellExecuteW(
                None,
                &HSTRING::from("runas"),
                &HSTRING::from(exe_str),
                None,
                None,
                SW_SHOW,
            );
        }
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    Err("Not supported on this platform".into())
}

// ─── Tauri app bootstrap ──────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_installed_apps,
            get_icon_data,
            run_uninstall,
            scan_leftovers,
            delete_leftover,
            restart_as_admin,
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
