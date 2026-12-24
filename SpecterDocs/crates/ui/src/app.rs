//! Estado de la aplicación, procesamiento de eventos y acciones.
//! El dibujo está en `view.rs`.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use ferrite_core::{ListEvent, ListRequest, Lister, SortKey};
use ferrite_platform::drives::{self, Drive, DriveInfo};
use ferrite_platform::host_client::{HostEvent, ShellHost};
use ferrite_platform::known::Known;
use ferrite_platform::protocol::{FileOp, MenuOutcome, Request, Response, Role};
use ferrite_platform::{allow_foreground, clipboard, cursor_pos};

use crate::config::Config;
use crate::icons::IconCache;
use crate::thumbs::ThumbCache;
use crate::tab::{Rename, Tab, eq_path};
use crate::theme::Palette;
use crate::watcher::Watcher;

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub enum Task {
    Paste { tab: u64, files: Vec<PathBuf>, cut: bool },
    Copied { paths: Vec<PathBuf>, cut: bool },
    NewFolder { tab: u64, name: String },
    Error(String),
    /// Texto de la vista previa leído en segundo plano.
    Preview { path: PathBuf, text: Result<String, String> },
    Bin(Result<Vec<ferrite_platform::recycle::BinItem>, String>),
    Search { tab: u64, generation: u64, entries: Vec<ferrite_core::Entry>, done: bool, limited: bool },
    NewKinds(Vec<ferrite_platform::shellnew::NewKind>),
    /// Operación terminada en segundo plano: refresca la pestaña y avisa.
    Info { tab: u64, msg: String, error: bool },
}

/// Lo que muestra el panel de vista previa para el archivo bajo el cursor.
#[derive(Default)]
pub struct Preview {
    pub path: Option<PathBuf>,
    /// Solo para archivos de texto: `None` mientras se lee.
    pub text: Option<Result<String, String>>,
}

const PREVIEW_BYTES: usize = 256 * 1024;
const TEXT_EXT: [&str; 44] = [
    "txt", "md", "log", "ini", "cfg", "conf", "toml", "json", "jsonc", "yaml", "yml", "xml", "csv", "tsv", "rs", "py", "js",
    "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "java", "go", "kt", "rb", "php", "html", "htm", "css", "scss", "sql",
    "ps1", "psm1", "bat", "cmd", "sh", "reg", "lua", "gitignore", "env",
];

