use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Atributos de Windows que nos interesan (valores de `FILE_ATTRIBUTE_*`).
pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const ATTR_REPARSE_POINT: u32 = 0x400;

/// Un elemento de una carpeta. Se construye una sola vez en el hilo de listado
/// y después es inmutable: la UI solo lo lee.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// Nombre en minúsculas, precalculado para ordenar y filtrar sin asignar.
    pub name_lower: String,
    /// Extensión en minúsculas sin el punto (vacía si no tiene o es carpeta).
    pub ext: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub attrs: u32,
}

impl Entry {
    pub fn new(name: String, is_dir: bool, size: u64, modified: Option<SystemTime>, attrs: u32) -> Self {
        let name_lower = name.to_lowercase();
        let ext = if is_dir {
            String::new()
        } else {
            match name_lower.rfind('.') {
                Some(i) if i > 0 && i + 1 < name_lower.len() => name_lower[i + 1..].to_string(),
                _ => String::new(),
            }
        };
        Self { name, name_lower, ext, is_dir, size, modified, attrs }
    }

    pub fn is_hidden(&self) -> bool {
        self.attrs & (ATTR_HIDDEN | ATTR_SYSTEM) != 0 || self.name.starts_with('.')
    }

    pub fn path_in(&self, dir: &Path) -> PathBuf {
        dir.join(&self.name)
    }

    /// Longitud (en caracteres) del nombre sin extensión: lo que se selecciona al renombrar.
    pub fn stem_chars(&self) -> usize {
        if self.is_dir || self.ext.is_empty() {
            self.name.chars().count()
        } else {
            self.name.chars().count() - self.ext.chars().count() - 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_y_stem() {
        let e = Entry::new("Informe.Final.PDF".into(), false, 0, None, 0);
        assert_eq!(e.ext, "pdf");
        assert_eq!(e.stem_chars(), "Informe.Final".len());

        let dot = Entry::new(".gitignore".into(), false, 0, None, 0);
        assert_eq!(dot.ext, "");
        assert!(dot.is_hidden());

        let dir = Entry::new("carpeta.v2".into(), true, 0, None, ATTR_DIRECTORY);
        assert_eq!(dir.ext, "");
        assert_eq!(dir.stem_chars(), 10);
    }
}
