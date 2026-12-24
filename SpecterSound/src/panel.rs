//! El panel emergente: distribución, dibujo e interacción.
use crate::audio::*;
use crate::gfx::*;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WIDTH: f32 = 360.0;
const SLIDER_X0: f32 = 60.0;
const SLIDER_X1: f32 = WIDTH - 62.0;
/// Margen para agarrar la barra. Mayor, un clic al borde del icono pondría el volumen a 0.
const GRAB: f32 = 7.0;
const NAME_H: f32 = 26.0;
const TIMER: usize = 1;
const STEP: f32 = 0.02;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Main(Flow),
    App(usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Header(Flow),
    Device(Flow, usize),
    Slider(Target),
    /// Salida para una aplicación: 0 es la predeterminada; las demás, `outputs[n - 1]`.
    Route(usize, usize),
    NoDevice(Flow),
    NoApps,
    Line,
}

struct Item {
    kind: Kind,
    y: f32,
    h: f32,
}

pub struct Panel {
    pub hwnd: HWND,
    pub visible: bool,
    pub hidden_at: Option<Instant>,
    pub anchor: POINT,
    scale: f32,
    expanded: Option<Target>,
    devices: Vec<Device>,
    items: Vec<Item>,
    content: f32,
    view: f32,
    scroll: f32,
    hover: Option<Kind>,
    focus: Option<Kind>,
    drag: Option<Target>,
    wheel: i32,
    tick: u32,
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    surface: Option<Surface>,
}

pub fn set_volume(audio: &mut Audio, t: Target, v: f32) {
    match t {
        Target::Main(f) => {
            if let Some(e) = audio.endpoint(f) {
                e.set_volume(v);
                if e.muted && v > 0.0 {
                    e.set_mute(false);
                }
            }
        }
        Target::App(i) => {
            if let Some(a) = audio.apps.get_mut(i) {
                a.set_volume(v);
                if a.muted && v > 0.0 {
                    a.set_mute(false);
                }
            }
        }
    }
}

fn state(audio: &Audio, t: Target) -> Option<(f32, bool, f32)> {
    match t {
        Target::Main(Flow::Output) => audio.output.as_ref().map(|e| (e.volume, e.muted, e.peak)),
        Target::Main(Flow::Input) => audio.input.as_ref().map(|e| (e.volume, e.muted, e.peak)),
        Target::App(i) => audio.apps.get(i).map(|a| (a.volume, a.muted, a.peak)),
    }
}

/// Sube o baja redondeando al paso, para que 47 % suba a 48 % y no a 49 %.
pub fn nudge(audio: &mut Audio, t: Target, steps: i32) {
    if let Some((v, ..)) = state(audio, t) {
        let n = v / STEP;
        let n = if steps > 0 { (n + 0.05).floor() } else { (n - 0.05).ceil() };
        set_volume(audio, t, ((n + steps as f32) * STEP).clamp(0.0, 1.0));
    }
}

pub fn toggle_mute(audio: &mut Audio, t: Target) {
    match t {
        Target::Main(f) => {
            if let Some(e) = audio.endpoint(f) {
                e.set_mute(!e.muted);
            }
        }
        Target::App(i) => {
            if let Some(a) = audio.apps.get_mut(i) {
                a.set_mute(!a.muted);
            }
        }
    }
}

pub fn speaker_glyph(volume: f32, muted: bool) -> &'static str {
    match volume {
        _ if muted => "\u{E74F}",
        v if v < 0.005 => "\u{E992}",
        v if v < 0.34 => "\u{E993}",
        v if v < 0.67 => "\u{E994}",
        _ => "\u{E995}",
    }
}

impl Panel {
    pub fn new(hwnd: HWND) -> Self {
        Panel {
            hwnd,
            visible: false,
            hidden_at: None,
            anchor: POINT::default(),
            scale: 1.0,
            expanded: None,
            devices: vec![],
            items: vec![],
            content: 0.0,
            view: 0.0,
            scroll: 0.0,
            hover: None,
            focus: None,
            drag: None,
            wheel: 0,
            tick: 0,
            icons: HashMap::new(),
            surface: None,
        }
    }

