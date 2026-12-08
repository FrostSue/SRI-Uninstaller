mod scanner;

use scanner::{scan_installed_apps, AppInfo};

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

// â”€â”€â”€ helpers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn parse_cmd(cmd: &str) -> Result<(String, Vec<String>), String> {
    let cmd = cmd.trim();
    if cmd.starts_with('"') {
        // "C:\path\exe.exe" /args...
        if let Some(end) = cmd[1..].find('"') {
            let exe = cmd[1..end + 1].to_string();
            let rest = cmd[end + 2..].trim();
            return Ok((exe, shell_split(rest)));
        }
    }
    // Unquoted: first token is exe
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

// â”€â”€â”€ Tauri app bootstrap â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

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
        ])
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}

