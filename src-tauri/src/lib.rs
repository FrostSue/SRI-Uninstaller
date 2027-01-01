mod scanner;
pub mod snapshot;

use scanner::{AppInfo, scan_installed_apps};
use serde::{Deserialize, Serialize};
use snapshot::{SnapshotState, SnapshotStatus};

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
    let path = icon_path
        .split(',')
        .next()?
        .trim()
        .trim_matches('"')
        .to_string();
    if path.is_empty() {
        return None;
    }

    // .ico files: read bytes and return as x-icon data URL
    if path.to_lowercase().ends_with(".ico") {
        return std::fs::read(&path)
            .ok()
            .map(|b| format!("data:image/x-icon;base64,{}", b64_encode(&b)));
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
    let mut results: Vec<LeftoverItem> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    let mut push = |item: LeftoverItem| {
        if seen.insert(item.path.clone()) {
            results.push(item);
        }
    };

    let name_norm = normalize_key(&app_name);
    let pub_norm = publisher
        .as_deref()
        .map(|p| normalize_key(p.trim()))
        .unwrap_or_default();

    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::*;

        // ── 1. Known Uninstall entries ────────────────────────────────────────
        let uninstall_checks: Vec<(&str, HKEY, String)> = vec![
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                format!(
                    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
                    app_id
                ),
            ),
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                format!(
                    "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
                    app_id
                ),
            ),
            (
                "HKCU",
                HKEY_CURRENT_USER,
                format!(
                    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{}",
                    app_id
                ),
            ),
        ];
        for (label, root, subkey) in &uninstall_checks {
            if reg_key_exists(*root, subkey) {
                push(LeftoverItem {
                    kind: "registry".into(),
                    path: format!("HKEY_{}\\{}", label, subkey),
                    reg_root: label.to_string(),
                    reg_subkey: subkey.clone(),
                    description: "Uninstall registry entry".into(),
                });
            }
        }

        // ── 2. Enumerate SOFTWARE keys — match by name or publisher ───────────
        let sw_roots: &[(&str, HKEY, &[&str])] = &[
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                &["SOFTWARE", "SOFTWARE\\WOW6432Node"],
            ),
            ("HKCU", HKEY_CURRENT_USER, &["SOFTWARE"]),
        ];
        for (label, root, bases) in sw_roots {
            for base in *bases {
                for key_name in reg_enum_subkeys(*root, base) {
                    let kn = normalize_key(&key_name);
                    if kn.len() < 3 {
                        continue;
                    }
                    let matches = (name_norm.len() >= 3
                        && (kn == name_norm
                            || kn.starts_with(&name_norm)
                            || name_norm.starts_with(&kn)))
                        || (!pub_norm.is_empty()
                            && pub_norm.len() >= 3
                            && (kn == pub_norm
                                || kn.starts_with(&pub_norm)
                                || pub_norm.starts_with(&kn)));
                    if matches {
                        let subkey = format!("{}\\{}", base, key_name);
                        push(LeftoverItem {
                            kind: "registry".into(),
                            path: format!("HKEY_{}\\{}", label, subkey),
                            reg_root: label.to_string(),
                            reg_subkey: subkey,
                            description: format!("Application registry key: {}", key_name),
                        });
                    }
                }
            }
        }

        // ── 3. Run / startup keys ─────────────────────────────────────────────
        let run_paths: &[(&str, HKEY, &str)] = &[
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
            (
                "HKCU",
                HKEY_CURRENT_USER,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
        ];
        for (label, root, path) in run_paths {
            if let Some(vals) = reg_read_value_names(*root, path) {
                for val_name in vals {
                    let vn = normalize_key(&val_name);
                    if name_norm.len() >= 3 && (vn.contains(&name_norm) || name_norm.contains(&vn))
                    {
                        push(LeftoverItem {
                            kind: "registry".into(),
                            path: format!("HKEY_{}\\{}\\{}", label, path, val_name),
                            reg_root: label.to_string(),
                            reg_subkey: path.to_string(),
                            description: format!("Startup registry value: {}", val_name),
                        });
                    }
                }
            }
        }
    }

    // ── 4. Common filesystem locations ────────────────────────────────────────
    let dir_name = safe_dirname(&app_name);
    let pub_dir = publisher.as_deref().map(safe_dirname).unwrap_or_default();
    let env_dirs = [
        ("APPDATA", "Application data (Roaming)"),
        ("LOCALAPPDATA", "Application data (Local)"),
        ("PROGRAMDATA", "Application data (ProgramData)"),
    ];
    for (env, desc) in &env_dirs {
        if let Ok(base) = std::env::var(env) {
            // Check <base>\AppName
            let full = format!("{}\\{}", base, dir_name);
            if !full.is_empty() && std::path::Path::new(&full).exists() {
                push(LeftoverItem {
                    kind: "folder".into(),
                    path: full,
                    reg_root: String::new(),
                    reg_subkey: String::new(),
                    description: desc.to_string(),
                });
            }
            // Check <base>\PublisherName (folder) and <base>\PublisherName\AppName (nested)
            if !pub_dir.is_empty() && pub_dir != dir_name {
                let pub_full = format!("{}\\{}", base, pub_dir);
                let nested = format!("{}\\{}", pub_full, dir_name);
                // Prefer the specific nested path; fall back to publisher folder only if nested absent
                if std::path::Path::new(&nested).exists() {
                    push(LeftoverItem {
                        kind: "folder".into(),
                        path: nested,
                        reg_root: String::new(),
                        reg_subkey: String::new(),
                        description: format!("{} (publisher subfolder)", desc),
                    });
                } else if std::path::Path::new(&pub_full).exists() {
                    push(LeftoverItem {
                        kind: "folder".into(),
                        path: pub_full,
                        reg_root: String::new(),
                        reg_subkey: String::new(),
                        description: format!("{} (publisher folder)", desc),
                    });
                }
            }
        }
    }

    // ── 5. Install folder ─────────────────────────────────────────────────────
    if let Some(loc) = &install_location {
        let loc = loc.trim();
        let ll = loc.to_lowercase();
        let is_sys = ll.contains("\\windows\\") || ll.contains("\\system32") || ll == "c:\\windows";
        if !loc.is_empty() && !is_sys && std::path::Path::new(loc).exists() {
            push(LeftoverItem {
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
fn delete_leftover(
    kind: String,
    reg_root: String,
    reg_subkey: String,
    path: String,
) -> Result<(), String> {
    match kind.as_str() {
        "registry" => {
            #[cfg(windows)]
            {
                delete_registry_key_tree(&reg_root, &reg_subkey).map_err(|e| {
                    format!("{e}\n\nNote: Deleting HKLM keys requires running as Administrator.")
                })
            }
            #[cfg(not(windows))]
            Err("Registry operations not supported on this platform".into())
        }
        "folder" => std::fs::remove_dir_all(&path)
            .map_err(|e| format!("Failed to delete folder '{path}': {e}")),
        "file" => {
            std::fs::remove_file(&path).map_err(|e| format!("Failed to delete file '{path}': {e}"))
        }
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
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(windows)]
fn shell_open_url(url: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
    use windows::core::PCWSTR;

    let url_wide: Vec<u16> = url.encode_utf16().chain([0u16]).collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(url_wide.as_ptr()),
            None,
            None,
            SW_SHOW,
        );
    }
    Ok(())
}

/// Enumerates immediate child key names under a registry path.
#[cfg(windows)]
pub(crate) fn reg_enum_subkeys(
    root: windows::Win32::System::Registry::HKEY,
    path: &str,
) -> Vec<String> {
    use windows::Win32::System::Registry::*;
    use windows::core::{PCWSTR, PWSTR};

    let path_wide: Vec<u16> = path.encode_utf16().chain([0u16]).collect();
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path_wide.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if !ok {
        return vec![];
    }

    let mut names = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if rc.0 != 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]).to_string());
        index += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    names
}