    pub fn show(&mut self, audio: &mut Audio) {
        audio.open_sessions();
        (self.expanded, self.hover, self.focus, self.drag) = (None, None, None, None);
        (self.scroll, self.tick, self.wheel) = (0.0, 0, 0);
        self.visible = true;
        self.layout(audio);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(Some(self.hwnd), TIMER, 33, None);
        }
    }

    pub fn hide(&mut self, audio: &mut Audio) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.hidden_at = Some(Instant::now());
        self.drag = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        // Con el panel cerrado no queda nada trabajando ni ocupando memoria.
        audio.close_sessions();
        self.icons.clear();
        self.surface = None;
        self.devices.clear();
    }

    pub fn redraw(&self) {
        if self.visible {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    pub fn devices_changed(&mut self, audio: &mut Audio) {
        if self.visible {
            audio.open_sessions();
            self.drag = None;
            match self.expanded {
                Some(Target::Main(f)) => self.devices = audio.devices(f),
                _ => self.expanded = None,
            }
            self.layout(audio);
        }
    }

    fn section(&mut self, audio: &mut Audio, flow: Flow, y: &mut f32) {
        let mut push = |kind, h: f32| {
            self.items.push(Item { kind, y: *y, h });
            *y += h;
        };
        if audio.endpoint(flow).is_none() {
            push(Kind::NoDevice(flow), 44.0);
            return;
        }
        push(Kind::Header(flow), 36.0);
        if self.expanded == Some(Target::Main(flow)) {
            for i in 0..self.devices.len() {
                push(Kind::Device(flow, i), 34.0);
            }
        }
        push(Kind::Slider(Target::Main(flow)), 44.0);
    }

    fn layout(&mut self, audio: &mut Audio) {
        self.items.clear();
        let mut y = 8.0;
        self.section(audio, Flow::Output, &mut y);
        let mut push = |items: &mut Vec<Item>, kind, h: f32| {
            items.push(Item { kind, y, h });
            y += h;
        };
        push(&mut self.items, Kind::Line, 13.0);
        if audio.apps.is_empty() {
            push(&mut self.items, Kind::NoApps, 44.0);
        }
        for i in 0..audio.apps.len() {
            push(&mut self.items, Kind::Slider(Target::App(i)), 54.0);
            if self.expanded == Some(Target::App(i)) {
                for n in 0..=audio.outputs.len() {
                    push(&mut self.items, Kind::Route(i, n), 34.0);
                }
            }
        }
        push(&mut self.items, Kind::Line, 13.0);
        self.section(audio, Flow::Input, &mut y);
        self.content = y + 6.0;

        unsafe {
            let monitor = MonitorFromPoint(self.anchor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let scale = dx as f32 / 96.0;
            if scale != self.scale {
                self.icons.clear();
            }
            self.scale = scale;
            let work = info.rcWork;
            let margin = (12.0 * scale) as i32;
            let max = (work.bottom - work.top - 2 * margin) as f32 / scale;
            self.view = self.content.min(max);
            self.scroll = self.scroll.clamp(0.0, self.content - self.view);
            let (w, h) = ((WIDTH * scale).round() as i32, (self.view * scale).round() as i32);
            let x = (self.anchor.x - w / 2).clamp(work.left + margin, (work.right - margin - w).max(work.left + margin));
            // Junto a la barra de tareas, esté abajo o arriba.
            let below = self.anchor.y >= (work.top + work.bottom) / 2;
            let y = if below { work.bottom - margin - h } else { work.top + margin };
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
        self.redraw();
    }

    fn hit(&self, y: f32) -> Option<Kind> {
        let y = y + self.scroll;
        self.items.iter().find(|i| y >= i.y && y < i.y + i.h).map(|i| i.kind)
    }

    /// La parte alta de la fila de una aplicación es su nombre; la baja, la barra.
    fn on_name(&self, app: usize, y: f32) -> bool {
        let y = y + self.scroll;
        self.items.iter().any(|i| i.kind == Kind::Slider(Target::App(app)) && y - i.y < NAME_H)
    }

    fn point(&self, l: LPARAM) -> (f32, f32) {
        ((l.0 as i16) as f32 / self.scale, ((l.0 >> 16) as i16) as f32 / self.scale)
    }

    fn toggle_devices(&mut self, audio: &mut Audio, flow: Flow) {
        let t = Target::Main(flow);
        self.expanded = if self.expanded == Some(t) { None } else { Some(t) };
        self.devices = if self.expanded.is_some() { audio.devices(flow) } else { vec![] };
        self.layout(audio);
    }

    fn toggle_routes(&mut self, audio: &mut Audio, app: usize) {
        if audio.can_route(app) {
            let t = Target::App(app);
            self.expanded = if self.expanded == Some(t) { None } else { Some(t) };
            self.devices.clear();
            self.layout(audio);
        }
    }

    /// Relee las aplicaciones y conserva desplegada la misma, aunque haya cambiado de fila.
    fn refresh_apps(&mut self, audio: &mut Audio) {
        let open = match self.expanded {
            Some(Target::App(i)) => audio.apps.get(i).map(|a| a.key.clone()),
            _ => None,
        };
        if audio.refresh_apps() {
            if let Some(key) = open {
                self.expanded = audio.apps.iter().position(|a| a.key == key).map(Target::App);
            }
            self.focus = None;
            self.layout(audio);
        }
    }

    fn activate(&mut self, audio: &mut Audio, kind: Kind) {
        match kind {
            Kind::Header(f) => self.toggle_devices(audio, f),
            Kind::Device(f, i) => {
                if let Some(d) = self.devices.get(i) {
                    audio.set_default(&d.id);
                }
                self.focus = self.focus.map(|_| Kind::Header(f));
                self.expanded = None;
                self.devices.clear();
                self.layout(audio);
            }
            Kind::Route(app, n) => {
                let id = n.checked_sub(1).and_then(|n| audio.outputs.get(n)).map(|d| d.id.clone());
                audio.set_route(app, id.as_deref());
                self.focus = self.focus.map(|_| Kind::Slider(Target::App(app)));
                self.expanded = None;
                self.layout(audio);
            }
            Kind::Slider(t) => toggle_mute(audio, t),
            _ => {}
        }
        self.redraw();
    }

    fn drag_to(&self, audio: &mut Audio, t: Target, x: f32) {
        set_volume(audio, t, ((x - SLIDER_X0) / (SLIDER_X1 - SLIDER_X0)).clamp(0.0, 1.0));
        self.redraw();
    }

    fn move_focus(&mut self, dir: i32) {
        let list: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| matches!(i.kind, Kind::Header(_) | Kind::Device(..) | Kind::Route(..) | Kind::Slider(_)))
            .collect();
        if list.is_empty() {
            return;
        }
        let n = list.len() as i32;
        let now = self.focus.and_then(|f| list.iter().position(|i| i.kind == f));
        let next = match now {
            Some(i) => (i as i32 + dir).rem_euclid(n),
            None if dir > 0 => 0,
            None => n - 1,
        };
        let (kind, y, h) = (list[next as usize].kind, list[next as usize].y, list[next as usize].h);
        self.focus = Some(kind);
        self.scroll = self.scroll.min(y).max(y + h - self.view).clamp(0.0, self.content - self.view);
        self.redraw();
    }

    /// Devuelve true si el mensaje quedó atendido.
    pub fn message(&mut self, audio: &mut Audio, msg: u32, w: WPARAM, l: LPARAM) -> bool {
        match msg {
            WM_TIMER if w.0 == TIMER => {
                self.tick += 1;
                // Una vez por segundo se comprueba si se abrió o cerró alguna aplicación.
                if self.tick % 30 == 0 && self.drag.is_none() {
                    self.refresh_apps(audio);
                    self.redraw();
                }
                if audio.update_meters() {
                    self.redraw();
                }
            }
            WM_LBUTTONDOWN => {
                let (x, y) = self.point(l);
                self.focus = None;
                match self.hit(y) {
                    Some(Kind::Slider(Target::App(i))) if x >= SLIDER_X0 - GRAB && self.on_name(i, y) => {
                        self.toggle_routes(audio, i)
                    }
                    Some(Kind::Slider(t)) if x >= SLIDER_X0 - GRAB && x <= SLIDER_X1 + GRAB => {
                        self.drag = Some(t);
                        unsafe { SetCapture(self.hwnd) };
                        self.drag_to(audio, t, x);
                    }
                    Some(Kind::Slider(t)) if x < SLIDER_X0 - GRAB => self.activate(audio, Kind::Slider(t)),
                    Some(k @ (Kind::Header(_) | Kind::Device(..) | Kind::Route(..))) => self.activate(audio, k),
                    _ => {}
                }
            }
            WM_MBUTTONDOWN => {
                if let Some(k @ Kind::Slider(_)) = self.hit(self.point(l).1) {
                    self.activate(audio, k);
                }
            }
            WM_MOUSEMOVE => {
                let (x, y) = self.point(l);
                if let Some(t) = self.drag {
                    self.drag_to(audio, t, x);
                    return true;
                }
                let hover = self.hit(y);
                if hover != self.hover {
                    self.hover = hover;
                    self.redraw();
                }
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
            }
            windows::Win32::UI::Controls::WM_MOUSELEAVE => {
                self.hover = None;
                self.redraw();
            }
            WM_LBUTTONUP => {
                if self.drag.take().is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            WM_CAPTURECHANGED => self.drag = None,
            WM_MOUSEWHEEL => {
                let mut r = RECT::default();
                unsafe {
                    let _ = GetWindowRect(self.hwnd, &mut r);
                }
                let y = (((l.0 >> 16) as i16) as i32 - r.top) as f32 / self.scale;
                let x = ((l.0 as i16) as i32 - r.left) as f32 / self.scale;
                let delta = ((w.0 >> 16) as i16) as i32;
                match self.hit(y) {
                    // Si todo cabe, la rueda ajusta en toda la fila; si no, solo sobre la barra.
                    Some(Kind::Slider(t)) if self.content <= self.view || x >= SLIDER_X0 => {
                        self.wheel += delta;
                        let steps = self.wheel / WHEEL_DELTA as i32;
                        self.wheel -= steps * WHEEL_DELTA as i32;
                        if steps != 0 {
                            nudge(audio, t, steps);
                        }
                    }
                    _ => self.scroll = (self.scroll - delta as f32 * 0.5).clamp(0.0, self.content - self.view),
                }
                self.redraw();
            }
            WM_KEYDOWN => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                match (VIRTUAL_KEY(w.0 as u16), self.focus) {
                    (VK_ESCAPE, _) => self.hide(audio),
                    (VK_TAB, _) => self.move_focus(if shift { -1 } else { 1 }),
                    (VK_DOWN, _) => self.move_focus(1),
                    (VK_UP, _) => self.move_focus(-1),
                    (VK_LEFT, Some(Kind::Slider(t))) => nudge(audio, t, -1),
                    (VK_RIGHT, Some(Kind::Slider(t))) => nudge(audio, t, 1),
                    (VK_RETURN, Some(Kind::Slider(Target::App(i)))) => self.toggle_routes(audio, i),
                    (VK_RETURN | VK_SPACE, Some(k)) => self.activate(audio, k),
                    _ => return false,
                }
                self.redraw();
            }
            _ => return false,
        }
        true
    }

    pub fn paint(&mut self, audio: &Audio, gfx: &Gfx, theme: &Theme, dc: HDC) {
        let (w, h) = ((WIDTH * self.scale).round() as i32, (self.view * self.scale).round() as i32);
        if self.surface.as_ref().is_none_or(|s| s.w != w || s.h != h) {
            self.surface = Surface::new(w, h).ok();
        }
        for a in &audio.apps {
            if a.key != SYSTEM_KEY && !self.icons.contains_key(&a.key) {
                self.icons.insert(a.key.clone(), gfx.exe_icon(&a.key, (24.0 * self.scale).round() as i32));
            }
        }
        let Some(s) = &self.surface else { return };
        let _ = gfx.draw(s, self.scale, theme.bg, |g| {
            for i in &self.items {
                let y = i.y - self.scroll;
                if y + i.h > 0.0 && y < self.view {
                    self.item(g, audio, theme, i.kind, y, i.h);
                }
            }
            if self.content > self.view {
                let len = self.view * self.view / self.content;
                let top = self.scroll * self.view / self.content;
                g.fill(rect(WIDTH - 5.0, top + 4.0, WIDTH - 2.0, top + len - 4.0), 1.5, theme.muted);
            }
        });
        unsafe {
            let _ = BitBlt(dc, 0, 0, w, h, Some(s.dc), 0, 0, SRCCOPY);
        }
    }

    fn item(&self, g: &Gfx, audio: &Audio, t: &Theme, kind: Kind, y: f32, h: f32) {
        let hot = self.hover == Some(kind);
        let row = rect(6.0, y + 1.0, WIDTH - 6.0, y + h - 1.0);
        if hot && matches!(kind, Kind::Header(_) | Kind::Device(..) | Kind::Route(..)) {
            g.fill(row, 6.0, t.hover);
        }
        if self.focus == Some(kind) {
            g.frame(row, 6.0, t.thumb);
        }
        match kind {
            Kind::Line => g.fill(rect(16.0, y + 6.0, WIDTH - 16.0, y + 7.0), 0.0, t.line),
            Kind::NoApps => {
                g.text("Ninguna aplicación está usando el audio", Font::Body, rect(18.0, y, WIDTH - 16.0, y + h), t.dim)
            }
            Kind::NoDevice(f) => {
                let s = if f == Flow::Output { "No hay dispositivos de salida" } else { "No hay micrófono" };
                g.text(s, Font::Body, rect(18.0, y, WIDTH - 16.0, y + h), t.dim);
            }
            Kind::Header(f) => {
                let e = if f == Flow::Output { &audio.output } else { &audio.input };
                if let Some(e) = e {
                    g.text(&e.name, Font::Title, rect(18.0, y, WIDTH - 48.0, y + h), t.text);
                }
                let glyph = if self.expanded == Some(Target::Main(f)) { "\u{E70E}" } else { "\u{E70D}" };
                g.text(glyph, Font::Glyph, rect(WIDTH - 44.0, y, WIDTH - 16.0, y + h), t.dim);
            }
            Kind::Device(f, i) => {
                let Some(d) = self.devices.get(i) else { return };
                let e = if f == Flow::Output { &audio.output } else { &audio.input };
                let now = e.as_ref().is_some_and(|e| e.id == d.id);
                if now {
                    g.text("\u{E73E}", Font::Glyph, rect(18.0, y, 42.0, y + h), t.thumb);
                }
                g.text(&d.name, Font::Body, rect(50.0, y, WIDTH - 18.0, y + h), if now { t.text } else { t.dim });
            }
            Kind::Route(app, n) => {
                let Some(a) = audio.apps.get(app) else { return };
                let device = n.checked_sub(1).and_then(|n| audio.outputs.get(n));
                // Una salida desconectada cuenta como predeterminada, que es donde suena.
                let route = route_device(audio, a);
                let now = device.map(|d| &d.id) == route.map(|d| &d.id);
                if now {
                    g.text("\u{E73E}", Font::Glyph, rect(SLIDER_X0 - 8.0, y, SLIDER_X0 + 16.0, y + h), t.thumb);
                }
                let name = device.map_or("Salida predeterminada", |d| &d.name);
                let c = if now { t.text } else { t.dim };
                g.text(name, Font::Body, rect(SLIDER_X0 + 24.0, y, WIDTH - 18.0, y + h), c);
            }
            Kind::Slider(target) => {
                let Some((volume, muted, peak)) = state(audio, target) else { return };
                let mut cy = y + h / 2.0;
                match target {
                    Target::Main(f) => {
                        let glyph = match f {
                            Flow::Output => speaker_glyph(volume, muted),
                            Flow::Input if muted => "\u{F781}",
                            Flow::Input => "\u{E720}",
                        };
                        let c = if muted { t.dim } else { t.text };
                        g.text(glyph, Font::Glyph, rect(14.0, cy - 16.0, 46.0, cy + 16.0), c);
                    }
                    Target::App(i) => {
                        let a = &audio.apps[i];
                        let c = if muted { t.dim } else { t.text };
                        let name = match route_device(audio, a) {
                            Some(d) => format!("{}  \u{2192}  {}", a.name, short_name(audio, d)),
                            None => a.name.clone(),
                        };
                        g.text(&name, Font::Body, rect(SLIDER_X0 - 6.0, y + 5.0, WIDTH - 48.0, y + 25.0), c);
                        if audio.can_route(i) {
                            let glyph = if self.expanded == Some(target) { "\u{E70E}" } else { "\u{E70D}" };
                            g.text(glyph, Font::Glyph, rect(WIDTH - 44.0, y + 5.0, WIDTH - 16.0, y + 25.0), t.dim);
                        }
                        match self.icons.get(&a.key).and_then(|b| b.as_ref()) {
                            Some(b) => g.image(b, rect(18.0, cy - 12.0, 42.0, cy + 12.0), if muted { 0.35 } else { 1.0 }),
                            None => {
                                let glyph = if a.key == SYSTEM_KEY { "\u{E770}" } else { "\u{E8D6}" };
                                g.text(glyph, Font::Glyph, rect(14.0, cy - 16.0, 46.0, cy + 16.0), c);
                            }
                        }
                        if muted {
                            g.circle(41.0, cy + 10.0, 9.0, t.bg);
                            g.text("\u{E74F}", Font::Glyph, rect(31.0, cy, 51.0, cy + 20.0), t.text);
                        }
                        cy = y + 36.0;
                    }
                }
                let active = hot || self.drag == Some(target) || self.focus == Some(kind);
                slider(g, t, cy, volume, peak, muted, active);
                let n = format!("{}", (volume * 100.0).round());
                let c = if muted { t.muted } else { t.text };
                g.text(&n, Font::Number, rect(WIDTH - 54.0, cy - 12.0, WIDTH - 20.0, cy + 12.0), c);
            }
        }
    }
}

/// Salida propia de una aplicación, si tiene una y está conectada.
fn route_device<'a>(audio: &'a Audio, app: &App) -> Option<&'a Device> {
    audio.outputs.iter().find(|d| Some(&d.id) == app.route.as_ref())
}

