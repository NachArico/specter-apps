//! Portapapeles de archivos compatible con el Explorador (`CF_HDROP` + "Preferred DropEffect").
//!
//! **Bloqueante**: otra app puede retener el portapapeles o renderizarlo con retraso.
//! Llamar siempre desde un hilo de trabajo, nunca desde la UI.
use std::path::PathBuf;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::w;

use crate::util::wide;

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
const DROPEFFECT_LINK: u32 = 4;

struct Open;

impl Open {
    fn new() -> Result<Self, String> {
        for _ in 0..20 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Err("El portapapeles está ocupado por otra aplicación.".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn drop_effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

unsafe fn alloc_with(bytes: &[u8]) -> Result<HGLOBAL, String> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.message().to_string())?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return Err("GlobalLock falló".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}

pub fn set_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut bytes: Vec<u8> = unsafe {
        std::slice::from_raw_parts((&header as *const DROPFILES).cast::<u8>(), std::mem::size_of::<DROPFILES>())
    }
    .to_vec();
    for p in paths {
        for u in wide(p) {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };

    let _open = Open::new()?;
    unsafe {
        EmptyClipboard().map_err(|e| e.message().to_string())?;
        let h = alloc_with(&bytes)?;
        if SetClipboardData(CF_HDROP, Some(HANDLE(h.0))).is_err() {
            let _ = GlobalFree(Some(h));
            return Err("No se pudo escribir en el portapapeles.".into());
        }
        let e = alloc_with(&effect.to_le_bytes())?;
        if SetClipboardData(drop_effect_format(), Some(HANDLE(e.0))).is_err() {
            let _ = GlobalFree(Some(e));
        }
    }
    Ok(())
}

/// Archivos del portapapeles y si eran un "cortar".
pub fn get_files() -> Result<Option<(Vec<PathBuf>, bool)>, String> {
    let _open = Open::new()?;
    unsafe {
        let Ok(h) = GetClipboardData(CF_HDROP) else { return Ok(None) };
        let hdrop = HDROP(h.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None);
        let mut files = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            files.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
        }
        let mut cut = false;
        if let Ok(e) = GetClipboardData(drop_effect_format()) {
            let g = HGLOBAL(e.0);
            let p = GlobalLock(g) as *const u32;
            if !p.is_null() {
                cut = p.read_unaligned() & DROPEFFECT_MOVE != 0;
                let _ = GlobalUnlock(g);
            }
        }
        Ok((!files.is_empty()).then_some((files, cut)))
    }
}
