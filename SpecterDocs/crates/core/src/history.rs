use std::path::{Path, PathBuf};

/// Historial atrás/adelante de una pestaña.
#[derive(Debug, Clone, Default)]
pub struct History {
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
}

const MAX: usize = 200;

impl History {
    /// Se navega de `from` a otra carpeta: `from` va a atrás y adelante se vacía.
    pub fn push(&mut self, from: &Path) {
        if self.back.last().map(|p| p.as_path()) != Some(from) {
            self.back.push(from.to_path_buf());
            if self.back.len() > MAX {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    pub fn go_back(&mut self, current: &Path) -> Option<PathBuf> {
        let p = self.back.pop()?;
        self.forward.push(current.to_path_buf());
        Some(p)
    }

    pub fn go_forward(&mut self, current: &Path) -> Option<PathBuf> {
        let p = self.forward.pop()?;
        self.back.push(current.to_path_buf());
        Some(p)
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atras_y_adelante() {
        let mut h = History::default();
        h.push(Path::new("C:\\a"));
        h.push(Path::new("C:\\b"));
        assert_eq!(h.go_back(Path::new("C:\\c")).unwrap(), PathBuf::from("C:\\b"));
        assert_eq!(h.go_forward(Path::new("C:\\b")).unwrap(), PathBuf::from("C:\\c"));
        h.push(Path::new("C:\\c"));
        assert!(!h.can_forward());
    }
}
