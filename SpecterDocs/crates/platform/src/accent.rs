//! Color de acento del sistema (el que eligió el usuario en Personalización).
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;

/// `(r, g, b)` del acento, si Windows lo expone.
pub fn accent_rgb() -> Option<(u8, u8, u8)> {
    let mut argb = 0u32;
    let mut opaque = windows::core::BOOL(0);
    unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.ok()?;
    Some(((argb >> 16) as u8, (argb >> 8) as u8, argb as u8))
}

/// `true` si las aplicaciones usan el tema oscuro.
pub fn prefers_dark() -> Option<bool> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut size),
        )
    };
    r.is_ok().then_some(v == 0)
}

/// Pinta la barra de título de Windows 11 con los colores de la app (en vez del
/// color de énfasis del sistema): fondo, texto y borde, y modo oscuro para los
/// botones de minimizar/maximizar/cerrar. En Windows 10 no hace nada.
pub fn style_title_bar(hwnd: u64, dark: bool, caption: (u8, u8, u8), text: (u8, u8, u8), border: (u8, u8, u8)) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let hwnd = HWND(hwnd as isize as *mut _);
    let rgb = |(r, g, b): (u8, u8, u8)| r as u32 | (g as u32) << 8 | (b as u32) << 16;
    let set = |attr, v: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd, attr, &v as *const u32 as *const _, 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
    set(DWMWA_CAPTION_COLOR, rgb(caption));
    set(DWMWA_TEXT_COLOR, rgb(text));
    set(DWMWA_BORDER_COLOR, rgb(border));
}