pub fn is_text_ext(ext: &str) -> bool {
    TEXT_EXT.contains(&ext)
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub struct FerriteApp {
    pub cfg: Config,
    cfg_saved: Config,
    cfg_saved_at: Instant,
    pub pal: Palette,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_tab_id: u64,
    next_gen: u64,
    next_req: u64,
    lister: Lister,
    list_rx: Receiver<ListEvent>,
    host_rx: Receiver<HostEvent>,
    icons_host: Arc<ShellHost>,
    pub(crate) ops_host: Arc<ShellHost>,
    thumbs_host: Arc<ShellHost>,
    pub icons: IconCache,
    pub thumbs: ThumbCache,
    pub preview: Preview,
    /// Carpeta de la que salió el último arrastre propio (para ignorar soltarlo en ella misma).
    drag_source: Option<(PathBuf, Instant)>,
    watcher: Watcher,
    watch_rx: Receiver<PathBuf>,
    watched: HashSet<PathBuf>,
    pub drives: Vec<Drive>,
    pub drive_info: HashMap<char, DriveInfo>,
    drive_rx: Receiver<DriveInfo>,
    drive_tx: Sender<DriveInfo>,
    drives_list_rx: Receiver<Vec<Drive>>,
    pub known: Vec<(Known, PathBuf)>,
    pub(crate) task_tx: Sender<Task>,
    task_rx: Receiver<Task>,
    ipc_rx: Receiver<String>,
    pub hwnd: u64,
    pub address_edit: Option<String>,
    pub focus_address: bool,
    pub focus_filter: bool,
    pub text_focused: bool,
    pub ops: HashMap<u64, String>,
    pub toast: Option<Toast>,
    pub cut_paths: HashSet<PathBuf>,
    menu_pending: Option<(u64, u64)>,
    pub quick_menu: Option<crate::menu::QuickMenu>,
    pub bin: Option<crate::bin::BinView>,
    pub undo: Vec<crate::undo::Undo>,
    undo_pending: HashMap<u64, crate::undo::Undo>,
    pub band: Option<crate::menu::Band>,
    pub frames: u64,
    title_bar: Option<[u8; 3]>,
    pub side_collapsed: [bool; 3],
    pub new_kinds: Option<Vec<ferrite_platform::shellnew::NewKind>>,
    pub(crate) new_kinds_loading: bool,
    pub palette: Option<crate::palette::CommandPalette>,
    /// Doble panel: el panel con foco muestra `active`; el otro, la pestaña `other_tab` (id).
    pub focus_pane: usize,
    pub other_tab: u64,
    last_active_id: u64,
    /// Rectángulos de los paneles en el último frame (para saber dónde se suelta).
    pub pane_rects: [egui::Rect; 2],
    /// Columnas de la cuadrícula en el último frame (para moverse con ↑/↓).
    pub grid_cols: usize,
    /// Desplazamiento y alto visible de la cuadrícula en el último frame.
    pub grid_scroll: (f32, f32),
    pub(crate) wake: Waker,
    last_title: String,
}

impl FerriteApp {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, initial: Option<PathBuf>, ipc_rx: Receiver<String>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let pal = crate::theme::install(&ctx);
        ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
        ferrite_platform::keyhook::install();

        let wake: Waker = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let (list_tx, list_rx) = unbounded();
        let (host_tx, host_rx) = unbounded();
        let (watch_tx, watch_rx) = unbounded();
        let (drive_tx, drive_rx) = unbounded();
        let (task_tx, task_rx) = unbounded();
        let icons_host = ShellHost::new(Role::Icons, host_tx.clone(), wake.clone());
        let ops_host = ShellHost::new(Role::Ops, host_tx.clone(), wake.clone());
        let thumbs_host = ShellHost::new(Role::Thumbs, host_tx, wake.clone());

        let known: Vec<(Known, PathBuf)> = Known::SIDEBAR.iter().filter_map(|k| k.path().map(|p| (*k, p))).collect();
        let home = known.first().map(|(_, p)| p.clone()).unwrap_or_else(|| PathBuf::from("C:\\"));

        let drives = drives::list();
        drives::query_info(&drives, drive_tx.clone(), wake.clone());
        let drives_list_rx = spawn_drive_poller(drives.iter().map(|d| d.letter).collect(), wake.clone());

        let mut app = Self {
            cfg_saved: cfg.clone(),
            cfg_saved_at: Instant::now(),
            cfg,
            pal,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            next_gen: 1,
            next_req: 1,
            lister: Lister::new(list_tx, wake.clone()),
            list_rx,
            host_rx,
            icons: IconCache::new(icons_host.clone()),
            icons_host,
            ops_host,
            thumbs: ThumbCache::new(thumbs_host.clone()),
            thumbs_host,
            preview: Preview::default(),
            drag_source: None,
            watcher: Watcher::spawn(watch_tx, wake.clone()),
            watch_rx,
            watched: HashSet::new(),
            drives,
            drive_info: HashMap::new(),
            drive_rx,
            drive_tx,
            drives_list_rx,
            known,
            task_tx,
            task_rx,
            ipc_rx,
            hwnd: 0,
            address_edit: None,
            focus_address: false,
            focus_filter: false,
            text_focused: false,
            ops: HashMap::new(),
            toast: None,
            cut_paths: HashSet::new(),
            menu_pending: None,
            quick_menu: None,
            bin: None,
            undo: Vec::new(),
            undo_pending: HashMap::new(),
            band: None,
            frames: 0,
            title_bar: None,
            side_collapsed: [false; 3],
            new_kinds: None,
            new_kinds_loading: false,
            palette: None,
            focus_pane: 0,
            other_tab: 0,
            last_active_id: 0,
            pane_rects: [egui::Rect::NOTHING; 2],
            grid_cols: 1,
            grid_scroll: (0.0, 0.0),
            wake,
            last_title: String::new(),
        };

        // Sin pestañas repetidas (versiones anteriores las acumulaban).
        let mut start: Vec<PathBuf> = Vec::new();
        let mut active_path = app.cfg.tabs.get(app.cfg.active_tab).cloned();
        for p in &app.cfg.tabs {
            if !start.iter().any(|q| eq_path(q, p)) {
                start.push(p.clone());
            }
        }
        if let Some(a) = active_path.take() {
            app.cfg.active_tab = start.iter().position(|q| eq_path(q, &a)).unwrap_or(0);
        }
        if crate::is_detached() {
            start.clear();
            start.extend(initial.clone());
        }
        if start.is_empty() {
            start.push(home);
        }
        let mut active = app.cfg.active_tab.min(start.len() - 1);
        if let Some(p) = initial {
            // Si esa carpeta ya estaba abierta, se reutiliza su pestaña.
            match start.iter().position(|t| eq_path(t, &p)) {
                Some(i) => active = i,
                None => {
                    start.push(p);
                    active = start.len() - 1;
                }
            }
        }
        for p in start {
            app.new_tab(p, false);
        }
        app.active = active;
        app
    }

    // ───────────────────────────── eventos ─────────────────────────────

    /// Procesa todo lo que llegó de los hilos de trabajo. No bloquea nunca.
    pub fn pump(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.list_rx.try_recv() {
            self.on_list_event(ev);
        }
        while let Ok(ev) = self.host_rx.try_recv() {
            self.on_host_event(ctx, ev);
        }
        let mut changed: Vec<PathBuf> = Vec::new();
        while let Ok(p) = self.watch_rx.try_recv() {
            changed.push(p);
        }
        for p in changed {
            for i in 0..self.tabs.len() {
                if eq_path(&self.tabs[i].path, &p) {
                    // Las pestañas de fondo no se recargan hasta que se vuelve a ellas:
                    // carpetas muy activas (el perfil, System32) no gastan CPU sin estar a la vista.
                    self.tabs[i].stale = true;
                }
            }
        }
        let visible = [Some(self.active), self.other_index()];
        for a in visible.into_iter().flatten() {
            if self.tabs[a].stale && !self.tabs[a].loading {
                self.tabs[a].stale = false;
                self.refresh(a);
            }
        }
        while let Ok(info) = self.drive_rx.try_recv() {
            self.drive_info.insert(info.letter, info);
        }
        while let Ok(list) = self.drives_list_rx.try_recv() {
            drives::query_info(&list, self.drive_tx.clone(), self.wake.clone());
            self.drives = list;
        }
        while let Ok(t) = self.task_rx.try_recv() {
            self.on_task(t);
        }
        while let Ok(msg) = self.ipc_rx.try_recv() {
            let path = msg.trim().trim_matches('"').to_string();
            let target = if path.is_empty() { self.home() } else { PathBuf::from(path) };
            match self.tabs.iter().position(|t| eq_path(&t.path, &target)) {
                Some(i) => self.active = i,
                None => self.new_tab(target, true),
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        if self.icons.watchdog() {
            self.notify("Un manejador de iconos no respondía; se ha reiniciado su proceso.", false);
        }
        if self.thumbs.watchdog() {
            self.notify("Un generador de miniaturas no respondía; se ha reiniciado su proceso.", false);
        }
        if self.icons.has_pending() || self.thumbs.has_pending() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(t) = &self.toast {
            let now = Instant::now();
            if now >= t.until {
                self.toast = None;
            } else {
                ctx.request_repaint_after(t.until - now);
            }
        }
        if self.frames == 2 {
            // Tras el primer frame: lanzar los auxiliares para que el primer uso sea instantáneo.
            let hosts = [self.icons_host.clone(), self.ops_host.clone(), self.thumbs_host.clone()];
            std::thread::spawn(move || hosts.iter().for_each(|h| h.warm_up()));
        }
        self.sync_title(ctx);
        self.sync_config(ctx);
    }

    fn tab_by_id(&mut self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn on_list_event(&mut self, ev: ListEvent) {
        let show_hidden = self.cfg.show_hidden;
        match ev {
            ListEvent::Partial { tab, generation, entries } => {
                if let Some(i) = self.tab_by_id(tab) {
                    let t = &mut self.tabs[i];
                    if t.generation == generation && !t.refreshing {
                        t.replace_entries(entries, show_hidden);
                    }
                }
            }
            ListEvent::Complete { tab, generation, entries, elapsed } => {
                if let Some(i) = self.tab_by_id(tab) {
                    let t = &mut self.tabs[i];
                    if t.generation == generation {
                        if !t.refreshing {
                            let p = t.path.clone();
                            self.cfg.record_visit(&p);
                        }
                        let t = &mut self.tabs[i];
                        t.loading = false;
                        t.refreshing = false;
                        t.error = None;
                        t.list_ms = Some(elapsed.as_millis());
                        t.cancel = None;
                        t.replace_entries(entries, show_hidden);
                    }
                }
            }
            ListEvent::Error { tab, generation, message } => {
                if let Some(i) = self.tab_by_id(tab) {
                    let t = &mut self.tabs[i];
                    if t.generation == generation {
                        t.loading = false;
                        t.cancel = None;
                        if t.refreshing {
                            // La carpeta abierta desapareció o dejó de estar accesible.
                            t.refreshing = false;
                        }
                        t.entries.clear();
                        t.view.clear();
                        t.selected.clear();
                        t.error = Some(message);
                    }
                }
            }
        }
    }

    fn on_host_event(&mut self, ctx: &egui::Context, ev: HostEvent) {
        match ev {
            HostEvent::Response { role: Role::Icons, epoch, response } => {
                if self.icons_host.epoch() == Some(epoch) {
                    self.icons.on_response(ctx, response);
                }
            }
            HostEvent::Response { role: Role::Ops, response, .. } => match response {
                Response::Menu { id, outcome } => {
                    let pending = self.menu_pending.take_if(|(req, _)| *req == id);
                    match outcome {
                        MenuOutcome::Rename => {
                            if let Some((_, tab)) = pending {
                                if let Some(i) = self.tab_by_id(tab) {
                                    self.active = i;
                                    self.start_rename();
                                }
                            }
                        }
                        MenuOutcome::Failed { error } => self.notify(&format!("Menú contextual: {error}"), true),
                        MenuOutcome::Dismissed | MenuOutcome::Invoked { .. } => {}
                    }
                }
                Response::FileOpDone { id, ok, aborted, error } => {
                    let desc = self.ops.remove(&id).unwrap_or_default();
                    if let Some(u) = self.undo_pending.remove(&id).filter(|_| ok && !aborted) {
                        self.push_undo(u);
                    }
                    if !ok {
                        self.notify(&format!("{desc}: {}", error.unwrap_or_else(|| "error".into())), true);
                    } else if aborted {
                        self.notify(&format!("{desc}: cancelado"), false);
                    }
                    // Por si el sistema de archivos no notifica (algunas unidades de red).
                    self.refresh(self.active);
                    if let Some(o) = self.other_index() {
                        self.refresh(o);
                    }
                }
                Response::BinDone { error } => self.on_bin_done(error),
                Response::OpenFailed { path, error } => self.notify(&format!("No se pudo abrir {path}: {error}"), true),
                _ => {}
            },
            HostEvent::Response { role: Role::Thumbs, epoch, response } => {
                if self.thumbs_host.epoch() == Some(epoch) {
                    self.thumbs.on_response(ctx, response);
                }
            }
            HostEvent::Died { role: Role::Thumbs, epoch } => {
                if self.thumbs_host.epoch() == Some(epoch) {
                    self.thumbs_host.restart();
                    self.thumbs.on_host_died();
                }
            }
            HostEvent::Died { role: Role::Icons, epoch } => {
                if self.icons_host.epoch() == Some(epoch) {
                    self.icons_host.restart();
                    self.icons.on_host_died();
                }
            }
            HostEvent::Died { role: Role::Ops, epoch } => {
                if self.ops_host.epoch() == Some(epoch) {
                    self.ops_host.restart();
                    if !self.ops.is_empty() {
                        self.ops.clear();
                        self.notify("El proceso de operaciones se cerró inesperadamente; se ha reiniciado.", true);
                    }
                    self.menu_pending = None;
                }
            }
        }
    }

    fn on_task(&mut self, t: Task) {
        match t {
            Task::Paste { tab, files, cut } => {
                let Some(i) = self.tab_by_id(tab) else { return };
                let dest = self.tabs[i].path.to_string_lossy().into_owned();
                let sources: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                self.tabs[i].select_after = files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                if cut {
                    self.cut_paths.clear();
                    self.file_op(FileOp::Move { sources, dest });
                } else {
                    self.file_op(FileOp::Copy { sources, dest });
                }
            }
            Task::Copied { paths, cut } => {
                self.cut_paths = if cut { paths.iter().cloned().collect() } else { HashSet::new() };
                let n = paths.len();
                self.notify(&format!("{n} elemento(s) {} al portapapeles", if cut { "cortados" } else { "copiados" }), false);
            }
            Task::NewFolder { tab, name } => {
                if let Some(i) = self.tab_by_id(tab) {
                    self.tabs[i].rename_after = Some(name);
                    self.refresh(i);
                }
            }
            Task::Error(e) => self.notify(&e, true),
            Task::NewKinds(k) => self.new_kinds = Some(k),
            Task::Info { tab, msg, error } => {
                if let Some(i) = self.tab_by_id(tab) {
                    self.refresh(i);
                }
                self.notify(&msg, error);
            }
            Task::Bin(r) => self.on_bin_list(r),
            Task::Search { tab, generation, entries, done, limited } => {
                let hidden = self.cfg.show_hidden;
                if let Some(i) = self.tab_by_id(tab) {
                    let sort = self.sort_for(&self.tabs[i].path);
                    let t = &mut self.tabs[i];
                    if t.generation == generation && t.search.is_some() {
                        t.entries.extend(entries);
                        if done {
                            t.loading = false;
                            t.search_limited = limited;
                            t.resort(sort, hidden);
                        } else {
                            t.rebuild_view(hidden);
                        }
                    }
                }
            }
            Task::Preview { path, text } => {
                if self.preview.path.as_ref() == Some(&path) {
                    self.preview.text = Some(text);
                }
            }
        }
    }

    /// Barra de título del mismo color que la fila de pestañas (cambia con el tema).
    pub fn sync_title_bar(&mut self, ctx: &egui::Context) {
        if self.hwnd == 0 {
            return;
        }
        let v = ctx.global_style().visuals.clone();
        let c = v.extreme_bg_color;
        if self.title_bar == Some([c.r(), c.g(), c.b()]) {
            return;
        }
        self.title_bar = Some([c.r(), c.g(), c.b()]);
        let t = v.weak_text_color();
        let b = v.widgets.noninteractive.bg_stroke.color;
        ferrite_platform::accent::style_title_bar(self.hwnd, v.dark_mode, (c.r(), c.g(), c.b()), (t.r(), t.g(), t.b()), (b.r(), b.g(), b.b()));
    }

    pub fn notify(&mut self, text: &str, error: bool) {
        let secs = if error { 8 } else { 3 };
        self.toast = Some(Toast { text: text.to_string(), error, until: Instant::now() + Duration::from_secs(secs) });
    }

    fn sync_title(&mut self, ctx: &egui::Context) {
        let title = format!("{} — SpecterDocs", self.tabs[self.active].title());
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn sync_config(&mut self, ctx: &egui::Context) {
        if crate::is_detached() {
            return;
        }
        self.cfg.tabs = self.tabs.iter().map(|t| t.path.clone()).collect();
        self.cfg.active_tab = self.active;
        // Minimizada, Windows informa de un tamaño diminuto: no se guarda.
        let (rect, outer, minimized, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.outer_rect, v.minimized.unwrap_or(false), v.maximized.unwrap_or(false))
        });
        if !minimized {
            self.cfg.maximized = maximized;
            // Maximizada se guarda solo eso: al restaurar vuelve a su tamaño normal.
            if !maximized {
                if let Some(r) = rect.filter(|r| r.width() >= 400.0 && r.height() >= 300.0) {
                    self.cfg.window = [r.width().round(), r.height().round()];
                }
                if let Some(o) = outer {
                    self.cfg.window_pos = Some([o.min.x.round(), o.min.y.round()]);
                }
            }
        }
        if self.cfg != self.cfg_saved && self.cfg_saved_at.elapsed() > Duration::from_secs(1) {
            self.cfg.save_in_background();
            self.cfg_saved = self.cfg.clone();
            self.cfg_saved_at = Instant::now();
        }
    }

    pub fn save_now(&mut self) {
        self.cfg.save_in_background();
        self.cfg_saved = self.cfg.clone();
    }

    // ───────────────────────────── navegación ─────────────────────────────

    pub fn home(&self) -> PathBuf {
        self.known.first().map(|(_, p)| p.clone()).unwrap_or_else(|| PathBuf::from("C:\\"))
    }

    pub fn new_tab(&mut self, path: PathBuf, activate: bool) {
        self.bin = None;
        let path = normalize(&path);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab::new(id, path));
        let i = self.tabs.len() - 1;
        if activate {
            self.active = i;
        }
        self.start_listing(i, false);
        self.sync_watcher();
    }

    /// Abre la pestaña en una ventana nueva y la quita de esta.
    pub fn detach_tab(&mut self, i: usize) {
        if self.tabs.len() <= 1 {
            return;
        }
        let path = self.tabs[i].path.clone();
        let r = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(&path).arg("--window").spawn());
        match r {
            Ok(child) => {
                allow_foreground(Some(child.id()));
                self.close_tab(i);
            }
            Err(e) => self.notify(&format!("No se pudo abrir la ventana: {e}"), true),
        }
    }

    pub fn close_tab(&mut self, i: usize) {
        if self.tabs.len() <= 1 {
            return;
        }
        if self.cfg.dual && self.tabs.len() <= 2 {
            self.cfg.dual = false; // no quedan pestañas para dos paneles
        }
        self.tabs[i].cancel_listing();
        self.tabs.remove(i);
        if self.active >= self.tabs.len() || self.active > i {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        self.sync_watcher();
    }

    pub fn navigate(&mut self, i: usize, path: PathBuf, record: bool) {
        self.bin = None;
        let path = normalize(&path);
        let t = &mut self.tabs[i];
        if record && !eq_path(&t.path, &path) {
            let from = t.path.clone();
            t.history.push(&from);
        }
        t.path = path;
        t.filter.clear();
        t.rename = None;
        self.address_edit = None;
        self.start_listing(i, false);
        self.sync_watcher();
    }

    pub fn refresh(&mut self, i: usize) {
        // Con resultados de búsqueda en pantalla, recargar la carpeta los borraría.
        if i < self.tabs.len() && self.tabs[i].search.is_none() {
            self.start_listing(i, true);
        }
    }

    fn start_listing(&mut self, i: usize, refresh: bool) {
        let generation = self.next_gen;
        self.next_gen += 1;
        let t = &mut self.tabs[i];
        t.cancel_listing();
        t.generation = generation;
        t.search = None;
        t.loading = true;
        t.refreshing = refresh && t.error.is_none();
        if !t.refreshing {
            t.entries.clear();
            t.view.clear();
            t.selected.clear();
            t.cursor = None;
            t.anchor = None;
            t.error = None;
        }
        let sort = self.sort_for(&self.tabs[i].path);
        let t = &mut self.tabs[i];
        t.cancel = Some(self.lister.list(ListRequest { tab: t.id, generation, path: t.path.clone(), sort }));
    }

    fn sync_watcher(&mut self) {
        let dirs: HashSet<PathBuf> = self.tabs.iter().map(|t| t.path.clone()).collect();
        if dirs != self.watched {
            self.watched = dirs.clone();
            self.watcher.set(dirs);
        }
    }

    pub fn back(&mut self) {
        self.bin = None;
        let i = self.active;
        let cur = self.tabs[i].path.clone();
        if let Some(p) = self.tabs[i].history.go_back(&cur) {
            self.tabs[i].select_after = child_name(&p, &cur).into_iter().collect();
            self.navigate(i, p, false);
        }
    }

    pub fn forward(&mut self) {
        self.bin = None;
        let i = self.active;
        let cur = self.tabs[i].path.clone();
        if let Some(p) = self.tabs[i].history.go_forward(&cur) {
            self.navigate(i, p, false);
        }
    }

    pub fn up(&mut self) {
        self.bin = None;
        let i = self.active;
        let cur = self.tabs[i].path.clone();
        if let Some(parent) = cur.parent() {
            self.tabs[i].select_after = cur.file_name().map(|n| n.to_string_lossy().into_owned()).into_iter().collect();
            self.navigate(i, parent.to_path_buf(), true);
        }
    }

    /// Abre el elemento en la posición `pos` de la vista.
    pub fn open_at(&mut self, pos: usize, new_tab: bool) {
        let i = self.active;
        let Some(e) = self.tabs[i].entry_at(pos) else { return };
        let path = e.path_in(&self.tabs[i].path);
        if e.is_dir {
            if new_tab {
                self.new_tab(path, false);
            } else {
                self.navigate(i, path, true);
            }
        } else {
            self.open_file(&path);
        }
    }

    pub fn open_selected(&mut self) {
        let t = &self.tabs[self.active];
        let mut positions: Vec<usize> = t.view.iter().enumerate().filter(|(_, i)| t.selected.contains(i)).map(|(p, _)| p).collect();
        if positions.is_empty() {
            positions.extend(t.cursor);
        }
        let dirs: Vec<usize> = positions.iter().copied().filter(|&p| t.entry_at(p).is_some_and(|e| e.is_dir)).collect();
        if positions.len() == 1 || (dirs.len() == 1 && positions.len() == dirs.len()) {
            self.open_at(positions[0], false);
        } else {
            // Varios: carpetas en pestañas nuevas, archivos con su aplicación.
            for p in positions {
                self.open_at(p, true);
            }
        }
    }

    fn open_file(&mut self, path: &Path) {
        self.ops_host.warm_up();
        allow_foreground(self.ops_host.pid());
        let req = Request::Open { path: path.to_string_lossy().into_owned(), owner: self.hwnd };
        if let Err(e) = self.ops_host.send(&req) {
            self.notify(&format!("No se pudo abrir: {e}"), true);
        }
    }

    pub fn open_typed_path(&mut self, text: &str) {
        let cur = self.tabs[self.active].path.clone();
        let p = parse_typed_path(text, &cur);
        self.navigate(self.active, p, true);
    }

    // ───────────────────────────── acciones ─────────────────────────────

    pub fn set_sort(&mut self, key: SortKey) {
        let sort = self.cur_sort().toggled(key);
        let view = self.cur_view();
        self.remember_view(sort, view);
        self.resort_all();
    }

    pub fn set_view(&mut self, view: crate::config::ViewMode) {
        let sort = self.cur_sort();
        self.remember_view(sort, view);
    }

    fn folder_view(&self, path: &Path) -> Option<&crate::config::FolderView> {
        let key = path.to_string_lossy().to_lowercase();
        self.cfg.folder_views.iter().find(|v| v.path == key)
    }

    /// Orden de esa carpeta: el recordado o el general.
    pub fn sort_for(&self, path: &Path) -> ferrite_core::SortSpec {
        self.folder_view(path).map_or(self.cfg.sort, |v| v.sort)
    }

    pub fn view_for(&self, path: &Path) -> crate::config::ViewMode {
        self.folder_view(path).map_or(self.cfg.view_mode, |v| v.view)
    }

    pub fn cur_sort(&self) -> ferrite_core::SortSpec {
        self.sort_for(&self.tabs[self.active].path)
    }

    pub fn cur_view(&self) -> crate::config::ViewMode {
        self.view_for(&self.tabs[self.active].path)
    }

    /// Guarda el orden y la vista para la carpeta activa (la más reciente al final).
    fn remember_view(&mut self, sort: ferrite_core::SortSpec, view: crate::config::ViewMode) {
        let key = self.tabs[self.active].path.to_string_lossy().to_lowercase();
        self.cfg.folder_views.retain(|v| v.path != key);
        if sort != self.cfg.sort || view != self.cfg.view_mode {
            self.cfg.folder_views.push(crate::config::FolderView { path: key, sort, view });
        }
        let n = self.cfg.folder_views.len();
        if n > crate::config::MAX_FOLDER_VIEWS {
            self.cfg.folder_views.drain(..n - crate::config::MAX_FOLDER_VIEWS);
        }
    }

    /// La vista de esta carpeta pasa a ser la de todas.
    pub fn view_for_all(&mut self) {
        self.cfg.sort = self.cur_sort();
        self.cfg.view_mode = self.cur_view();
        self.cfg.folder_views.clear();
        self.resort_all();
        self.notify("Esta vista se usa ahora en todas las carpetas", false);
    }

    fn resort_all(&mut self) {
        let hidden = self.cfg.show_hidden;
        for i in 0..self.tabs.len() {
            let sort = self.sort_for(&self.tabs[i].path);
            self.tabs[i].resort(sort, hidden);
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.cfg.show_hidden = !self.cfg.show_hidden;
        let hidden = self.cfg.show_hidden;
        for t in &mut self.tabs {
            t.rebuild_view(hidden);
        }
    }

    pub fn set_filter(&mut self, text: String) {
        if text.is_empty() && self.tabs[self.active].search.is_some() {
            self.end_search();
            return;
        }
        let hidden = self.cfg.show_hidden;
        let t = &mut self.tabs[self.active];
        if t.filter != text {
            t.filter = text;
            t.rebuild_view(hidden);
            t.scroll_to_cursor = true;
        }
    }

    pub fn file_op(&mut self, op: FileOp) {
        self.file_op_with(op, true);
    }

    /// `record`: apuntar la operación para poder deshacerla.
    pub fn file_op_with(&mut self, op: FileOp, record: bool) {
        let id = self.next_req;
        self.next_req += 1;
        self.ops.insert(id, op.describe());
        if let Some(u) = record.then(|| self.undo_for(&op)).flatten() {
            self.undo_pending.insert(id, u);
        }
        self.ops_host.warm_up();
        allow_foreground(self.ops_host.pid());
        if let Err(e) = self.ops_host.send(&Request::FileOp { id, owner: self.hwnd, op }) {
            self.ops.remove(&id);
            self.undo_pending.remove(&id);
            self.notify(&format!("No se pudo iniciar la operación: {e}"), true);
        }
    }

    pub fn context_menu(&mut self, background: bool, extended: bool) {
        self.context_menu_at(background, extended, cursor_pos());
    }

    /// Menú clásico de Windows en `(x, y)` (píxeles de pantalla).
    pub fn context_menu_at(&mut self, background: bool, extended: bool, (x, y): (i32, i32)) {
        let t = &self.tabs[self.active];
        let items: Vec<String> = if background { Vec::new() } else { t.selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect() };
        if !background && items.is_empty() {
            return;
        }
        let id = self.next_req;
        self.next_req += 1;
        self.menu_pending = Some((id, t.id));
        let req = Request::ContextMenu { id, owner: self.hwnd, x, y, folder: t.path.to_string_lossy().into_owned(), items, extended };
        self.ops_host.warm_up();
        allow_foreground(self.ops_host.pid());
        if let Err(e) = self.ops_host.send(&req) {
            self.notify(&format!("Menú contextual no disponible: {e}"), true);
        }
    }

    pub fn copy_selection(&mut self, cut: bool) {
        let paths = self.tabs[self.active].selected_paths();
        if paths.is_empty() {
            return;
        }
        let tx = self.task_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match clipboard::set_files(&paths, cut) {
                Ok(()) => Task::Copied { paths, cut },
                Err(e) => Task::Error(e),
            });
            wake();
        });
    }

    pub fn paste(&mut self) {
        let tab = self.tabs[self.active].id;
        let tx = self.task_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match clipboard::get_files() {
                Ok(Some((files, cut))) => Task::Paste { tab, files, cut },
                Ok(None) => Task::Error("No hay archivos en el portapapeles.".into()),
                Err(e) => Task::Error(e),
            });
            wake();
        });
    }

    pub fn delete_selection(&mut self, permanent: bool) {
        let paths: Vec<String> = self.tabs[self.active].selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if !paths.is_empty() {
            self.file_op(FileOp::Delete { paths, permanent });
        }
    }

    pub fn new_folder(&mut self) {
        let t = &self.tabs[self.active];
        let (tab, dir) = (t.id, t.path.clone());
        let tx = self.task_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let task = (1..1000)
                .find_map(|n| {
                    let name = if n == 1 { "Nueva carpeta".to_string() } else { format!("Nueva carpeta ({n})") };
                    match std::fs::create_dir(dir.join(&name)) {
                        Ok(()) => Some(Task::NewFolder { tab, name }),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                        Err(e) => Some(Task::Error(format!("No se pudo crear la carpeta: {}", ferrite_core::listing::describe(&e)))),
                    }
                })
                .unwrap_or_else(|| Task::Error("Demasiadas carpetas nuevas.".into()));
            let _ = tx.send(task);
            wake();
        });
    }

    /// Busca el texto del filtro en la carpeta actual y todas sus subcarpetas.
    pub fn start_search(&mut self) {
        let generation = self.next_gen;
        self.next_gen += 1;
        let t = &mut self.tabs[self.active];
        let query = t.filter.trim().to_string();
        if query.is_empty() {
            return;
        }
        t.cancel_listing();
        t.generation = generation;
        t.search = Some(query.clone());
        t.search_limited = false;
        t.loading = true;
        t.refreshing = false;
        t.entries.clear();
        t.view.clear();
        t.selected.clear();
        t.cursor = None;
        t.anchor = None;
        t.error = None;
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        t.cancel = Some(cancel.clone());
        let (tab, root) = (t.id, t.path.clone());
        let tx = self.task_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let limited = ferrite_core::listing::search(&root, &query, &cancel, |entries| {
                if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = tx.send(Task::Search { tab, generation, entries, done: false, limited: false });
                    wake();
                }
            });
            if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = tx.send(Task::Search { tab, generation, entries: Vec::new(), done: true, limited });
                wake();
            }
        });
    }

    /// Sale de la búsqueda y vuelve a listar la carpeta.
    pub fn end_search(&mut self) {
        let i = self.active;
        if self.tabs[i].search.is_some() {
            self.tabs[i].filter.clear();
            self.start_listing(i, false);
        }
    }

    pub fn start_rename(&mut self) {
        if self.tabs[self.active].search.is_some() {
            self.notify("Para cambiar el nombre, abre su carpeta (en resultados de búsqueda no se puede).", false);
            return;
        }
        let t = &mut self.tabs[self.active];
        let target = t.cursor.and_then(|c| t.view.get(c).copied()).filter(|i| t.selected.contains(i)).or_else(|| t.selected.iter().min().copied());
        if let Some(i) = target {
            let name = t.entries[i as usize].name.clone();
            t.rename = Some(Rename { entry: i, text: name, started: false });
            t.cursor = t.view.iter().position(|&v| v == i);
            t.scroll_to_cursor = true;
        }
    }

    pub fn commit_rename(&mut self) {
        let t = &mut self.tabs[self.active];
        let Some(r) = t.rename.take() else { return };
        let Some(e) = t.entries.get(r.entry as usize) else { return };
        let new = r.text.trim().trim_end_matches('.').to_string();
        if new.is_empty() || new == e.name {
            return;
        }
        if let Some(bad) = new.chars().find(|c| r#"\/:*?"<>|"#.contains(*c)) {
            self.notify(&format!("Un nombre no puede contener «{bad}»."), true);
            return;
        }
        let path = e.path_in(&t.path).to_string_lossy().into_owned();
        t.select_after = vec![new.clone()];
        self.file_op(FileOp::Rename { path, new_name: new });
    }

    pub fn drop_files(&mut self, files: Vec<PathBuf>, move_: bool, target: Option<usize>) {
        if files.is_empty() {
            return;
        }
        let i = target.unwrap_or(self.active);
        // Soltar en la misma carpeta de la que se arrastró no hace nada (como el Explorador).
        if let Some((src, at)) = self.drag_source.take() {
            if at.elapsed() < Duration::from_secs(2) && eq_path(&src, &self.tabs[i].path) {
                return;
            }
        }
        let dest = self.tabs[i].path.to_string_lossy().into_owned();
        let sources: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        self.tabs[i].select_after = files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        self.file_op(if move_ { FileOp::Move { sources, dest } } else { FileOp::Copy { sources, dest } });
    }
}

