//! Todo lo que habla con Windows Core Audio: dispositivos, volumen general y por aplicación.
use crate::{WM_APP_DEVICES, WM_APP_VOLUME, util::*};
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

pub const SYSTEM_KEY: &str = "\0system";
const FRIENDLY_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    Output,
    Input,
}

/// Interfaz no documentada de Windows: la única forma de cambiar el dispositivo predeterminado.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn unused1(&self) -> HRESULT;
    fn unused2(&self) -> HRESULT;
    fn unused3(&self) -> HRESULT;
    fn unused4(&self) -> HRESULT;
    fn unused5(&self) -> HRESULT;
    fn unused6(&self) -> HRESULT;
    fn unused7(&self) -> HRESULT;
    fn unused8(&self) -> HRESULT;
    fn unused9(&self) -> HRESULT;
    fn unused10(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}
const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Interfaz no documentada: la que usa Configuración para elegir la salida de cada aplicación.
/// Cambió de identificador en Windows 11, pero no de forma.
macro_rules! app_policy {
    ($name:ident, $iid:literal) => {
        #[interface($iid)]
        unsafe trait $name: IUnknown {
            fn u1(&self) -> HRESULT;
            fn u2(&self) -> HRESULT;
            fn u3(&self) -> HRESULT;
            fn u4(&self) -> HRESULT;
            fn u5(&self) -> HRESULT;
            fn u6(&self) -> HRESULT;
            fn u7(&self) -> HRESULT;
            fn u8(&self) -> HRESULT;
            fn u9(&self) -> HRESULT;
            fn u10(&self) -> HRESULT;
            fn u11(&self) -> HRESULT;
            fn u12(&self) -> HRESULT;
            fn u13(&self) -> HRESULT;
            fn u14(&self) -> HRESULT;
            fn u15(&self) -> HRESULT;
            fn u16(&self) -> HRESULT;
            fn u17(&self) -> HRESULT;
            fn u18(&self) -> HRESULT;
            fn u19(&self) -> HRESULT;
            fn u20(&self) -> HRESULT;
            fn u21(&self) -> HRESULT;
            fn u22(&self) -> HRESULT;
            fn set(&self, pid: u32, flow: i32, role: i32, device: *mut std::ffi::c_void) -> HRESULT;
            fn get(&self, pid: u32, flow: i32, role: i32, device: *mut HSTRING) -> HRESULT;
        }
    };
}
app_policy!(IAppPolicy11, "ab3d4648-e242-459f-b02f-541c70306324");
app_policy!(IAppPolicy10, "2a59116d-6c4f-45e0-a74f-707e3fef9258");

enum AppPolicy {
    Win11(IAppPolicy11),
    Win10(IAppPolicy10),
}

const ROUTE_PREFIX: &str = "\\\\?\\SWD#MMDEVAPI#";
const ROUTE_SUFFIX: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

impl AppPolicy {
    fn new() -> Option<Self> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        unsafe {
            RoGetActivationFactory(&class)
                .map(AppPolicy::Win11)
                .or_else(|_| RoGetActivationFactory(&class).map(AppPolicy::Win10))
                .ok()
        }
    }

    /// Salida elegida para un proceso; None si usa la predeterminada.
    fn get(&self, pid: u32) -> Option<String> {
        let mut s = HSTRING::new();
        unsafe {
            match self {
                AppPolicy::Win11(p) => p.get(pid, eRender.0, eMultimedia.0, &mut s),
                AppPolicy::Win10(p) => p.get(pid, eRender.0, eMultimedia.0, &mut s),
            }
            .ok()
            .ok()?;
        }
        let s = String::from_utf16_lossy(&s);
        let id = s.strip_prefix(ROUTE_PREFIX).unwrap_or(&s);
        let id = id.strip_suffix(ROUTE_SUFFIX).unwrap_or(id);
        (!id.is_empty()).then(|| id.to_string())
    }

    fn set(&self, pid: u32, device: Option<&str>) {
        let s = device.map_or(HSTRING::new(), |d| HSTRING::from(format!("{ROUTE_PREFIX}{d}{ROUTE_SUFFIX}")));
        for role in [eConsole.0, eMultimedia.0] {
            unsafe {
                // HSTRING es un puntero; aquí se presta sin ceder su propiedad.
                let raw = std::mem::transmute_copy(&s);
                let _ = match self {
                    AppPolicy::Win11(p) => p.set(pid, eRender.0, role, raw),
                    AppPolicy::Win10(p) => p.set(pid, eRender.0, role, raw),
                };
            }
        }
    }
}

