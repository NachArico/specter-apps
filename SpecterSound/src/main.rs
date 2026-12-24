//! SpecterSound: control de volumen ligero para la bandeja de Windows.
#![windows_subsystem = "windows"]

mod audio;
mod gfx;
mod panel;
mod util;

use audio::*;
use gfx::*;
use panel::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::time::Duration;
use util::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const WM_TRAY: u32 = WM_APP + 1;
pub const WM_APP_VOLUME: u32 = WM_APP + 2;
pub const WM_APP_DEVICES: u32 = WM_APP + 3;
const WM_APP_KEY: u32 = WM_APP + 4;
const WM_APP_OPEN: u32 = WM_APP + 5;

const CLASS: PCWSTR = w!("SpecterSound.Panel");
const OSD_CLASS: PCWSTR = w!("SpecterSound.Osd");
const OSD_TIMER: usize = 1;
const DEVICES_TIMER: usize = 2;
const HOTKEY_PANEL: i32 = 1;
const HOTKEY_MIC: i32 = 2;

const OUTPUT: Target = Target::Main(Flow::Output);
const INPUT: Target = Target::Main(Flow::Input);

mod cmd {
    pub const OPEN: usize = 1;
    pub const KEYS: usize = 2;
    pub const AUTOSTART: usize = 3;
    pub const HIDE_WINDOWS_ICON: usize = 4;
    pub const SOUND_SETTINGS: usize = 5;
    pub const QUIT: usize = 6;
    pub const DEVICE: usize = 100;
}

static MAIN: AtomicIsize = AtomicIsize::new(0);
static HAS_OUTPUT: AtomicBool = AtomicBool::new(false);

struct App {
    hwnd: HWND,
    osd: HWND,
    osd_flow: Flow,
    osd_surface: Option<Surface>,
    audio: Audio,
    gfx: Gfx,
    theme: Theme,
    light: bool,
    panel: Panel,
    hook: Option<HHOOK>,
    icon: HICON,
    icon_state: Option<(u32, bool, i32)>,
    tray_wheel: i32,
    raw_input: bool,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Da acceso al estado. Si Windows reentra mientras ya se está usando, devuelve None.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

impl App {
    fn tray_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn tray_rect(&self) -> Option<RECT> {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        };
        unsafe { Shell_NotifyIconGetRect(&id).ok() }
    }

    fn add_tray(&mut self) {
        self.icon_state = None;
        let mut d = self.tray_data();
        d.uFlags = NIF_MESSAGE;
        d.uCallbackMessage = WM_TRAY;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
        self.update_tray();
    }

