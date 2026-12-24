//! Configuración en `%APPDATA%\SpecterDocs\config.toml`. Se guarda en segundo plano
//! y de forma atómica (archivo temporal + renombrar), así un cierre brusco no la corrompe.
use std::path::PathBuf;

use ferrite_core::SortSpec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Details,
    Thumbnails,
}

/// Carpeta visitada y su puntuación (frecuencia con olvido gradual, estilo zoxide).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Visit {
    pub path: PathBuf,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub tabs: Vec<PathBuf>,
    pub active_tab: usize,
    pub show_hidden: bool,
    pub sort: SortSpec,
    pub window: [f32; 2],
    pub sidebar_width: f32,
    pub view_mode: ViewMode,
    pub show_preview: bool,
    pub preview_width: f32,
    pub folders: Vec<Visit>,
    pub dual: bool,
    /// Carpetas ancladas en Acceso rápido.
    pub pins: Vec<PathBuf>,
    pub window_pos: Option<[f32; 2]>,
    pub maximized: bool,
    /// Orden y vista recordados por carpeta (las demás usan `sort` y `view_mode`).
    pub folder_views: Vec<FolderView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FolderView {
    /// Ruta en minúsculas.
    pub path: String,
    pub sort: SortSpec,
    pub view: ViewMode,
}

/// Límite de carpetas recordadas: las más antiguas se olvidan.
pub const MAX_FOLDER_VIEWS: usize = 400;

impl Default for Config {
    fn default() -> Self {
        Self { tabs: Vec::new(), active_tab: 0, show_hidden: false, sort: SortSpec::default(), window: [1180.0, 720.0], sidebar_width: 210.0, view_mode: ViewMode::Details, show_preview: false, preview_width: 320.0, folders: Vec::new(), dual: false, pins: Vec::new(), window_pos: None, maximized: false, folder_views: Vec::new() }
    }
}

fn path() -> Option<PathBuf> {
    let base = ferrite_platform::known::Known::RoamingAppData.path()?;
    let dir = base.join("SpecterDocs");
    // Antes la app se llamaba Ferrite: su configuración se trae una sola vez.
    let old = base.join("Ferrite");
    if !dir.exists() && old.join("config.toml").exists() {
        let _ = std::fs::rename(&old, &dir);
    }
    Some(dir.join("config.toml"))
}

impl Config {
    /// Suma una visita. Cuando el total crece, todo envejece un poco y lo
    /// que ya casi no se usa se olvida.
    pub fn record_visit(&mut self, path: &std::path::Path) {
        let key = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        match self.folders.iter_mut().find(|v| v.path.to_string_lossy().trim_end_matches('\\').to_lowercase() == key) {
            Some(v) => v.score += 1.0,
            None => self.folders.push(Visit { path: path.to_path_buf(), score: 1.0 }),
        }
        if self.folders.iter().map(|v| v.score).sum::<f32>() > 500.0 {
            self.folders.iter_mut().for_each(|v| v.score *= 0.9);
            self.folders.retain(|v| v.score >= 0.5);
        }
        self.folders.sort_by(|a, b| b.score.total_cmp(&a.score));
        self.folders.truncate(300);
    }

    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_in_background(&self) {
        let Some(p) = path() else { return };
        let Ok(text) = toml::to_string_pretty(self) else { return };
        std::thread::spawn(move || {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = p.with_extension("toml.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        });
    }
}
