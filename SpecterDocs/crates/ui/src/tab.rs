//! Estado de una pestaña: carpeta, historial, entradas, vista filtrada y selección.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferrite_core::{Entry, History, SortSpec};

pub struct Rename {
    pub entry: u32,
    pub text: String,
    pub started: bool,
}

pub struct Tab {
    pub id: u64,
    pub path: PathBuf,
    pub history: History,
    pub entries: Vec<Entry>,
    /// Índices de `entries` visibles (filtro + ocultos), en el orden de `entries`.
    pub view: Vec<u32>,
    pub selected: HashSet<u32>,
    /// Posición en `view` del elemento con el foco del teclado.
    pub cursor: Option<usize>,
    pub anchor: Option<usize>,
    pub generation: u64,
    pub cancel: Option<Arc<AtomicBool>>,
    pub loading: bool,
    /// Recarga de la misma carpeta: se mantiene lo visible hasta tener la lista nueva.
    pub refreshing: bool,
    pub error: Option<String>,
    pub filter: String,
    pub scroll_to_cursor: bool,
    pub rename: Option<Rename>,
    /// Nombres a seleccionar cuando llegue el listado (subir de carpeta, crear, pegar...).
    pub select_after: Vec<String>,
    pub rename_after: Option<String>,
    pub list_ms: Option<u128>,
    /// La carpeta cambió mientras la pestaña no estaba visible.
    pub stale: bool,
    /// Búsqueda en subcarpetas activa: texto buscado. Las entradas son resultados.
    pub search: Option<String>,
    pub search_limited: bool,
}

impl Tab {
    pub fn new(id: u64, path: PathBuf) -> Self {
        Self {
            id,
            path,
            history: History::default(),
            entries: Vec::new(),
            view: Vec::new(),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            generation: 0,
            cancel: None,
            loading: false,
            refreshing: false,
            error: None,
            filter: String::new(),
            scroll_to_cursor: false,
            rename: None,
            select_after: Vec::new(),
            rename_after: None,
            list_ms: None,
            stale: false,
            search: None,
            search_limited: false,
        }
    }

