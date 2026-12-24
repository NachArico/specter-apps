//! Dibujo de la ventana y manejo de teclado/ratón.
use std::path::PathBuf;

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Id, Key, Label, Layout, Margin, Modifiers, RichText, Sense, TextEdit, Ui,
    load::SizedTexture,
};
use egui_extras::{Column, TableBuilder};
use ferrite_core::format::{human_size, human_time};
use ferrite_core::{Entry, SortKey};
use ferrite_platform::drives::DriveKind;
use ferrite_platform::keyhook::{self, ClipKey};
use ferrite_platform::known::Known;

use crate::app::{FerriteApp, is_text_ext};
use crate::config::ViewMode;
use crate::thumbs::wants_thumb;
use crate::glyphs as g;
use crate::icons::IconReq;
use crate::tab::{Rename, Tab, eq_path};
use crate::theme::icon;

const ROW_H: f32 = 24.0;
const CELL_W: f32 = 116.0;
const CELL_H: f32 = 136.0;
const THUMB: f32 = 96.0;

enum RowAction {
    Click { pos: usize, ctrl: bool, shift: bool },
    Open { pos: usize, new_tab: bool },
    Menu { pos: usize },
    RenameDone { commit: bool },
    Drag { pos: usize },
    Band { start: egui::Pos2, ctrl: bool },
}

