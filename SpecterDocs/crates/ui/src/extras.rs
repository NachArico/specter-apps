//! «Nuevo», ZIP, «Abrir con…» y vista rápida en Visor. Todo en hilos que terminan
//! al acabar: nada se queda en marcha ni se carga hasta que se usa.
use std::path::{Path, PathBuf};

use ferrite_platform::shellnew;

use crate::app::{FerriteApp, Task};

const MEDIA_EXT: [&str; 30] = [
    "jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif", "ico", "jxr", "dng", "mp4", "m4v",
    "mkv", "webm", "mov", "avi", "wmv", "mpg", "mpeg", "ts", "m2ts", "3gp", "flv", "mp3", "flac",
];

pub fn is_media(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| MEDIA_EXT.contains(&e.to_lowercase().as_str()))
}

/// Visor junto a SpecterDocs (D:\Visor al lado de D:\SpecterDocs) o en su sitio habitual.
fn visor_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join("visor.exe"), dir.parent().map(|p| p.join("Visor").join("visor.exe")).unwrap_or_default(), PathBuf::from(r"D:\Visor\visor.exe")]
        .into_iter()
        .find(|p| p.is_file())
}

impl FerriteApp {
    /// Lee los tipos de «Nuevo» del registro una sola vez, en segundo plano.
    pub fn load_new_kinds(&mut self) {
        if self.new_kinds.is_some() || self.new_kinds_loading {
            return;
        }
        self.new_kinds_loading = true;
        let (tx, wake) = (self.task_tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Task::NewKinds(shellnew::list()));
            wake();
        });
    }

    pub fn new_file(&mut self, i: usize) {
        let Some(kind) = self.new_kinds.as_ref().and_then(|k| k.get(i)).cloned() else { return };
        let t = &self.tabs[self.active];
        let (tab, dir) = (t.id, t.path.clone());
        let (tx, wake) = (self.task_tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let task = match shellnew::create(&dir, &kind) {
                Ok(name) => Task::NewFolder { tab, name },
                Err(e) => Task::Error(format!("No se pudo crear el archivo: {}", ferrite_core::listing::describe(&e))),
            };
            let _ = tx.send(task);
            wake();
        });
    }

    pub fn zip_selection(&mut self) {
        let t = &self.tabs[self.active];
        let names: Vec<String> = t.view.iter().filter(|i| t.selected.contains(i)).map(|&i| t.entries[i as usize].name.clone()).collect();
        if names.is_empty() || t.search.is_some() {
            return;
        }
        let (tab, dir) = (t.id, t.path.clone());
        let (tx, wake) = (self.task_tx.clone(), self.wake.clone());
        self.notify("Comprimiendo…", false);
        std::thread::spawn(move || {
            let task = match shellnew::zip(&dir, &names) {
                Ok(p) => Task::NewFolder { tab, name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() },
                Err(e) => Task::Info { tab, msg: format!("No se pudo comprimir: {e}"), error: true },
            };
            let _ = tx.send(task);
            wake();
        });
    }

    pub fn unzip(&mut self, zip: PathBuf) {
        let tab = self.tabs[self.active].id;
        let (tx, wake) = (self.task_tx.clone(), self.wake.clone());
        self.notify("Extrayendo…", false);
        std::thread::spawn(move || {
            let task = match shellnew::unzip(&zip) {
                Ok(p) => Task::Info { tab, msg: format!("Extraído en «{}»", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()), error: false },
                Err(e) => Task::Info { tab, msg: format!("No se pudo extraer: {e}"), error: true },
            };
            let _ = tx.send(task);
            wake();
        });
    }

    pub fn open_with(&mut self, path: PathBuf) {
        let owner = self.hwnd;
        let (tx, wake) = (self.task_tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            if let Err(e) = shellnew::open_with(owner, &path.to_string_lossy()) {
                // Cancelar el diálogo también llega como error: no se avisa.
                if !e.to_lowercase().contains("cancel") {
                    let _ = tx.send(Task::Error(format!("«Abrir con» no disponible: {e}")));
                    wake();
                }
            }
        });
    }

    /// Espacio: fotos y vídeos en Visor; cualquier otro archivo, panel de vista previa.
    pub fn quick_look(&mut self) {
        let t = &self.tabs[self.active];
        let Some(e) = t.cursor.and_then(|c| t.entry_at(c)) else { return };
        if e.is_dir {
            return;
        }
        let path = e.path_in(&t.path);
        if is_media(&e.name) {
            if let Some(visor) = visor_exe() {
                match std::process::Command::new(visor).arg(&path).spawn() {
                    Ok(c) => ferrite_platform::allow_foreground(Some(c.id())),
                    Err(e) => self.notify(&format!("No se pudo abrir Visor: {e}"), true),
                }
                return;
            }
        }
        self.cfg.show_preview = !self.cfg.show_preview;
    }
}
