//! Listado de carpetas fuera del hilo de la UI.
//!
//! - Cada petición lleva un `generation` (generación). La UI descarta lo que llegue con
//!   una generación vieja, así que navegar rápido nunca mezcla carpetas.
//! - Un primer lote pequeño y ordenado llega enseguida para pintar la pantalla;
//!   después llega la lista completa ya ordenada (la ordenación ocurre aquí, en paralelo).
//! - Cancelable: si la UI navega a otra parte, el hilo deja de trabajar en cuanto
//!   puede. Si el disco no responde (red caída), el hilo queda bloqueado en el
//!   sistema operativo, pero la UI no se entera: nunca espera por él.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use crate::entry::{ATTR_DIRECTORY, ATTR_REPARSE_POINT, Entry};
use crate::sort::SortSpec;

#[derive(Debug, Clone)]
pub struct ListRequest {
    pub tab: u64,
    pub generation: u64,
    pub path: PathBuf,
    pub sort: SortSpec,
}

#[derive(Debug)]
pub enum ListEvent {
    /// Primer lote (ordenado entre sí) para pintar algo cuanto antes.
    Partial { tab: u64, generation: u64, entries: Vec<Entry> },
    /// Todas las entradas, ordenadas. Sustituye a cualquier `Partial`.
    Complete { tab: u64, generation: u64, entries: Vec<Entry>, elapsed: Duration },
    Error { tab: u64, generation: u64, message: String },
}

pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Lister {
    tx: Sender<ListEvent>,
    wake: Waker,
}

const FIRST_BATCH: usize = 400;
const FIRST_BATCH_TIME: Duration = Duration::from_millis(40);

impl Lister {
    pub fn new(tx: Sender<ListEvent>, wake: Waker) -> Self {
        Self { tx, wake }
    }

    /// Lanza el listado en un hilo propio. Devuelve el testigo de cancelación.
    pub fn list(&self, req: ListRequest) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("ferrite-list".into())
            .spawn(move || {
                let ev = run(&req, &c, &tx, &wake);
                if !c.load(Ordering::Relaxed) {
                    let _ = tx.send(ev);
                    wake();
                }
            });
        if let Err(e) = spawned {
            let _ = self.tx.send(ListEvent::Error { tab: 0, generation: 0, message: e.to_string() });
        }
        cancel
    }
}

fn run(req: &ListRequest, cancel: &AtomicBool, tx: &Sender<ListEvent>, wake: &Waker) -> ListEvent {
    let start = Instant::now();
    let (tab, generation) = (req.tab, req.generation);
    let rd = match std::fs::read_dir(long_path(&req.path)) {
        Ok(rd) => rd,
        Err(e) => return ListEvent::Error { tab, generation, message: describe(&e) },
    };
    let mut entries = Vec::with_capacity(256);
    let mut partial_sent = false;
    for item in rd {
        if cancel.load(Ordering::Relaxed) {
            return ListEvent::Error { tab, generation, message: "cancelado".into() };
        }
        let Ok(item) = item else { continue };
        // En Windows, `DirEntry::metadata` sale de los datos de FindNextFileW:
        // no hay una llamada extra al disco por archivo.
        let Ok(md) = item.metadata() else { continue };
        let attrs = attributes(&md);
        let is_dir = attrs & ATTR_DIRECTORY != 0 || md.is_dir();
        let name = item.file_name().to_string_lossy().into_owned();
        entries.push(Entry::new(name, is_dir, if is_dir { 0 } else { md.len() }, md.modified().ok(), attrs));

        if !partial_sent && (entries.len() >= FIRST_BATCH || start.elapsed() >= FIRST_BATCH_TIME) {
            partial_sent = true;
            let mut first = entries.clone();
            req.sort.sort(&mut first);
            let _ = tx.send(ListEvent::Partial { tab, generation, entries: first });
            wake();
        }
    }
    req.sort.sort(&mut entries);
    ListEvent::Complete { tab, generation, entries, elapsed: start.elapsed() }
}

#[cfg(windows)]
fn attributes(md: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes()
}

#[cfg(not(windows))]
fn attributes(md: &std::fs::Metadata) -> u32 {
    if md.is_dir() { ATTR_DIRECTORY } else { 0 }
}

/// Rutas de más de 260 caracteres: prefijo `\\?\` (la API de Rust lo acepta tal cual).
pub fn long_path(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if cfg!(windows) && s.len() >= 240 && !s.starts_with(r"\\?\") {
        if let Some(unc) = s.strip_prefix(r"\\") {
            return PathBuf::from(format!(r"\\?\UNC\{unc}"));
        }
        return PathBuf::from(format!(r"\\?\{s}"));
    }
    p.to_path_buf()
}