impl FerriteApp {
    /// Índice de la pestaña del panel sin foco (si hay doble panel).
    pub fn other_index(&self) -> Option<usize> {
        if !self.cfg.dual {
            return None;
        }
        self.tabs.iter().position(|t| t.id == self.other_tab).filter(|&i| i != self.active)
    }

    /// Mantiene válido el panel sin foco: si su pestaña se cerró o pasó al panel con
    /// foco, toma la que tenía el foco antes, otra cualquiera o una nueva.
    pub fn sync_panes(&mut self) {
        let active_id = self.tabs[self.active].id;
        if self.cfg.dual && self.other_index().is_none() {
            let prev = self.tabs.iter().position(|t| t.id == self.last_active_id && t.id != active_id);
            let any = (0..self.tabs.len()).find(|&i| i != self.active);
            match prev.or(any) {
                Some(i) => self.other_tab = self.tabs[i].id,
                None => {
                    let p = self.tabs[self.active].path.clone();
                    self.new_tab(p, false);
                    self.other_tab = self.tabs.last().map(|t| t.id).unwrap_or(0);
                }
            }
        }
        self.last_active_id = active_id;
    }

    /// Pasa el foco al otro panel (F6 o clic en él).
    pub fn switch_pane(&mut self) {
        if let Some(o) = self.other_index() {
            self.other_tab = self.tabs[self.active].id;
            self.active = o;
            self.focus_pane = 1 - self.focus_pane;
            self.last_active_id = self.tabs[o].id;
        }
    }

