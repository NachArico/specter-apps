//! Unidades. La lista de letras es instantánea; la etiqueta y el espacio libre se
//! consultan en un hilo por unidad, para que un lector vacío o una unidad de red
//! caída no retrase a las demás ni a la UI.
use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::Sender;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::core::PCWSTR;

use crate::util::{from_wide, wide};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    Ram,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Drive {
    pub letter: char,
    pub root: PathBuf,
    pub kind: DriveKind,
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub letter: char,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

pub fn list() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let letter = (b'A' + i as u8) as char;
            let root = format!("{letter}:\\");
            let kind = match unsafe { GetDriveTypeW(PCWSTR(wide(&root).as_ptr())) } {
                2 => DriveKind::Removable,
                3 => DriveKind::Fixed,
                4 => DriveKind::Network,
                5 => DriveKind::Optical,
                6 => DriveKind::Ram,
                _ => DriveKind::Unknown,
            };
            Drive { letter, root: PathBuf::from(root), kind }
        })
        .collect()
}

/// Consulta etiqueta y espacio de cada unidad en segundo plano.
pub fn query_info(drives: &[Drive], tx: Sender<DriveInfo>, wake: Arc<dyn Fn() + Send + Sync>) {
    for d in drives {
        let (letter, root, tx, wake) = (d.letter, d.root.clone(), tx.clone(), wake.clone());
        let _ = std::thread::Builder::new().name("ferrite-drive".into()).spawn(move || {
            let w = wide(&root);
            let mut label = [0u16; 261];
            let mut info = DriveInfo { letter, label: String::new(), total: 0, free: 0 };
            unsafe {
                if GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut label), None, None, None, None).is_ok() {
                    info.label = from_wide(&label);
                }
                let (mut free, mut total) = (0u64, 0u64);
                if GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None).is_ok() {
                    info.free = free;
                    info.total = total;
                }
            }
            let _ = tx.send(info);
            wake();
        });
    }
}
