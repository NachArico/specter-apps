//! Hacer que Win+E abra SpecterDocs en lugar del Explorador. Solo toca HKEY_CURRENT_USER
//! (sin administrador) y se deshace borrando la misma clave. Si SpecterDocs desaparece,
//! basta con `--unregister-win-e` o borrar la clave para recuperar el Explorador.
use std::path::Path;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::PCWSTR;

use crate::util::{from_wide, wide};

/// Win+E abre el objeto "Explorador de archivos" ({52205fd8-…}). Según la versión de
/// Windows usa el verbo `opener` (antiguas) u `open` / `OpenNewWindow` (recientes): se
/// sustituyen los tres en HKCU, que tiene prioridad sobre la definición del sistema.
const WIN_E_KEY: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const VERBS: [&str; 3] = ["open", "OpenNewWindow", "opener"];
const COMMAND_KEY: &str = r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\open\command";

fn set(sub: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    let sub = wide(sub);
    let name_w = name.map(wide);
    let data = wide(value);
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            name_w.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("registro: error {}", r.0)) }
}

pub fn register_win_e(exe: &Path) -> Result<(), String> {
    for verb in VERBS {
        let key = format!(r"{WIN_E_KEY}\shell\{verb}\command");
        set(&key, None, &format!("\"{}\"", exe.display()))?;
        // Vacío: anula el manejador COM del sistema y el shell usa el comando de arriba.
        set(&key, Some("DelegateExecute"), "")?;
    }
    notify();
    Ok(())
}

pub fn unregister_win_e() -> Result<(), String> {
    let key = wide(WIN_E_KEY);
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
    notify();
    // 2 = la clave ya no existía: también vale.
    if r == ERROR_SUCCESS || r.0 == 2 { Ok(()) } else { Err(format!("registro: error {}", r.0)) }
}

/// Ruta del programa registrado para Win+E, si hay alguno.
pub fn win_e_target() -> Option<String> {
    let sub = wide(COMMAND_KEY);
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    (r == ERROR_SUCCESS).then(|| from_wide(&buf).trim_matches('"').to_string()).filter(|s| !s.is_empty())
}

pub fn win_e_is_ferrite() -> bool {
    win_e_target().is_some_and(|t| { let t = t.to_lowercase(); t.ends_with("specterdocs.exe") || t.ends_with("ferrite.exe") })
}

fn notify() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "SpecterDocs Win+E";

/// Arranque con Windows del residente `--win-e` (solo para este usuario).
pub fn set_autostart(exe: &Path, on: bool) -> Result<(), String> {
    if on {
        return set(RUN_KEY, Some(RUN_VALUE), &format!("\"{}\" --win-e", exe.display()));
    }
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr())) };
    if r == ERROR_SUCCESS || r.0 == 2 { Ok(()) } else { Err(format!("registro: error {}", r.0)) }
}

pub fn autostart_enabled() -> bool {
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, None, None) };
    r == ERROR_SUCCESS
}

// ───────────── abrir carpetas y unidades con SpecterDocs ─────────────
// Solo `Directory` y `Drive` (carpetas reales del disco). `Folder` no se toca: también
// cubre carpetas virtuales (Panel de control, Papelera...) que SpecterDocs no muestra.
const FOLDER_CLASSES: [&str; 2] = [r"Software\Classes\Directory\shell", r"Software\Classes\Drive\shell"];
const FOLDER_VERB: &str = "SpecterDocs";

fn get(sub: &str, name: Option<&str>) -> Option<String> {
    let sub = wide(sub);
    let name_w = name.map(wide);
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            name_w.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    (r == ERROR_SUCCESS).then(|| from_wide(&buf))
}

pub fn register_folders(exe: &Path) -> Result<(), String> {
    for base in FOLDER_CLASSES {
        let verb = format!(r"{base}\{FOLDER_VERB}");
        set(&verb, None, "Abrir en SpecterDocs")?;
        set(&format!(r"{verb}\command"), None, &format!("\"{}\" \"%1\"", exe.display()))?;
        // Verbo por defecto: doble clic en una carpeta → SpecterDocs.
        set(base, None, FOLDER_VERB)?;
    }
    notify();
    Ok(())
}

pub fn unregister_folders() -> Result<(), String> {
    for base in FOLDER_CLASSES {
        let verb = wide(&format!(r"{base}\{FOLDER_VERB}"));
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(verb.as_ptr())) };
        // Solo se borra el verbo por defecto si es el nuestro.
        if get(base, None).is_some_and(|v| v == FOLDER_VERB) {
            let k = wide(base);
            let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR::null()) };
        }
    }
    notify();
    Ok(())
}

pub fn folders_are_ours() -> bool {
    get(FOLDER_CLASSES[0], None).is_some_and(|v| v == FOLDER_VERB)
}
