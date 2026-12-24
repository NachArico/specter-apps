//! SpecterDocs — explorador de archivos para Windows.
//!
//! Un mismo ejecutable con tres papeles:
//! - `specterdocs.exe [ruta]`: la ventana (o, si ya hay una abierta, le pasa la ruta y sale).
//! - `specterdocs.exe --shell-host icons`: auxiliar aislado para iconos.
//! - `specterdocs.exe --shell-host ops`: auxiliar aislado para menú contextual y operaciones.
//! - `specterdocs.exe --win-e`: residente mínimo que intercepta Win+E y abre SpecterDocs.
//! - `specterdocs.exe --register-win-e` / `--unregister-win-e`: Win+E abre SpecterDocs / vuelve al Explorador.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use ferrite_platform::protocol::Role;
use ferrite_platform::{host_server, ipc};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--shell-host") {
        let role = args.get(1).and_then(|r| Role::from_arg(r)).unwrap_or(Role::Ops);
        host_server::run(role);
    }
    ferrite_platform::quiet_critical_errors();
    match args.first().map(String::as_str) {
        Some("--register-win-e") => {
            let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| ferrite_platform::shellreg::register_win_e(&exe));
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        Some("--win-e") => ferrite_platform::wine::run(),
        Some("--register-folders") => {
            let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| ferrite_platform::shellreg::register_folders(&exe));
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        Some("--unregister-folders") => std::process::exit(if ferrite_platform::shellreg::unregister_folders().is_ok() { 0 } else { 1 }),
        // Instalar/quitar Win+E completo: registro + arranque con Windows + residente.
        Some("--install-win-e") => {
            use ferrite_platform::shellreg;
            let r = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| {
                shellreg::register_win_e(&exe)?;
                shellreg::set_autostart(&exe, true)?;
                std::process::Command::new(&exe).arg("--win-e").spawn().map_err(|e| e.to_string())?;
                Ok(())
            });
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        Some("--uninstall-win-e") => {
            use ferrite_platform::shellreg;
            ferrite_platform::wine::stop_running();
            let a = shellreg::unregister_win_e();
            let b = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| shellreg::set_autostart(&exe, false));
            std::process::exit(if a.is_ok() && b.is_ok() { 0 } else { 1 });
        }
        Some("--unregister-win-e") => std::process::exit(if ferrite_platform::shellreg::unregister_win_e().is_ok() { 0 } else { 1 }),
        _ => {}
    }

    let target: Option<PathBuf> = args.iter().find(|a| !a.starts_with("--")).map(|a| absolute(a.trim_matches('"')));
    let message = target.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();

    // ¿Ya hay una ventana? Le pasamos la ruta y salimos: abre en milisegundos.
    // `--window`: ventana suelta (una pestaña arrastrada fuera). No recibe las
    // aperturas de Win+E ni guarda la configuración: eso es cosa de la principal.
    let detached = args.iter().any(|a| a == "--window");
    if !detached && !args.iter().any(|a| a == "--new-instance") && ipc::send_to_running(&message) {
        return;
    }

    let (tx, rx) = crossbeam_channel::unbounded::<String>();
    let ctx_cell: Arc<OnceLock<eframe::egui::Context>> = Arc::new(OnceLock::new());
    let cell = ctx_cell.clone();
    let _ = (!detached).then(|| ipc::serve(move |msg| {
        let _ = tx.send(msg);
        ferrite_platform::restore_main_window();
        if let Some(ctx) = cell.get() {
            ctx.request_repaint();
        }
    }));

    if let Err(e) = ferrite_ui::run(target, rx, ctx_cell) {
        show_fatal(&format!("SpecterDocs no pudo iniciarse:\n\n{e}"));
    }
}

fn absolute(p: &str) -> PathBuf {
    // `"D:\"` llega como `D:"` (la barra final escapa la comilla): es la raíz de D:.
    let p = p.trim_end_matches('"');
    if p.len() == 2 && p.ends_with(':') {
        return PathBuf::from(format!("{p}\\"));
    }
    let path = PathBuf::from(p);
    if path.is_absolute() { path } else { std::env::current_dir().map(|d| d.join(&path)).unwrap_or(path) }
}

fn show_fatal(msg: &str) {
    // Sin consola (subsistema windows): el error se muestra en un cuadro de diálogo.
    let _ = std::process::Command::new("mshta")
        .arg(format!("javascript:alert({:?});close()", msg))
        .spawn();
}
