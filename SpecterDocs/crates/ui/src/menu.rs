//! Menú propio del clic derecho: rápido, corto y con las acciones de siempre.
//! «Más opciones» abre el menú clásico de Windows (también Mayús + clic derecho).
use std::collections::HashSet;

use eframe::egui::{self, Button, Frame, Id, Key, Order, RichText, Ui};
use ferrite_core::SortKey;
use ferrite_platform::protocol::Request;
use ferrite_platform::{allow_foreground, cursor_pos};

use crate::app::FerriteApp;
use crate::config::ViewMode;
use crate::glyphs as g;
use crate::theme::icon;

pub struct QuickMenu {
    pos: egui::Pos2,
    screen: (i32, i32),
    background: bool,
    tab: u64,
    opened: u64,
    /// Submenú «Nuevo» desplegado.
    new_open: bool,
}

/// Selección con recuadro (arrastrar desde una zona vacía).
pub struct Band {
    pub tab: u64,
    pub start: egui::Pos2,
    pub base: HashSet<u32>,
    pub hit: HashSet<u32>,
}

#[derive(Clone, Copy)]
enum Act {
    Open,
    OpenNewTab,
    OpenOther,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    Delete,
    CopyOther,
    MoveOther,
    Terminal,
    Properties,
    More,
    NewFolder,
    ToggleView,
    Sort(SortKey),
    ToggleHidden,
    Refresh,
    SelectAll,
    Undo,
    Pin,
    Unpin,
    NewMenu,
    NewFile(usize),
    Zip,
    Unzip,
    OpenWith,
    QuickLook,
}