impl FerriteApp {
    pub fn draw(&mut self, ui: &mut Ui) {
        self.handle_keyboard(ui.ctx());
        self.sync_panes();
        self.handle_drops(ui.ctx());
        self.sync_preview();
        let mut text_focused = false;

        egui::Panel::top("tabs").frame(Frame::new().inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 0 }).fill(ui.visuals().extreme_bg_color)).show(ui, |ui| {
            self.tab_strip(ui);
        });
        egui::Panel::top("toolbar").frame(Frame::new().inner_margin(Margin::symmetric(8, 6)).fill(ui.visuals().panel_fill)).show(ui, |ui| {
            text_focused |= self.toolbar(ui);
        });
        egui::Panel::top("commands").frame(Frame::new().inner_margin(Margin::symmetric(8, 2)).fill(ui.visuals().panel_fill)).show(ui, |ui| {
            self.command_bar(ui);
        });
        egui::Panel::bottom("status").frame(Frame::new().inner_margin(Margin::symmetric(10, 4)).fill(ui.visuals().panel_fill)).show(ui, |ui| {
            self.status_bar(ui);
        });
        let side = egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(self.cfg.sidebar_width)
            .min_size(150.0)
            .max_size(420.0)
            .frame(Frame::new().inner_margin(Margin::symmetric(6, 8)).fill(ui.visuals().panel_fill))
            .show(ui, |ui| self.sidebar(ui));
        self.cfg.sidebar_width = side.response.rect.width().round();
        if self.cfg.show_preview {
            let pv = egui::Panel::right("preview")
                .resizable(true)
                .default_size(self.cfg.preview_width)
                .min_size(200.0)
                .max_size(900.0)
                .frame(Frame::new().inner_margin(Margin::symmetric(12, 10)).fill(ui.visuals().panel_fill))
                .show(ui, |ui| self.preview_panel(ui));
            self.cfg.preview_width = pv.response.rect.width().round();
        }

        egui::CentralPanel::default().frame(Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(Margin::symmetric(4, 2))).show(ui, |ui| {
            if self.bin.is_some() {
                self.pane_rects = [ui.max_rect(), egui::Rect::NOTHING];
                self.bin_ui(ui);
            } else if self.cfg.dual {
                text_focused |= self.dual(ui);
            } else {
                self.pane_rects = [ui.max_rect(), egui::Rect::NOTHING];
                text_focused |= self.central(ui);
            }
        });
        text_focused |= self.palette_ui(ui.ctx());
        text_focused |= self.quick_menu_ui(ui.ctx());
        self.text_focused = text_focused;
        self.frames += 1;
    }

    // ───────────────────────────── teclado ─────────────────────────────

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        let clip = keyhook::take();
        let ctrl = Modifiers::COMMAND;
        let alt = Modifiers::ALT;
        let shift = Modifiers::SHIFT;
        let none = Modifiers::NONE;
        let k = |m: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(m, key));
        if self.quick_menu.is_some() {
            return;
        }
        if self.bin.is_some() {
            // En la papelera solo vale volver; sus teclas las lee su propia vista.
            if k(alt, Key::ArrowLeft) || k(none, Key::Backspace) || k(none, Key::Escape) || ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1)) {
                self.bin = None;
            }
            return;
        }

        // Globales (funcionan aunque haya un campo de texto con el foco).
        if k(ctrl, Key::T) {
            let p = self.tabs[self.active].path.clone();
            self.new_tab(p, true);
        }
        if k(ctrl, Key::W) {
            self.close_tab(self.active);
        }
        if k(ctrl | shift, Key::Tab) {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        } else if k(ctrl, Key::Tab) {
            self.active = (self.active + 1) % self.tabs.len();
        }
        if k(ctrl, Key::L) || k(alt, Key::D) || k(none, Key::F4) {
            self.address_edit = Some(self.tabs[self.active].path.to_string_lossy().into_owned());
            self.focus_address = true;
        }
        if k(ctrl, Key::F) {
            self.focus_filter = true;
        }
        if k(none, Key::F5) {
            self.refresh(self.active);
        }
        if k(alt, Key::ArrowLeft) || ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1)) {
            self.back();
        }
        if k(alt, Key::ArrowRight) || ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra2)) {
            self.forward();
        }
        if k(alt, Key::ArrowUp) {
            self.up();
        }
        if k(ctrl, Key::H) {
            self.toggle_hidden();
        }
        if k(ctrl | shift, Key::N) {
            self.new_folder();
        }
        if k(ctrl, Key::P) || k(ctrl | shift, Key::P) {
            self.open_palette();
        }
        if k(ctrl | shift, Key::D) {
            self.toggle_dual();
        }
        if k(none, Key::F6) {
            self.switch_pane();
        }
        if k(alt, Key::P) {
            self.cfg.show_preview = !self.cfg.show_preview;
        }
        if k(ctrl | shift, Key::Num2) {
            self.set_view(ViewMode::Thumbnails);
        }
        if k(ctrl | shift, Key::Num6) {
            self.set_view(ViewMode::Details);
        }

        if self.text_focused {
            return; // el resto son atajos de la lista
        }
        match clip {
            Some(ClipKey::Copy) => self.copy_selection(false),
            Some(ClipKey::Cut) => self.copy_selection(true),
            Some(ClipKey::Paste) => self.paste(),
            Some(ClipKey::DeletePermanent) => self.delete_selection(true),
            None => {}
        }
        if k(none, Key::Delete) {
            self.delete_selection(false);
        }
        if k(none, Key::F2) {
            self.start_rename();
        }
        if k(shift, Key::F7) {
            self.transfer_to_other(true);
        } else if k(none, Key::F7) {
            self.transfer_to_other(false);
        }
        if k(none, Key::Backspace) {
            self.back();
        }
        if k(alt, Key::Enter) {
            let background = self.tabs[self.active].selected.is_empty();
            self.show_properties(background);
        }
        if k(none, Key::Enter) {
            self.open_selected();
        }
        if k(ctrl, Key::Z) {
            self.undo_last();
        }
        if k(ctrl, Key::A) {
            self.tabs[self.active].select_all();
        }
        if k(shift, Key::F10) {
            self.context_menu(false, false);
        }
        if k(none, Key::Escape) {
            let t = &mut self.tabs[self.active];
            if !t.filter.is_empty() {
                self.set_filter(String::new());
            } else {
                t.selected.clear();
            }
        }
        let grid = self.cur_view() == ViewMode::Thumbnails;
        let (step, page) = if grid {
            let cols = self.grid_cols.max(1) as isize;
            (cols, cols * ((self.grid_scroll.1 / CELL_H) as isize).max(1))
        } else {
            (1, (ctx.content_rect().height() / ROW_H).max(1.0) as isize - 4)
        };
        let mut moves = vec![(Key::ArrowDown, step), (Key::ArrowUp, -step), (Key::PageDown, page), (Key::PageUp, -page), (Key::Home, isize::MIN / 2), (Key::End, isize::MAX / 2)];
        if grid {
            moves.extend([(Key::ArrowRight, 1), (Key::ArrowLeft, -1)]);
        }
        let mods = ctx.input(|i| i.modifiers);
        for (key, delta) in moves {
            if ctx.input_mut(|i| i.consume_key(mods, key)) {
                self.tabs[self.active].move_cursor(delta, mods.shift, mods.command);
            }
        }
        if mods.command && ctx.input_mut(|i| i.consume_key(mods, Key::Space)) {
            let t = &mut self.tabs[self.active];
            if let Some(c) = t.cursor {
                t.toggle(c);
            }
        }
        // Espacio (sin filtro escrito): vista rápida en Visor.
        if !mods.any() && self.tabs[self.active].filter.is_empty() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space)) {
            self.quick_look();
        }
        // Escribir filtra: el texto va al cuadro de búsqueda.
        let typed: String = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.alt {
                return String::new();
            }
            i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.as_str()) } else { None }).collect()
        });
        let typed = if self.tabs[self.active].filter.is_empty() { typed.trim_start().to_string() } else { typed };
        if !typed.is_empty() {
            let f = format!("{}{}", self.tabs[self.active].filter, typed);
            self.set_filter(f);
            self.focus_filter = true;
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let (files, shift): (Vec<PathBuf>, bool) = ctx.input(|i| (i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect(), i.modifiers.shift));
        if files.is_empty() {
            return;
        }
        // Durante un arrastre OLE la UI no recibe la posición del ratón: se pregunta al sistema.
        let mut target = None;
        if let (Some(o), Some(win)) = (self.other_index(), ctx.input(|i| i.viewport().inner_rect)) {
            let (x, y) = ferrite_platform::cursor_pos();
            let ppp = ctx.pixels_per_point();
            let p = egui::pos2(x as f32 / ppp, y as f32 / ppp) - win.min.to_vec2();
            if self.pane_rects[1 - self.focus_pane].contains(p) {
                target = Some(o);
            }
        }
        self.drop_files(files, shift, target);
    }

    // ───────────────────────────── pestañas ─────────────────────────────

    fn tab_strip(&mut self, ui: &mut Ui) {
        let mut activate = None;
        let mut close = None;
        let mut swap = None;
        let mut detach = None;
        let mut dup = None;
        let mut close_others = None;
        let n = self.tabs.len();
        let h = 34.0;
        let avail = ui.available_width() - 44.0;
        let w = (avail / n as f32).clamp(96.0, 230.0);
        let vis = ui.visuals().clone();
        let (strip, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
        let painter = ui.painter().clone();
        let icon_font = egui::FontId::new(13.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into()));
        let pointer_x = ui.input(|i| i.pointer.latest_pos().map(|p| p.x));

        let mut hovered_tab = None;
        let rects: Vec<egui::Rect> = (0..n).map(|i| egui::Rect::from_min_size(strip.min + egui::vec2(i as f32 * w, 0.0), egui::vec2(w, h))).collect();
        for (i, t) in self.tabs.iter().enumerate() {
            let rect = rects[i];
            let id = Id::unique(("tab", t.id));
            let resp = ui.interact(rect, id, Sense::click_and_drag());
            let active = i == self.active;
            let hovered = resp.hovered() || resp.dragged();
            if hovered {
                hovered_tab = Some(i);
            }
            let in_other = self.cfg.dual && t.id == self.other_tab && !active;

            // Fondo: la activa se funde con la barra de herramientas; las demás solo al pasar.
            if active {
                painter.rect_filled(rect.shrink2(egui::vec2(1.0, 0.0)), CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, vis.panel_fill);
            } else if hovered {
                painter.rect_filled(egui::Rect::from_min_max(rect.min + egui::vec2(3.0, 4.0), rect.max - egui::vec2(3.0, 3.0)), 6, vis.widgets.hovered.weak_bg_fill);
            }
            if in_other {
                painter.hline(rect.x_range().shrink(12.0), rect.bottom() - 2.0, egui::Stroke::new(2.0, self.pal.accent.gamma_multiply(0.7)));
            }

            // Icono (o indicador de carga), título y cerrar.
            let cy = rect.center().y;
            let x = rect.left() + 12.0;
            if t.loading && !t.refreshing {
                ui.put(egui::Rect::from_center_size(egui::pos2(x + 6.0, cy), egui::vec2(12.0, 12.0)), egui::Spinner::new().size(12.0));
            } else {
                painter.text(egui::pos2(x, cy), egui::Align2::LEFT_CENTER, if t.search.is_some() { g::SEARCH } else { g::FOLDER }, icon_font.clone(), self.pal.folder);
            }
            let show_close = n > 1 && (active || hovered);
            let title_w = (rect.right() - 32.0 - (x + 20.0)).max(10.0);
            let color = if active { vis.strong_text_color() } else { vis.text_color().gamma_multiply(0.85) };
            let mut job = egui::text::LayoutJob::single_section(t.title(), egui::TextFormat { font_id: egui::FontId::proportional(13.0), color, ..Default::default() });
            job.wrap = egui::text::TextWrapping { max_width: title_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(x + 20.0, cy - galley.size().y / 2.0), galley, color);

            let mut close_hit = false;
            if show_close {
                let cr = egui::Rect::from_center_size(egui::pos2(rect.right() - 17.0, cy), egui::vec2(20.0, 20.0));
                let c = ui.interact(cr, id.with("close"), Sense::click()).on_hover_text("Cerrar (Ctrl+W)");
                if c.hovered() {
                    painter.circle_filled(cr.center(), 10.0, vis.widgets.active.weak_bg_fill);
                }
                painter.text(cr.center(), egui::Align2::CENTER_CENTER, g::CLOSE, egui::FontId::new(9.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), vis.text_color());
                if c.clicked() {
                    close = Some(i);
                    close_hit = true;
                }
            }

            if resp.clicked() && !close_hit {
                activate = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            if resp.drag_started() {
                activate = Some(i);
            }
            // Arrastrar en la fila reordena; sacarla de la fila la separa en otra ventana.
            let pointer = ui.input(|i| i.pointer.latest_pos());
            let outside = pointer.is_some_and(|p| p.y > strip.bottom() + 28.0 || p.y < strip.top() - 28.0);
            if resp.dragged() {
                if outside && n > 1 {
                    if let Some(p) = pointer {
                        let ghost = egui::Rect::from_min_size(p - egui::vec2(w * 0.4, 14.0), egui::vec2(w.min(200.0), 30.0));
                        let fp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("tab-ghost")));
                        fp.rect(ghost, 8, vis.panel_fill, egui::Stroke::new(1.0, self.pal.accent), egui::StrokeKind::Inside);
                        fp.text(ghost.left_center() + egui::vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, g::FOLDER, icon_font.clone(), self.pal.folder);
                        fp.text(ghost.left_center() + egui::vec2(30.0, 0.0), egui::Align2::LEFT_CENTER, t.title(), egui::FontId::proportional(13.0), vis.strong_text_color());
                        fp.text(ghost.center_bottom() + egui::vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, "Suelta para abrir en otra ventana", egui::FontId::proportional(11.0), vis.text_color());
                    }
                } else if let Some(px) = pointer_x {
                    if px > rect.right() + w * 0.1 && i + 1 < n {
                        swap = Some((i, i + 1));
                    } else if px < rect.left() - w * 0.1 && i > 0 {
                        swap = Some((i, i - 1));
                    }
                }
            }
            if resp.drag_stopped() && outside && n > 1 {
                detach = Some(i);
            }
            resp.context_menu(|ui| {
                if ui.button("Abrir en una ventana nueva").clicked() {
                    detach = Some(i);
                    ui.close();
                }
                if ui.button("Duplicar pestaña").clicked() {
                    dup = Some(i);
                    ui.close();
                }
                ui.separator();
                if ui.add_enabled(n > 1, Button::new("Cerrar otras pestañas")).clicked() {
                    close_others = Some(i);
                    ui.close();
                }
                if ui.add_enabled(n > 1, Button::new("Cerrar")).clicked() {
                    close = Some(i);
                    ui.close();
                }
            });
            if resp.hovered() && !resp.dragged() {
                resp.on_hover_text(format!("{}\nArrastra fuera de la barra para abrirla en otra ventana", t.path.display()));
            }
        }
        // Separadores finos entre pestañas que no están activas ni bajo el ratón.
        for i in 0..n.saturating_sub(1) {
            let quiet = |j: usize| j != self.active && Some(j) != hovered_tab;
            if quiet(i) && quiet(i + 1) {
                let x = rects[i].right();
                painter.vline(x, egui::Rangef::new(strip.top() + 10.0, strip.bottom() - 9.0), egui::Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color));
            }
        }

        let plus = egui::Rect::from_center_size(egui::pos2(strip.left() + n as f32 * w + 20.0, strip.center().y), egui::vec2(28.0, 28.0));
        let pr = ui.interact(plus, Id::unique("tab-add"), Sense::click()).on_hover_text("Nueva pestaña (Ctrl+T)");
        if pr.hovered() {
            painter.circle_filled(plus.center(), 14.0, vis.widgets.hovered.weak_bg_fill);
        }
        painter.text(plus.center(), egui::Align2::CENTER_CENTER, g::ADD, egui::FontId::new(12.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), vis.text_color());
        let add = pr.clicked();

        if let Some(i) = activate {
            self.active = i;
        }
        if let Some((a, b)) = swap {
            self.tabs.swap(a, b);
            if self.active == a {
                self.active = b;
            } else if self.active == b {
                self.active = a;
            }
        }
        if let Some(i) = detach {
            self.detach_tab(i);
        } else if let Some(i) = close {
            self.close_tab(i);
        }
        if let Some(i) = dup {
            let p = self.tabs[i].path.clone();
            self.new_tab(p, true);
        }
        if let Some(keep) = close_others {
            let id = self.tabs[keep].id;
            while self.tabs.len() > 1 {
                match self.tabs.iter().position(|t| t.id != id) {
                    Some(j) => self.close_tab(j),
                    None => break,
                }
            }
        }
        if add {
            let p = self.tabs[self.active].path.clone();
            self.new_tab(p, true);
        }
    }

    // ───────────────────────────── barra de herramientas ─────────────────────────────

    fn toolbar(&mut self, ui: &mut Ui) -> bool {
        let mut focused = false;
        ui.horizontal(|ui| {
            let t = &self.tabs[self.active];
            let (can_back, can_fwd, can_up) = (t.history.can_back(), t.history.can_forward(), t.path.parent().is_some());
            ui.spacing_mut().item_spacing.x = 2.0;
            let nav = |ui: &mut Ui, enabled: bool, glyph: &str, tip: &str| icon_button(ui, glyph, enabled, tip);
            if nav(ui, can_back, g::BACK, "Atrás (Alt+←)") {
                self.back();
            }
            if nav(ui, can_fwd, g::FORWARD, "Adelante (Alt+→)") {
                self.forward();
            }
            if nav(ui, can_up, g::UP, "Subir (Alt+↑)") {
                self.up();
            }
            if nav(ui, true, g::REFRESH, "Actualizar (F5)") {
                self.refresh(self.active);
            }
            ui.add_space(6.0);
            let search_w = 260.0_f32.min(ui.available_width() * 0.35);
            let addr_w = (ui.available_width() - search_w - 8.0).max(120.0);
            focused |= self.address_bar(ui, addr_w);
            focused |= self.search_box(ui, search_w);
        });
        focused
    }

    fn address_bar(&mut self, ui: &mut Ui, width: f32) -> bool {
        let height = 30.0;
        let mut focused = false;
        if let Some(mut text) = self.address_edit.take() {
            let id = Id::unique("address");
            let out = TextEdit::singleline(&mut text).id(id).desired_width(width).min_size(egui::vec2(width, height)).show(ui);
            if self.focus_address {
                self.focus_address = false;
                out.response.request_focus();
                select_text(ui.ctx(), id, 0, text.chars().count());
            }
            focused = out.response.has_focus();
            if out.response.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.open_typed_path(&text);
                }
            } else {
                self.address_edit = Some(text);
            }
            return focused;
        }

        let path = self.tabs[self.active].path.clone();
        let mut go: Option<PathBuf> = None;
        let mut edit = false;
        let (rect, bg) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
        ui.painter().rect_filled(rect, 6, ui.visuals().extreme_bg_color);
        if bg.clicked() {
            edit = true;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(6.0, 2.0))).layout(Layout::left_to_right(Align::Center)));
        egui::ScrollArea::horizontal().stick_to_right(true).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut child, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let crumbs: Vec<PathBuf> = path.ancestors().map(|p| p.to_path_buf()).collect::<Vec<_>>().into_iter().rev().collect();
                for (n, c) in crumbs.iter().enumerate() {
                    if n > 0 {
                        ui.label(icon(g::CHEVRON, 9.0).weak());
                    }
                    let label = c.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| c.to_string_lossy().trim_end_matches('\\').to_string());
                    if ui.add(Button::new(label).frame(false)).clicked() {
                        go = Some(c.clone());
                    }
                }
            });
        });
        if edit {
            self.address_edit = Some(path.to_string_lossy().into_owned());
            self.focus_address = true;
        }
        if let Some(p) = go {
            if !eq_path(&p, &path) {
                self.navigate(self.active, p, true);
            }
        }
        focused
    }

    fn search_box(&mut self, ui: &mut Ui, width: f32) -> bool {
        let t = &self.tabs[self.active];
        let mut text = t.filter.clone();
        let searching = t.search.clone();
        let local_empty = t.view.is_empty() && !t.loading;
        let hint = format!("Filtrar en {} (Intro: buscar en subcarpetas)", t.title());
        let width = if text.is_empty() { width } else { width - 34.0 };
        let id = Id::unique(("filter", t.id));
        let out = TextEdit::singleline(&mut text)
            .id(id)
            .hint_text(RichText::new(hint).weak())
            .desired_width(width)
            .min_size(egui::vec2(width, 30.0))
            
            .show(ui);
        if self.focus_filter {
            self.focus_filter = false;
            out.response.request_focus();
            let n = text.chars().count();
            select_text(ui.ctx(), id, n, n);
        }
        let focused = out.response.has_focus();
        if focused {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                text.clear();
                out.response.surrender_focus();
            } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                out.response.surrender_focus();
            }
        }
        // Botón de buscar en subcarpetas, justo a la derecha del cuadro.
        let mut search_now = false;
        if !text.is_empty() {
            let tip = if searching.is_some() { "Repetir la búsqueda en subcarpetas (Intro)" } else { "Buscar en esta carpeta y sus subcarpetas (Intro)" };
            if ui.add(Button::new(icon(g::SEARCH, 14.0)).min_size(egui::vec2(30.0, 30.0))).on_hover_text(tip).clicked() {
                search_now = true;
            }
        }
        if out.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let changed = searching.as_deref().is_some_and(|q| q != text.trim());
            self.set_filter(text.clone());
            // Intro busca en subcarpetas si aquí no hay nada o si cambió el texto buscado.
            if !text.trim().is_empty() && (changed || (searching.is_none() && local_empty)) {
                self.start_search();
            } else {
                self.open_selected();
            }
            return false;
        }
        self.set_filter(text);
        if search_now {
            self.start_search();
        }
        focused
    }

    fn command_bar(&mut self, ui: &mut Ui) {
        let accent = self.pal.accent;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let has_sel = !self.tabs[self.active].selected.is_empty();
            let cmd = |ui: &mut Ui, enabled: bool, glyph: &str, text: &str, tip: &str| tool_button(ui, glyph, text, enabled, false, accent, tip);
            if cmd(ui, true, g::NEW_FOLDER, "Nueva carpeta", "Ctrl+Mayús+N") {
                self.new_folder();
            }
            bar_sep(ui);
            if cmd(ui, has_sel, g::CUT, "", "Cortar (Ctrl+X)") {
                self.copy_selection(true);
            }
            if cmd(ui, has_sel, g::COPY, "", "Copiar (Ctrl+C)") {
                self.copy_selection(false);
            }
            if cmd(ui, true, g::PASTE, "", "Pegar (Ctrl+V)") {
                self.paste();
            }
            if cmd(ui, has_sel, g::RENAME, "", "Cambiar nombre (F2)") {
                self.start_rename();
            }
            if cmd(ui, has_sel, g::DELETE, "", "Eliminar (Supr = papelera · Mayús+Supr = definitivo)") {
                let shift = ui.input(|i| i.modifiers.shift);
                self.delete_selection(shift);
            }
            if cmd(ui, self.can_undo(), g::UNDO, "", "Deshacer (Ctrl+Z)") {
                self.undo_last();
            }
            bar_sep(ui);
            if cmd(ui, true, g::FOLDER, "Ir a…", "Carpetas frecuentes y comandos (Ctrl+P)") {
                self.open_palette();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let toggle = |ui: &mut Ui, on: bool, glyph: &str, text: &str, tip: &str| tool_button(ui, glyph, text, true, on, accent, tip);
                if toggle(ui, self.cfg.show_hidden, g::VIEW, "Ocultos", "Mostrar archivos ocultos (Ctrl+H)") {
                    self.toggle_hidden();
                }
                if toggle(ui, self.cfg.dual, g::DUAL, "Doble panel", "Dos carpetas lado a lado (Ctrl+Mayús+D) · F6 cambia de panel · F7 copia y Mayús+F7 mueve al otro") {
                    self.toggle_dual();
                }
                if toggle(ui, self.cfg.show_preview, g::PREVIEW, "Vista previa", "Panel de vista previa (Alt+P)") {
                    self.cfg.show_preview = !self.cfg.show_preview;
                }
                bar_sep(ui);
                // Selector de vista: dos botones, el activo resaltado.
                let grid = self.cur_view() == ViewMode::Thumbnails;
                if toggle(ui, grid, g::GRID, "", "Miniaturas (Ctrl+Mayús+2) · se recuerda para esta carpeta") {
                    self.set_view(ViewMode::Thumbnails);
                }
                if toggle(ui, !grid, g::LIST, "", "Detalles (Ctrl+Mayús+6) · se recuerda para esta carpeta") {
                    self.set_view(ViewMode::Details);
                }
            });
        });
    }

    // ───────────────────────────── barra lateral ─────────────────────────────

    fn sidebar(&mut self, ui: &mut Ui) {
        let current = self.tabs[self.active].path.clone();
        let mut go: Option<(PathBuf, bool)> = None;
        let mut open_bin = false;
        let accent = self.pal.accent;
        let in_bin = self.bin.is_some();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if section(ui, "Acceso rápido", &mut self.side_collapsed[0]) {
                for (k, p) in &self.known {
                    // Colores propios por carpeta, como en Windows 11: se reconocen de un vistazo.
                    let (glyph, color) = match k {
                        Known::Profile => (g::HOME, accent),
                        Known::Desktop => (g::DESKTOP, Color32::from_rgb(0x4C, 0xA8, 0xF0)),
                        Known::Downloads => (g::DOWNLOADS, Color32::from_rgb(0x5C, 0xC4, 0x6E)),
                        Known::Documents => (g::DOCUMENTS, Color32::from_rgb(0x8A, 0xA8, 0xD8)),
                        Known::Pictures => (g::PICTURES, Color32::from_rgb(0x3D, 0xC2, 0xB6)),
                        Known::Music => (g::MUSIC, Color32::from_rgb(0xF0, 0x8A, 0x4B)),
                        Known::Videos => (g::VIDEOS, Color32::from_rgb(0xB3, 0x82, 0xF2)),
                        Known::RoamingAppData => (g::FOLDER, self.pal.folder),
                    };
                    let r = side_item(ui, !in_bin && eq_path(p, &current), glyph, color, k.label(), None, accent);
                    if r.clicked() || r.middle_clicked() {
                        go = Some((p.clone(), r.middle_clicked()));
                    }
                }
                let r = side_item(ui, in_bin, g::DELETE, ui.visuals().text_color(), "Papelera", None, accent);
                if r.clicked() {
                    open_bin = true;
                }
            }
            if !self.cfg.pins.is_empty() {
                ui.add_space(6.0);
                let mut unpin = None;
                if section(ui, "Ancladas", &mut self.side_collapsed[1]) {
                    for p in &self.cfg.pins {
                        let label = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
                        let r = side_item(ui, !in_bin && eq_path(p, &current), g::FOLDER, self.pal.folder, &label, None, accent).on_hover_text(p.display().to_string());
                        if r.clicked() || r.middle_clicked() {
                            go = Some((p.clone(), r.middle_clicked()));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Quitar de Acceso rápido").clicked() {
                                unpin = Some(p.clone());
                                ui.close();
                            }
                            if ui.button("Abrir en pestaña nueva").clicked() {
                                go = Some((p.clone(), true));
                                ui.close();
                            }
                        });
                    }
                }
                if let Some(p) = unpin {
                    self.unpin(&p);
                }
            }
            ui.add_space(6.0);
            if section(ui, "Este equipo", &mut self.side_collapsed[2]) {
                for d in &self.drives {
                    let info = self.drive_info.get(&d.letter);
                    let label = match info {
                        Some(i) if !i.label.is_empty() => format!("{} ({}:)", i.label, d.letter),
                        _ => format!("{} ({}:)", kind_label(d.kind), d.letter),
                    };
                    let usage = info.filter(|i| i.total > 0).map(|i| (1.0 - i.free as f32 / i.total as f32, format!("{} libres de {}", human_size(i.free), human_size(i.total))));
                    let glyph = match d.kind {
                        DriveKind::Removable => g::USB,
                        DriveKind::Network => g::NETWORK,
                        DriveKind::Optical => g::DISC,
                        _ => g::DRIVE,
                    };
                    let r = side_item(ui, !in_bin && eq_path(&d.root, &current), glyph, ui.visuals().text_color(), &label, usage, accent);
                    if r.clicked() || r.middle_clicked() {
                        go = Some((d.root.clone(), r.middle_clicked()));
                    }
                }
            }
        });
        if open_bin {
            self.open_bin();
        }
        if let Some((p, new_tab)) = go {
            if new_tab {
                self.new_tab(p, false);
            } else {
                self.navigate(self.active, p, true);
            }
        }
    }

    // ───────────────────────────── lista central ─────────────────────────────

    fn central(&mut self, ui: &mut Ui) -> bool {
        let hovering_files = ui.input(|i| !i.raw.hovered_files.is_empty());
        let full = ui.max_rect();
        // Fondo clicable *antes* de la tabla: las filas quedan encima y reciben sus clics.
        let idx = self.active;
        let bg = ui.interact(full, Id::unique(("list-bg", self.tabs[idx].id)), Sense::click_and_drag());
        let mut item_rects: Vec<(u32, egui::Rect)> = Vec::new();

        let (error, empty, loading) = {
            let t = &self.tabs[idx];
            (t.error.clone(), t.view.is_empty(), t.loading)
        };
        if let Some(err) = error {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.label(icon(g::FOLDER, 40.0).weak());
                ui.label(RichText::new(err).size(15.0));
                if ui.button("Reintentar").clicked() {
                    self.refresh(idx);
                }
            });
            return false;
        }

        let mut actions = Vec::new();
        let mut rename_focus = false;
        let sort = self.cur_sort();
        let mut sort_clicked = None;
        if self.cur_view() == ViewMode::Thumbnails {
            self.grid(ui, &mut actions, &mut rename_focus, &mut item_rects);
        } else {
            let FerriteApp { tabs, icons, pal, cut_paths, .. } = self;
            let t = &mut tabs[idx];
            let mut rename = t.rename.take();
            let scroll_to = t.scroll_to_cursor.then_some(t.cursor).flatten();
            t.scroll_to_cursor = false;
            let tab: &Tab = t;

            let mut table = TableBuilder::new(ui)
                .id_salt(("table", tab.id))
                .striped(false)
                .resizable(true)
                .sense(Sense::click_and_drag())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::remainder().at_least(220.0).clip(true))
                .column(Column::initial(140.0).at_least(80.0).clip(true))
                .column(Column::initial(170.0).at_least(80.0).clip(true))
                .column(Column::initial(95.0).at_least(60.0).clip(true))
                .min_scrolled_height(0.0)
                .max_scroll_height(f32::INFINITY)
                .auto_shrink([false, false]);
            if let Some(row) = scroll_to {
                table = table.scroll_to_row(row, None);
            }
            table
                .header(26.0, |mut h| {
                    for (label, key) in [("Nombre", SortKey::Name), ("Fecha de modificación", SortKey::Modified), ("Tipo", SortKey::Type), ("Tamaño", SortKey::Size)] {
                        h.col(|ui| {
                            let arrow = if sort.key == key { if sort.descending { g::SORT_DOWN } else { g::SORT_UP } } else { "" };
                            let r = ui.add(Button::new(RichText::new(label).weak()).right_text(icon(arrow, 9.0)).frame(false));
                            if r.clicked() {
                                sort_clicked = Some(key);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(ROW_H, tab.view.len(), |mut row| {
                        let pos = row.index();
                        let i = tab.view[pos];
                        let e = &tab.entries[i as usize];
                        row.set_selected(tab.selected.contains(&i));
                        let dim = e.is_hidden() || (!cut_paths.is_empty() && cut_paths.contains(&e.path_in(&tab.path)));
                        let mut check_rect = egui::Rect::NOTHING;
                        let mut text_right = f32::INFINITY;
                        row.col(|ui| {
                            ui.add_space(2.0);
                            check_rect = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover()).0;
                            ui.add_space(2.0);
                            match icons.get(IconReq::for_entry(e, &tab.path)) {
                                Some(tex) => {
                                    let img = egui::Image::new(SizedTexture::new(tex, egui::vec2(16.0, 16.0)));
                                    ui.add(if dim { img.tint(Color32::from_white_alpha(120)) } else { img });
                                }
                                None => {
                                    let (glyph, color) = if e.is_dir { (g::FOLDER, pal.folder) } else { (g::DOCUMENT, ui.visuals().weak_text_color()) };
                                    ui.label(icon(glyph, 15.0).color(color));
                                }
                            }
                            match rename.as_mut().filter(|r| r.entry == i) {
                                Some(r) => {
                                    if let Some(done) = rename_cell(ui, r, e, tab.id) {
                                        actions.push(RowAction::RenameDone { commit: done });
                                    } else {
                                        rename_focus = true;
                                    }
                                }
                                None => {
                                    let text = if dim { RichText::new(&e.name).weak() } else { RichText::new(&e.name) };
                                    text_right = ui.add(Label::new(text).truncate()).rect.right();
                                }
                            }
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(human_time(e.modified)).weak());
                        });
                        row.col(|ui| {
                            let ty = icons.type_name(e, &tab.path).map(str::to_string).unwrap_or_else(|| fallback_type(e));
                            ui.add(Label::new(RichText::new(ty).weak()).truncate());
                        });
                        row.col(|ui| {
                            if !e.is_dir {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(human_size(e.size)).weak());
                                });
                            }
                        });
                        let r = row.response();
                        item_rects.push((i, r.rect));
                        let selected = tab.selected.contains(&i);
                        if r.hovered() || (selected && tab.selected.len() > 1) {
                            paint_check(&egui::Painter::new(r.ctx.clone(), r.layer_id, r.rect), check_rect, selected, pal.accent);
                        }
                        let m = r.ctx.input(|i| i.modifiers);
                        let press = r.ctx.input(|i| i.pointer.press_origin());
                        let on_check = press.is_some_and(|p| check_rect.expand(3.0).contains(p));
                        if r.drag_started_by(egui::PointerButton::Primary) && rename.is_none() {
                            // Arrastrar desde la parte vacía de la fila selecciona con recuadro.
                            match press {
                                Some(p) if p.x > text_right + 12.0 => actions.push(RowAction::Band { start: p, ctrl: m.command }),
                                _ => actions.push(RowAction::Drag { pos }),
                            }
                        } else if r.clicked() && on_check {
                            actions.push(RowAction::Click { pos, ctrl: true, shift: false });
                        } else if r.double_clicked() {
                            actions.push(RowAction::Open { pos, new_tab: false });
                        } else if r.clicked() {
                            actions.push(RowAction::Click { pos, ctrl: m.command, shift: m.shift });
                        } else if r.middle_clicked() {
                            actions.push(RowAction::Open { pos, new_tab: true });
                        } else if r.secondary_clicked() {
                            actions.push(RowAction::Menu { pos });
                        }
                    });
                });
            tabs[idx].rename = rename;
        }
        if let Some(k) = sort_clicked {
            self.set_sort(k);
        }

        let row_hit = !actions.is_empty();
        for a in actions {
            match a {
                RowAction::Click { pos, ctrl, shift } => {
                    let t = &mut self.tabs[idx];
                    if shift {
                        t.select_range(pos, ctrl);
                    } else if ctrl {
                        t.toggle(pos);
                    } else {
                        t.select_only(pos);
                    }
                }
                RowAction::Open { pos, new_tab } => {
                    self.tabs[idx].select_only(pos);
                    self.open_at(pos, new_tab);
                }
                RowAction::Menu { pos } => {
                    let t = &mut self.tabs[idx];
                    if !t.view.get(pos).is_some_and(|i| t.selected.contains(i)) {
                        t.select_only(pos);
                    }
                    // Mayús: directamente el menú completo de Windows.
                    if ui.input(|i| i.modifiers.shift) {
                        self.context_menu(false, true);
                    } else {
                        self.open_quick_menu(ui.ctx(), false);
                    }
                }
                RowAction::Band { start, ctrl } => self.start_band(idx, start, ctrl),
                RowAction::Drag { pos } => {
                    let t = &mut self.tabs[idx];
                    if !t.view.get(pos).is_some_and(|i| t.selected.contains(i)) {
                        t.select_only(pos);
                    }
                    self.drag_out();
                }
                RowAction::RenameDone { commit } => {
                    if commit {
                        self.commit_rename();
                    } else {
                        self.tabs[idx].rename = None;
                    }
                }
            }
        }
        if !row_hit {
            if bg.secondary_clicked() {
                self.tabs[idx].selected.clear();
                if ui.input(|i| i.modifiers.shift) {
                    self.context_menu(true, true);
                } else {
                    self.open_quick_menu(ui.ctx(), true);
                }
            } else if bg.drag_started_by(egui::PointerButton::Primary) {
                if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                    let ctrl = ui.input(|i| i.modifiers.command);
                    self.start_band(idx, p, ctrl);
                }
            } else if bg.clicked() {
                self.tabs[idx].selected.clear();
            }
        }

        self.update_band(ui, idx, &item_rects);

        if empty && !loading {
            let filter = self.tabs[idx].filter.clone();
            let msg = if self.tabs[idx].search.is_some() {
                format!("No hay nada llamado «{filter}» en esta carpeta ni en sus subcarpetas.")
            } else if filter.is_empty() {
                "Esta carpeta está vacía.".to_string()
            } else {
                format!("Ningún elemento coincide con «{filter}» aquí. Pulsa Intro para buscar en las subcarpetas.")
            };
            ui.put(egui::Rect::from_center_size(full.center(), egui::vec2(full.width(), 40.0)), Label::new(RichText::new(msg).weak()));
        }
        if hovering_files {
            let p = ui.painter();
            p.rect_filled(full.shrink(6.0), 10, self.pal.accent.gamma_multiply(0.15));
            p.text(full.center(), egui::Align2::CENTER_CENTER, "Suelta para copiar aquí (Mayús = mover)", egui::FontId::proportional(18.0), ui.visuals().strong_text_color());
        }
        rename_focus
    }

    /// Dos paneles: cada uno se dibuja con el código de siempre, haciendo que su
    /// pestaña sea la activa mientras se dibuja.
    fn dual(&mut self, ui: &mut Ui) -> bool {
        let full = ui.max_rect();
        let gap = 6.0;
        let half = (full.width() - gap) / 2.0;
        let rects = [
            egui::Rect::from_min_size(full.min, egui::vec2(half, full.height())),
            egui::Rect::from_min_size(egui::pos2(full.min.x + half + gap, full.min.y), egui::vec2(half, full.height())),
        ];
        self.pane_rects = rects;
        // Un clic en el panel sin foco le pasa el foco antes de dibujar, para que ese
        // mismo clic ya actúe sobre él.
        let other = 1 - self.focus_pane;
        let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if pressed.is_some_and(|p| rects[other].contains(p)) {
            self.switch_pane();
        }
        let sep = full.center().x;
        ui.painter().vline(sep, full.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);

        let mut focused = false;
        let mut focus_idx = self.active;
        for p in 0..2 {
            let idx = if p == self.focus_pane { focus_idx } else { match self.other_index() { Some(o) => o, None => continue } };
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rects[p]).id_salt(("pane", p)));
            // Cabecera del panel: carpeta y, en el que tiene el foco, una línea de acento.
            let is_focus = p == self.focus_pane;
            let title = self.tabs[idx].path.display().to_string();
            let head = child.horizontal(|ui| {
                ui.add_space(6.0);
                let text = RichText::new(title).size(12.0);
                ui.add(Label::new(if is_focus { text.strong() } else { text.weak() }).truncate());
            });
            let line = head.response.rect.bottom() + 2.0;
            let stroke = if is_focus { egui::Stroke::new(2.0, self.pal.accent) } else { egui::Stroke::new(1.0, child.visuals().widgets.noninteractive.bg_stroke.color) };
            child.painter().hline(rects[p].x_range(), line, stroke);
            child.add_space(6.0);

            self.active = idx;
            let before = (self.tabs[idx].cursor, self.tabs[idx].selected.len(), self.tabs[idx].path.clone());
            let f = self.central(&mut child);
            if is_focus {
                focused = f;
                focus_idx = self.active; // p. ej. abrió una carpeta en pestaña nueva
                self.active = focus_idx;
            } else {
                self.active = focus_idx;
                // Seleccionar o abrir algo en el panel sin foco (teclado accesible, lector
                // de pantalla...) también le da el foco.
                let t = &self.tabs[idx];
                if (t.cursor, t.selected.len(), t.path.clone()) != before {
                    self.switch_pane();
                    focus_idx = self.active;
                }
            }
        }
        // Lo que se dibujó en el panel sin foco puede haber cambiado de pestaña activa
        // (abrir una carpeta en pestaña nueva...): se respeta.
        focused
    }

    fn grid(&mut self, ui: &mut Ui, actions: &mut Vec<RowAction>, rename_focus: &mut bool, item_rects: &mut Vec<(u32, egui::Rect)>) {
        let idx = self.active;
        let ppp = ui.ctx().pixels_per_point();
        let thumb_px = ((THUMB * ppp / 32.0).ceil() * 32.0) as u32;
        let cols = ((ui.available_width() / CELL_W).floor() as usize).max(1);
        self.grid_cols = cols;
        let (prev_off, prev_h) = self.grid_scroll;
        let FerriteApp { tabs, icons, thumbs, pal, cut_paths, .. } = self;
        let t = &mut tabs[idx];
        let mut rename = t.rename.take();
        let scroll_to = t.scroll_to_cursor.then_some(t.cursor).flatten();
        t.scroll_to_cursor = false;
        let tab: &Tab = t;
        let n = tab.view.len();
        let rows = n.div_ceil(cols);

        let mut area = egui::ScrollArea::vertical().id_salt(("grid", tab.id)).auto_shrink([false, false]);
        if let Some(c) = scroll_to {
            let top = (c / cols) as f32 * CELL_H;
            if top < prev_off {
                area = area.vertical_scroll_offset(top);
            } else if top + CELL_H > prev_off + prev_h {
                area = area.vertical_scroll_offset(top + CELL_H - prev_h);
            }
        }
        let out = area.show_rows(ui, CELL_H, rows, |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for c in 0..cols {
                        let pos = r * cols + c;
                        if pos >= n {
                            break;
                        }
                        let i = tab.view[pos];
                        let e = &tab.entries[i as usize];
                        let path = e.path_in(&tab.path);
                        let selected = tab.selected.contains(&i);
                        let dim = e.is_hidden() || (!cut_paths.is_empty() && cut_paths.contains(&path));
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(CELL_W, CELL_H), Sense::click_and_drag());
                        item_rects.push((i, rect.shrink(3.0)));
                        let check_rect = egui::Rect::from_min_size(rect.min + egui::vec2(7.0, 7.0), egui::vec2(18.0, 18.0));
                        let vis = ui.visuals();
                        let cell = rect.shrink(3.0);
                        if selected {
                            ui.painter().rect_filled(cell, 6, vis.selection.bg_fill);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(cell, 6, vis.widgets.hovered.weak_bg_fill);
                        }
                        let tint = if dim { Color32::from_white_alpha(120) } else { Color32::WHITE };
                        let img_box = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 8.0 + THUMB / 2.0), egui::vec2(THUMB, THUMB));
                        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        let thumb = (!e.is_dir && wants_thumb(&e.ext)).then(|| thumbs.get(&path, e.modified, thumb_px)).flatten();
                        if let Some((tex, size)) = thumb {
                            // Encajar en la caja sin ampliar más allá de los píxeles reales.
                            let scale = (THUMB / size.x).min(THUMB / size.y).min(1.0 / ppp);
                            let fitted = egui::Rect::from_center_size(img_box.center(), size * scale);
                            ui.painter().image(tex, fitted, uv, tint);
                        } else if let Some(tex) = icons.get(IconReq::for_entry(e, &tab.path)) {
                            ui.painter().image(tex, egui::Rect::from_center_size(img_box.center(), egui::vec2(48.0, 48.0)), uv, tint);
                        } else {
                            let (glyph, color) = if e.is_dir { (g::FOLDER, pal.folder) } else { (g::DOCUMENT, vis.weak_text_color()) };
                            ui.painter().text(img_box.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(44.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), color);
                        }
                        let name_rect = egui::Rect::from_min_max(egui::pos2(rect.left() + 5.0, img_box.bottom() + 4.0), egui::pos2(rect.right() - 5.0, rect.bottom() - 4.0));
                        match rename.as_mut().filter(|r| r.entry == i) {
                            Some(rn) => {
                                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(name_rect));
                                if let Some(done) = rename_cell(&mut child, rn, e, tab.id) {
                                    actions.push(RowAction::RenameDone { commit: done });
                                } else {
                                    *rename_focus = true;
                                }
                            }
                            None => {
                                let color = if dim { vis.weak_text_color() } else { vis.text_color() };
                                let mut job = egui::text::LayoutJob::single_section(e.name.clone(), egui::TextFormat { font_id: egui::FontId::proportional(13.0), color, ..Default::default() });
                                job.wrap = egui::text::TextWrapping { max_width: name_rect.width(), max_rows: 2, break_anywhere: true, overflow_character: Some('…') };
                                job.halign = Align::Center;
                                let galley = ui.painter().layout_job(job);
                                ui.painter().galley(egui::pos2(name_rect.center().x, name_rect.top()), galley, color);
                            }
                        }
                        if resp.hovered() || (selected && tab.selected.len() > 1) {
                            paint_check(ui.painter(), check_rect, selected, pal.accent);
                        }
                        let m = ui.input(|i| i.modifiers);
                        let on_check = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| check_rect.expand(3.0).contains(p));
                        if resp.drag_started_by(egui::PointerButton::Primary) && rename.is_none() {
                            actions.push(RowAction::Drag { pos });
                        } else if resp.clicked() && on_check {
                            actions.push(RowAction::Click { pos, ctrl: true, shift: false });
                        } else if resp.double_clicked() {
                            actions.push(RowAction::Open { pos, new_tab: false });
                        } else if resp.clicked() {
                            actions.push(RowAction::Click { pos, ctrl: m.command, shift: m.shift });
                        } else if resp.middle_clicked() {
                            actions.push(RowAction::Open { pos, new_tab: true });
                        } else if resp.secondary_clicked() {
                            actions.push(RowAction::Menu { pos });
                        }
                        if resp.hovered() {
                            resp.on_hover_text(&e.name);
                        }
                    }
                });
            }
        });
        self.grid_scroll = (out.state.clamped_offset().y, out.inner_rect.height());
        self.tabs[idx].rename = rename;
    }

    fn preview_panel(&mut self, ui: &mut Ui) {
        let t = &self.tabs[self.active];
        let Some(e) = t.cursor.and_then(|c| t.view.get(c)).map(|&i| t.entries[i as usize].clone()) else {
            ui.centered_and_justified(|ui| ui.label(RichText::new("Selecciona un archivo para verlo aquí.").weak()));
            return;
        };
        let dir = t.path.clone();
        let path = e.path_in(&dir);
        ui.add(Label::new(RichText::new(&e.name).strong().size(15.0)).wrap());
        let ty = self.icons.type_name(&e, &dir).map(str::to_string).unwrap_or_else(|| fallback_type(&e));
        let meta = if e.is_dir { ty } else { format!("{ty} · {}", human_size(e.size)) };
        ui.label(RichText::new(meta).weak());
        ui.label(RichText::new(format!("Modificado: {}", human_time(e.modified))).weak());
        ui.separator();

        let big_icon = |ui: &mut Ui, icons: &mut crate::icons::IconCache, note: Option<&str>| {
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                if let Some(tex) = icons.get(IconReq::for_entry(&e, &dir)) {
                    ui.add(egui::Image::new(SizedTexture::new(tex, egui::vec2(64.0, 64.0))));
                }
                if let Some(n) = note {
                    ui.label(RichText::new(n).weak());
                }
            });
        };
        if e.is_dir {
            big_icon(ui, &mut self.icons, None);
        } else if is_text_ext(&e.ext) {
            match &self.preview.text {
                None => {
                    ui.spinner();
                }
                Some(Ok(text)) => {
                    egui::ScrollArea::both().id_salt("preview-text").auto_shrink([false, false]).show(ui, |ui| {
                        ui.add(Label::new(RichText::new(text.as_str()).monospace().size(12.0)).extend());
                    });
                }
                Some(Err(err)) => big_icon(ui, &mut self.icons, Some(err)),
            }
        } else {
            let ppp = ui.ctx().pixels_per_point();
            let want = ui.available_width() * ppp;
            let px = if want <= 256.0 { 256 } else if want <= 512.0 { 512 } else { 1024 };
            match self.thumbs.get(&path, e.modified, px) {
                Some((tex, size)) => {
                    let max = egui::vec2(ui.available_width(), ui.available_height() * 0.8);
                    let scale = (max.x / size.x).min(max.y / size.y).min(1.0 / ppp);
                    ui.vertical_centered(|ui| ui.add(egui::Image::new(SizedTexture::new(tex, size * scale))));
                }
                None if self.thumbs.is_failed(&path, e.modified, px) => big_icon(ui, &mut self.icons, Some("Sin vista previa")),
                None => {
                    ui.vertical_centered(|ui| ui.spinner());
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let t = &self.tabs[self.active];
            match &t.search {
                Some(q) if t.loading => {
                    ui.spinner();
                    ui.label(format!("Buscando «{q}» en subcarpetas… {} encontrados", t.view.len()));
                }
                Some(q) => {
                    let more = if t.search_limited { " (límite alcanzado: afina la búsqueda)" } else { "" };
                    ui.label(format!("{} resultados de «{q}» en subcarpetas{more}", t.view.len()));
                }
                None => {
                    ui.label(format!("{} elementos", t.view.len()));
                }
            }
            if !t.selected.is_empty() {
                let size: u64 = t.selected.iter().filter_map(|&i| t.entries.get(i as usize)).filter(|e| !e.is_dir).map(|e| e.size).sum();
                ui.separator();
                ui.label(format!("{} seleccionados", t.selected.len()));
                if size > 0 {
                    ui.label(RichText::new(human_size(size)).weak());
                }
            }
            if t.loading {
                ui.separator();
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new("Cargando…").weak());
            }
            for desc in self.ops.values() {
                ui.separator();
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new(desc).weak());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(ms) = t.list_ms {
                    ui.label(RichText::new(format!("{ms} ms")).small().weak()).on_hover_text("Tiempo de listado de la carpeta");
                }
                if let Some(toast) = &self.toast {
                    let color = if toast.error { Color32::from_rgb(0xE8, 0x5C, 0x5C) } else { ui.visuals().text_color() };
                    ui.add(Label::new(RichText::new(&toast.text).color(color)).truncate());
                }
            });
        });
    }
}

