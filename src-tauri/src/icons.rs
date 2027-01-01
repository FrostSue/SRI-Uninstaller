/// Returns a base64 data URL for the given icon path (DisplayIcon registry value).
/// Supports .ico files and Windows executables/.dll via GDI extraction.
pub fn load_data_url(icon_path: &str) -> Option<String> {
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

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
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
