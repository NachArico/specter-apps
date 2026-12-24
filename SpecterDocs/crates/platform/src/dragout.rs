//! Arrastrar archivos de SpecterDocs a otras aplicaciones (OLE). Corre en el hilo de la UI,
//! que winit ya inicializa con `OleInitialize` al activar arrastrar y soltar.
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropSource};
use windows::Win32::UI::Shell::{BHID_DataObject, SHDoDragDrop};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, PostMessageW, WM_LBUTTONUP};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEffect {
    None,
    Copy,
    Move,
    Link,
}

/// Bloquea hasta que el usuario suelta (como el Explorador). El sistema dibuja la imagen
/// de arrastre y el destino hace la copia o el movimiento.
pub fn drag_files(owner: u64, paths: &[String]) -> Result<DragEffect, String> {
    let _com = crate::util::ComSta::init();
    let hwnd = HWND(owner as usize as *mut _);
    let result = unsafe {
        crate::fileops::item_array(paths)
            .and_then(|items| items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK))
    };
    // El bucle modal de OLE se queda el WM_LBUTTONUP: se repone para que la UI
    // no siga creyendo que el botón está pulsado.
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let _ = ScreenToClient(hwnd, &mut pt);
        }
        let lp = ((pt.y as u16 as isize) << 16) | (pt.x as u16 as isize);
        let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(lp));
    }
    let eff: DROPEFFECT = result.map_err(|e| e.message().to_string())?;
    Ok(if eff.contains(DROPEFFECT_MOVE) {
        DragEffect::Move
    } else if eff.contains(DROPEFFECT_COPY) {
        DragEffect::Copy
    } else if eff.contains(DROPEFFECT_LINK) {
        DragEffect::Link
    } else {
        DragEffect::None
    })
}