    pub fn toggle_dual(&mut self) {
        self.cfg.dual = !self.cfg.dual;
        self.focus_pane = 0;
        self.sync_panes();
    }

    /// Copia o mueve la selección a la carpeta del otro panel (F7 / Mayús+F7).
    pub fn transfer_to_other(&mut self, move_: bool) {
        let Some(o) = self.other_index() else {
            self.notify("Activa el doble panel para copiar al otro lado (Ctrl+Mayús+D).", false);
            return;
        };
        let sources: Vec<String> = self.tabs[self.active].selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if sources.is_empty() {
            return;
        }
        let dest = self.tabs[o].path.to_string_lossy().into_owned();
        self.file_op(if move_ { FileOp::Move { sources, dest } } else { FileOp::Copy { sources, dest } });
    }

    /// Arrastra la selección fuera de SpecterDocs (a otra app, al escritorio...). Bloquea
    /// hasta soltar, como en el Explorador.
    pub fn drag_out(&mut self) {
        let t = &self.tabs[self.active];
        let paths: Vec<String> = t.selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if paths.is_empty() || self.hwnd == 0 {
            return;
        }
        let src = t.path.clone();
        self.drag_source = Some((src, Instant::now()));
        match ferrite_platform::dragout::drag_files(self.hwnd, &paths) {
            Ok(ferrite_platform::dragout::DragEffect::Move) => self.refresh(self.active),
            Ok(_) => {}
            Err(e) => self.notify(&format!("Arrastrar: {e}"), true),
        }
        if let Some((_, at)) = &mut self.drag_source {
            *at = Instant::now(); // el evento de soltar llega en el frame siguiente
        }
    }

