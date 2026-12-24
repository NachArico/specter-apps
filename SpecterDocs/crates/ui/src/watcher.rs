//! Vigila las carpetas abiertas y avisa cuando cambian.
//!
//! - Todo ocurre en un hilo propio: registrar una vigilancia sobre una unidad de
//!   red caída puede bloquear, y eso nunca debe congelar la UI.
//! - Agrupa ráfagas de cambios: avisa tras 200 ms de calma o, como mucho, cada
//!   segundo durante una ráfaga larga (p. ej. una compilación escribiendo archivos).
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select};
use notify::{RecursiveMode, Watcher as _};

pub struct Watcher {
    tx: Sender<HashSet<PathBuf>>,
}

const QUIET: Duration = Duration::from_millis(200);
const MAX_DELAY: Duration = Duration::from_millis(1000);

impl Watcher {
    pub fn spawn(out: Sender<PathBuf>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let _ = std::thread::Builder::new().name("ferrite-watch".into()).spawn(move || run(rx, out, wake));
        Self { tx }
    }

    /// Conjunto completo de carpetas a vigilar (las de todas las pestañas).
    pub fn set(&self, dirs: HashSet<PathBuf>) {
        let _ = self.tx.send(dirs);
    }
}

fn norm(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

fn run(cmds: Receiver<HashSet<PathBuf>>, out: Sender<PathBuf>, wake: Arc<dyn Fn() + Send + Sync>) {
    let (ev_tx, ev_rx) = crossbeam_channel::unbounded::<notify::Result<notify::Event>>();
    let mut watcher = match notify::recommended_watcher(move |r| {
        let _ = ev_tx.send(r);
    }) {
        Ok(w) => w,
        Err(_) => return,
    };
    // clave normalizada (minúsculas) -> ruta original
    let mut watched: HashMap<PathBuf, PathBuf> = HashMap::new();
    // carpeta -> (primer cambio, último cambio)
    let mut dirty: HashMap<PathBuf, (Instant, Instant)> = HashMap::new();
    loop {
        select! {
            recv(cmds) -> msg => {
                let Ok(dirs) = msg else { return };
                let wanted: HashMap<PathBuf, PathBuf> = dirs.into_iter().map(|d| (norm(&d), d)).collect();
                watched.retain(|k, orig| {
                    let keep = wanted.contains_key(k);
                    if !keep { let _ = watcher.unwatch(orig); }
                    keep
                });
                for (k, d) in wanted {
                    if !watched.contains_key(&k) && watcher.watch(&d, RecursiveMode::NonRecursive).is_ok() {
                        watched.insert(k, d);
                    }
                }
            }
            recv(ev_rx) -> ev => {
                let Ok(Ok(ev)) = ev else { continue };
                let now = Instant::now();
                for p in ev.paths {
                    for cand in [p.parent().map(Path::to_path_buf), Some(p.clone())].into_iter().flatten() {
                        let k = norm(&cand);
                        if watched.contains_key(&k) {
                            dirty.entry(k).and_modify(|e| e.1 = now).or_insert((now, now));
                        }
                    }
                }
            }
            // En reposo el hilo duerme de verdad: sin despertares periódicos.
            default(if dirty.is_empty() { Duration::from_secs(3600) } else { Duration::from_millis(50) }) => {}
        }
        if dirty.is_empty() {
            continue;
        }
        let now = Instant::now();
        let ready: Vec<PathBuf> = dirty
            .iter()
            .filter(|(_, (first, last))| now - *last >= QUIET || now - *first >= MAX_DELAY)
            .map(|(k, _)| k.clone())
            .collect();
        let any = !ready.is_empty();
        for k in ready {
            dirty.remove(&k);
            if let Some(orig) = watched.get(&k) {
                let _ = out.send(orig.clone());
            }
        }
        if any {
            wake();
        }
    }
}