/// "Altavoces (Realtek Audio)" pasa a "Altavoces", salvo que haya otra salida llamada igual.
fn short_name<'a>(audio: &Audio, d: &'a Device) -> &'a str {
    let short = |d: &'a Device| d.name.split(" (").next().unwrap_or(&d.name);
    let name = short(d);
    let repeated = audio.outputs.iter().filter(|o| o.name.split(" (").next() == Some(name)).count() > 1;
    if repeated { &d.name } else { name }
}

fn slider(g: &Gfx, t: &Theme, cy: f32, volume: f32, peak: f32, muted: bool, active: bool) {
    let (x0, x1) = (SLIDER_X0, SLIDER_X1);
    let x = x0 + (x1 - x0) * volume;
    g.fill(rect(x0, cy - 2.0, x1, cy + 2.0), 2.0, t.track);
    g.fill(rect(x0, cy - 2.0, x, cy + 2.0), 2.0, if muted { t.muted } else { t.fill });
    if !muted && peak > 0.0 {
        g.fill(rect(x0, cy - 2.0, x0 + (x - x0) * peak.min(1.0), cy + 2.0), 2.0, t.peak);
    }
    g.circle(x, cy, if active { 9.0 } else { 8.0 }, t.bg);
    g.circle(x, cy, if active { 7.0 } else { 6.0 }, if muted { t.muted } else { t.thumb });
}