    fn update_tray(&mut self) {
        let (volume, muted, name) = match &self.audio.output {
            Some(e) => (e.volume, e.muted, e.name.as_str()),
            None => (0.0, true, "Sin dispositivo de salida"),
        };
        HAS_OUTPUT.store(self.audio.output.is_some(), Relaxed);
        let percent = (volume * 100.0).round() as i32;
        let waves = if percent == 0 { 0 } else { (percent as u32).div_ceil(34) };
        let state = (waves, muted, percent);
        if self.icon_state == Some(state) {
            return;
        }
        let mut d = self.tray_data();
        d.uFlags = NIF_TIP | NIF_SHOWTIP;
        let level = if muted { "en silencio".to_string() } else { format!("{percent} %") };
        let name: String = name.chars().take(80).collect();
        for (o, c) in d.szTip[..127].iter_mut().zip(format!("{name}: {level}").encode_utf16()) {
            *o = c;
        }
        let redraw = self.icon_state.is_none_or(|(w, m, _)| (w, m) != (waves, muted));
        let old = self.icon;
        if redraw {
            unsafe {
                let px = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
                if let Ok(icon) = self.gfx.tray_icon(px, self.light, waves, muted) {
                    self.icon = icon;
                    d.uFlags |= NIF_ICON;
                    d.hIcon = icon;
                }
            }
        }
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() {
                self.icon_state = Some(state);
            }
            if old != self.icon && !old.is_invalid() {
                let _ = DestroyIcon(old);
            }
        }
    }

    fn open_panel(&mut self) {
        let r = self.tray_rect();
        self.panel.anchor = r.map_or_else(
            || {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                }
                p
            },
            |r| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 },
        );
        self.hide_osd();
        self.panel.show(&mut self.audio);
    }

    fn toggle_panel(&mut self) {
        // Al pulsar el icono con el panel abierto, este ya se cerró al perder el foco.
        let just_closed = self.panel.hidden_at.is_some_and(|t| t.elapsed() < Duration::from_millis(250));
        if self.panel.visible {
            self.panel.hide(&mut self.audio);
        } else if !just_closed {
            self.open_panel();
        }
    }

    fn after_change(&mut self, flow: Flow) {
        self.update_tray();
        if self.panel.visible { self.panel.redraw() } else { self.show_osd(flow) }
    }

    fn show_osd(&mut self, flow: Flow) {
        if self.audio.endpoint(flow).is_none() {
            return;
        }
        self.osd_flow = flow;
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let k = dx as f32 / 96.0;
            let (w, h) = ((OSD_W * k) as i32, (OSD_H * k) as i32);
            let work = info.rcWork;
            let x = (work.left + work.right - w) / 2;
            let y = work.bottom - h - (16.0 * k) as i32;
            let _ = SetWindowPos(self.osd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = InvalidateRect(Some(self.osd), None, false);
            SetTimer(Some(self.osd), OSD_TIMER, 1500, None);
        }
    }

    fn hide_osd(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.osd), OSD_TIMER);
            let _ = ShowWindow(self.osd, SW_HIDE);
        }
        self.osd_surface = None;
    }

    fn paint_osd(&mut self, dc: HDC) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.osd, &mut r);
        }
        if self.osd_surface.as_ref().is_none_or(|s| s.w != r.right || s.h != r.bottom) {
            self.osd_surface = Surface::new(r.right, r.bottom).ok();
        }
        let e = if self.osd_flow == Flow::Output { &self.audio.output } else { &self.audio.input };
        let (Some(s), Some(e)) = (&self.osd_surface, e) else { return };
        let (t, k) = (&self.theme, r.right as f32 / OSD_W);
        let percent = (e.volume * 100.0).round() as u32;
        let _ = self.gfx.draw(s, k, t.bg, |g| {
            if self.osd_flow == Flow::Output {
                let _ = g.ghost(16.0, 11.0, 26.0, t.text, percent.div_ceil(34), e.muted);
            } else {
                let glyph = if e.muted { "\u{F781}" } else { "\u{E720}" };
                g.text(glyph, Font::Glyph, rect(14.0, 8.0, 42.0, 40.0), t.text);
            }
            let (x0, x1, cy) = (56.0, OSD_W - 60.0, OSD_H / 2.0);
            g.fill(rect(x0, cy - 2.5, x1, cy + 2.5), 2.5, t.track);
            let c = if e.muted { t.muted } else { t.thumb };
            g.fill(rect(x0, cy - 2.5, x0 + (x1 - x0) * e.volume, cy + 2.5), 2.5, c);
            g.text(&percent.to_string(), Font::Number, rect(OSD_W - 54.0, 8.0, OSD_W - 20.0, 40.0), t.text);
        });
        unsafe {
            let _ = BitBlt(dc, 0, 0, s.w, s.h, Some(s.dc), 0, 0, SRCCOPY);
        }
    }

    fn set_hook(&mut self, on: bool) {
        unsafe {
            if let Some(h) = self.hook.take() {
                let _ = UnhookWindowsHookEx(h);
            }
            if on {
                self.hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), None, 0).ok();
            }
        }
    }

    fn apply_theme(&mut self) {
        self.light = system_is_light();
        self.theme = Theme::new(self.light);
        let c = self.theme.border;
        let border = (c & 0xFF) << 16 | c & 0xFF00 | c >> 16;
        for h in [self.hwnd, self.osd] {
            unsafe {
                let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &raw const border as _, 4);
            }
        }
        self.icon_state = None;
        self.update_tray();
        self.panel.redraw();
    }

    /// La rueda solo se escucha mientras el puntero está sobre el icono.
    fn watch_wheel(&mut self, on: bool) {
        if self.raw_input == on {
            return;
        }
        self.raw_input = on;
        self.tray_wheel = 0;
        let d = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if on { self.hwnd } else { HWND::default() },
        };
        unsafe {
            let _ = RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32);
        }
    }

    fn raw_wheel(&mut self, l: LPARAM) {
        let mut p = POINT::default();
        let mut raw = RAWINPUT::default();
        let mut n = size_of::<RAWINPUT>() as u32;
        let wheel = unsafe {
            let _ = GetCursorPos(&mut p);
            let got = GetRawInputData(
                HRAWINPUT(l.0 as _),
                RID_INPUT,
                Some(&raw mut raw as _),
                &mut n,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            let b = raw.data.mouse.Anonymous.Anonymous;
            if got != u32::MAX && b.usButtonFlags & 0x400 != 0 { b.usButtonData as i16 as i32 } else { 0 }
        };
        let over = self.tray_rect().is_some_and(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom);
        if !over {
            self.watch_wheel(false);
        } else if wheel != 0 {
            self.tray_wheel += wheel;
            let steps = self.tray_wheel / WHEEL_DELTA as i32;
            self.tray_wheel -= steps * WHEEL_DELTA as i32;
            if steps != 0 {
                nudge(&mut self.audio, OUTPUT, steps);
                self.after_change(Flow::Output);
            }
        }
    }

    fn message(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(self.hwnd, &mut ps);
                self.panel.paint(&self.audio, &self.gfx, &self.theme, dc);
                let _ = EndPaint(self.hwnd, &ps);
            },
            WM_TRAY => match l.0 as u32 & 0xFFFF {
                NIN_SELECT | 0x401 => self.toggle_panel(),
                WM_MBUTTONUP => {
                    toggle_mute(&mut self.audio, OUTPUT);
                    self.after_change(Flow::Output);
                }
                WM_MOUSEMOVE => self.watch_wheel(true),
                _ => {}
            },
            WM_INPUT => {
                self.raw_wheel(l);
                return None;
            }
            WM_APP_OPEN if !self.panel.visible => self.open_panel(),
            WM_APP_KEY => {
                match VIRTUAL_KEY(w.0 as u16) {
                    VK_VOLUME_MUTE => toggle_mute(&mut self.audio, OUTPUT),
                    VK_VOLUME_UP => nudge(&mut self.audio, OUTPUT, 1),
                    _ => nudge(&mut self.audio, OUTPUT, -1),
                }
                self.after_change(Flow::Output);
            }
            WM_HOTKEY if w.0 as i32 == HOTKEY_PANEL => self.toggle_panel(),
            WM_HOTKEY if w.0 as i32 == HOTKEY_MIC => {
                toggle_mute(&mut self.audio, INPUT);
                self.after_change(Flow::Input);
            }
            WM_APP_VOLUME => {
                for e in [&mut self.audio.output, &mut self.audio.input].into_iter().flatten() {
                    e.sync();
                }
                self.update_tray();
                self.panel.redraw();
            }
            // Conectar unos auriculares genera una ráfaga de avisos: se atienden juntos.
            WM_APP_DEVICES => unsafe {
                SetTimer(Some(self.hwnd), DEVICES_TIMER, 150, None);
            },
            WM_TIMER if w.0 == DEVICES_TIMER => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), DEVICES_TIMER);
                }
                self.audio.reload_defaults();
                self.icon_state = None;
                self.update_tray();
                self.panel.devices_changed(&mut self.audio);
            }
            WM_ACTIVATE if w.0 as u32 & 0xFFFF == WA_INACTIVE => self.panel.hide(&mut self.audio),
            WM_SETTINGCHANGE => {
                if system_is_light() != self.light {
                    self.apply_theme();
                }
            }
            WM_DISPLAYCHANGE => {
                self.panel.hide(&mut self.audio);
                self.icon_state = None;
                self.update_tray();
            }
            m if m == self.taskbar_created => self.add_tray(),
            _ => {
                if !self.panel.message(&mut self.audio, msg, w, l) {
                    return None;
                }
                self.update_tray();
            }
        }
        Some(LRESULT(0))
    }
}

