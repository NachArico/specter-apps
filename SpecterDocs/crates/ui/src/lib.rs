//! Interfaz de SpecterDocs (egui + glow).
mod app;
mod bin;
mod config;
mod glyphs;
mod extras;
mod menu;
mod palette;
mod icons;
mod tab;
mod theme;
mod thumbs;
mod undo;
mod view;
mod watcher;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use crossbeam_channel::Receiver;
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub use app::FerriteApp;

impl eframe::App for FerriteApp {
    /// Se ejecuta aunque la ventana esté minimizada: aquí entra todo lo que llega
    /// de los hilos de trabajo (listados, auxiliares, IPC...).
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hwnd == 0 {
            if let Ok(h) = frame.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    self.hwnd = w.hwnd.get() as u64;
                    ferrite_platform::set_main_window(self.hwnd);
                }
            }
        }
        self.pump(ctx);
        self.sync_title_bar(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    #[cfg(feature = "glow")]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_now();
    }

    #[cfg(not(feature = "glow"))]
    fn on_exit(&mut self) {
        self.save_now();
    }
}

/// Arranca la ventana. `ctx_cell` recibe el contexto de egui en cuanto existe,
/// para que el hilo de IPC pueda despertar la ventana.
/// Ventana suelta creada al arrastrar una pestaña fuera.
pub fn is_detached() -> bool {
    std::env::args().any(|a| a == "--window")
}

pub fn run(initial: Option<PathBuf>, ipc_rx: Receiver<String>, ctx_cell: Arc<OnceLock<egui::Context>>) -> eframe::Result {
    let cfg = config::Config::load();
    // Que nunca se abra más grande que la pantalla ni fuera de ella.
    let detached = is_detached();
    let mut fitted = ferrite_platform::fit_window(cfg.window_pos, cfg.window);
    if detached {
        // Ventana suelta: donde se soltó la pestaña, con tamaño normal.
        let (x, y) = ferrite_platform::cursor_pos();
        let size = [cfg.window[0].min(1100.0), cfg.window[1].min(720.0)];
        let f = ferrite_platform::fit_window(Some([x as f32 - 120.0, y as f32 - 20.0]), size);
        fitted = (f.0, f.1, false);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SpecterDocs")
            .with_icon(std::sync::Arc::new(egui::IconData {
                rgba: include_bytes!("../../app/assets/icon-128.rgba").to_vec(),
                width: 128,
                height: 128,
            }))
            .with_app_id("SpecterDocs")
            .with_inner_size(fitted.1)
            .with_position(fitted.0)
            .with_maximized(!detached && (cfg.maximized || fitted.2))
            .with_min_inner_size([560.0, 360.0])
            .with_drag_and_drop(true),
        #[cfg(feature = "glow")]
        renderer: eframe::Renderer::Glow,
        #[cfg(not(feature = "glow"))]
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "SpecterDocs",
        options,
        Box::new(move |cc| {
            let _ = ctx_cell.set(cc.egui_ctx.clone());
            Ok(Box::new(FerriteApp::new(cc, cfg, initial, ipc_rx)))
        }),
    )
}
