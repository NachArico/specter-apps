//! Paleta de comandos (Ctrl+P): saltar a carpetas frecuentes, conocidas o unidades,
//! y ejecutar cualquier comando escribiendo unas letras. Con `>` delante, solo comandos.
use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{self, Align2, Frame, Id, Key, Modifiers, RichText, Sense, TextEdit};

use crate::app::FerriteApp;
use crate::config::ViewMode;
use crate::glyphs as g;

const MAX_RESULTS: usize = 12;

#[derive(Default)]
pub struct CommandPalette {
    pub query: String,
    pub selected: usize,
    pub opened: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    NewTab,
    CloseTab,
    NewFolder,
    Refresh,
    Up,
    Back,
    Forward,
    ToggleHidden,
    TogglePreview,
    Details,
    Thumbnails,
    ViewForAll,
    CopyPath,
    Terminal,
    SystemExplorer,
    SelectAll,
    Paste,
    Dual,
    SwitchPane,
    CopyOther,
    MoveOther,
    WinE,
    Folders,
}

const COMMANDS: [(Cmd, &str, &str, &str); 23] = [
    (Cmd::Folders, "Abrir carpetas con SpecterDocs o el Explorador", "", g::FOLDER),
    (Cmd::WinE, "Win+E: abrir SpecterDocs o el Explorador", "", g::FOLDER),
    (Cmd::Dual, "Doble panel", "Ctrl+Mayús+D", g::DUAL),
    (Cmd::SwitchPane, "Cambiar al otro panel", "F6", g::DUAL),
    (Cmd::CopyOther, "Copiar la selección al otro panel", "F7", g::COPY),
    (Cmd::MoveOther, "Mover la selección al otro panel", "Mayús+F7", g::CUT),
    (Cmd::NewTab, "Nueva pestaña", "Ctrl+T", g::FOLDER),
    (Cmd::CloseTab, "Cerrar pestaña", "Ctrl+W", g::FOLDER),
    (Cmd::NewFolder, "Nueva carpeta", "Ctrl+Mayús+N", g::NEW_FOLDER),
    (Cmd::Refresh, "Actualizar", "F5", g::FOLDER),
    (Cmd::Up, "Subir a la carpeta superior", "Alt+↑", g::FOLDER),
    (Cmd::Back, "Atrás", "Alt+←", g::FOLDER),
    (Cmd::Forward, "Adelante", "Alt+→", g::FOLDER),
    (Cmd::ToggleHidden, "Mostrar u ocultar archivos ocultos", "Ctrl+H", g::VIEW),
    (Cmd::TogglePreview, "Panel de vista previa", "Alt+P", g::PREVIEW),
    (Cmd::Details, "Vista: detalles", "Ctrl+Mayús+6", g::LIST),
    (Cmd::Thumbnails, "Vista: miniaturas", "Ctrl+Mayús+2", g::GRID),
    (Cmd::ViewForAll, "Usar esta vista y este orden en todas las carpetas", "", g::VIEW),
    (Cmd::CopyPath, "Copiar la ruta de esta carpeta", "", g::COPY),
    (Cmd::Terminal, "Abrir terminal aquí", "", g::FOLDER),
    (Cmd::SystemExplorer, "Abrir en el Explorador de Windows", "", g::FOLDER),
    (Cmd::SelectAll, "Seleccionar todo", "Ctrl+A", g::FOLDER),
    (Cmd::Paste, "Pegar", "Ctrl+V", g::PASTE),
];

enum Action {
    Go(PathBuf),
    Typed(String),
    Run(Cmd),
}

struct Item {
    label: String,
    detail: String,
    glyph: &'static str,
    action: Action,
    score: i32,
}

/// Coincidencia difusa: las letras de `q` en orden dentro de `text`. Puntúa más
/// los aciertos seguidos, a principio de palabra y al principio del texto.
pub fn fuzzy(q: &str, text: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut ti = 0;
    let mut prev: Option<usize> = None;
    for qc in q.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = (ti..t.len()).find(|&j| t[j] == qc)?;
        score += 1;
        if prev.is_some_and(|p| p + 1 == found) {
            score += 5;
        }
        if found == 0 || matches!(t[found - 1], ' ' | '\\' | '/' | '-' | '_' | '.') {
            score += 8;
        }
        score -= (found - ti).min(10) as i32 / 3;
        prev = Some(found);
        ti = found + 1;
    }
    Some(score)
}

fn looks_like_path(q: &str) -> bool {
    let q = q.trim();
    q.contains(":\\") || q.starts_with("\\\\") || q.starts_with('~') || q.starts_with('%') || (q.len() == 2 && q.ends_with(':'))
}

impl FerriteApp {
    pub fn open_palette(&mut self) {
        self.palette = Some(CommandPalette::default());
    }

