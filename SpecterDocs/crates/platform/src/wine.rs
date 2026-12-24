//! `specterdocs.exe --win-e`: proceso residente mínimo que intercepta Win+E y abre SpecterDocs.
//! En Windows 11 reciente el shell atiende Win+E por su cuenta, sin pasar por el
//! registro, así que la única forma fiable es un gancho de teclado de bajo nivel
//! (lo mismo que hace PowerToys). No hace nada más: ni ventana, ni disco, ni red.
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetCurrentThreadId, INFINITE, OpenEventW, ResetEvent, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_QUIT,
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::w;

const VK_E: u32 = 0x45;
/// Tecla sin asignar: se "pulsa" para que Windows no abra el menú Inicio al soltar Win.
const VK_MASK: u16 = 0xE8;
const WM_LAUNCH: u32 = WM_APP + 1;

static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);
static SWALLOWED_DOWN: AtomicBool = AtomicBool::new(false);
static EXE: OnceLock<PathBuf> = OnceLock::new();

fn down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        if k.vkCode == VK_E && (k.flags.0 & LLKHF_INJECTED.0) == 0 {
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let win = down(VK_LWIN) || down(VK_RWIN);
            let others = down(VK_CONTROL) || down(VK_MENU) || down(VK_SHIFT);
            if is_down && win && !others {
                mask_start_menu();
                // El trabajo se hace fuera del gancho: Windows lo desconecta si tarda.
                let _ = unsafe { PostThreadMessageW(MAIN_THREAD.load(Ordering::Relaxed), WM_LAUNCH, WPARAM(0), LPARAM(0)) };
                SWALLOWED_DOWN.store(true, Ordering::Relaxed);
                return LRESULT(1);
            }
            if is_up && SWALLOWED_DOWN.swap(false, Ordering::Relaxed) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn mask_start_menu() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(VK_MASK), dwFlags: flags, ..Default::default() } },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

pub fn run() -> ! {
    unsafe {
        // Una sola copia residente por usuario.
        let _mutex = CreateMutexW(None, true, w!("Local\\SpecterDocsWinE"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            std::process::exit(0);
        }
        let Ok(exe) = std::env::current_exe() else { std::process::exit(1) };
        let _ = EXE.set(exe);
        MAIN_THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
        let module = GetModuleHandleW(None).ok();
        let Ok(_hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module.map(Into::into), 0) else { std::process::exit(1) };
        // Otro proceso puede pedirle que salga (desactivar Win+E desde SpecterDocs).
        if let Ok(stop) = CreateEventW(None, false, false, w!("Local\\SpecterDocsWinEStop")) {
            // Puede existir ya, señalado por una parada anterior: se rearma.
            let _ = ResetEvent(stop);
            let stop = stop.0 as usize;
            let tid = GetCurrentThreadId();
            std::thread::spawn(move || {
                let h = windows::Win32::Foundation::HANDLE(stop as *mut _);
                WaitForSingleObject(h, INFINITE);
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            });
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_LAUNCH {
                if let Some(exe) = EXE.get() {
                    crate::allow_foreground(None);
                    let _ = std::process::Command::new(exe).spawn();
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    std::process::exit(0)
}

/// Pide al residente `--win-e` (si está en marcha) que termine.
pub fn stop_running() {
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\SpecterDocsWinEStop")) {
            let _ = SetEvent(h);
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}