    /// Mantiene la vista previa en el archivo bajo el cursor. El texto se lee en otro
    /// hilo: una unidad de red lenta no congela la ventana.
    pub fn sync_preview(&mut self) {
        if !self.cfg.show_preview {
            self.preview = Preview::default();
            return;
        }
        let t = &self.tabs[self.active];
        let current = t.cursor.and_then(|c| t.view.get(c)).map(|&i| &t.entries[i as usize]).filter(|e| !e.is_dir);
        let path = current.map(|e| e.path_in(&t.path));
        if path == self.preview.path {
            return;
        }
        let text_file = current.is_some_and(|e| is_text_ext(&e.ext));
        self.preview = Preview { path: path.clone(), text: None };
        if let (true, Some(p)) = (text_file, path) {
            let tx = self.task_tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let text = read_text(&p);
                let _ = tx.send(Task::Preview { path: p, text });
                wake();
            });
        }
    }
}

fn read_text(p: &Path) -> Result<String, String> {
    use std::io::Read;
    let f = std::fs::File::open(ferrite_core::listing::long_path(p)).map_err(|e| ferrite_core::listing::describe(&e))?;
    let mut buf = Vec::with_capacity(PREVIEW_BYTES);
    f.take(PREVIEW_BYTES as u64).read_to_end(&mut buf).map_err(|e| ferrite_core::listing::describe(&e))?;
    let mut text = if buf.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = buf[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else if buf.iter().take(4096).filter(|&&b| b == 0).count() > 8 {
        return Err("Archivo binario".into());
    } else {
        String::from_utf8_lossy(buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&buf)).into_owned()
    };
    if buf.len() == PREVIEW_BYTES {
        text.push_str("\n…");
    }
    Ok(text)
}

