//! Caché de miniaturas. Las genera el auxiliar `thumbs` (proceso aparte: los
//! proveedores de miniaturas de vídeo/PDF de terceros se cuelgan con facilidad).
//! Solo se piden para lo visible, con pocas peticiones en vuelo y un límite de
//! texturas en memoria (se descartan las menos usadas).
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions, Vec2};
use ferrite_platform::host_client::ShellHost;
use ferrite_platform::protocol::{Request, Response};

const HANG_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_IN_FLIGHT: usize = 6;
const MAX_TEXTURES: usize = 300;

/// Tipos que nunca tienen miniatura: ni se piden.
const NO_THUMB: [&str; 14] = ["txt", "log", "ini", "cfg", "toml", "json", "rs", "d", "rlib", "dll", "sys", "lnk", "url", "md"];

struct Slot {
    tex: TextureHandle,
    used: u64,
}

pub struct ThumbCache {
    host: Arc<ShellHost>,
    slots: HashMap<String, Slot>,
    pending: HashMap<String, Instant>,
    failed: HashSet<String>,
    strikes: HashMap<String, u8>,
    tick: u64,
}

pub fn wants_thumb(ext: &str) -> bool {
    !NO_THUMB.contains(&ext)
}

fn key(path: &Path, modified: Option<SystemTime>, size: u32) -> String {
    let m = modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{size}|{m}|{}", path.to_string_lossy().to_lowercase())
}

impl ThumbCache {
    pub fn new(host: Arc<ShellHost>) -> Self {
        Self { host, slots: HashMap::new(), pending: HashMap::new(), failed: HashSet::new(), strikes: HashMap::new(), tick: 0 }
    }

    /// Textura y su tamaño en píxeles, o `None` (pendiente o sin miniatura).
    pub fn get(&mut self, path: &Path, modified: Option<SystemTime>, size: u32) -> Option<(TextureId, Vec2)> {
        let k = key(path, modified, size);
        self.tick += 1;
        if let Some(s) = self.slots.get_mut(&k) {
            s.used = self.tick;
            return Some((s.tex.id(), s.tex.resolution_vec2()));
        }
        if self.failed.contains(&k) || self.pending.contains_key(&k) || self.pending.len() >= MAX_IN_FLIGHT {
            return None;
        }
        let req = Request::Thumb { key: k.clone(), path: path.to_string_lossy().into_owned(), size };
        if self.host.send(&req).is_ok() {
            self.pending.insert(k, Instant::now());
        } else {
            self.failed.insert(k);
        }
        None
    }

    pub fn is_failed(&self, path: &Path, modified: Option<SystemTime>, size: u32) -> bool {
        self.failed.contains(&key(path, modified, size))
    }

    pub fn on_response(&mut self, ctx: &egui::Context, r: Response) {
        let Response::Thumb { key, image } = r else { return };
        self.pending.remove(&key);
        match image {
            Some(img) => {
                let ci = ColorImage::from_rgba_premultiplied([img.width as usize, img.height as usize], &img.rgba);
                let tex = ctx.load_texture(format!("thumb-{key}"), ci, TextureOptions::LINEAR);
                self.tick += 1;
                self.slots.insert(key, Slot { tex, used: self.tick });
                self.evict();
            }
            None => {
                self.failed.insert(key);
            }
        }
    }

    fn evict(&mut self) {
        if self.slots.len() <= MAX_TEXTURES {
            return;
        }
        let mut by_age: Vec<(u64, String)> = self.slots.iter().map(|(k, s)| (s.used, k.clone())).collect();
        by_age.sort_unstable();
        for (_, k) in by_age.into_iter().take(self.slots.len() - MAX_TEXTURES * 3 / 4) {
            self.slots.remove(&k);
        }
    }

    /// El auxiliar murió: lo pendiente suma un "strike"; a los dos, sin miniatura.
    pub fn on_host_died(&mut self) {
        for (k, _) in self.pending.drain() {
            let s = self.strikes.entry(k.clone()).or_insert(0);
            *s += 1;
            if *s >= 2 {
                self.failed.insert(k);
            }
        }
    }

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