/// Cabecera de sección plegable de la barra lateral. Devuelve si está abierta.
fn section(ui: &mut Ui, title: &str, collapsed: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::click());
    let v = ui.visuals();
    let color = if r.hovered() { v.text_color() } else { v.weak_text_color() };
    let chevron = if *collapsed { g::CHEVRON } else { g::CHEVRON_DOWN };
    ui.painter().text(egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::CENTER_CENTER, chevron, egui::FontId::new(8.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), color);
    ui.painter().text(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(12.0), color);
    if r.on_hover_text(if *collapsed { "Mostrar" } else { "Ocultar" }).clicked() {
        *collapsed = !*collapsed;
    }
    !*collapsed
}

fn side_item(ui: &mut Ui, selected: bool, glyph: &str, glyph_color: Color32, label: &str, usage: Option<(f32, String)>, accent: Color32) -> egui::Response {
    let h = if usage.is_some() { 50.0 } else { 32.0 };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
    let v = ui.visuals().clone();
    let p = ui.painter();
    let body = rect.shrink2(egui::vec2(2.0, 1.0));
    if selected {
        p.rect_filled(body, 7, accent.gamma_multiply(if r.hovered() { 0.28 } else { 0.2 }));
        let pill = egui::Rect::from_center_size(egui::pos2(body.left() + 2.0, rect.top() + 16.0), egui::vec2(3.0, 16.0));
        p.rect_filled(pill, 2, accent);
    } else if r.hovered() {
        let fill = if r.is_pointer_button_down_on() { v.widgets.active.weak_bg_fill } else { v.widgets.hovered.weak_bg_fill };
        p.rect_filled(body, 7, fill);
    }
    let cy = rect.top() + 16.0;
    p.text(egui::pos2(rect.left() + 20.0, cy), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(15.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), glyph_color);
    let tx = rect.left() + 38.0;
    let color = if selected { v.strong_text_color() } else { v.text_color() };
    let mut job = egui::text::LayoutJob::single_section(label.to_string(), egui::TextFormat { font_id: egui::FontId::proportional(13.0), color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: (rect.right() - 8.0 - tx).max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = p.layout_job(job);
    p.galley(egui::pos2(tx, cy - galley.size().y / 2.0), galley, color);

    if let Some((frac, tip)) = usage {
        // Barra fina de uso y, debajo, el espacio libre en letra pequeña.
        let x1 = rect.right() - 10.0;
        let frac = frac.clamp(0.0, 1.0);
        let track = egui::Rect::from_min_max(egui::pos2(tx, rect.top() + 28.0), egui::pos2(x1, rect.top() + 31.0));
        let fill = if frac > 0.9 {
            Color32::from_rgb(0xE0, 0x4F, 0x4F)
        } else if frac > 0.75 {
            Color32::from_rgb(0xE8, 0xA3, 0x3D)
        } else {
            accent
        };
        p.rect_filled(track, 2, v.widgets.noninteractive.bg_stroke.color);
        p.rect_filled(egui::Rect::from_min_max(track.min, egui::pos2(tx + (x1 - tx) * frac, track.max.y)), 2, fill);
        let g = p.layout_no_wrap(tip.clone(), egui::FontId::proportional(11.0), v.weak_text_color());
        p.galley(egui::pos2(tx, rect.top() + 34.0), g, v.weak_text_color());
        return r.on_hover_text(format!("{tip} · {:.0} % usado", frac * 100.0));
    }
    r
}

fn kind_label(k: DriveKind) -> &'static str {
    match k {
        DriveKind::Fixed => "Disco local",
        DriveKind::Removable => "Unidad extraíble",
        DriveKind::Network => "Unidad de red",
        DriveKind::Optical => "Unidad de CD/DVD",
        DriveKind::Ram => "Disco RAM",
        DriveKind::Unknown => "Unidad",
    }
}

fn fallback_type(e: &Entry) -> String {
    if e.is_dir {
        "Carpeta de archivos".into()
    } else if e.ext.is_empty() {
        "Archivo".into()
    } else {
        format!("Archivo {}", e.ext.to_uppercase())
    }
}

/// Edición en línea del nombre. `Some(true)` = confirmar, `Some(false)` = cancelar.
fn rename_cell(ui: &mut Ui, r: &mut Rename, e: &Entry, tab: u64) -> Option<bool> {
    let id = Id::unique(("rename", tab));
    let out = TextEdit::singleline(&mut r.text).id(id).desired_width(f32::INFINITY).margin(Margin::symmetric(4, 1)).show(ui);
    if !r.started {
        r.started = true;
        out.response.request_focus();
        // Como el Explorador: se selecciona el nombre sin la extensión.
        select_text(ui.ctx(), id, 0, e.stem_chars());
        return None;
    }
    if out.response.lost_focus() {
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        return Some(!cancel);
    }
    None
}

fn select_text(ctx: &egui::Context, id: Id, from: usize, to: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    state.store(ctx, id);
}

/// Casilla de selección (al pasar el ratón o con varios elementos marcados).
fn paint_check(p: &egui::Painter, r: egui::Rect, checked: bool, accent: Color32) {
    if checked {
        p.rect_filled(r, 4, accent);
        let c = r.center();
        let pts = vec![c + egui::vec2(-4.5, 0.0), c + egui::vec2(-1.5, 3.5), c + egui::vec2(4.5, -3.5)];
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.8, Color32::WHITE)));
    } else {
        p.rect_filled(r, 4, Color32::from_black_alpha(90));
        p.rect_stroke(r, 4, egui::Stroke::new(1.2, Color32::from_gray(170)), egui::StrokeKind::Inside);
    }
}