    fn palette_items(&self, query: &str) -> Vec<Item> {
        let (only_cmds, q) = match query.strip_prefix('>') {
            Some(rest) => (true, rest.trim()),
            None => (false, query.trim()),
        };
        let mut items = Vec::new();
        if !only_cmds {
            if looks_like_path(q) {
                items.push(Item { label: format!("Ir a «{q}»"), detail: String::new(), glyph: g::FOLDER, action: Action::Typed(q.to_string()), score: i32::MAX });
            }
            let mut seen = HashSet::new();
            let mut folder = |path: &PathBuf, label: String, bonus: i32, glyph: &'static str, items: &mut Vec<Item>| {
                let key = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
                if !seen.insert(key) {
                    return;
                }
                let text = format!("{label} {}", path.display());
                if let Some(s) = fuzzy(q, &text) {
                    items.push(Item { label, detail: path.display().to_string(), glyph, action: Action::Go(path.clone()), score: s * 10 + bonus });
                }
            };
            for v in &self.cfg.folders {
                let name = v.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| v.path.display().to_string());
                folder(&v.path, name, (v.score.ln_1p() * 12.0) as i32, g::FOLDER, &mut items);
            }
            for (k, p) in &self.known {
                folder(p, k.label().to_string(), 5, g::FOLDER, &mut items);
            }
            for d in &self.drives {
                let label = match self.drive_info.get(&d.letter).map(|i| i.label.as_str()).filter(|l| !l.is_empty()) {
                    Some(l) => format!("{l} ({}:)", d.letter),
                    None => format!("Disco local ({}:)", d.letter),
                };
                folder(&d.root, label, 0, g::DRIVE, &mut items);
            }
        }
        for (cmd, label, keys, glyph) in COMMANDS {
            if let Some(s) = fuzzy(q, label) {
                // Sin texto, las carpetas van primero; escribiendo, compiten por puntuación.
                let bonus = if q.is_empty() && !only_cmds { -1000 } else { 0 };
                items.push(Item { label: label.to_string(), detail: keys.to_string(), glyph, action: Action::Run(cmd), score: s * 10 + bonus });
            }
        }
        items.sort_by(|a, b| b.score.cmp(&a.score));
        items.truncate(MAX_RESULTS);
        items
    }

    /// Dibuja la paleta encima de todo. Devuelve `true` si tiene el foco del teclado.
    pub fn palette_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut pal) = self.palette.take() else { return false };
        let items = self.palette_items(&pal.query);
        let n = items.len();
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if n > 0 {
            if up {
                pal.selected = (pal.selected + n - 1) % n;
            }
            if down {
                pal.selected = (pal.selected + 1) % n;
            }
        }
        pal.selected = pal.selected.min(n.saturating_sub(1));

        let width = 580.0_f32.min(ctx.content_rect().width() - 40.0);
        let mut chosen = enter.then_some(pal.selected).filter(|_| n > 0);
        let mut close = esc;
        let area = egui::Area::new(Id::unique("palette"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, egui::vec2(0.0, 56.0))
            .show(ctx, |ui| {
                Frame::popup(ui.style()).inner_margin(8).show(ui, |ui| {
                    ui.set_width(width);
                    let edit = TextEdit::singleline(&mut pal.query)
                        .hint_text(RichText::new("Carpeta o comando… (> solo comandos)").weak())
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Heading)
                        .show(ui);
                    if !pal.opened {
                        pal.opened = true;
                        edit.response.request_focus();
                    }
                    if edit.response.changed() {
                        pal.selected = 0;
                    }
                    ui.add_space(4.0);
                    if items.is_empty() {
                        ui.label(RichText::new("Sin resultados").weak());
                    }
                    for (k, it) in items.iter().enumerate() {
                        let sel = k == pal.selected;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
                        let vis = ui.visuals();
                        if sel {
                            ui.painter().rect_filled(rect, 5, vis.selection.bg_fill);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 5, vis.widgets.hovered.weak_bg_fill);
                        }
                        let p = ui.painter();
                        let y = rect.center().y;
                        p.text(egui::pos2(rect.left() + 10.0, y), Align2::LEFT_CENTER, it.glyph, egui::FontId::new(15.0, egui::FontFamily::Name(crate::theme::ICON_FAMILY.into())), vis.text_color());
                        p.text(egui::pos2(rect.left() + 36.0, y), Align2::LEFT_CENTER, &it.label, egui::FontId::proportional(14.0), vis.strong_text_color());
                        if !it.detail.is_empty() {
                            let max = rect.width() * 0.45;
                            let detail = if it.detail.chars().count() > 60 { format!("…{}", it.detail.chars().rev().take(58).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { it.detail.clone() };
                            let galley = p.layout_no_wrap(detail, egui::FontId::proportional(12.0), vis.weak_text_color());
                            let w = galley.size().x.min(max);
                            p.galley(egui::pos2(rect.right() - 10.0 - w, y - galley.size().y / 2.0), galley, vis.weak_text_color());
                        }
                        if resp.clicked() {
                            chosen = Some(k);
                        }
                    }
                });
            });
        if area.response.clicked_elsewhere() {
            close = true;
        }
        if let Some(k) = chosen {
            match &items[k].action {
                Action::Go(p) => self.navigate(self.active, p.clone(), true),
                Action::Typed(t) => self.open_typed_path(t),
                Action::Run(c) => self.run_command(ctx, *c),
            }
            return false;
        }
        if close {
            return false;
        }
        self.palette = Some(pal);
        true
    }

    pub fn run_command(&mut self, ctx: &egui::Context, c: Cmd) {
        let cur = self.tabs[self.active].path.clone();
        match c {
            Cmd::NewTab => self.new_tab(cur, true),
            Cmd::CloseTab => self.close_tab(self.active),
            Cmd::NewFolder => self.new_folder(),
            Cmd::Refresh => self.refresh(self.active),
            Cmd::Up => self.up(),
            Cmd::Back => self.back(),
            Cmd::Forward => self.forward(),
            Cmd::ToggleHidden => self.toggle_hidden(),
            Cmd::TogglePreview => self.cfg.show_preview = !self.cfg.show_preview,
            Cmd::Details => self.set_view(ViewMode::Details),
            Cmd::Thumbnails => self.set_view(ViewMode::Thumbnails),
            Cmd::ViewForAll => self.view_for_all(),
            Cmd::CopyPath => {
                ctx.copy_text(cur.display().to_string());
                self.notify("Ruta copiada", false);
            }
            Cmd::Terminal => {
                if let Err(e) = open_terminal(&cur) {
                    self.notify(&format!("No se pudo abrir la terminal: {e}"), true);
                }
            }
            Cmd::SystemExplorer => {
                if let Err(e) = std::process::Command::new("explorer.exe").arg(&cur).spawn() {
                    self.notify(&format!("No se pudo abrir el Explorador: {e}"), true);
                }
            }
            Cmd::SelectAll => self.tabs[self.active].select_all(),
            Cmd::Paste => self.paste(),
            Cmd::Dual => self.toggle_dual(),
            Cmd::SwitchPane => self.switch_pane(),
            Cmd::CopyOther => self.transfer_to_other(false),
            Cmd::MoveOther => self.transfer_to_other(true),
            Cmd::Folders => {
                use ferrite_platform::shellreg;
                let r = if shellreg::folders_are_ours() {
                    shellreg::unregister_folders().map(|_| "Las carpetas vuelven a abrirse en el Explorador.")
                } else {
                    std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| shellreg::register_folders(&exe)).map(|_| "Las carpetas se abren ahora en SpecterDocs.")
                };
                match r {
                    Ok(msg) => self.notify(msg, false),
                    Err(e) => self.notify(&format!("No se pudo cambiar: {e}"), true),
                }
            }
            Cmd::WinE => {
                use ferrite_platform::shellreg;
                let enabled = shellreg::win_e_is_ferrite() || shellreg::autostart_enabled();
                let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
                    if enabled {
                        shellreg::unregister_win_e()?;
                        shellreg::set_autostart(&exe, false)?;
                        ferrite_platform::wine::stop_running();
                        Ok("Win+E vuelve a abrir el Explorador.")
                    } else {
                        shellreg::register_win_e(&exe)?;
                        shellreg::set_autostart(&exe, true)?;
                        std::process::Command::new(&exe).arg("--win-e").spawn().map_err(|e| e.to_string())?;
                        Ok("Win+E ahora abre SpecterDocs (también tras reiniciar).")
                    }
                });
                match r {
                    Ok(msg) => self.notify(msg, false),
                    Err(e) => self.notify(&format!("No se pudo cambiar Win+E: {e}"), true),
                }
            }
        }
    }
}

/// Windows Terminal si está; si no, PowerShell en una consola nueva.
pub(crate) fn open_terminal(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    if std::process::Command::new("wt.exe").arg("-d").arg(dir).spawn().is_ok() {
        return Ok(());
    }
    std::process::Command::new("powershell.exe").current_dir(dir).creation_flags(CREATE_NEW_CONSOLE).spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::fuzzy;

    #[test]
    fn coincidencia_difusa() {
        assert!(fuzzy("dsc", "Descargas").is_some());
        assert!(fuzzy("xyz", "Descargas").is_none());
        // A principio de palabra puntúa más que en medio.
        assert!(fuzzy("nc", "Nueva carpeta").unwrap() > fuzzy("nc", "Sincronizar").unwrap());
    }
}
