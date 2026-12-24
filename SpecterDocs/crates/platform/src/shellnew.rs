//! Tipos del menú «Nuevo» de Windows (claves `ShellNew` del registro), «Abrir con»
//! y ZIP con el `tar.exe` que trae Windows.
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, REG_VALUE_TYPE, RRF_RT_ANY, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OAIF_REGISTER_EXT, OPENASINFO, SHLoadIndirectString, SHOpenWithDialog};
use windows::core::{PCWSTR, PWSTR};

use crate::util::{from_wide, wide};

#[derive(Clone, Debug)]
pub struct NewKind {
    /// Con punto: ".txt".
    pub ext: String,
    /// Nombre del tipo para el menú: «Documento de texto».
    pub name: String,
    pub content: NewContent,
}

#[derive(Clone, Debug)]
pub enum NewContent {
    Empty,
    Template(PathBuf),
    Data(Vec<u8>),
}

/// Lee un valor (texto o binario) de HKCR. `None` si no existe.
fn value(sub: &str, name: Option<&str>) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let sub_w = wide(sub);
    let name_w = name.map(wide);
    let name_p = name_w.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    let mut len = 0u32;
    let mut ty = REG_VALUE_TYPE::default();
    unsafe {
        if RegGetValueW(HKEY_CLASSES_ROOT, PCWSTR(sub_w.as_ptr()), name_p, RRF_RT_ANY, Some(&mut ty), None, Some(&mut len)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u8; len as usize + 2];
        if RegGetValueW(HKEY_CLASSES_ROOT, PCWSTR(sub_w.as_ptr()), name_p, RRF_RT_ANY, Some(&mut ty), Some(buf.as_mut_ptr().cast()), Some(&mut len)) != ERROR_SUCCESS {
            return None;
        }
        buf.truncate(len as usize);
        Some((ty, buf))
    }
}

fn text(sub: &str, name: Option<&str>) -> Option<String> {
    let (_, b) = value(sub, name)?;
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(from_wide(&w)).filter(|s| !s.is_empty())
}

fn friendly(progid: &str, ext: &str) -> String {
    if let Some(f) = text(progid, Some("FriendlyTypeName")) {
        if f.starts_with('@') {
            let src = wide(&f);
            let mut out = [0u16; 260];
            if unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut out, None) }.is_ok() {
                let s = from_wide(&out);
                if !s.is_empty() {
                    return s;
                }
            }
        } else {
            return f;
        }
    }
    text(progid, None).unwrap_or_else(|| format!("Archivo {}", ext.trim_start_matches('.').to_uppercase()))
}

fn template(name: &str) -> Option<PathBuf> {
    let expanded = expand(name);
    let p = PathBuf::from(&expanded);
    if p.is_absolute() {
        return p.exists().then_some(p);
    }
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    [PathBuf::from(&windir).join("ShellNew"), PathBuf::from(appdata).join(r"Microsoft\Windows\Templates")]
        .into_iter()
        .map(|d| d.join(&expanded))
        .find(|p| p.exists())
}

fn expand(s: &str) -> String {
    let mut out = s.to_string();
    for (k, v) in std::env::vars() {
        out = out.replace(&format!("%{k}%"), &v).replace(&format!("%{}%", k.to_uppercase()), &v);
    }
    out
}

/// Recorre HKCR (unos cientos de extensiones; decenas de ms): llamar fuera de la UI.
pub fn list() -> Vec<NewKind> {
    let mut out = Vec::new();
    unsafe {
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            if RegEnumKeyExW(HKEY_CLASSES_ROOT, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            i += 1;
            let ext = from_wide(&buf);
            if !ext.starts_with('.') {
                // Las extensiones van primero (orden alfabético); al acabarse, fin.
                if i > 1 && !out.is_empty() {
                    break;
                }
                continue;
            }
            if ext.eq_ignore_ascii_case(".lnk") {
                continue;
            }
            let progid = text(&ext, None).unwrap_or_default();
            let candidates = [format!(r"{ext}\ShellNew"), format!(r"{ext}\{progid}\ShellNew")];
            let Some(key) = candidates.iter().find(|k| key_exists(k)) else { continue };
            let content = if value(key, Some("NullFile")).is_some() {
                NewContent::Empty
            } else if let Some(f) = text(key, Some("FileName")) {
                template(&f).map(NewContent::Template).unwrap_or(NewContent::Empty)
            } else if let Some((_, d)) = value(key, Some("Data")) {
                NewContent::Data(d)
            } else {
                continue; // «Command» y demás: necesitan el propio programa
            };
            let name = if progid.is_empty() { format!("Archivo {}", ext.trim_start_matches('.').to_uppercase()) } else { friendly(&progid, &ext) };
            out.push(NewKind { ext, name, content });
        }
    }
    // El documento de texto siempre está, aunque el registro no lo ofrezca.
    if !out.iter().any(|k| k.ext.eq_ignore_ascii_case(".txt")) {
        out.push(NewKind { ext: ".txt".into(), name: "Documento de texto".into(), content: NewContent::Empty });
    }
    out.sort_by_key(|k| k.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn key_exists(sub: &str) -> bool {
    let w = wide(sub);
    let mut h = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_CLASSES_ROOT, PCWSTR(w.as_ptr()), None, KEY_READ, &mut h) == ERROR_SUCCESS;
        if ok {
            let _ = RegCloseKey(h);
        }
        ok
    }
}