impl FerriteApp {
    fn start_band(&mut self, idx: usize, start: egui::Pos2, ctrl: bool) {
        let t = &mut self.tabs[idx];
        let base = if ctrl { t.selected.clone() } else { Default::default() };
        if !ctrl {
            t.selected.clear();
        }
        self.band = Some(crate::menu::Band { tab: t.id, start, base, hit: Default::default() });
    }

    /// Mientras se arrastra: selecciona lo que toca el recuadro y lo dibuja.
    fn update_band(&mut self, ui: &Ui, idx: usize, rects: &[(u32, egui::Rect)]) {
        let tab_id = self.tabs[idx].id;
        let Some(b) = self.band.as_mut().filter(|b| b.tab == tab_id) else { return };
        let (down, pos) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
        if !down {
            self.band = None;
            return;
        }
        let Some(pos) = pos else { return };
        let band = egui::Rect::from_two_pos(b.start, pos);
        for (i, r) in rects {
            if band.intersects(*r) {
                b.hit.insert(*i);
            } else {
                b.hit.remove(i);
            }
        }
        let t = &mut self.tabs[idx];
        t.selected = b.base.union(&b.hit).copied().collect();
        if let Some(last) = rects.iter().rev().find(|(i, _)| b.hit.contains(i)).map(|(i, _)| *i) {
            t.cursor = t.view.iter().position(|&v| v == last);
        }
        let p = ui.painter();
        p.rect(band, 2, self.pal.accent.gamma_multiply(0.18), egui::Stroke::new(1.0, self.pal.accent), egui::StrokeKind::Inside);
        ui.ctx().request_repaint();
    }
}

