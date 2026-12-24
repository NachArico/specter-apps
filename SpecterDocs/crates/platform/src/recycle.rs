//! Papelera de reciclaje: leer su contenido, restaurar, eliminar y vaciar.
//!
//! La lectura corre en un hilo de fondo de la app. Restaurar/eliminar/vaciar se hace
//! en el auxiliar `ops` (diálogos de Windows con dueño y bucle de mensajes).
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{FILETIME, HWND, PROPERTYKEY};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemServices::SFGAO_FOLDER;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, BHID_SFUIObject, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHGetIDListFromObject, CMF_NORMAL, CMINVOKECOMMANDINFO, FOLDERID_RecycleBinFolder, IContextMenu, IEnumShellItems,
    IShellItem, IShellItem2, KF_FLAG_DEFAULT, SHEmptyRecycleBinW, SHGetKnownFolderItem,
    SHQUERYRBINFO, SHQueryRecycleBinW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, SW_SHOWNORMAL};
use windows::core::{GUID, PCSTR, PCWSTR, PWSTR};

use crate::util::ComSta;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BinItem {
    /// Nombre de análisis dentro de la papelera (identifica el elemento).
    pub key: String,
    pub name: String,
    /// Carpeta de donde se eliminó.
    pub original: String,
    /// Segundos Unix.
    pub deleted: i64,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum BinAct {
    Restore,
    Delete,
    Empty,
}

const FMTID_DISPLACED: GUID = GUID::from_u128(0x9B174B33_40FF_11D2_A27E_00C04FC30871);
const PKEY_ORIGINAL: PROPERTYKEY = PROPERTYKEY { fmtid: FMTID_DISPLACED, pid: 2 };
const PKEY_DATE_DELETED: PROPERTYKEY = PROPERTYKEY { fmtid: FMTID_DISPLACED, pid: 3 };
const PKEY_SIZE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC), pid: 12 };

/// Elementos y bytes en todas las papeleras.
pub fn summary() -> (u64, u64) {
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) } {
        Ok(()) => (info.i64NumItems.max(0) as u64, info.i64Size.max(0) as u64),
        Err(_) => (0, 0),
    }
}

fn name_of(it: &IShellItem, sigdn: SIGDN) -> String {
    unsafe {
        match it.GetDisplayName(sigdn) {
            Ok(p) => take(p),
            Err(_) => String::new(),
        }
    }
}

unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn unix(ft: FILETIME) -> i64 {
    let t = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    (t / 10_000_000) as i64 - 11_644_473_600
}

fn bin() -> windows::core::Result<IShellItem> {
    unsafe { SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None) }
}

pub fn list() -> Result<Vec<BinItem>, String> {
    let _com = ComSta::init();
    let run = || -> windows::core::Result<Vec<BinItem>> {
        unsafe {
            let en: IEnumShellItems = bin()?.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = Vec::new();
            loop {
                let mut slot = [None];
                let mut got = 0u32;
                if en.Next(&mut slot, Some(&mut got)).is_err() || got == 0 {
                    break;
                }
                let Some(it) = slot[0].take() else { break };
                let it2: Option<IShellItem2> = windows::core::Interface::cast(&it).ok();
                let original = it2.as_ref().and_then(|i| i.GetString(&PKEY_ORIGINAL).ok()).map(|p| take(p)).unwrap_or_default();
                let deleted = it2.as_ref().and_then(|i| i.GetFileTime(&PKEY_DATE_DELETED).ok()).map(unix).unwrap_or(0);
                let size = it2.as_ref().and_then(|i| i.GetUInt64(&PKEY_SIZE).ok()).unwrap_or(0);
                let is_dir = it.GetAttributes(SFGAO_FOLDER).map(|a| a.contains(SFGAO_FOLDER)).unwrap_or(false);
                out.push(BinItem { key: name_of(&it, SIGDN_PARENTRELATIVEPARSING), name: name_of(&it, SIGDN_NORMALDISPLAY), original, deleted, size, is_dir });
            }
            Ok(out)
        }
    };
    run().map_err(|e| e.message().to_string())
}

/// Ejecuta la acción con los diálogos de Windows (confirmación, conflictos).
pub fn act(owner: u64, act: BinAct, keys: &[String]) -> Result<(), String> {
    let hwnd = HWND(owner as isize as *mut _);
    unsafe {
        if act == BinAct::Empty {
            return SHEmptyRecycleBinW(Some(hwnd), PCWSTR::null(), 0).map_err(|e| e.message().to_string());
        }
        let run = || -> windows::core::Result<()> {
            // Se vuelven a buscar en la papelera: así la selección es la del shell.
            let en: IEnumShellItems = bin()?.BindToHandler(None, &BHID_EnumItems)?;
            let mut pidls: Vec<*mut ITEMIDLIST> = Vec::new();
            loop {
                let mut slot = [None];
                let mut got = 0u32;
                if en.Next(&mut slot, Some(&mut got)).is_err() || got == 0 {
                    break;
                }
                let Some(it) = slot[0].take() else { break };
                if keys.iter().any(|k| *k == name_of(&it, SIGDN_PARENTRELATIVEPARSING)) {
                    if let Ok(p) = SHGetIDListFromObject(&it) {
                        pidls.push(p);
                    }
                }
            }
            let r = (|| {
                if pidls.is_empty() {
                    return Ok(());
                }
                let refs: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const _).collect();
                let arr: IShellItemArray = SHCreateShellItemArrayFromIDLists(&refs)?;
                let cm: IContextMenu = arr.BindToHandler(None, &BHID_SFUIObject)?;
                let menu = CreatePopupMenu()?;
                cm.QueryContextMenu(menu, 0, 1, 0x7FFF, CMF_NORMAL).ok()?;
                let verb: &[u8] = if act == BinAct::Restore { b"undelete\0" } else { b"delete\0" };
                let info = CMINVOKECOMMANDINFO {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR(verb.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let res = cm.InvokeCommand(&info);
                let _ = DestroyMenu(menu);
                res
            })();
            for p in pidls {
                CoTaskMemFree(Some(p as *const _));
            }
            r
        };
        run().map_err(|e| e.message().to_string())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lee_la_papelera() {
        let (n, bytes) = super::summary();
        let items = super::list().expect("lista");
        eprintln!("papelera: {n} elementos, {bytes} bytes; leídos {}", items.len());
        for i in items.iter().take(3) {
            eprintln!("  {:?}", i);
        }
    }
}