// Windows avisa desde otros hilos: estos objetos solo reenvían el aviso a la ventana.
fn notify(hwnd: isize, msg: u32) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as _)), msg, WPARAM(0), LPARAM(0));
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatcher(isize);
impl IAudioEndpointVolumeCallback_Impl for VolumeWatcher_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        notify(self.0, WM_APP_VOLUME);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatcher(isize);
impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        notify(self.0, WM_APP_DEVICES);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        notify(self.0, WM_APP_DEVICES);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        notify(self.0, WM_APP_DEVICES);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        notify(self.0, WM_APP_DEVICES);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    control: IAudioEndpointVolume,
    meter: IAudioMeterInformation,
    watcher: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    unsafe fn open(dev: &IMMDevice, hwnd: isize) -> Result<Self> {
        unsafe {
            let control: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
            let meter = dev.Activate(CLSCTX_ALL, None)?;
            let watcher: IAudioEndpointVolumeCallback = VolumeWatcher(hwnd).into();
            control.RegisterControlChangeNotify(&watcher)?;
            let mut e = Endpoint {
                id: take(dev.GetId()?),
                name: device_name(dev),
                volume: 0.0,
                muted: false,
                peak: 0.0,
                control,
                meter,
                watcher,
            };
            e.sync();
            Ok(e)
        }
    }

    pub fn sync(&mut self) {
        unsafe {
            self.volume = self.control.GetMasterVolumeLevelScalar().unwrap_or(self.volume);
            self.muted = self.control.GetMute().map(|m| m.as_bool()).unwrap_or(self.muted);
        }
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        unsafe {
            let _ = self.control.SetMasterVolumeLevelScalar(self.volume, std::ptr::null());
        }
    }

    pub fn set_mute(&mut self, m: bool) {
        self.muted = m;
        unsafe {
            let _ = self.control.SetMute(m, std::ptr::null());
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        unsafe {
            let _ = self.control.UnregisterControlChangeNotify(&self.watcher);
        }
    }
}

pub struct Device {
    pub id: String,
    pub name: String,
}

/// Una aplicación con sonido. Agrupa todas sus sesiones (un navegador suele abrir varias).
pub struct App {
    pub key: String,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    /// Salida propia; None si usa la predeterminada.
    pub route: Option<String>,
    pids: Vec<u32>,
    controls: Vec<ISimpleAudioVolume>,
    meters: Vec<IAudioMeterInformation>,
}

impl App {
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        for c in &self.controls {
            unsafe {
                let _ = c.SetMasterVolume(self.volume, std::ptr::null());
            }
        }
    }

    pub fn set_mute(&mut self, m: bool) {
        self.muted = m;
        for c in &self.controls {
            unsafe {
                let _ = c.SetMute(m, std::ptr::null());
            }
        }
    }
}

pub struct Audio {
    enumerator: IMMDeviceEnumerator,
    hwnd: isize,
    pub output: Option<Endpoint>,
    pub input: Option<Endpoint>,
    pub apps: Vec<App>,
    /// Salidas activas mientras el panel está abierto.
    pub outputs: Vec<Device>,
    app_policy: Option<AppPolicy>,
    managers: Vec<IAudioSessionManager2>,
    names: HashMap<String, String>,
}