    pub fn title(&self) -> String {
        match self.path.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => self.path.to_string_lossy().trim_end_matches('\\').to_string(),
        }
    }

    pub fn cancel_listing(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn rebuild_view(&mut self, show_hidden: bool) {
        let needle = self.filter.to_lowercase();
        let cursor_entry = self.cursor.and_then(|c| self.view.get(c).copied());
        self.view = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| show_hidden || !e.is_hidden())
            .filter(|(_, e)| needle.is_empty() || e.name_lower.contains(&needle))
            .map(|(i, _)| i as u32)
            .collect();
        let visible: HashSet<u32> = self.view.iter().copied().collect();
        self.selected.retain(|i| visible.contains(i));
        self.cursor = cursor_entry.and_then(|e| self.view.iter().position(|&v| v == e));
        if self.cursor.is_none() && !self.view.is_empty() && !needle.is_empty() {
            // Al filtrar, el primer resultado queda listo para Enter.
            self.cursor = Some(0);
            self.selected.clear();
            self.selected.insert(self.view[0]);
        }
    }

    /// Sustituye las entradas conservando la selección y el foco por nombre.
    pub fn replace_entries(&mut self, entries: Vec<Entry>, show_hidden: bool) {
        let mut keep: HashSet<String> = self.selected.iter().filter_map(|&i| self.entries.get(i as usize)).map(|e| e.name.clone()).collect();
        let cursor_name = self.cursor.and_then(|c| self.view.get(c)).and_then(|&i| self.entries.get(i as usize)).map(|e| e.name.clone());
        let mut cursor_name = cursor_name;
        if !self.select_after.is_empty() {
            keep = self.select_after.iter().cloned().collect();
            cursor_name = self.select_after.first().cloned();
        }
        self.entries = entries;
        self.selected = self.entries.iter().enumerate().filter(|(_, e)| keep.contains(&e.name)).map(|(i, _)| i as u32).collect();
        self.cursor = None;
        self.rebuild_view(show_hidden);
        if let Some(name) = cursor_name {
            if let Some(pos) = self.view.iter().position(|&i| self.entries[i as usize].name == name) {
                self.cursor = Some(pos);
                self.anchor = Some(pos);
                if !self.select_after.is_empty() {
                    self.scroll_to_cursor = true;
                }
            }
        }
        if !self.select_after.is_empty() && self.selected.len() == self.select_after.len() {
            self.select_after.clear();
        }
        if let Some(name) = self.rename_after.clone() {
            if let Some(i) = self.entries.iter().position(|e| e.name == name) {
                self.rename_after = None;
                self.selected = [i as u32].into();
                self.cursor = self.view.iter().position(|&v| v == i as u32);
                self.scroll_to_cursor = true;
                self.rename = Some(Rename { entry: i as u32, text: name, started: false });
            }
        }
        // Si la entrada en edición ya no existe (la borraron desde fuera), cancelar.
        if let Some(r) = &self.rename {
            if r.entry as usize >= self.entries.len() {
                self.rename = None;
            }
        }
    }

    pub fn resort(&mut self, sort: SortSpec, show_hidden: bool) {
        let names: HashSet<String> = self.selected.iter().map(|&i| self.entries[i as usize].name.clone()).collect();
        let cursor_name = self.cursor.and_then(|c| self.view.get(c)).map(|&i| self.entries[i as usize].name.clone());
        sort.sort(&mut self.entries);
        self.selected = self.entries.iter().enumerate().filter(|(_, e)| names.contains(&e.name)).map(|(i, _)| i as u32).collect();
        self.cursor = None;
        self.rebuild_view(show_hidden);
        if let Some(n) = cursor_name {
            self.cursor = self.view.iter().position(|&i| self.entries[i as usize].name == n);
            self.scroll_to_cursor = true;
        }
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let mut idx: Vec<u32> = self.selected.iter().copied().collect();
        idx.sort_unstable();
        idx.iter().filter_map(|&i| self.entries.get(i as usize)).map(|e| e.path_in(&self.path)).collect()
    }

    pub fn entry_at(&self, pos: usize) -> Option<&Entry> {
        self.view.get(pos).and_then(|&i| self.entries.get(i as usize))
    }

    pub fn select_only(&mut self, pos: usize) {
        if let Some(&i) = self.view.get(pos) {
            self.selected.clear();
            self.selected.insert(i);
            self.cursor = Some(pos);
            self.anchor = Some(pos);
        }
    }

    pub fn toggle(&mut self, pos: usize) {
        if let Some(&i) = self.view.get(pos) {
            if !self.selected.remove(&i) {
                self.selected.insert(i);
            }
            self.cursor = Some(pos);
            self.anchor = Some(pos);
        }
    }

    pub fn select_range(&mut self, pos: usize, additive: bool) {
        let anchor = self.anchor.unwrap_or(pos);
        if !additive {
            self.selected.clear();
        }
        let (a, b) = if anchor <= pos { (anchor, pos) } else { (pos, anchor) };
        for p in a..=b.min(self.view.len().saturating_sub(1)) {
            self.selected.insert(self.view[p]);
        }
        self.cursor = Some(pos);
    }

    pub fn select_all(&mut self) {
        self.selected = self.view.iter().copied().collect();
    }

    /// Mueve el foco `delta` filas (con Shift extiende, con Ctrl solo mueve el foco).
    pub fn move_cursor(&mut self, delta: isize, shift: bool, ctrl: bool) {
        if self.view.is_empty() {
            return;
        }
        let last = self.view.len() as isize - 1;
        let pos = match self.cursor {
            Some(c) => (c as isize + delta).clamp(0, last) as usize,
            None => if delta >= 0 { 0 } else { last as usize },
        };
        if shift {
            if self.anchor.is_none() {
                self.anchor = self.cursor.or(Some(pos));
            }
            self.select_range(pos, false);
        } else if ctrl {
            self.cursor = Some(pos);
        } else {
            self.select_only(pos);
        }
        self.scroll_to_cursor = true;
    }

    pub fn is_parent_of(&self, p: &Path) -> bool {
        p.parent().is_some_and(|d| eq_path(d, &self.path))
    }
}

pub fn eq_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}
