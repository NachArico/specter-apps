//! Ventana eframe vacía (mismo renderer) para medir el coste fijo del driver gráfico.
#![windows_subsystem = "windows"]
use eframe::egui;
struct App;
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| ui.label("baseline"));
    }
}
fn main() -> eframe::Result {
    eframe::run_native("baseline", eframe::NativeOptions { renderer: eframe::Renderer::Glow, ..Default::default() }, Box::new(|_| Ok(Box::new(App))))
}