impl Audio {
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let watcher: IMMNotificationClient = DeviceWatcher(hwnd.0 as isize).into();
            // Vive tanto como el proceso, así que no hace falta darlo de baja.
            enumerator.RegisterEndpointNotificationCallback(&watcher)?;
            std::mem::forget(watcher);
            let mut a = Audio {
                enumerator,
                hwnd: hwnd.0 as isize,
                output: None,
                input: None,
                apps: vec![],
                outputs: vec![],
                app_policy: AppPolicy::new(),
                managers: vec![],
                names: HashMap::new(),
            };
            a.reload_defaults();
            Ok(a)
        }
    }

    pub fn reload_defaults(&mut self) {
        let open = |flow| unsafe {
            self.enumerator.GetDefaultAudioEndpoint(flow, eConsole).and_then(|d| Endpoint::open(&d, self.hwnd)).ok()
        };
        (self.output, self.input) = (open(eRender), open(eCapture));
    }

    pub fn endpoint(&mut self, flow: Flow) -> Option<&mut Endpoint> {
        match flow {
            Flow::Output => self.output.as_mut(),
            Flow::Input => self.input.as_mut(),
        }
    }

    unsafe fn active(&self, flow: EDataFlow) -> Vec<IMMDevice> {
        unsafe {
            let Ok(list) = self.enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else { return vec![] };
            (0..list.GetCount().unwrap_or(0)).filter_map(|i| list.Item(i).ok()).collect()
        }
    }

    pub fn devices(&self, flow: Flow) -> Vec<Device> {
        unsafe {
            let mut v: Vec<_> = self
                .active(if flow == Flow::Output { eRender } else { eCapture })
                .iter()
                .filter_map(|d| Some(Device { id: take(d.GetId().ok()?), name: device_name(d) }))
                .collect();
            v.sort_by_key(|d| d.name.to_lowercase());
            v
        }
    }

    pub fn set_default(&mut self, id: &str) {
        let id = wide(id);
        unsafe {
            let Ok(cfg) = CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) else { return };
            // Consola, multimedia y comunicaciones: que todo pase al dispositivo elegido.
            for role in 0..3 {
                let _ = cfg.set_default_endpoint(PCWSTR(id.as_ptr()), role);
            }
        }
        self.reload_defaults();
    }

    /// Al abrir el panel: prepara el acceso a las aplicaciones de todas las salidas activas.
    pub fn open_sessions(&mut self) {
        unsafe {
            self.managers =
                self.active(eRender).iter().filter_map(|d| d.Activate(CLSCTX_ALL, None).ok()).collect();
        }
        self.outputs = self.devices(Flow::Output);
        self.refresh_apps();
    }

    pub fn can_route(&self, app: usize) -> bool {
        self.app_policy.is_some() && self.apps.get(app).is_some_and(|a| a.key != SYSTEM_KEY)
    }

    /// Envía una aplicación a una salida concreta, o a la predeterminada con None.
    pub fn set_route(&mut self, app: usize, device: Option<&str>) {
        let (Some(p), Some(a)) = (&self.app_policy, self.apps.get_mut(app)) else { return };
        for pid in &a.pids {
            p.set(*pid, device);
        }
        a.route = a.pids.first().and_then(|pid| p.get(*pid));
    }

    pub fn close_sessions(&mut self) {
        self.managers.clear();
        self.outputs.clear();
        self.apps.clear();
    }

    /// Vuelve a leer qué aplicaciones hay. Devuelve true si la lista cambió.
    pub fn refresh_apps(&mut self) -> bool {
        let old = std::mem::take(&mut self.apps);
        let mut apps: Vec<App> = vec![];
        for m in &self.managers {
            unsafe {
                let Ok(list) = m.GetSessionEnumerator() else { continue };
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(s) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                    if s.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                        continue;
                    }
                    let (Ok(vol), Ok(meter)) =
                        (s.cast::<ISimpleAudioVolume>(), s.cast::<IAudioMeterInformation>())
                    else {
                        continue;
                    };
                    let pid = s.GetProcessId().unwrap_or(0);
                    let key = if s.IsSystemSoundsSession() == S_OK {
                        SYSTEM_KEY.to_string()
                    } else {
                        // Un proceso protegido o ya cerrado no deja leer su ruta.
                        match process_path(pid) {
                            Some(p) => p,
                            None => continue,
                        }
                    };
                    let a = match apps.iter().position(|a| a.key.eq_ignore_ascii_case(&key)) {
                        Some(i) => &mut apps[i],
                        None => {
                            let name = self.names.entry(key.clone()).or_insert_with(|| app_name(&key)).clone();
                            apps.push(App {
                                peak: old.iter().find(|o| o.key == key).map_or(0.0, |o| o.peak),
                                key,
                                name,
                                volume: 0.0,
                                muted: true,
                                route: None,
                                pids: vec![],
                                controls: vec![],
                                meters: vec![],
                            });
                            apps.last_mut().unwrap()
                        }
                    };
                    if pid != 0 && !a.pids.contains(&pid) {
                        a.pids.push(pid);
                    }
                    a.controls.push(vol);
                    a.meters.push(meter);
                }
            }
        }
        apps.sort_by_key(|a| (a.key == SYSTEM_KEY, a.name.to_lowercase()));
        if let Some(p) = &self.app_policy {
            for a in apps.iter_mut().filter(|a| a.key != SYSTEM_KEY) {
                a.route = a.pids.first().and_then(|pid| p.get(*pid));
            }
        }
        self.apps = apps;
        self.sync_apps();
        self.apps.len() != old.len() || self.apps.iter().zip(&old).any(|(a, b)| a.key != b.key)
    }

    fn sync_apps(&mut self) {
        for a in &mut self.apps {
            unsafe {
                a.volume = a.controls.iter().filter_map(|c| c.GetMasterVolume().ok()).fold(0.0, f32::max);
                a.muted = a.controls.iter().all(|c| c.GetMute().is_ok_and(|m| m.as_bool()));
            }
        }
    }

    /// Lee los medidores. Devuelve true si algo cambió lo bastante como para redibujar.
    pub fn update_meters(&mut self) -> bool {
        let mut changed = false;
        let mut step = |peak: &mut f32, now: f32| {
            let next = if now >= *peak { now } else { (*peak * 0.82).max(now) };
            let next = if next < 0.004 { 0.0 } else { next };
            changed |= (next - *peak).abs() > 0.002;
            *peak = next;
        };
        unsafe {
            for e in [&mut self.output, &mut self.input].into_iter().flatten() {
                let now = e.meter.GetPeakValue().unwrap_or(0.0);
                step(&mut e.peak, now);
            }
            for a in &mut self.apps {
                let now = a.meters.iter().filter_map(|m| m.GetPeakValue().ok()).fold(0.0, f32::max);
                step(&mut a.peak, now);
            }
        }
        changed
    }
}

