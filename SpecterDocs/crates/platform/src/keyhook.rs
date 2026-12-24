//! Atajos de portapapeles de archivos.
//!
//! egui-winit traduce Ctrl+C/X/V en eventos de texto y, si el portapapeles solo
//! tiene archivos (lo que pone el Explorador), Ctrl+V no produce ningún evento.
//! Además Shift+Supr se convierte en "Cortar". Un hook de teclado **limitado al
//! hilo de la UI** (no global, sin DLL inyectada) ve las teclas antes que winit.
use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_DELETE, VK_INSERT, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HHOOK, SetWindowsHookExW, WH_KEYBOARD};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKey {
    Copy,
    Cut,
    Paste,
    /// Shift+Supr: eliminar sin papelera.
    DeletePermanent,
}

static PENDING: AtomicU8 = AtomicU8::new(0);

/// Instalar desde el hilo de la ventana (una sola vez).
pub fn install() {
    unsafe {
        let _: windows::core::Result<HHOOK> = SetWindowsHookExW(WH_KEYBOARD, Some(proc_), None, GetCurrentThreadId());
    }
}

/// Último atajo pulsado (y lo consume).
pub fn take() -> Option<ClipKey> {
    match PENDING.swap(0, Ordering::AcqRel) {
        1 => Some(ClipKey::Copy),
        2 => Some(ClipKey::Cut),
        3 => Some(ClipKey::Paste),
        4 => Some(ClipKey::DeletePermanent),
        _ => None,
    }
}

fn down(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

unsafe extern "system" fn proc_(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Bit 31 de lParam = 0 → tecla pulsada (no soltada).
    if code >= 0 && (lp.0 as u32) & 0x8000_0000 == 0 {
        let vk = wp.0 as u16;
        let (ctrl, shift, alt) = (down(VK_CONTROL.0), down(VK_SHIFT.0), down(VK_MENU.0));
        let hit = match vk {
            0x43 if ctrl && !alt && !shift => 1, // C
            0x58 if ctrl && !alt && !shift => 2, // X
            0x56 if ctrl && !alt && !shift => 3, // V
            v if v == VK_INSERT.0 && ctrl && !shift => 1,
            v if v == VK_INSERT.0 && shift && !ctrl => 3,
            v if v == VK_DELETE.0 && shift && !ctrl && !alt => 4,
            _ => 0,
        };
        if hit != 0 {
            PENDING.store(hit, Ordering::Release);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