fn child_name(parent: &Path, child: &Path) -> Option<String> {
    if child.parent().is_some_and(|p| eq_path(p, parent)) {
        child.file_name().map(|n| n.to_string_lossy().into_owned())
    } else {
        None
    }
}

/// "C:" → "C:\" (sin la barra, Windows usa el directorio actual de esa unidad).
pub fn normalize(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.len() == 2 && s.ends_with(':') {
        return PathBuf::from(format!("{s}\\"));
    }
    p.to_path_buf()
}

/// Ruta escrita a mano: comillas, `%VARIABLES%`, `~` y rutas relativas.
pub fn parse_typed_path(text: &str, current: &Path) -> PathBuf {
    let mut s = text.trim().trim_matches('"').to_string();
    while let Some(start) = s.find('%') {
        let Some(len) = s[start + 1..].find('%') else { break };
        let name = &s[start + 1..start + 1 + len];
        match std::env::var(name) {
            Ok(v) => s.replace_range(start..start + len + 2, &v),
            Err(_) => break,
        }
    }
    if let Some(rest) = s.strip_prefix('~') {
        if let Ok(home) = std::env::var("USERPROFILE") {
            s = format!("{home}{rest}");
        }
    }
    let p = PathBuf::from(&s);
    if p.has_root() || s.contains(':') { normalize(&p) } else { current.join(p) }
}

/// Avisa cuando cambian las letras de unidad (USB conectado, unidad de red montada).
fn spawn_drive_poller(initial: Vec<char>, wake: Waker) -> Receiver<Vec<Drive>> {
    let (tx, rx) = unbounded();
    let _ = std::thread::Builder::new().name("ferrite-drives".into()).spawn(move || {
        let mut last = initial;
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            let now = drives::list();
            let letters: Vec<char> = now.iter().map(|d| d.letter).collect();
            if letters != last {
                last = letters;
                if tx.send(now).is_err() {
                    return;
                }
                wake();
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rutas_escritas() {
        let cur = Path::new("C:\\Users\\x");
        assert_eq!(parse_typed_path("d:", cur), PathBuf::from("d:\\"));
        assert_eq!(parse_typed_path("\"C:\\Windows\"", cur), PathBuf::from("C:\\Windows"));
        assert_eq!(parse_typed_path("Documentos", cur), PathBuf::from("C:\\Users\\x\\Documentos"));
        unsafe { std::env::set_var("FERRITE_T", "E:\\datos") };
        assert_eq!(parse_typed_path("%FERRITE_T%\\a", cur), PathBuf::from("E:\\datos\\a"));
    }
}
pub use crate::extras::is_media;
