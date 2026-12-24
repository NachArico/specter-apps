//! Extracción de iconos (solo se ejecuta dentro del auxiliar `--shell-host icons`).
use std::collections::HashSet;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP, HDC,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::Foundation::SIZE;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList,
    SHIL_LARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::PCWSTR;

use crate::protocol::{IconImage, Response};
use crate::util::{from_wide, wide};

pub struct IconExtractor {
    list: Option<IImageList>,
    sent: HashSet<i32>,
}

impl IconExtractor {
    pub fn new() -> Self {
        let list = unsafe { SHGetImageList::<IImageList>(SHIL_LARGE as i32) }.ok();
        Self { list, sent: HashSet::new() }
    }

    pub fn get(&mut self, key: String, path: &str, is_dir: bool, by_type: bool) -> Response {
        let w = wide(path);
        let mut sfi = SHFILEINFOW::default();
        let attrs = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let mut flags = SHGFI_SYSICONINDEX | SHGFI_TYPENAME;
        if by_type {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let ok = unsafe {
            SHGetFileInfoW(PCWSTR(w.as_ptr()), attrs, Some(&mut sfi), std::mem::size_of::<SHFILEINFOW>() as u32, flags)
        };
        if ok == 0 {
            return Response::IconFailed { key };
        }
        let index = sfi.iIcon;
        let type_name = from_wide(&sfi.szTypeName);
        let image = if self.sent.contains(&index) {
            None
        } else {
            let img = self.render(index);
            if img.is_some() {
                self.sent.insert(index);
            }
            img
        };
        if image.is_none() && !self.sent.contains(&index) {
            return Response::IconFailed { key };
        }
        Response::Icon { key, index, type_name, image }
    }

    fn render(&self, index: i32) -> Option<IconImage> {
        let list = self.list.as_ref()?;
        unsafe {
            let hicon = list.GetIcon(index, ILD_TRANSPARENT.0 as u32).ok()?;
            let img = hicon_to_rgba(hicon);
            let _ = DestroyIcon(hicon);
            img
        }
    }
}

/// Miniatura del sistema (la misma que muestra el Explorador). Solo miniaturas reales:
/// si el archivo no tiene, `None` y la UI usa el icono.
pub fn thumbnail(path: &str, size: u32) -> Option<IconImage> {
    let w = wide(path);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let side = size.clamp(16, 1024) as i32;
        let hbm = factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT).ok()?;
        let mut bm = BITMAP::default();
        let got = GetObjectW(hbm.into(), std::mem::size_of::<BITMAP>() as i32, Some((&mut bm as *mut BITMAP).cast()));
        let img = if got != 0 && bm.bmWidth > 0 && bm.bmHeight > 0 && bm.bmWidth <= 2048 && bm.bmHeight <= 2048 {
            let hdc = CreateCompatibleDC(None);
            let bits = bitmap_bits(hdc, hbm, bm.bmWidth, bm.bmHeight);
            let _ = DeleteDC(hdc);
            bits.map(|mut px| {
                let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
                for p in px.chunks_exact_mut(4) {
                    p.swap(0, 2);
                    if opaque {
                        p[3] = 255; // JPEG y similares: sin canal alfa
                    }
                }
                IconImage { width: bm.bmWidth as u32, height: bm.bmHeight as u32, rgba: px }
            })
        } else {
            None
        };
        let _ = DeleteObject(hbm.into());
        img
    }
}

unsafe fn bitmap_bits(hdc: HDC, hbm: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // de arriba abajo
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = unsafe { GetDIBits(hdc, hbm, 0, h as u32, Some(buf.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS) };
    (lines == h).then_some(buf)
}

unsafe fn hicon_to_rgba(hicon: HICON) -> Option<IconImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(hicon, &mut ii).ok()?;
        let cleanup = |ii: &ICONINFO| {
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(ii.hbmColor.into());
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(ii.hbmMask.into());
            }
        };
        if ii.hbmColor.is_invalid() {
            cleanup(&ii);
            return None; // iconos monocromo: se usa el genérico
        }
        let mut bm = BITMAP::default();
        let got = GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some((&mut bm as *mut BITMAP).cast()));
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 512 || bm.bmHeight > 512 {
            cleanup(&ii);
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        let hdc = CreateCompatibleDC(None);
        let color = bitmap_bits(hdc, ii.hbmColor, w, h);
        let mask = if color.as_ref().is_some_and(|c| c.chunks_exact(4).all(|p| p[3] == 0)) {
            bitmap_bits(hdc, ii.hbmMask, w, h)
        } else {
            None
        };
        let _ = DeleteDC(hdc);
        cleanup(&ii);

        let mut px = color?;
        let has_alpha = mask.is_none();
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            p.swap(0, 2); // BGRA -> RGBA
            if !has_alpha {
                // Sin canal alfa: la máscara dice qué es transparente (blanco = transparente).
                let m = mask.as_ref().map(|m| m[i * 4]).unwrap_or(0);
                p[3] = if m == 0 { 255 } else { 0 };
            }
        }
        Some(IconImage { width: w as u32, height: h as u32, rgba: px })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrae_iconos_del_sistema() {
        let _com = crate::util::ComSta::init();
        let mut ex = IconExtractor::new();
        assert!(ex.list.is_some(), "sin lista de imágenes del sistema");
        for (key, path, dir) in [("<dir>", "carpeta", true), (".txt", "x.txt", false)] {
            match ex.get(key.into(), path, dir, true) {
                Response::Icon { index, type_name, image, .. } => {
                    let img = image.expect("imagen");
                    eprintln!("{key}: idx={index} tipo={type_name} {}x{}", img.width, img.height);
                    assert!(img.rgba.iter().skip(3).step_by(4).any(|&a| a > 0), "icono transparente");
                }
                other => panic!("{key}: {other:?}"),
            }
        }
    }

    #[test]
    fn miniatura_de_imagen() {
        let _com = crate::util::ComSta::init();
        let Some(img) = std::fs::read_dir(r"C:\Windows\Web\Wallpaper\Windows").ok().and_then(|mut d| d.find_map(|e| e.ok().map(|e| e.path()))) else { return };
        let t = thumbnail(&img.to_string_lossy(), 256).expect("miniatura");
        eprintln!("{}: {}x{}", img.display(), t.width, t.height);
        assert!(t.width <= 256 && t.height <= 256 && t.width.max(t.height) >= 128);
        assert!(thumbnail(r"C:\Windows\win.ini", 256).is_none(), "un .ini no tiene miniatura");
    }
}