/// Botón redondo de solo icono (navegación).
fn icon_button(ui: &mut Ui, glyph: &str, enabled: bool, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(34.0, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let v = ui.visuals();
    if enabled && r.hovered() {
        let fill = if r.is_pointer_button_down_on() { v.widgets.active.weak_bg_fill } else { v.widgets.hovered.weak_bg_fill };
        ui.painter().rect_filled(rect.shrink(1.0), 8, fill);
    }
    let color = if enabled { v.text_color() } else { v.weak_text_color().gamma_multiply(0.45) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(14.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), color);
    let clicked = enabled && r.clicked();
    r.on_hover_text(tip);
    clicked
}

/// Botón de la barra de comandos: icono y texto opcional, fondo al pasar el ratón
/// y resaltado con el color de acento cuando está activado (`on`).
fn tool_button(ui: &mut Ui, glyph: &str, text: &str, enabled: bool, on: bool, accent: Color32, tip: &str) -> bool {
    let v = ui.visuals().clone();
    let font = egui::FontId::proportional(13.0);
    let text_color = if !enabled { v.weak_text_color().gamma_multiply(0.45) } else if on { v.strong_text_color() } else { v.text_color() };
    let galley = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.to_string(), font, text_color));
    let w = 32.0 + galley.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(w, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if on {
        p.rect_filled(rect.shrink2(egui::vec2(0.0, 1.0)), 7, accent.gamma_multiply(if r.hovered() { 0.32 } else { 0.22 }));
    } else if enabled && r.hovered() {
        let fill = if r.is_pointer_button_down_on() { v.widgets.active.weak_bg_fill } else { v.widgets.hovered.weak_bg_fill };
        p.rect_filled(rect.shrink2(egui::vec2(0.0, 1.0)), 7, fill);
    }
    let icon_color = if !enabled { text_color } else if on { accent } else { v.text_color() };
    p.text(egui::pos2(rect.left() + 16.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, egui::FontId::new(14.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), icon_color);
    if let Some(g) = galley {
        p.galley(egui::pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, text_color);
    }
    let clicked = enabled && r.clicked();
    r.on_hover_text(tip);
    clicked
}

/// Separador vertical fino entre grupos de botones.
fn bar_sep(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(13.0, 30.0), Sense::hover());
    ui.painter().vline(rect.center().x, egui::Rangef::new(rect.top() + 7.0, rect.bottom() - 7.0), ui.visuals().widgets.noninteractive.bg_stroke);
}
