//! Menú contextual nativo del shell (dentro del auxiliar `ops`).
//!
//! Un hilo STA propio con una ventana oculta: `TrackPopupMenuEx` necesita una ventana
//! y un bucle de mensajes, y los submenús dinámicos ("Enviar a", "Abrir con", "Nuevo")
//! necesitan reenviar mensajes a `IContextMenu3`.
use std::cell::RefCell;

use crossbeam_channel::{Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::{
    BHID_SFObject, BHID_SFUIObject, CMF_CANRENAME, CMF_EXPLORE, CMF_EXTENDEDVERBS, CMF_NORMAL,
    CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, GCS_VERBW, IContextMenu,
    IContextMenu2, IContextMenu3, IShellFolder,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW, GetMessageW, MSG, PostMessageW,
    RegisterClassW, SW_SHOWNORMAL, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
    WM_MENUSELECT, WM_NULL, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Interface, PCSTR, PCWSTR, PSTR, w};

use crate::fileops::{item, item_array};
use crate::protocol::{MenuOutcome, Response};
use crate::util::{from_wide, wide};

pub struct MenuJob {
    pub id: u64,
    pub owner: u64,
    pub x: i32,
    pub y: i32,
    pub folder: String,
    pub items: Vec<String>,
    pub extended: bool,
    /// En vez del menú, abrir el diálogo «Propiedades».
    pub properties: bool,
}

const WM_JOB: u32 = WM_APP + 1;
// No exportadas por windows-rs; valores de ShObjIdl_core.h (iguales a SEE_MASK_*).
const CMIC_MASK_UNICODE: u32 = 0x0000_4000;
const CMIC_MASK_ASYNCOK: u32 = 0x0010_0000;

thread_local! {
    static ACTIVE: RefCell<Option<(Option<IContextMenu3>, Option<IContextMenu2>)>> = const { RefCell::new(None) };
}

/// Lanza el hilo del menú. Devuelve una función para encolar trabajos.
pub fn spawn(out: Sender<Response>) -> impl Fn(MenuJob) + Send + Sync + 'static {
    let (tx, rx) = crossbeam_channel::unbounded::<MenuJob>();
    let (hwnd_tx, hwnd_rx) = crossbeam_channel::bounded::<isize>(1);
    std::thread::Builder::new()
        .name("ferrite-menu".into())
        .spawn(move || menu_thread(rx, hwnd_tx, out))
        .expect("hilo de menú");
    let hwnd = hwnd_rx.recv().unwrap_or(0);
    move |job| {
        if tx.send(job).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_JOB, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn menu_thread(rx: Receiver<MenuJob>, hwnd_tx: Sender<isize>, out: Sender<Response>) {
    unsafe {
        // OLE (no solo COM): "Copiar"/"Cortar" del menú usan el portapapeles OLE.
        let _ = OleInitialize(None);
        let class = w!("SpecterDocsMenuHost");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .unwrap_or_default();
        let _ = hwnd_tx.send(hwnd.0 as isize);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_JOB {
                while let Ok(job) = rx.try_recv() {
                    let id = job.id;
                    let outcome = show(hwnd, &job).unwrap_or_else(|e| MenuOutcome::Failed { error: e.message().to_string() });
                    let _ = out.send(Response::Menu { id, outcome });
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn show(hwnd: HWND, job: &MenuJob) -> windows::core::Result<MenuOutcome> {
    unsafe {
        let owner = if job.owner != 0 { HWND(job.owner as isize as *mut _) } else { hwnd };
        if job.properties {
            let items = if job.items.is_empty() { vec![job.folder.clone()] } else { job.items.clone() };
            let data: windows::Win32::System::Com::IDataObject = item_array(&items)?.BindToHandler(None, &windows::Win32::UI::Shell::BHID_DataObject)?;
            windows::Win32::UI::Shell::SHMultiFileProperties(&data, 0)?;
            return Ok(MenuOutcome::Dismissed);
        }
        let cm: IContextMenu = if job.items.is_empty() {
            let folder: IShellFolder = item(&job.folder)?.BindToHandler(None, &BHID_SFObject)?;
            folder.CreateViewObject(owner)?
        } else {
            item_array(&job.items)?.BindToHandler(None, &BHID_SFUIObject)?
        };
        let hmenu = CreatePopupMenu()?;
        let mut flags = CMF_NORMAL | CMF_EXPLORE | CMF_CANRENAME;
        if job.extended {
            flags |= CMF_EXTENDEDVERBS;
        }
        cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, flags).ok()?;

        ACTIVE.with(|a| *a.borrow_mut() = Some((cm.cast().ok(), cm.cast().ok())));
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(hmenu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, job.x, job.y, hwnd, None).0 as u32;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        ACTIVE.with(|a| *a.borrow_mut() = None);
        // Seguimos en primer plano: devolvérselo a la ventana de SpecterDocs para que
        // el teclado siga funcionando sin tener que hacer clic.
        if owner != hwnd {
            let _ = SetForegroundWindow(owner);
        }

        let result = if cmd == 0 {
            Ok(MenuOutcome::Dismissed)
        } else {
            let offset = (cmd - 1) as usize;
            let mut buf = [0u16; 128];
            let verb = cm
                .GetCommandString(offset, GCS_VERBW, None, PSTR(buf.as_mut_ptr().cast()), buf.len() as u32)
                .map(|_| from_wide(&buf))
                .unwrap_or_default();
            if verb.eq_ignore_ascii_case("rename") {
                Ok(MenuOutcome::Rename)
            } else {
                let dir = wide(&job.folder);
                let ci = CMINVOKECOMMANDINFOEX {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | CMIC_MASK_ASYNCOK,
                    hwnd: owner,
                    lpVerb: PCSTR(offset as *const u8),
                    lpVerbW: PCWSTR(offset as *const u16),
                    lpDirectoryW: PCWSTR(dir.as_ptr()),
                    nShow: SW_SHOWNORMAL.0,
                    ptInvoke: POINT { x: job.x, y: job.y },
                    ..Default::default()
                };
                cm.InvokeCommand((&ci as *const CMINVOKECOMMANDINFOEX).cast::<CMINVOKECOMMANDINFO>())
                    .map(|_| MenuOutcome::Invoked { verb })
            }
        };
        let _ = DestroyMenu(hmenu);
        result
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR | WM_MENUSELECT) {
        let handled = ACTIVE.with(|a| {
            let a = a.borrow();
            let (cm3, cm2) = a.as_ref()?;
            let mut res = LRESULT(0);
            unsafe {
                if let Some(cm3) = cm3 {
                    cm3.HandleMenuMsg2(msg, wp, lp, Some(&mut res)).ok()?;
                } else if let Some(cm2) = cm2 {
                    cm2.HandleMenuMsg(msg, wp, lp).ok()?;
                } else {
                    return None;
                }
            }
            Some(res)
        });
        if let Some(r) = handled {
            return r;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
