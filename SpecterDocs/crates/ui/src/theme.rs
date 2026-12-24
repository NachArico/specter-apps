//! Aspecto tipo Fluent / Windows 11: fuentes del sistema, acento del usuario,
//! claro/oscuro según Windows, esquinas redondeadas y espaciado cómodo.
use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};

pub const ICON_FAMILY: &str = "fluent-icons";

pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    pub folder: Color32,
}

fn read_font(names: &[&str]) -> Option<Vec<u8>> {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    names.iter().find_map(|n| std::fs::read(dir.join("Fonts").join(n)).ok())
}

pub fn install(ctx: &egui::Context) -> Palette {
    let mut fonts = FontDefinitions::default();
    if let Some(ui) = read_font(&["SegUIVar.ttf", "segoeui.ttf"]) {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(ui)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    if let Some(mono) = read_font(&["CascadiaMono.ttf", "consola.ttf"]) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(mono)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    let mut icon_chain = Vec::new();
    if let Some(icons) = read_font(&["SegoeIcons.ttf", "segmdl2.ttf"]) {
        fonts.font_data.insert("icons".into(), Arc::new(FontData::from_owned(icons)));
        icon_chain.push("icons".to_string());
    }
    // Si no hay fuente de iconos, que al menos no reviente: cae en la proporcional.
    icon_chain.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name(ICON_FAMILY.into()), icon_chain);
    ctx.set_fonts(fonts);

    let dark = ferrite_platform::accent::prefers_dark().unwrap_or(true);
    let accent = ferrite_platform::accent::accent_rgb()
        .map(|(r, g, b)| Color32::from_rgb(r, g, b))
        .unwrap_or(Color32::from_rgb(0x00, 0x67, 0xC0));
    let pal = Palette { dark, accent, folder: Color32::from_rgb(0xF0, 0xC0, 0x4C) };
    ctx.set_visuals(visuals(&pal));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.scroll.floating = true;
        s.interaction.tooltip_delay = 0.4;
        for (_, font) in s.text_styles.iter_mut() {
            font.size = (font.size * 1.0).max(13.0);
        }
    });
    pal
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    let (bg, panel, faint, text) = if p.dark {
        (Color32::from_rgb(0x1C, 0x1C, 0x1C), Color32::from_rgb(0x20, 0x20, 0x20), Color32::from_rgb(0x2D, 0x2D, 0x2D), Color32::from_rgb(0xE6, 0xE6, 0xE6))
    } else {
        (Color32::from_rgb(0xF9, 0xF9, 0xF9), Color32::from_rgb(0xF3, 0xF3, 0xF3), Color32::from_rgb(0xE9, 0xE9, 0xE9), Color32::from_rgb(0x1A, 0x1A, 0x1A))
    };
    v.panel_fill = panel;
    v.window_fill = panel;
    v.extreme_bg_color = bg;
    v.faint_bg_color = faint;
    v.override_text_color = Some(text);
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.45 } else { 0.30 });
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    let r = CornerRadius::same(6);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.weak_bg_fill = faint;
    v.widgets.hovered.bg_fill = faint;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.weak_bg_fill = faint.gamma_multiply(1.2);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v
}

pub fn icon(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).family(FontFamily::Name(ICON_FAMILY.into())).size(size)
}
