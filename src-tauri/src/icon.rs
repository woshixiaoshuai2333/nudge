//! 从注册表的 DisplayIcon（或安装目录里找 exe）抠出软件小图标 → PNG data URL
//!
//! 用 Windows 的 SHGetFileInfoW 拿 HICON，再 GetDIBits 转成 32 位 RGBA 像素、编码 PNG、base64。
//! 每个图标 16~32px，base64 后 1~3KB，直接塞进 JSON 传给前端当 <img src>。

use crate::registry::RegApp;
use base64::Engine;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

/// 给注册表里的一条记录找图标；找不到就返回空串
pub fn for_app(app: &RegApp) -> String {
    if let Some(p) = icon_path(app) {
        if let Some(url) = data_url(&p) {
            return url;
        }
    }
    String::new()
}

/// DisplayIcon / 安装目录里的 exe → 候选图标文件路径
fn icon_path(app: &RegApp) -> Option<String> {
    // 1) 注册表 DisplayIcon（形如 "C:\x\a.exe",1 或 C:\x\a.exe,0）
    let from_reg = clean_icon_path(&app.icon);
    if !from_reg.is_empty() && Path::new(&from_reg).is_file() {
        return Some(from_reg);
    }

    // 2) 安装目录里挑一个「像主程序」的 exe
    if let Some(dir) = dir_of_exe(&app.location).or_else(|| dir_of_exe(&app.uninstall)) {
        if let Some(exe) = pick_exe(&dir) {
            return Some(exe);
        }
    }
    None
}

/// 剥掉 DisplayIcon 的引号和尾巴上的 `,0` / `,1`
fn clean_icon_path(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(i) = rest.find('"') {
            return rest[..i].to_string();
        }
        return rest.to_string();
    }
    // 无引号：把尾巴的 ,数字 去掉（用 rfind 兼容路径里带空格）
    if let Some(i) = s.rfind(',') {
        let tail = &s[i + 1..];
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            return s[..i].trim().to_string();
        }
    }
    s.to_string()
}

/// 从「exe 路径」或「带参数的卸载命令」里取所在目录
fn dir_of_exe(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // InstallLocation 本身就是个目录（常见，比如 C:\Program Files\Honor\Magicore，带空格）
    let bare = s.trim_matches('"');
    if Path::new(bare).is_dir() {
        return Some(bare.to_string());
    }
    let exe = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        // 无引号：取到第一个 .exe 为止（后面可能带参数）
        let low = s.to_lowercase();
        if let Some(i) = low.find(".exe") {
            s[..i + 4].to_string()
        } else {
            s.split_whitespace().next().unwrap_or("").to_string()
        }
    };
    let p = Path::new(&exe);
    let dir = if p.is_dir() { p.to_path_buf() } else { p.parent()?.to_path_buf() };
    if dir.is_dir() { Some(dir.to_string_lossy().to_string()) } else { None }
}

/// 目录里挑主程序 exe：排除 unins*/setup*/update 之类
fn pick_exe(dir: &str) -> Option<String> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(i32, String)> = None;
    for ent in rd.filter_map(|e| e.ok()) {
        let name = ent.file_name().to_string_lossy().to_string();
        let low = name.to_lowercase();
        if !low.ends_with(".exe") {
            continue;
        }
        if ["unins", "uninst", "setup", "update", "helper", "crash", "report"]
            .iter()
            .any(|k| low.contains(k))
        {
            continue;
        }
        // 名字跟文件夹更像的优先，否则按字母序
        let dirname = Path::new(dir)
            .file_name()
            .map(|x| x.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let score = if low.trim_end_matches(".exe") == dirname { 0 } else { 1 };
        let p = ent.path().to_string_lossy().to_string();
        match &best {
            None => best = Some((score, p)),
            Some((bs, bp)) => {
                if score < *bs || (score == *bs && p < *bp) {
                    best = Some((score, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn data_url(path: &str) -> Option<String> {
    let png = extract_png(path)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Some(format!("data:image/png;base64,{b64}"))
}

/// 文件 → HICON → PNG
fn extract_png(path: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let ok = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || info.hIcon.is_null() {
            return None;
        }
        let png = hicon_to_png(info.hIcon);
        DestroyIcon(info.hIcon);
        png
    }
}

unsafe fn hicon_to_png(hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    unsafe {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(hicon, &mut ii) == 0 {
        return None;
    }
    // 单色图标没有 color bitmap，懒得管
    if ii.hbmColor.is_null() {
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        return None;
    }

    let mut bmp: BITMAP = std::mem::zeroed();
    let got_obj = GetObjectW(
        ii.hbmColor,
        std::mem::size_of::<BITMAP>() as i32,
        &mut bmp as *mut _ as *mut core::ffi::c_void,
    );
    if got_obj == 0 {
        DeleteObject(ii.hbmColor);
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        return None;
    }

    let w = bmp.bmWidth;
    let h = bmp.bmHeight;
    if w <= 0 || h <= 0 || w > 256 || h > 256 {
        DeleteObject(ii.hbmColor);
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        return None;
    }

    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;

    let hdc = CreateCompatibleDC(std::ptr::null_mut());
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(
        hdc,
        ii.hbmColor,
        0,
        h as u32,
        buf.as_mut_ptr() as *mut core::ffi::c_void,
        &mut bi,
        DIB_RGB_COLORS,
    );
    if !hdc.is_null() {
        DeleteDC(hdc);
    }
    DeleteObject(ii.hbmColor);
    if !ii.hbmMask.is_null() {
        DeleteObject(ii.hbmMask);
    }
    if lines == 0 {
        return None;
    }

    // BGRA → RGBA
    let mut rgba = vec![0u8; buf.len()];
    for i in (0..buf.len()).step_by(4) {
        rgba[i] = buf[i + 2];
        rgba[i + 1] = buf[i + 1];
        rgba[i + 2] = buf[i];
        rgba[i + 3] = buf[i + 3];
    }
    // 有些老图标没有 alpha 通道：整张全透明就直接当不透明
    let any_alpha = rgba.chunks_exact(4).any(|p| p[3] != 0);
    if !any_alpha {
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
    }

    // 编码 PNG
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_display_icon_paths() {
        assert_eq!(clean_icon_path("\"C:\\Program Files\\Microsoft OneDrive\\OneDrive.App.exe\",1"), "C:\\Program Files\\Microsoft OneDrive\\OneDrive.App.exe");
        assert_eq!(clean_icon_path("D:\\WPS\\WPS Office\\ksolaunch.exe"), "D:\\WPS\\WPS Office\\ksolaunch.exe");
        assert_eq!(clean_icon_path("D:\\L19\\skins\\theme1\\DeviceDriver.ico"), "D:\\L19\\skins\\theme1\\DeviceDriver.ico");
        assert_eq!(clean_icon_path("C:\\x\\a.exe,0"), "C:\\x\\a.exe");
    }
}