pub fn describe(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "La carpeta no existe o no está disponible.".into(),
        io::ErrorKind::PermissionDenied => "Acceso denegado.".into(),
        io::ErrorKind::NotADirectory => "No es una carpeta.".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::unbounded;

    #[test]
    fn lista_una_carpeta_y_ordena() {
        let dir = std::env::temp_dir().join(format!("ferrite-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for n in ["b10.txt", "b2.txt", "a.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let (tx, rx) = unbounded();
        let lister = Lister::new(tx, Arc::new(|| {}));
        lister.list(ListRequest { tab: 1, generation: 7, path: dir.clone(), sort: SortSpec::default() });
        let names = loop {
            match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                ListEvent::Complete { generation, entries, .. } => {
                    assert_eq!(generation, 7);
                    break entries.into_iter().map(|e| e.name).collect::<Vec<_>>();
                }
                ListEvent::Partial { .. } => continue,
                ListEvent::Error { message, .. } => panic!("{message}"),
            }
        };
        assert_eq!(names, ["sub", "a.txt", "b2.txt", "b10.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn carpeta_inexistente_da_error_legible() {
        let (tx, rx) = unbounded();
        Lister::new(tx, Arc::new(|| {})).list(ListRequest {
            tab: 1,
            generation: 1,
            path: PathBuf::from("Z:\\no\\existe\\jamás"),
            sort: SortSpec::default(),
        });
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            ListEvent::Error { .. } => {}
            other => panic!("esperaba error, llegó {other:?}"),
        }
    }
}

/// Máximo de resultados de una búsqueda (más no se pueden revisar a mano).
pub const SEARCH_LIMIT: usize = 20_000;

/// Busca en `root` y sus subcarpetas los nombres que contienen `needle` (sin
/// distinguir mayúsculas). Las entradas llevan como nombre su ruta relativa a
/// `root`, así que `Entry::path_in(root)` da la ruta completa. Va entregando lotes
/// con `emit` y devuelve true si llegó al límite. No entra en enlaces ni uniones
/// (evita bucles). Se detiene al activarse `cancel`.
pub fn search(root: &Path, needle: &str, cancel: &AtomicBool, mut emit: impl FnMut(Vec<Entry>)) -> bool {
    let needle = needle.to_lowercase();
    let mut queue = std::collections::VecDeque::from([PathBuf::new()]);
    let mut batch = Vec::new();
    let mut last = Instant::now();
    let mut total = 0usize;
    while let Some(rel) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let Ok(rd) = std::fs::read_dir(long_path(&root.join(&rel))) else { continue };
        for item in rd {
            let Ok(item) = item else { continue };
            let Ok(md) = item.metadata() else { continue };
            let attrs = attributes(&md);
            let is_dir = attrs & ATTR_DIRECTORY != 0 || md.is_dir();
            let name = item.file_name().to_string_lossy().into_owned();
            let relname = rel.join(&name);
            if is_dir && attrs & ATTR_REPARSE_POINT == 0 {
                queue.push_back(relname.clone());
            }
            if name.to_lowercase().contains(&needle) {
                batch.push(Entry::new(relname.to_string_lossy().into_owned(), is_dir, if is_dir { 0 } else { md.len() }, md.modified().ok(), attrs));
                total += 1;
                if total >= SEARCH_LIMIT {
                    emit(batch);
                    return true;
                }
            }
        }
        if !batch.is_empty() && (batch.len() >= 300 || last.elapsed() >= Duration::from_millis(120)) {
            emit(std::mem::take(&mut batch));
            last = Instant::now();
        }
    }
    emit(batch);
    false
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn busca_en_subcarpetas() {
        let root = std::env::temp_dir().join(format!("sd-search-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a").join("b")).unwrap();
        std::fs::write(root.join("Informe.txt"), "x").unwrap();
        std::fs::write(root.join("a").join("b").join("informe final.pdf"), "x").unwrap();
        std::fs::write(root.join("a").join("otro.txt"), "x").unwrap();
        let mut found = Vec::new();
        let limited = search(&root, "INFORME", &AtomicBool::new(false), |b| found.extend(b));
        let mut names: Vec<String> = found.iter().map(|e| e.name.clone()).collect();
        names.sort();
        assert!(!limited);
        assert_eq!(names, vec![r"Informe.txt".to_string(), r"a\b\informe final.pdf".to_string()]);
        assert!(found.iter().all(|e| e.path_in(&root).exists()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
