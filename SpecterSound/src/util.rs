//! Utilidades: cadenas de Windows y registro.
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::core::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const OURS: PCWSTR = w!("Software\\SpecterSound");
const NAME: PCWSTR = w!("SpecterSound");

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copia una cadena reservada por COM y libera la original.
pub fn take(p: PWSTR) -> String {
    unsafe {
        let s = if p.is_null() { String::new() } else { String::from_utf16_lossy(p.as_wide()) };
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&raw mut v as _), Some(&mut n));
        (r == ERROR_SUCCESS).then_some(v)
    }
}

pub fn system_is_light() -> bool {
    // Solo en compilaciones de desarrollo: ver el tema claro sin cambiar el de Windows.
    #[cfg(debug_assertions)]
    if std::env::var_os("SPECTER_LIGHT").is_some() {
        return true;
    }
    read_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("SystemUsesLightTheme"))
        == Some(1)
}

pub fn keys_enabled() -> bool {
    read_dword(OURS, w!("VolumeKeys")) != Some(0)
}

pub fn set_keys_enabled(on: bool) {
    let v = on as u32;
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, OURS, w!("VolumeKeys"), REG_DWORD.0 as _, Some(&raw const v as _), 4);
    }
}

pub fn autostart() -> bool {
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS
    }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let v = wide(&format!("\"{}\"", exe.display()));
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0 as _, Some(v.as_ptr() as _), v.len() as u32 * 2);
    }
}

pub const POLICY_KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer";

pub fn windows_icon_hidden() -> bool {
    read_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer"), w!("HideSCAVolume")) == Some(1)
}
