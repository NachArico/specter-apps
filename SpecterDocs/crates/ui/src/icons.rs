//! Caché de iconos en la UI. Los pide al auxiliar `icons` solo para las filas
//! visibles, los deduplica por índice de la lista de imágenes del sistema y
//! vigila que el auxiliar no se cuelgue (un manejador de iconos de terceros roto).
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions};
use ferrite_core::Entry;
use ferrite_platform::host_client::ShellHost;
use ferrite_platform::protocol::{Request, Response};

/// Tras este tiempo sin respuesta, el auxiliar se da por colgado y se relanza.
const HANG_TIMEOUT: Duration = Duration::from_secs(3);
/// Extensiones con icono propio por archivo (no por tipo).
const PER_FILE: [&str; 9] = ["exe", "lnk", "ico", "url", "msc", "cpl", "scr", "appref-ms", "cur"];

pub struct IconCache {
    host: Arc<ShellHost>,
    by_key: HashMap<String, i32>,
    textures: HashMap<i32, TextureHandle>,
    type_names: HashMap<String, String>,
    pending: HashMap<String, Instant>,
    strikes: HashMap<String, u8>,
    failed: HashSet<String>,
}

pub struct IconReq {
    pub key: String,
    path: String,
    is_dir: bool,
    by_type: bool,
}

impl IconReq {
    pub fn for_entry(e: &Entry, dir: &Path) -> Self {
        if e.is_dir {
            IconReq { key: "<dir>".into(), path: "carpeta".into(), is_dir: true, by_type: true }
        } else if PER_FILE.contains(&e.ext.as_str()) {
            let p = e.path_in(dir).to_string_lossy().into_owned();
            IconReq { key: p.to_lowercase(), path: p, is_dir: false, by_type: false }
        } else {
            IconReq { key: format!(".{}", e.ext), path: format!("x.{}", e.ext), is_dir: false, by_type: true }
        }
    }

    pub fn for_drive(root: &Path) -> Self {
        let p = root.to_string_lossy().into_owned();
        IconReq { key: p.to_lowercase(), path: p, is_dir: true, by_type: false }
    }
}

impl IconCache {
    pub fn new(host: Arc<ShellHost>) -> Self {
        Self {
            host,
            by_key: HashMap::new(),
            textures: HashMap::new(),
            type_names: HashMap::new(),
            pending: HashMap::new(),
            strikes: HashMap::new(),
            failed: HashSet::new(),
        }
    }

    /// Textura del icono si ya está; si no, la pide (una vez) y devuelve `None`.
    pub fn get(&mut self, req: IconReq) -> Option<TextureId> {
        if let Some(idx) = self.by_key.get(&req.key) {
            return self.textures.get(idx).map(|t| t.id());
        }
        if self.failed.contains(&req.key) || self.pending.contains_key(&req.key) {
            return None;
        }
        let msg = Request::Icon { key: req.key.clone(), path: req.path, is_dir: req.is_dir, by_type: req.by_type };
        if self.host.send(&msg).is_ok() {
            self.pending.insert(req.key, Instant::now());
        } else {
            self.failed.insert(req.key);
        }
        None
    }

    pub fn type_name(&self, e: &Entry, dir: &Path) -> Option<&str> {
        let key = IconReq::for_entry(e, dir).key;
        self.type_names.get(&key).map(String::as_str).filter(|s| !s.is_empty())
    }

    pub fn on_response(&mut self, ctx: &egui::Context, r: Response) {
        match r {
            Response::Icon { key, index, type_name, image } => {
                self.pending.remove(&key);
                if let Some(img) = image {
                    let ci = ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba);
                    let tex = ctx.load_texture(format!("icon-{index}"), ci, TextureOptions::LINEAR);
                    self.textures.insert(index, tex);
                }
                if self.textures.contains_key(&index) {
                    self.by_key.insert(key.clone(), index);
                } else {
                    self.failed.insert(key.clone());
                }
                self.type_names.insert(key, type_name);
            }
            Response::IconFailed { key } => {
                self.pending.remove(&key);
                self.failed.insert(key);
            }
            _ => {}
        }
    }

    /// El auxiliar murió: los índices eran suyos, se olvidan. Lo que estaba pendiente
    /// suma un "strike"; a los dos, ese archivo se queda con el icono genérico.
    pub fn on_host_died(&mut self) {
        for (k, _) in self.pending.drain() {
            let s = self.strikes.entry(k.clone()).or_insert(0);
            *s += 1;
            if *s >= 2 {
                self.failed.insert(k);
            }
        }
        self.by_key.clear();
        self.textures.clear();
    }

    /// Vigilancia de cuelgues. Devuelve `true` si ha tenido que relanzar el auxiliar.
    pub fn watchdog(&mut self) -> bool {
        let hung = self.pending.values().any(|t| t.elapsed() > HANG_TIMEOUT);
        if hung {
            self.host.restart();
            self.on_host_died();
        }
        hung
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}