fn normalize_key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Enumerates value names (not data) under a registry key.
#[cfg(windows)]
pub(crate) fn reg_read_value_names(
    root: windows::Win32::System::Registry::HKEY,
    path: &str,
) -> Option<Vec<String>> {
    use windows::Win32::System::Registry::*;
    use windows::core::{PCWSTR, PWSTR};

    let path_wide: Vec<u16> = path.encode_utf16().chain([0u16]).collect();
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path_wide.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if !ok {
        return None;
    }

    let mut names = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegEnumValueW(
                hkey,
                index,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if rc.0 != 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]).to_string());
        index += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    Some(names)
}

fn safe_dirname(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Returns true if the given subkey exists under the specified registry root.
#[cfg(windows)]
fn reg_key_exists(root: windows::Win32::System::Registry::HKEY, subkey: &str) -> bool {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    let path_wide: Vec<u16> = subkey.encode_utf16().chain([0u16]).collect();
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(path_wide.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if ok {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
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
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, RGBQUAD, ReleaseDC, SelectObject,
    };
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGetFileInfoW};
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx};
    use windows::core::PCWSTR;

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

// ─── Snapshot commands ────────────────────────────────────────────────────────

/// Captures the current system state (registry SOFTWARE keys + AppData/ProgramData
/// filesystem entries) and stores it as the "before" snapshot. Returns the
/// number of entries captured.
#[tauri::command]
fn take_snapshot(state: tauri::State<'_, SnapshotState>) -> SnapshotStatus {
    let snap = snapshot::capture();
    let status = SnapshotStatus {
        taken: true,
        reg_count: snap.reg_entries.len(),
        fs_count: snap.fs_entries.len(),
    };
    *state.0.lock().unwrap() = Some(snap);
    status
}

/// Takes a new "after" snapshot and diffs it against the stored "before" snapshot.
/// Returns leftover items that survived the uninstall and match the app name.
#[tauri::command]
fn diff_snapshot(
    state: tauri::State<'_, SnapshotState>,
    app_name: String,
    publisher: Option<String>,
) -> Vec<LeftoverItem> {
    // Clone before so the mutex is released before we capture the after snapshot
    let before = match state.0.lock().unwrap().clone() {
        Some(s) => s,
        None => return vec![],
    };
    let after = snapshot::capture();
    snapshot::diff_leftovers(&before, &after, &app_name, publisher.as_deref())
}

// ─── Restart as administrator ─────────────────────────────────────────────────

#[tauri::command]
fn restart_as_admin(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
        use windows::core::HSTRING;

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
        .manage(SnapshotState::default())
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
            take_snapshot,
            diff_snapshot,
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
