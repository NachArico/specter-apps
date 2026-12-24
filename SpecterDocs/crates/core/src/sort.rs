use std::cmp::Ordering;

use rayon::slice::ParallelSliceMut;
use serde::{Deserialize, Serialize};

use crate::entry::Entry;
use crate::natural::natural_cmp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Type,
    Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self { key: SortKey::Name, descending: false }
    }
}

impl SortSpec {
    /// Pulsar la misma columna invierte el orden; otra columna la selecciona ascendente.
    pub fn toggled(self, key: SortKey) -> Self {
        if self.key == key {
            Self { key, descending: !self.descending }
        } else {
            Self { key, descending: false }
        }
    }

    pub fn compare(&self, a: &Entry, b: &Entry) -> Ordering {
        // Carpetas siempre primero, en ambos sentidos (como el Explorador).
        if a.is_dir != b.is_dir {
            return if a.is_dir { Ordering::Less } else { Ordering::Greater };
        }
        let by_name = || natural_cmp(&a.name_lower, &b.name_lower);
        let ord = match self.key {
            SortKey::Name => by_name(),
            SortKey::Size => a.size.cmp(&b.size).then_with(by_name),
            SortKey::Modified => a.modified.cmp(&b.modified).then_with(by_name),
            SortKey::Type => a.ext.cmp(&b.ext).then_with(by_name),
        };
        if self.descending { ord.reverse() } else { ord }
    }

    /// Ordena en paralelo: 100k entradas en unos pocos milisegundos.
    pub fn sort(&self, entries: &mut [Entry]) {
        entries.par_sort_unstable_by(|a, b| self.compare(a, b));
    }

    /// Ordena índices sobre `entries` (para vistas filtradas sin copiar entradas).
    pub fn sort_indices(&self, entries: &[Entry], idx: &mut [u32]) {
        idx.par_sort_unstable_by(|&a, &b| self.compare(&entries[a as usize], &entries[b as usize]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, dir: bool, size: u64) -> Entry {
        Entry::new(name.into(), dir, size, None, 0)
    }

    #[test]
    fn carpetas_primero_en_ambos_sentidos() {
        let mut v = vec![e("b.txt", false, 5), e("zeta", true, 0), e("a.txt", false, 9), e("alfa", true, 0)];
        SortSpec::default().sort(&mut v);
        let names: Vec<_> = v.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["alfa", "zeta", "a.txt", "b.txt"]);

        let desc = SortSpec { key: SortKey::Size, descending: true };
        desc.sort(&mut v);
        let names: Vec<_> = v.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["zeta", "alfa", "a.txt", "b.txt"]);
    }
}
