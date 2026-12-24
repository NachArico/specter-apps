//! Instancia única: la primera ejecución abre un named pipe; las siguientes le
//! mandan la ruta a abrir y salen al instante.
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
    PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::core::PCWSTR;

use crate::util::wide;

fn pipe_name() -> Vec<u16> {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    wide(format!(r"\\.\pipe\SpecterDocs-{user}"))
}

/// Intenta entregar `msg` a una instancia ya abierta. `true` si la había.
pub fn send_to_running(msg: &str) -> bool {
    let name = pipe_name();
    for _ in 0..3 {
        let h = unsafe {
            CreateFileW(PCWSTR(name.as_ptr()), GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
        };
        match h {
            Ok(h) => {
                // La instancia abierta podrá ponerse en primer plano.
                crate::allow_foreground(None);
                let ok = unsafe { WriteFile(h, Some(msg.as_bytes()), None, None) }.is_ok();
                unsafe {
                    let _ = CloseHandle(h);
                }
                return ok;
            }
            Err(_) => {
                // Ocupado atendiendo a otro: esperar un poco. Si no existe, no hay instancia.
                if !unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), 500) }.as_bool() {
                    return false;
                }
            }
        }
    }
    false
}

/// Se convierte en la instancia principal. Devuelve `false` si otra ya lo es.
pub fn serve(on_message: impl Fn(String) + Send + 'static) -> bool {
    let name = pipe_name();
    let h = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            64 * 1024,
            0,
            None,
        )
    };
    if h.is_invalid() {
        return false;
    }
    let raw = h.0 as isize;
    std::thread::Builder::new()
        .name("ferrite-ipc".into())
        .spawn(move || {
            let h = HANDLE(raw as *mut _);
            loop {
                let connected = match unsafe { ConnectNamedPipe(h, None) } {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                };
                if connected {
                    let mut data = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        let mut n = 0u32;
                        match unsafe { ReadFile(h, Some(&mut buf), Some(&mut n), None) } {
                            Ok(()) if n > 0 => data.extend_from_slice(&buf[..n as usize]),
                            _ => break,
                        }
                        if data.len() > 64 * 1024 {
                            break;
                        }
                    }
                    if !data.is_empty() {
                        on_message(String::from_utf8_lossy(&data).into_owned());
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(50));
                }
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                }
            }
        })
        .is_ok()
}
