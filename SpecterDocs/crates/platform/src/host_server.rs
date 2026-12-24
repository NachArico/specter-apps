//! Lado auxiliar: `specterdocs.exe --shell-host icons|ops`.
//!
//! Lee peticiones por stdin y responde por stdout. Todo el código de terceros
//! (extensiones del shell) se carga aquí, nunca en la ventana principal.
use std::io::{BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use crate::protocol::{Request, Response, Role, read_frame, write_frame};
use crate::util::{ComSta, wide};
use crate::{ctxmenu, fileops, icons};

pub fn run(role: Role) -> ! {
    crate::quiet_critical_errors();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let (out_tx, out_rx) = crossbeam_channel::unbounded::<Response>();
    // Un único escritor serializa las respuestas de todos los hilos.
    let writer = std::thread::spawn(move || {
        let mut stdout = std::io::stdout().lock();
        for resp in out_rx {
            if write_frame(&mut stdout, &resp).is_err() {
                break;
            }
        }
        let _ = stdout.flush();
    });

    let mut stdin = BufReader::new(std::io::stdin().lock());
    match role {
        Role::Icons | Role::Thumbs => {
            let _com = ComSta::init();
            let mut ex = icons::IconExtractor::new();
            while let Ok(req) = read_frame::<_, Request>(&mut stdin) {
                match req {
                    Request::Icon { key, path, is_dir, by_type } => {
                        let _ = out_tx.send(ex.get(key, &path, is_dir, by_type));
                    }
                    Request::Thumb { key, path, size } => {
                        let _ = out_tx.send(Response::Thumb { key, image: icons::thumbnail(&path, size) });
                    }
                    _ => {}
                }
            }
        }
        Role::Ops => {
            let active = Arc::new(AtomicUsize::new(0));
            let menu = ctxmenu::spawn(out_tx.clone());
            while let Ok(req) = read_frame::<_, Request>(&mut stdin) {
                match req {
                    Request::ContextMenu { id, owner, x, y, folder, items, extended } => {
                        menu(ctxmenu::MenuJob { id, owner, x, y, folder, items, extended, properties: false });
                    }
                    Request::Bin { owner, act, keys } => {
                        let out = out_tx.clone();
                        std::thread::spawn(move || {
                            let _com = ComSta::init();
                            let error = crate::recycle::act(owner, act, &keys).err();
                            let _ = out.send(Response::BinDone { error });
                        });
                    }
                    Request::Properties { owner, folder, items } => {
                        menu(ctxmenu::MenuJob { id: 0, owner, x: 0, y: 0, folder, items, extended: false, properties: true });
                    }
                    Request::Open { path, owner } => {
                        let out = out_tx.clone();
                        std::thread::spawn(move || {
                            if let Err(error) = open(&path, owner) {
                                let _ = out.send(Response::OpenFailed { path, error });
                            }
                        });
                    }
                    Request::FileOp { id, owner, op } => {
                        let out = out_tx.clone();
                        let active = active.clone();
                        active.fetch_add(1, Ordering::SeqCst);
                        std::thread::spawn(move || {
                            let r = fileops::run(owner, &op);
                            let _ = out.send(Response::FileOpDone { id, ok: r.ok, aborted: r.aborted, error: r.error });
                            active.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Request::Icon { .. } | Request::Thumb { .. } => {}
                }
            }
            // La app se cerró (o cayó): las copias en curso terminan igualmente.
            while active.load(Ordering::SeqCst) > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    // Sin `join` del escritor: el hilo del menú contextual conserva su propio extremo
    // del canal y el escritor no terminaría nunca (el auxiliar se quedaba huérfano).
    // La app ya no está para leer nada más.
    drop(out_tx);
    drop(writer);
    std::process::exit(0)
}

fn open(path: &str, owner: u64) -> Result<(), String> {
    let _com = ComSta::init();
    let file = wide(path);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC, // sin NO_UI: si no hay app asociada, Windows ofrece "Abrir con"
        hwnd: windows::Win32::Foundation::HWND(owner as isize as *mut _),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut sei) }.map_err(|e| e.message().to_string())
}
