//! Vista de la Papelera de reciclaje.
use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use eframe::egui::{Align, Button, Key, Label, Layout, Modifiers, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use ferrite_core::format::{human_size, human_time};
use ferrite_platform::allow_foreground;
use ferrite_platform::protocol::Request;
use ferrite_platform::recycle::{self, BinAct, BinItem};

use crate::app::{FerriteApp, Task};
use crate::glyphs as g;
use crate::theme::icon;

#[derive(Default)]
pub struct BinView {
    pub items: Vec<BinItem>,
    pub selected: HashSet<usize>,
    anchor: Option<usize>,
    pub loading: bool,
    pub error: Option<String>,
    busy: bool,
}

impl FerriteApp {
    pub fn open_bin(&mut self) {
        let mut v = self.bin.take().unwrap_or_default();
        v.loading = true;
        self.bin = Some(v);
        self.reload_bin();
    }

    pub fn reload_bin(&mut self) {
        let tx = self.task_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let mut r = recycle::list();
            if let Ok(items) = r.as_mut() {
                items.sort_by(|a, b| b.deleted.cmp(&a.deleted));
            }
            let _ = tx.send(Task::Bin(r));
            wake();
        });
    }

    pub fn on_bin_list(&mut self, r: Result<Vec<BinItem>, String>) {
        if let Some(v) = self.bin.as_mut() {
            v.loading = false;
            match r {
                Ok(items) => {
                    // Conservar la selección de lo que sigue ahí.
                    let keep: HashSet<String> = v.selected.iter().filter_map(|&i| v.items.get(i)).map(|i| i.key.clone()).collect();
                    v.selected = items.iter().enumerate().filter(|(_, i)| keep.contains(&i.key)).map(|(n, _)| n).collect();
                    v.items = items;
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        }
    }

    pub fn on_bin_done(&mut self, error: Option<String>) {
        if let Some(v) = self.bin.as_mut() {
            v.busy = false;
        }
        if let Some(e) = error {
            self.notify(&format!("Papelera: {e}"), true);
        }
        if self.bin.is_some() {
            self.reload_bin();
        }
        // Restaurar (también desde Ctrl+Z) devuelve archivos a carpetas abiertas.
        self.refresh(self.active);
        if let Some(o) = self.other_index() {
            self.refresh(o);
        }
    }

    fn bin_act(&mut self, act: BinAct) {
        let Some(v) = self.bin.as_mut() else { return };
        let keys: Vec<String> = v.selected.iter().filter_map(|&i| v.items.get(i)).map(|i| i.key.clone()).collect();
        if act != BinAct::Empty && keys.is_empty() {
            return;
        }
        v.busy = true;
        self.ops_host.warm_up();
        allow_foreground(self.ops_host.pid());
        if let Err(e) = self.ops_host.send(&Request::Bin { owner: self.hwnd, act, keys }) {
            if let Some(v) = self.bin.as_mut() {
                v.busy = false;
            }
            self.notify(&format!("Papelera no disponible: {e}"), true);
        }
    }

    pub fn bin_ui(&mut self, ui: &mut Ui) {
        let Some(v) = self.bin.as_ref() else { return };
        let total: u64 = v.items.iter().map(|i| i.size).sum();
        let n = v.items.len();
        let has_sel = !v.selected.is_empty();
        let busy = v.busy;
        let mut act = None;
        let mut reload = false;

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(icon(g::DELETE, 18.0).color(self.pal.accent));
            ui.label(RichText::new("Papelera de reciclaje").strong().size(16.0));
            ui.label(RichText::new(format!("{n} elementos · {}", human_size(total))).weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.add_enabled(n > 0 && !busy, Button::new((icon(g::DELETE, 13.0), "Vaciar papelera"))).clicked() {
                    act = Some(BinAct::Empty);
                }
                if ui.add_enabled(has_sel && !busy, Button::new((icon(g::CLOSE, 13.0), "Eliminar definitivamente"))).clicked() {
                    act = Some(BinAct::Delete);
                }
                if ui.add_enabled(has_sel && !busy, Button::new((icon(g::BACK, 13.0), "Restaurar"))).clicked() {
                    act = Some(BinAct::Restore);
                }
                if ui.add(Button::new(icon(g::REFRESH, 13.0)).frame(false)).on_hover_text("Actualizar (F5)").clicked() {
                    reload = true;
                }
            });
        });
        ui.separator();

        // Teclado: Supr elimina, Ctrl+A selecciona todo, F5 actualiza.
        let (del, all, f5) = ui.ctx().input_mut(|i| {
            (i.consume_key(Modifiers::NONE, Key::Delete), i.consume_key(Modifiers::COMMAND, Key::A), i.consume_key(Modifiers::NONE, Key::F5))
        });
        if del && has_sel && !busy {
            act = Some(BinAct::Delete);
        }
        reload |= f5;

        let v = self.bin.as_mut().expect("papelera abierta");
        if all {
            v.selected = (0..v.items.len()).collect();
        }
        if let Some(e) = &v.error {
            ui.label(RichText::new(format!("No se pudo leer la papelera: {e}")).color(ui.visuals().error_fg_color));
        } else if v.items.is_empty() {
            let msg = if v.loading { "Leyendo la papelera…" } else { "La papelera está vacía." };
            ui.centered_and_justified(|ui| ui.label(RichText::new(msg).weak()));
        } else {
            let mut click: Option<(usize, Modifiers)> = None;
            TableBuilder::new(ui)
                .id_salt("bin-table")
                .striped(false)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::initial(280.0).at_least(140.0).clip(true))
                .column(Column::remainder().at_least(160.0).clip(true))
                .column(Column::initial(150.0).at_least(90.0).clip(true))
                .column(Column::initial(95.0).at_least(60.0).clip(true))
                .min_scrolled_height(0.0)
                .max_scroll_height(f32::INFINITY)
                .auto_shrink([false, false])
                .header(26.0, |mut h| {
                    for label in ["Nombre", "Ubicación original", "Eliminado", "Tamaño"] {
                        h.col(|ui| {
                            ui.label(RichText::new(label).weak());
                        });
                    }
                })
                .body(|body| {
                    body.rows(26.0, v.items.len(), |mut row| {
                        let k = row.index();
                        let it = &v.items[k];
                        row.set_selected(v.selected.contains(&k));
                        row.col(|ui| {
                            ui.add_space(4.0);
                            ui.label(icon(if it.is_dir { g::FOLDER } else { g::DOCUMENT }, 15.0).color(if it.is_dir { self.pal.folder } else { ui.visuals().weak_text_color() }));
                            let name = std::path::Path::new(&it.name).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| it.name.clone());
                            ui.add(Label::new(name).truncate());
                        });
                        row.col(|ui| {
                            ui.add(Label::new(RichText::new(&it.original).weak()).truncate());
                        });
                        row.col(|ui| {
                            let t = (it.deleted > 0).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(it.deleted as u64));
                            ui.label(RichText::new(human_time(t)).weak());
                        });
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new(human_size(it.size)).weak());
                            });
                        });
                        let r = row.response();
                        if r.clicked() || r.secondary_clicked() {
                            click = Some((k, r.ctx.input(|i| i.modifiers)));
                        }
                    });
                });
            if let Some((k, m)) = click {
                if m.shift {
                    let a = v.anchor.unwrap_or(k);
                    if !m.command {
                        v.selected.clear();
                    }
                    v.selected.extend(a.min(k)..=a.max(k));
                } else if m.command {
                    if !v.selected.remove(&k) {
                        v.selected.insert(k);
                    }
                    v.anchor = Some(k);
                } else {
                    v.selected.clear();
                    v.selected.insert(k);
                    v.anchor = Some(k);
                }
            }
        }

        if reload {
            self.reload_bin();
        }
        if let Some(a) = act {
            self.bin_act(a);
        }
    }
}