unsafe fn device_name(dev: &IMMDevice) -> String {
    unsafe {
        dev.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&FRIENDLY_NAME))
            .map(|v| v.to_string())
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Dispositivo de audio".into())
    }
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Nombre legible: la descripción del ejecutable o, si no tiene, el nombre del archivo.
fn app_name(path: &str) -> String {
    if path == SYSTEM_KEY {
        return "Sonidos del sistema".into();
    }
    file_description(path).unwrap_or_else(|| {
        std::path::Path::new(path).file_stem().map_or_else(|| path.to_string(), |s| s.to_string_lossy().into_owned())
    })
}

fn file_description(path: &str) -> Option<String> {
    unsafe {
        let path = wide(path);
        let path = PCWSTR(path.as_ptr());
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, None, size, data.as_mut_ptr() as _).ok()?;
        let query = |key: &str| {
            let key = wide(key);
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            let ok = VerQueryValueW(data.as_ptr() as _, PCWSTR(key.as_ptr()), &mut p, &mut n);
            (ok.as_bool() && n > 0).then_some((p as *const u16, n as usize))
        };
        let (t, n) = query("\\VarFileInfo\\Translation")?;
        if n < 4 {
            return None;
        }
        let key = format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", *t, *t.add(1));
        let (p, n) = query(&key)?;
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let s = s.trim_end_matches('\0').trim();
        (!s.is_empty()).then(|| s.to_string())
    }
}
