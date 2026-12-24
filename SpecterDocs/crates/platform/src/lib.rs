//! Integración con Windows.
//!
//! Diseño anti-riesgos:
//! - **Extensiones del shell de terceros** (iconos, menú contextual, ganchos de copia)
//!   nunca se cargan en el proceso principal: viven en dos procesos auxiliares
//!   (`--shell-host icons` y `--shell-host ops`). Si uno se cuelga o revienta,
//!   la ventana sigue viva y el auxiliar se relanza solo ([`host_client`]).
//! - **Unidades lentas o caídas**: nada de aquí que toque disco o red se llama
//!   desde el hilo de la UI; las funciones bloqueantes están documentadas como tales.
#![cfg(windows)]

pub mod accent;
pub mod clipboard;
pub mod dragout;
pub mod drives;
pub mod host_client;
pub mod host_server;
pub mod ipc;
pub mod keyhook;
pub mod known;
pub mod protocol;
pub mod recycle;
pub mod shellnew;
pub mod shellreg;
pub mod wine;
mod util;

mod ctxmenu;
mod fileops;
mod icons;

/// Evita los diálogos modales del sistema del tipo "Inserte un disco en la unidad D:"
/// al consultar lectores vacíos. Llamar al arrancar cualquier proceso de SpecterDocs.
pub fn quiet_critical_errors() {
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetErrorMode};
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);
    }
}

/// Registro de diagnóstico: solo escribe si `FERRITE_LOG` apunta a un archivo.
pub fn debug_log(msg: impl std::fmt::Display) {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let f = FILE.get_or_init(|| {
        let p = std::env::var_os("FERRITE_LOG")?;
        std::fs::OpenOptions::new().create(true).append(true).open(p).ok().map(Mutex::new)
    });
    if let Some(f) = f {
        let _ = writeln!(f.lock().unwrap(), "[{}] {msg}", std::process::id());
    }
}

/// Encaja una ventana (en puntos) en el área de trabajo del monitor donde estaba,
/// o del principal si ya no existe. Devuelve posición y tamaño en puntos, y si
/// conviene maximizarla (el tamaño guardado ocupaba toda la pantalla).
pub fn fit_window(pos: Option<[f32; 2]>, size: [f32; 2]) -> ([f32; 2], [f32; 2], bool) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        // El monitor se busca con la escala del sistema: es solo una aproximación.
        let probe = pos.map_or(POINT { x: 0, y: 0 }, |p| POINT { x: (p[0] + size[0] / 2.0) as i32, y: (p[1] + 20.0) as i32 });
        let mon = MonitorFromPoint(probe, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return (pos.unwrap_or([60.0, 60.0]), size, false);
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let s = dx.max(96) as f32 / 96.0;
        let w = mi.rcWork;
        let (wx, wy, ww, wh) = (w.left as f32 / s, w.top as f32 / s, (w.right - w.left) as f32 / s, (w.bottom - w.top) as f32 / s);
        let fills = size[0] >= ww * 0.97 && size[1] >= wh * 0.9;
        let size = if fills { [ww * 0.75, wh * 0.75] } else { [size[0].min(ww), size[1].min(wh - 32.0)] };
        let centered = [wx + (ww - size[0]) / 2.0, wy + (wh - size[1]) / 2.0];
        let pos = match pos {
            Some(p) if p[0] >= wx - 8.0 && p[1] >= wy - 8.0 && p[0] + size[0] <= wx + ww + 8.0 && p[1] + size[1] <= wy + wh + 40.0 => p,
            _ => centered,
        };
        (pos, size, fills)
    }
}

static MAIN_WINDOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// La UI registra su ventana para que otros hilos puedan traerla al frente.
pub fn set_main_window(hwnd: u64) {
    MAIN_WINDOW.store(hwnd, std::sync::atomic::Ordering::Relaxed);
}

/// Restaura (si está minimizada) y trae al frente la ventana principal. Se llama
/// desde el hilo del IPC: con la ventana minimizada la UI no procesa nada hasta
/// que vuelve a verse.
pub fn restore_main_window() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let h = MAIN_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as usize as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            // Si se creó minimizada (acceso directo «Minimizada»), Windows no guarda un
            // tamaño normal y vuelve de 6×6 px: entonces se maximiza.
            let mut r = windows::Win32::Foundation::RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r);
            if r.right - r.left < 300 || r.bottom - r.top < 200 {
                let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE);
            }
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Posición del ratón en píxeles de pantalla (para colocar el menú contextual).
pub fn cursor_pos() -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Permite a otro proceso (un auxiliar, o la instancia ya abierta) traer su ventana al frente.
pub fn allow_foreground(pid: Option<u32>) {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    unsafe {
        let _ = AllowSetForegroundWindow(pid.unwrap_or(ASFW_ANY));
    }
}