/// Crea «Nuevo <tipo>.ext» (o «… (2)») en `dir`. Devuelve el nombre creado.
pub fn create(dir: &Path, kind: &NewKind) -> std::io::Result<String> {
    for n in 1..1000 {
        let name = if n == 1 { format!("Nuevo {}{}", kind.name, kind.ext) } else { format!("Nuevo {} ({n}){}", kind.name, kind.ext) };
        let path = dir.join(&name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                use std::io::Write;
                match &kind.content {
                    NewContent::Empty => {}
                    NewContent::Data(d) => f.write_all(d)?,
                    NewContent::Template(t) => {
                        drop(f);
                        std::fs::copy(t, &path)?;
                    }
                }
                return Ok(name);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("demasiados archivos nuevos"))
}

/// Diálogo «Abrir con» de Windows. Es modal: llamar en un hilo propio.
pub fn open_with(owner: u64, path: &str) -> Result<(), String> {
    let _com = crate::util::ComSta::init();
    let p = wide(path);
    let info = OPENASINFO { pcszFile: PCWSTR(p.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT };
    unsafe { SHOpenWithDialog(Some(HWND(owner as isize as *mut _)), &info) }.map_err(|e| e.message().to_string())
}

fn tar() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut c = std::process::Command::new(PathBuf::from(sys).join(r"System32\tar.exe"));
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    c
}

fn run(mut c: std::process::Command) -> Result<(), String> {
    let out = c.output().map_err(|e| format!("no se pudo ejecutar tar.exe: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("error de tar").to_string())
    }
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..1000)
        .map(|n| if n == 1 { dir.join(format!("{stem}{ext}")) } else { dir.join(format!("{stem} ({n}){ext}")) })
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{stem}-{}{ext}", std::process::id())))
}

/// Comprime `names` (dentro de `dir`) en un .zip nuevo en `dir`. Devuelve su ruta.
pub fn zip(dir: &Path, names: &[String]) -> Result<PathBuf, String> {
    let stem = if names.len() == 1 {
        Path::new(&names[0]).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archivo".into())
    } else {
        dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archivo".into())
    };
    let out = unique(dir, &stem, ".zip");
    let mut c = tar();
    c.arg("-a").arg("-c").arg("-f").arg(&out).arg("-C").arg(dir).args(names);
    match run(c) {
        Ok(()) => Ok(out),
        Err(e) => {
            let _ = std::fs::remove_file(&out);
            Err(e)
        }
    }
}

/// Extrae `zip` en una carpeta nueva con su nombre, junto a él. Devuelve la carpeta.
pub fn unzip(zip: &Path) -> Result<PathBuf, String> {
    let dir = zip.parent().ok_or("ruta sin carpeta")?;
    let stem = zip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Extraído".into());
    let out = unique(dir, &stem, "");
    std::fs::create_dir(&out).map_err(|e| e.to_string())?;
    let mut c = tar();
    c.arg("-x").arg("-f").arg(zip).arg("-C").arg(&out);
    match run(c) {
        Ok(()) => Ok(out),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&out);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lista_tipos_nuevo() {
        let t = std::time::Instant::now();
        let kinds = super::list();
        eprintln!("{} tipos en {:?}", kinds.len(), t.elapsed());
        for k in &kinds {
            eprintln!("  {} {} {:?}", k.ext, k.name, matches!(k.content, super::NewContent::Empty));
        }
        assert!(kinds.iter().any(|k| k.ext.eq_ignore_ascii_case(".txt")));
    }

    #[test]
    fn comprime_y_extrae() {
        let root = std::env::temp_dir().join(format!("sd-zip-{}", std::process::id()));
        std::fs::create_dir_all(root.join("carpeta ñ")).unwrap();
        std::fs::write(root.join("carpeta ñ").join("año.txt"), "hola").unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        let z = super::zip(&root, &["carpeta ñ".into(), "b.txt".into()]).expect("zip");
        let out = super::unzip(&z).expect("unzip");
        assert_eq!(std::fs::read_to_string(out.join("carpeta ñ").join("año.txt")).unwrap(), "hola");
        assert!(out.join("b.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