enum Item {
    Sep,
    Do(&'static str, &'static str, &'static str, Act),
    /// Elemento del submenú «Nuevo» (sangrado).
    Sub(String, String, Act),
    Note(&'static str),
    SortRow,
}

impl FerriteApp {
    pub fn is_pinned(&self, p: &std::path::Path) -> bool {
        self.cfg.pins.iter().any(|q| crate::tab::eq_path(q, p))
    }

    pub fn pin(&mut self, p: std::path::PathBuf) {
        if !self.is_pinned(&p) {
            self.cfg.pins.push(p);
            self.notify("Anclada en Acceso rápido", false);
        }
    }

    pub fn unpin(&mut self, p: &std::path::Path) {
        self.cfg.pins.retain(|q| !crate::tab::eq_path(q, p));
    }

    pub fn open_quick_menu(&mut self, ctx: &egui::Context, background: bool) {
        let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        self.quick_menu = Some(QuickMenu { pos, screen: cursor_pos(), background, tab: self.tabs[self.active].id, opened: self.frames, new_open: false });
        if background {
            self.load_new_kinds();
        }
    }

    pub fn show_properties(&mut self, background: bool) {
        let t = &self.tabs[self.active];
        let items = if background { Vec::new() } else { t.selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect() };
        let req = Request::Properties { owner: self.hwnd, folder: t.path.to_string_lossy().into_owned(), items };
        self.ops_host.warm_up();
        allow_foreground(self.ops_host.pid());
        if let Err(e) = self.ops_host.send(&req) {
            self.notify(&format!("Propiedades no disponibles: {e}"), true);
        }
    }

    /// Dibuja el menú si está abierto. Devuelve true si sigue abierto.
    pub fn quick_menu_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(m) = self.quick_menu.as_ref() else { return false };
        let Some(ti) = self.tabs.iter().position(|t| t.id == m.tab) else {
            self.quick_menu = None;
            return false;
        };
        let (pos, background, opened, new_open) = (m.pos, m.background, m.opened, m.new_open);
        let t = &self.tabs[ti];
        let sel: Vec<&ferrite_core::Entry> = t.view.iter().filter(|i| t.selected.contains(i)).map(|&i| &t.entries[i as usize]).collect();
        let one_dir = sel.len() == 1 && sel[0].is_dir;
        let dual = self.cfg.dual;
        let thumbs = self.view_for(&t.path) == ViewMode::Thumbnails;
        let hidden = self.cfg.show_hidden;
        let sort = self.sort_for(&t.path);
        let pin_target = if background { Some(t.path.clone()) } else if one_dir { Some(sel[0].path_in(&t.path)) } else { None };
        let pinned = pin_target.as_ref().is_some_and(|p| self.is_pinned(p));

        let mut items = Vec::new();
        if background {
            items.push(Item::Do(g::NEW_FOLDER, "Nueva carpeta", "Ctrl+Mayús+N", Act::NewFolder));
            items.push(Item::Do(if new_open { g::CHEVRON_DOWN } else { g::CHEVRON }, "Nuevo", "", Act::NewMenu));
            if new_open {
                match &self.new_kinds {
                    Some(kinds) => {
                        for (i, k) in kinds.iter().enumerate() {
                            items.push(Item::Sub(k.name.clone(), k.ext.clone(), Act::NewFile(i)));
                        }
                    }
                    None => items.push(Item::Note("Cargando tipos…")),
                }
            }
            items.push(Item::Do(g::PASTE, "Pegar", "Ctrl+V", Act::Paste));
            if self.can_undo() {
                items.push(Item::Do(g::UNDO, "Deshacer", "Ctrl+Z", Act::Undo));
            }
            items.push(Item::Sep);
            items.push(if thumbs { Item::Do(g::LIST, "Ver como lista", "Ctrl+Mayús+6", Act::ToggleView) } else { Item::Do(g::GRID, "Ver como miniaturas", "Ctrl+Mayús+2", Act::ToggleView) });
            items.push(Item::SortRow);
            items.push(Item::Do(g::VIEW, if hidden { "Ocultar archivos ocultos" } else { "Mostrar archivos ocultos" }, "Ctrl+H", Act::ToggleHidden));
            items.push(Item::Do(g::REFRESH, "Actualizar", "F5", Act::Refresh));
            items.push(Item::Sep);
            items.push(Item::Do(g::ADD, "Seleccionar todo", "Ctrl+A", Act::SelectAll));
            items.push(Item::Do(g::COPY, "Copiar ruta de la carpeta", "", Act::CopyPath));
            items.push(Item::Do(g::CHEVRON, "Abrir terminal aquí", "", Act::Terminal));
        } else {
            let n = sel.len();
            items.push(Item::Do(g::FOLDER, if n > 1 { "Abrir todos" } else { "Abrir" }, "Intro", Act::Open));
            let one_file = n == 1 && !sel[0].is_dir;
            if one_file && crate::app::is_media(&sel[0].name) {
                items.push(Item::Do(g::PICTURES, "Vista rápida en Visor", "Espacio", Act::QuickLook));
            }
            if one_file {
                items.push(Item::Do(g::VIEW, "Abrir con…", "", Act::OpenWith));
            }
            if one_dir {
                items.push(Item::Do(g::ADD, "Abrir en pestaña nueva", "Clic central", Act::OpenNewTab));
                items.push(Item::Do(g::DUAL, "Abrir en el otro panel", "", Act::OpenOther));
            }
            items.push(Item::Sep);
            items.push(Item::Do(g::CUT, "Cortar", "Ctrl+X", Act::Cut));
            items.push(Item::Do(g::COPY, "Copiar", "Ctrl+C", Act::Copy));
            items.push(Item::Do(g::COPY, if n > 1 { "Copiar rutas" } else { "Copiar ruta" }, "", Act::CopyPath));
            items.push(Item::Sep);
            if n == 1 {
                items.push(Item::Do(g::RENAME, "Cambiar nombre", "F2", Act::Rename));
            }
            items.push(Item::Do(g::DELETE, "Eliminar", "Supr", Act::Delete));
            items.push(Item::Sep);
            if n == 1 && !sel[0].is_dir && sel[0].name.to_lowercase().ends_with(".zip") {
                items.push(Item::Do(g::FOLDER, "Extraer aquí", "", Act::Unzip));
            }
            items.push(Item::Do(g::DOCUMENT, "Comprimir en ZIP", "", Act::Zip));
            if dual {
                items.push(Item::Sep);
                items.push(Item::Do(g::COPY, "Copiar al otro panel", "F7", Act::CopyOther));
                items.push(Item::Do(g::CUT, "Mover al otro panel", "Mayús+F7", Act::MoveOther));
            }
            if one_dir {
                items.push(Item::Do(g::CHEVRON, "Abrir terminal aquí", "", Act::Terminal));
            }
        }
        if pin_target.is_some() {
            items.push(Item::Sep);
            items.push(if pinned {
                Item::Do(g::UNPIN, "Quitar de Acceso rápido", "", Act::Unpin)
            } else if background {
                Item::Do(g::PIN, "Anclar esta carpeta a Acceso rápido", "", Act::Pin)
            } else {
                Item::Do(g::PIN, "Anclar a Acceso rápido", "", Act::Pin)
            });
        }
        items.push(Item::Sep);
        items.push(Item::Do(g::DOCUMENT, "Propiedades", "Alt+Intro", Act::Properties));
        items.push(Item::Do(g::VIEW, "Más opciones de Windows", "Mayús+clic der.", Act::More));

        let mut chosen = None;
        let area = egui::Area::new(Id::unique("quick-menu")).order(Order::Foreground).fixed_pos(pos).constrain(true).show(ctx, |ui| {
            Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(250.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for it in &items {
                    match it {
                        Item::Sep => {
                            ui.separator();
                        }
                        Item::Do(glyph, label, shortcut, act) => {
                            if entry(ui, glyph, label, shortcut).clicked() {
                                chosen = Some(*act);
                            }
                        }
                        Item::Sub(label, ext, act) => {
                            let w = ui.available_width();
                            let b = Button::new((RichText::new("      "), RichText::new(label.as_str()))).shortcut_text(RichText::new(ext.as_str()).weak().size(11.0)).frame(false).min_size(egui::vec2(w, 24.0));
                            if ui.add(b).clicked() {
                                chosen = Some(*act);
                            }
                        }
                        Item::Note(t) => {
                            ui.label(RichText::new(format!("      {t}")).weak());
                        }
                        Item::SortRow => {
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                ui.label(icon(g::SORT_DOWN, 13.0));
                                ui.label("Ordenar:");
                                for (k, name) in [(SortKey::Name, "Nombre"), (SortKey::Modified, "Fecha"), (SortKey::Type, "Tipo"), (SortKey::Size, "Tamaño")] {
                                    if ui.selectable_label(sort.key == k, name).on_hover_text("Se recuerda para esta carpeta").clicked() {
                                        chosen = Some(Act::Sort(k));
                                    }
                                }
                            });
                        }
                    }
                }
            });
        });

        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if let Some(Act::NewMenu) = chosen {
            if let Some(m) = self.quick_menu.as_mut() {
                m.new_open = !m.new_open;
            }
            return true;
        }
        if chosen.is_some() || esc || (outside && self.frames > opened) {
            let screen = self.quick_menu.take().map(|m| m.screen).unwrap_or_default();
            if let Some(a) = chosen {
                self.active = ti;
                self.run_menu_act(ctx, a, background, screen);
            }
            return false;
        }
        true
    }

    fn run_menu_act(&mut self, ctx: &egui::Context, a: Act, background: bool, screen: (i32, i32)) {
        let cur = self.tabs[self.active].path.clone();
        let sel = self.tabs[self.active].selected_paths();
        let target = if background { cur.clone() } else { sel.first().cloned().unwrap_or_else(|| cur.clone()) };
        match a {
            Act::Open => self.open_selected(),
            Act::OpenNewTab => self.new_tab(target, true),
            Act::OpenOther => {
                if !self.cfg.dual {
                    self.toggle_dual();
                }
                if let Some(o) = self.other_index() {
                    self.navigate(o, target, true);
                }
            }
            Act::Cut => self.copy_selection(true),
            Act::Copy => self.copy_selection(false),
            Act::Paste => self.paste(),
            Act::CopyPath => {
                let text = if background { cur.display().to_string() } else { sel.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\r\n") };
                ctx.copy_text(text);
                self.notify(if sel.len() > 1 && !background { "Rutas copiadas" } else { "Ruta copiada" }, false);
            }
            Act::Rename => self.start_rename(),
            Act::Delete => self.delete_selection(false),
            Act::CopyOther => self.transfer_to_other(false),
            Act::MoveOther => self.transfer_to_other(true),
            Act::Terminal => {
                if let Err(e) = crate::palette::open_terminal(&target) {
                    self.notify(&format!("No se pudo abrir la terminal: {e}"), true);
                }
            }
            Act::Properties => self.show_properties(background),
            Act::More => self.context_menu_at(background, false, screen),
            Act::NewFolder => self.new_folder(),
            Act::ToggleView => {
                let v = if self.cur_view() == ViewMode::Thumbnails { ViewMode::Details } else { ViewMode::Thumbnails };
                self.set_view(v);
            }
            Act::Sort(k) => self.set_sort(k),
            Act::ToggleHidden => self.toggle_hidden(),
            Act::Refresh => self.refresh(self.active),
            Act::SelectAll => self.tabs[self.active].select_all(),
            Act::Undo => self.undo_last(),
            Act::Pin => self.pin(target),
            Act::Unpin => self.unpin(&target),
            Act::NewMenu => {}
            Act::NewFile(i) => self.new_file(i),
            Act::Zip => self.zip_selection(),
            Act::Unzip => self.unzip(target),
            Act::OpenWith => self.open_with(target),
            Act::QuickLook => self.quick_look(),
        }
    }
}

fn entry(ui: &mut Ui, glyph: &str, label: &str, shortcut: &str) -> egui::Response {
    let w = ui.available_width();
    ui.add(
        Button::new((icon(glyph, 13.0), RichText::new(label)))
            .shortcut_text(RichText::new(shortcut).weak().size(11.0))
            .frame(false)
            .min_size(egui::vec2(w, 26.0)),
    )
}
