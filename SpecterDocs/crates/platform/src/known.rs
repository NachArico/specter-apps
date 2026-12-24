//! Carpetas conocidas (Escritorio, Descargas...), respetando las redirecciones
//! que haya hecho el usuario (p. ej. Documentos en D:).
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile,
    FOLDERID_RoamingAppData, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    Profile,
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    RoamingAppData,
}

impl Known {
    pub const SIDEBAR: [Known; 7] =
        [Known::Profile, Known::Desktop, Known::Downloads, Known::Documents, Known::Pictures, Known::Music, Known::Videos];

    pub fn label(self) -> &'static str {
        match self {
            Known::Profile => "Inicio",
            Known::Desktop => "Escritorio",
            Known::Downloads => "Descargas",
            Known::Documents => "Documentos",
            Known::Pictures => "Imágenes",
            Known::Music => "Música",
            Known::Videos => "Vídeos",
            Known::RoamingAppData => "AppData",
        }
    }

    fn id(self) -> GUID {
        match self {
            Known::Profile => FOLDERID_Profile,
            Known::Desktop => FOLDERID_Desktop,
            Known::Downloads => FOLDERID_Downloads,
            Known::Documents => FOLDERID_Documents,
            Known::Pictures => FOLDERID_Pictures,
            Known::Music => FOLDERID_Music,
            Known::Videos => FOLDERID_Videos,
            Known::RoamingAppData => FOLDERID_RoamingAppData,
        }
    }

    /// Solo lee el registro del usuario: no toca el disco.
    pub fn path(self) -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(&self.id(), KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    }
}
