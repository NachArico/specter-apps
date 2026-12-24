//! Protocolo entre la app y sus procesos auxiliares: tramas `[u32 LE longitud][postcard]`
//! sobre stdin/stdout.
use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// Iconos y nombres de tipo. Se puede matar y relanzar sin perder nada.
    Icons,
    /// Menú contextual, abrir archivos y operaciones de archivo (copias largas).
    Ops,
    /// Miniaturas: los proveedores de terceros (vídeo, PDF...) son los más propensos a colgarse.
    Thumbs,
}

impl Role {
    pub fn arg(self) -> &'static str {
        match self {
            Role::Icons => "icons",
            Role::Ops => "ops",
            Role::Thumbs => "thumbs",
        }
    }

    pub fn from_arg(s: &str) -> Option<Self> {
        match s {
            "icons" => Some(Role::Icons),
            "ops" => Some(Role::Ops),
            "thumbs" => Some(Role::Thumbs),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    /// `by_type`: icono genérico del tipo (sin tocar el archivo). Si es `false`
    /// se pide el icono concreto del archivo (ejecutables, accesos directos...).
    Icon { key: String, path: String, is_dir: bool, by_type: bool },
    Open { path: String, owner: u64 },
    ContextMenu { id: u64, owner: u64, x: i32, y: i32, folder: String, items: Vec<String>, extended: bool },
    FileOp { id: u64, owner: u64, op: FileOp },
    /// Diálogo «Propiedades» de Windows para `items` (o para `folder` si está vacío).
    Properties { owner: u64, folder: String, items: Vec<String> },
    /// Restaurar, eliminar definitivamente o vaciar la papelera.
    Bin { owner: u64, act: crate::recycle::BinAct, keys: Vec<String> },
    /// Miniatura de `path` que quepa en `size`×`size` píxeles.
    Thumb { key: String, path: String, size: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FileOp {
    Copy { sources: Vec<String>, dest: String },
    Move { sources: Vec<String>, dest: String },
    Delete { paths: Vec<String>, permanent: bool },
    Rename { path: String, new_name: String },
}

impl FileOp {
    pub fn describe(&self) -> String {
        match self {
            FileOp::Copy { sources, .. } => format!("Copiar {} elemento(s)", sources.len()),
            FileOp::Move { sources, .. } => format!("Mover {} elemento(s)", sources.len()),
            FileOp::Delete { paths, permanent: false } => format!("Enviar {} elemento(s) a la papelera", paths.len()),
            FileOp::Delete { paths, permanent: true } => format!("Eliminar {} elemento(s)", paths.len()),
            FileOp::Rename { new_name, .. } => format!("Renombrar a «{new_name}»"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    /// RGBA sin premultiplicar.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MenuOutcome {
    Dismissed,
    /// El usuario eligió "Cambiar nombre": la app lo hace en línea.
    Rename,
    Invoked { verb: String },
    Failed { error: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Response {
    BinDone { error: Option<String> },
    /// `index` identifica el icono en la lista de imágenes del sistema del auxiliar.
    /// `image` solo viaja la primera vez que aparece ese índice.
    Icon { key: String, index: i32, type_name: String, image: Option<IconImage> },
    IconFailed { key: String },
    OpenFailed { path: String, error: String },
    Menu { id: u64, outcome: MenuOutcome },
    FileOpDone { id: u64, ok: bool, aborted: bool, error: Option<String> },
    /// `image` en RGBA premultiplicado; `None` si el archivo no tiene miniatura.
    Thumb { key: String, image: Option<IconImage> },
}

const MAX_FRAME: usize = 64 * 1024 * 1024;

pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let bytes = postcard::to_allocvec(msg).map_err(io::Error::other)?;
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "trama demasiado grande"));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    postcard::from_bytes(&buf).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let mut buf = Vec::new();
        let req = Request::FileOp {
            id: 9,
            owner: 1234,
            op: FileOp::Copy { sources: vec!["C:\\á.txt".into()], dest: "D:\\".into() },
        };
        write_frame(&mut buf, &req).unwrap();
        let back: Request = read_frame(&mut buf.as_slice()).unwrap();
        match back {
            Request::FileOp { id: 9, op: FileOp::Copy { sources, .. }, .. } => assert_eq!(sources[0], "C:\\á.txt"),
            other => panic!("{other:?}"),
        }
    }
}
