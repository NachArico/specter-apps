//! Núcleo de SpecterDocs: Rust puro, sin UI y sin `unsafe`.
//!
//! Regla de oro: nada de lo que hay aquí se ejecuta en el hilo de la UI si toca
//! el disco. El listado vive en hilos de trabajo y se comunica por canales.
#![forbid(unsafe_code)]

pub mod entry;
pub mod format;
pub mod history;
pub mod listing;
pub mod natural;
pub mod sort;

pub use entry::Entry;
pub use history::History;
pub use listing::{ListEvent, ListRequest, Lister};
pub use sort::{SortKey, SortSpec};
