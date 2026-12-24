//! Operaciones de archivo con `IFileOperation` (dentro del auxiliar `ops`):
//! papelera, UAC, diálogos de progreso y de conflicto nativos y registro para deshacer.
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE,
    FileOperation, IFileOperation, ILFree, IShellItem, IShellItemArray, SHCreateItemFromParsingName,
    SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows::core::{Interface, PCWSTR};

use crate::protocol::FileOp;
use crate::util::{ComSta, wide};

pub struct Outcome {
    pub ok: bool,
    pub aborted: bool,
    pub error: Option<String>,
}

pub fn run(owner: u64, op: &FileOp) -> Outcome {
    let _com = ComSta::init();
    match unsafe { perform(owner, op) } {
        Ok(aborted) => Outcome { ok: true, aborted, error: None },
        Err(e) => {
            // 0x80270000 = COPYENGINE_E_USER_CANCELLED; 0x80004004 = E_ABORT
            let code = e.code().0 as u32;
            let aborted = code == 0x8027_0000 || code == 0x8000_4004;
            Outcome { ok: aborted, aborted, error: (!aborted).then(|| e.message().to_string()) }
        }
    }
}

pub(crate) unsafe fn item(path: &str) -> windows::core::Result<IShellItem> {
    let w = wide(path);
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
}

pub(crate) unsafe fn item_array(paths: &[String]) -> windows::core::Result<IShellItemArray> {
    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
    let mut result = Ok(());
    for p in paths {
        let w = wide(p);
        let mut pidl = std::ptr::null_mut();
        match unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) } {
            Ok(()) => pidls.push(pidl),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    let arr = result.and_then(|_| {
        let c: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const _).collect();
        unsafe { SHCreateShellItemArrayFromIDLists(&c) }
    });
    for p in pidls {
        unsafe { ILFree(Some(p)) };
    }
    arr
}

unsafe fn perform(owner: u64, op: &FileOp) -> windows::core::Result<bool> {
    unsafe {
        let fo: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        if owner != 0 {
            fo.SetOwnerWindow(HWND(owner as isize as *mut _))?;
        }
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD;
        match op {
            FileOp::Copy { sources, dest } => {
                // Pegar en la misma carpeta = duplicar ("archivo - copia").
                if sources.iter().any(|s| Path::new(s).parent() == Some(Path::new(dest))) {
                    flags |= FOF_RENAMEONCOLLISION;
                }
                fo.SetOperationFlags(flags)?;
                fo.CopyItems(&item_array(sources)?.cast::<windows::core::IUnknown>()?, &item(dest)?)?;
            }
            FileOp::Move { sources, dest } => {
                fo.SetOperationFlags(flags)?;
                fo.MoveItems(&item_array(sources)?.cast::<windows::core::IUnknown>()?, &item(dest)?)?;
            }
            FileOp::Delete { paths, permanent } => {
                if *permanent {
                    flags.0 &= !FOF_ALLOWUNDO.0;
                } else {
                    flags |= FOFX_RECYCLEONDELETE;
                }
                fo.SetOperationFlags(flags)?;
                fo.DeleteItems(&item_array(paths)?.cast::<windows::core::IUnknown>()?)?;
            }
            FileOp::Rename { path, new_name } => {
                fo.SetOperationFlags(flags)?;
                let w = wide(new_name);
                fo.RenameItem(&item(path)?, PCWSTR(w.as_ptr()), None)?;
            }
        }
        fo.PerformOperations()?;
        Ok(fo.GetAnyOperationsAborted()?.as_bool())
    }
}
