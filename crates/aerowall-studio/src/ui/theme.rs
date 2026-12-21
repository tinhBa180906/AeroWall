//! Dark-glass-inspired `egui` theme and Windows Unicode system font loader
//! (ensures Vietnamese diacritics like "Hà Nội" / "Đà Nẵng" render cleanly).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};
use tracing::info;

/// Accent cyan-blue used for primary buttons and active tabs.
pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
/// Emerald green for healthy `ActiveRender` engine status.
pub const STATUS_OK: Color32 = Color32::from_rgb(52, 211, 153);
/// Amber warning color for `EcoMode`, `Paused`, and WCAG low-contrast alerts.
pub const STATUS_WARN: Color32 = Color32::from_rgb(251, 191, 36);
/// Coral red for offline engine or validation errors.
pub const STATUS_ERR: Color32 = Color32::from_rgb(248, 113, 113);
/// Subtle card fill on dark slate canvas.
pub const CARD_BG: Color32 = Color32::from_rgb(22, 30, 46);
/// Subtle card border stroke.
pub const CARD_BORDER: Color32 = Color32::from_rgb(45, 58, 82);

/// Applies the `AeroWall` Studio dark-glass visual theme and installs Windows Unicode
/// system fonts (`Segoe UI` / `Arial`) into `egui` if available on disk.
pub fn configure_studio_theme_and_fonts(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(15, 21, 34);
    visuals.window_fill = Color32::from_rgb(18, 25, 40);
    visuals.extreme_bg_color = Color32::from_rgb(11, 16, 27);
    visuals.faint_bg_color = Color32::from_rgb(24, 33, 51);
    visuals.selection.bg_fill = Color32::from_rgb(24, 88, 132);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 41, 62);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(40, 56, 84);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.bg_fill = Color32::from_rgb(49, 71, 108);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    ctx.set_style(style);

    install_windows_unicode_fonts(ctx);
}

/// Renders a styled dark-glass section card.
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD_BG)
        .stroke(Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
}

fn install_windows_unicode_fonts(ctx: &egui::Context) {
    let win_dir =
        std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let fonts_dir = win_dir.join("Fonts");

    let candidates = [("segoe_ui", "segoeui.ttf"), ("arial", "arial.ttf")];
    let mut fonts = FontDefinitions::default();
    let mut loaded_any = false;

    for (key, filename) in candidates {
        let path = fonts_dir.join(filename);
        if let Ok(bytes) = fs::read(&path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(0, key.to_owned());
            }
            if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                family.push(key.to_owned());
            }
            info!(
                font = filename,
                "loaded Windows Unicode system font into egui"
            );
            loaded_any = true;
            break;
        }
    }

    if loaded_any {
        ctx.set_fonts(fonts);
    }
}
