//! App icons for the Usage page: the exe's shell icon as a 32×32 PNG.

use lanhawk_core::APP_PATH_MAX;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Only absolute `.exe` paths, as the helper reports them.
pub fn icon_path_ok(path: &str) -> bool {
    let p = std::path::Path::new(path);
    path.chars().count() <= APP_PATH_MAX
        && p.is_absolute()
        && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// PNG bytes of the exe's icon, cached for the app's lifetime; `None` when
/// the file has no icon or cannot be read.
pub fn cached_icon(path: &str) -> Option<Vec<u8>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|p| p.into_inner()).get(path) {
        return hit.clone();
    }
    let png = exe_icon_png(path);
    cache
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(path.to_owned(), png.clone());
    png
}

#[cfg(windows)]
pub fn exe_icon_png(path: &str) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP,
    };
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
    use windows::core::HSTRING;

    /// Top-down 32-bit BGRA pixels of a bitmap.
    fn pixels(
        dc: windows::Win32::Graphics::Gdi::HDC,
        bmp: HBITMAP,
        w: i32,
        h: i32,
    ) -> Option<Vec<u8>> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        // SAFETY: `buf` holds w*h 32-bit pixels, as `info` describes.
        let lines = unsafe {
            GetDIBits(
                dc,
                bmp,
                0,
                h as u32,
                Some(buf.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        (lines == h).then_some(buf)
    }

    let wide = HSTRING::from(path);
    // SAFETY: COM is initialized for this call only and uninitialized below;
    // SHGetFileInfoW wants an apartment on the calling thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut sfi = SHFILEINFOW::default();
    // SAFETY: `wide` is a NUL-terminated path; `sfi` is sized as passed.
    let got = unsafe {
        SHGetFileInfoW(
            &wide,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    let result = (|| {
        if got == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        // SAFETY: `sfi.hIcon` is a valid icon; the bitmaps it returns are
        // deleted below.
        unsafe { GetIconInfo(sfi.hIcon, &mut ii) }.ok()?;
        let out = (|| {
            let mut bm = BITMAP::default();
            // SAFETY: `bm` is a BITMAP-sized buffer for the colour bitmap.
            let n = unsafe {
                GetObjectW(
                    ii.hbmColor.into(),
                    size_of::<BITMAP>() as i32,
                    Some((&mut bm as *mut BITMAP).cast()),
                )
            };
            if n == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            // SAFETY: a memory DC compatible with the screen; deleted below.
            let dc = unsafe { CreateCompatibleDC(None) };
            let color = pixels(dc, ii.hbmColor, w, h);
            let mask = pixels(dc, ii.hbmMask, w, h);
            // SAFETY: created above.
            unsafe {
                let _ = DeleteDC(dc);
            }
            let mut px = color?;
            // Old icons carry no alpha: take transparency from the AND mask.
            if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
                let mask = mask?;
                for (p, m) in px
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(mask.as_chunks::<4>().0)
                {
                    p[3] = if m[0] == 0 { 255 } else { 0 };
                }
            }
            for p in px.as_chunks_mut::<4>().0 {
                p.swap(0, 2); // BGRA -> RGBA
            }
            let mut png = Vec::new();
            let mut enc = png::Encoder::new(&mut png, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().ok()?;
            writer.write_image_data(&px).ok()?;
            writer.finish().ok()?;
            Some(png)
        })();
        // SAFETY: GetIconInfo handed us these bitmaps; the icon is ours too.
        unsafe {
            let _ = DeleteObject(ii.hbmColor.into());
            let _ = DeleteObject(ii.hbmMask.into());
            let _ = DestroyIcon(sfi.hIcon);
        }
        out
    })();
    if com.is_ok() {
        // SAFETY: balances the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(not(windows))]
pub fn exe_icon_png(_path: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_path_rules() {
        assert!(icon_path_ok(r"C:\a\b.EXE"));
        assert!(icon_path_ok(r"\\server\share\b.exe"));
        assert!(!icon_path_ok("b.exe"));
        assert!(!icon_path_ok(r"C:\a\b.dll"));
        let long = format!(r"C:\{}.exe", "a".repeat(lanhawk_core::APP_PATH_MAX));
        assert!(!icon_path_ok(&long));
    }

    #[test]
    #[ignore]
    fn notepad_icon() {
        let png = exe_icon_png(r"C:\Windows\System32\notepad.exe").expect("icon");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