const OSD_W: f32 = 280.0;
const OSD_H: f32 = 48.0;

/// Las teclas de volumen se atienden aquí y no llegan a Windows, así no sale su indicador.
unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == 0 && HAS_OUTPUT.load(Relaxed) {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if [VK_VOLUME_MUTE, VK_VOLUME_DOWN, VK_VOLUME_UP].contains(&VIRTUAL_KEY(k.vkCode as u16)) {
                if w.0 as u32 == WM_KEYDOWN || w.0 as u32 == WM_SYSKEYDOWN {
                    let main = HWND(MAIN.load(Relaxed) as _);
                    let _ = PostMessageW(Some(main), WM_APP_KEY, WPARAM(k.vkCode as usize), LPARAM(0));
                }
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// El menú y los programas externos procesan mensajes: se ejecutan sin retener el estado.
fn show_menu(hwnd: HWND, x: i32, y: i32) {
    let Some((devices, current)) = with_app(|a| {
        (a.audio.devices(Flow::Output), a.audio.output.as_ref().map(|e| e.id.clone()).unwrap_or_default())
    }) else {
        return;
    };
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, cmd::OPEN, w!("Abrir SpecterSound\tWin+Alt+V"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        for (i, d) in devices.iter().enumerate() {
            let name = wide(&d.name.replace('&', "&&"));
            let _ = AppendMenuW(menu, check(d.id == current), cmd::DEVICE + i, PCWSTR(name.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, check(keys_enabled()), cmd::KEYS, w!("Usar las teclas de volumen"));
        let _ = AppendMenuW(menu, check(autostart()), cmd::AUTOSTART, w!("Iniciar con Windows"));
        let _ = AppendMenuW(
            menu,
            check(windows_icon_hidden()),
            cmd::HIDE_WINDOWS_ICON,
            w!("Ocultar el icono de volumen de Windows (experimental)"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, cmd::SOUND_SETTINGS, w!("Configuración de sonido de Windows"));
        let _ = AppendMenuW(menu, MF_STRING, cmd::QUIT, w!("Salir"));
        let _ = SetForegroundWindow(hwnd);
        let r = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, x, y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        r.0 as usize
    };
    match chosen {
        cmd::OPEN => drop(with_app(|a| a.open_panel())),
        cmd::KEYS => {
            let on = !keys_enabled();
            set_keys_enabled(on);
            with_app(|a| a.set_hook(on));
        }
        cmd::AUTOSTART => set_autostart(!autostart()),
        cmd::HIDE_WINDOWS_ICON => toggle_windows_icon(hwnd),
        cmd::SOUND_SETTINGS => unsafe {
            ShellExecuteW(None, w!("open"), w!("ms-settings:sound"), None, None, SW_SHOWNORMAL);
        },
        cmd::QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        n if n >= cmd::DEVICE => {
            with_app(|a| {
                if let Some(d) = devices.get(n - cmd::DEVICE) {
                    a.audio.set_default(&d.id);
                    a.icon_state = None;
                    a.update_tray();
                }
            });
        }
        _ => {}
    }
}

/// Esa directiva de Windows solo la puede cambiar un administrador, por eso pide permiso.
fn toggle_windows_icon(hwnd: HWND) {
    let hide = !windows_icon_hidden();
    let text = if hide {
        w!(
            "Se activará la directiva de Windows que oculta su icono de volumen. Windows pedirá permiso de administrador y el cambio se verá al cerrar sesión y volver a entrar.\n\nEs experimental: puede que tu versión de Windows no la respete. Se deshace desde este mismo menú.\n\n¿Continuar?"
        )
    } else {
        w!(
            "Se quitará la directiva y volverá el icono de volumen de Windows. El cambio se verá al cerrar sesión y volver a entrar.\n\n¿Continuar?"
        )
    };
    let args = if hide {
        format!("add \"{POLICY_KEY}\" /v HideSCAVolume /t REG_DWORD /d 1 /f")
    } else {
        format!("delete \"{POLICY_KEY}\" /v HideSCAVolume /f")
    };
    let args = wide(&args);
    unsafe {
        if MessageBoxW(Some(hwnd), text, w!("SpecterSound"), MB_YESNO | MB_ICONQUESTION) == IDYES {
            ShellExecuteW(Some(hwnd), w!("runas"), w!("reg.exe"), PCWSTR(args.as_ptr()), None, SW_HIDE);
        }
    }
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAY if l.0 as u32 & 0xFFFF == WM_CONTEXTMENU => {
                show_menu(h, w.0 as i16 as i32, (w.0 >> 16) as i16 as i32);
                return LRESULT(0);
            }
            WM_DESTROY => {
                with_app(|a| {
                    a.set_hook(false);
                    let _ = Shell_NotifyIconW(NIM_DELETE, &a.tray_data());
                });
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        with_app(|a| a.message(msg, w, l)).flatten().unwrap_or_else(|| DefWindowProcW(h, msg, w, l))
    }
}

unsafe extern "system" fn osd_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                with_app(|a| a.paint_osd(dc));
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                with_app(|a| a.hide_osd());
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}

fn main() -> Result<()> {
    unsafe {
        // Si ya está abierta, la segunda copia solo muestra el panel de la primera.
        let _mutex = CreateMutexW(None, false, w!("Local\\SpecterSound"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(CLASS, None)?;
            let mut pid = 0;
            GetWindowThreadProcessId(other, Some(&mut pid));
            let _ = AllowSetForegroundWindow(pid);
            return PostMessageW(Some(other), WM_APP_OPEN, WPARAM(0), LPARAM(0));
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;

        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = |name, proc| WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc,
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassExW(&class(CLASS, Some(main_proc)));
        RegisterClassExW(&class(OSD_CLASS, Some(osd_proc)));
        let window = |name, ex| {
            CreateWindowExW(ex, name, w!("SpecterSound"), WS_POPUP, 0, 0, 10, 10, None, None, Some(module), None)
        };
        let hwnd = window(CLASS, WS_EX_TOOLWINDOW | WS_EX_TOPMOST)?;
        let osd = window(OSD_CLASS, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT)?;
        let corners = DWMWCP_ROUND;
        for h in [hwnd, osd] {
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &raw const corners as _, 4);
        }
        MAIN.store(hwnd.0 as isize, Relaxed);

        let mut app = App {
            hwnd,
            osd,
            osd_flow: Flow::Output,
            osd_surface: None,
            audio: Audio::new(hwnd)?,
            gfx: Gfx::new()?,
            theme: Theme::new(false),
            light: false,
            panel: Panel::new(hwnd),
            hook: None,
            icon: HICON::default(),
            icon_state: None,
            tray_wheel: 0,
            raw_input: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.apply_theme();
        app.add_tray();
        app.set_hook(keys_enabled());
        let mods = MOD_WIN | MOD_ALT | MOD_NOREPEAT;
        let _ = RegisterHotKey(Some(hwnd), HOTKEY_PANEL, mods, b'V' as u32);
        let _ = RegisterHotKey(Some(hwnd), HOTKEY_MIC, mods, b'N' as u32);
        if autostart() {
            set_autostart(true); // por si el programa cambió de carpeta
        }
        APP.with(|a| *a.borrow_mut() = Some(app));

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        APP.with(|a| a.borrow_mut().take());
    }
    Ok(())
}
