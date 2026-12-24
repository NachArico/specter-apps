//! Deshacer (Ctrl+Z) de copiar, mover, renombrar y enviar a la papelera.
//!
//! Solo se apunta lo que se puede deshacer con seguridad: si en el destino ya había
//! un elemento con el mismo nombre (Windows pudo sustituirlo o llamarlo «- copia»),
//! ese elemento no se toca al deshacer.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ferrite_platform::protocol::{FileOp, Request};
use ferrite_platform::recycle::{self, BinAct};

use crate::app::FerriteApp;
use crate::tab::eq_path;

const MAX_UNDO: usize = 30;

#[derive(Clone, Debug)]
pub enum Undo {
    /// Deshacer una copia: mandar a la papelera lo copiado.
    Delete { paths: Vec<String> },
    /// Deshacer un movimiento: devolver cada elemento a su carpeta.
    MoveBack { items: Vec<(String, String)> },
    Rename { path: String, new_name: String },
    /// Deshacer un envío a la papelera: restaurar.
    Restore { paths: Vec<String> },
}

impl Undo {
    fn describe(&self) -> String {
        match self {
            Undo::Delete { paths } => format!("copia de {} elemento(s)", paths.len()),
            Undo::MoveBack { items } => format!("movimiento de {} elemento(s)", items.len()),
            Undo::Rename { new_name, .. } => format!("cambio de nombre (vuelve a «{new_name}»)"),
            Undo::Restore { paths } => format!("envío a la papelera de {} elemento(s)", paths.len()),
        }
    }
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

impl FerriteApp {
    /// Nombres que ya hay en `dest`, si alguna pestaña lo tiene listado.
    fn names_in(&self, dest: &str) -> Option<HashSet<String>> {
        let dest = Path::new(dest);
        self.tabs
            .iter()
            .find(|t| t.search.is_none() && !t.loading && t.error.is_none() && eq_path(&t.path, dest))
            .map(|t| t.entries.iter().map(|e| e.name_lower.clone()).collect())
    }

    /// Lo que desharía `op` (se apunta al terminar bien).
    pub fn undo_for(&self, op: &FileOp) -> Option<Undo> {
        match op {
            FileOp::Copy { sources, dest } | FileOp::Move { sources, dest } => {
                let existed = self.names_in(dest)?;
                let fresh: Vec<&String> = sources.iter().filter(|s| !existed.contains(&file_name(s).to_lowercase())).collect();
                if fresh.is_empty() {
                    return None;
                }
                let target = |s: &str| PathBuf::from(dest).join(file_name(s)).to_string_lossy().into_owned();
                Some(if matches!(op, FileOp::Copy { .. }) {
                    Undo::Delete { paths: fresh.iter().map(|s| target(s)).collect() }
                } else {
                    Undo::MoveBack {
                        items: fresh.iter().map(|s| (target(s), Path::new(s.as_str()).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())).collect(),
                    }
                })
            }
            FileOp::Rename { path, new_name } => {
                let parent = Path::new(path).parent()?;
                Some(Undo::Rename { path: parent.join(new_name).to_string_lossy().into_owned(), new_name: file_name(path) })
            }
            FileOp::Delete { paths, permanent: false } => Some(Undo::Restore { paths: paths.clone() }),
            FileOp::Delete { permanent: true, .. } => None,
        }
    }

    pub fn push_undo(&mut self, u: Undo) {
        self.undo.push(u);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo_last(&mut self) {
        let Some(u) = self.undo.pop() else {
            self.notify("No hay nada que deshacer.", false);
            return;
        };
        self.notify(&format!("Deshaciendo {}", u.describe()), false);
        match u {
            Undo::Delete { paths } => self.file_op_with(FileOp::Delete { paths, permanent: false }, false),
            Undo::Rename { path, new_name } => self.file_op_with(FileOp::Rename { path, new_name }, false),
            Undo::MoveBack { items } => {
                // Una operación por carpeta de origen.
                let mut groups: Vec<(String, Vec<String>)> = Vec::new();
                for (now, dir) in items {
                    match groups.iter_mut().find(|(d, _)| eq_path(Path::new(d), Path::new(&dir))) {
                        Some((_, v)) => v.push(now),
                        None => groups.push((dir, vec![now])),
                    }
                }
                for (dest, sources) in groups {
                    self.file_op_with(FileOp::Move { sources, dest }, false);
                }
            }
            Undo::Restore { paths } => {
                let host = self.ops_host.clone();
                let owner = self.hwnd;
                host.warm_up();
                ferrite_platform::allow_foreground(host.pid());
                std::thread::spawn(move || {
                    let Ok(items) = recycle::list() else { return };
                    // Para cada ruta, lo último que se borró con ese nombre en esa carpeta.
                    let keys: Vec<String> = paths
                        .iter()
                        .filter_map(|p| {
                            items
                                .iter()
                                .filter(|i| {
                                    let name = Path::new(&i.name).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                                    eq_path(&Path::new(&i.original).join(name), Path::new(p))
                                })
                                .max_by_key(|i| i.deleted)
                                .map(|i| i.key.clone())
                        })
                        .collect();
                    if !keys.is_empty() {
                        let _ = host.send(&Request::Bin { owner, act: BinAct::Restore, keys });
                    }
                });
            }
        }
    }
}
