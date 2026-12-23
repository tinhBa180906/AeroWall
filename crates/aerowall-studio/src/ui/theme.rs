//! Dark-glass-inspired `egui 0.31` theme (explicitly locked to Dark mode so Windows
//! Light theme never resets `CentralPanel` to white or text to black) and Windows Unicode
//! system font loader (`Segoe UI` / `Arial` for crisp Vietnamese diacritics).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};
use tracing::info;

/// Deep dark slate canvas fill for `CentralPanel`.
pub const PANEL_BG: Color32 = Color32::from_rgb(15, 21, 34);
/// Primary crisp light text color (`>= 13:1` contrast on `PANEL_BG` and `CARD_BG`).
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 242, 248);
/// Secondary muted light slate text color.
pub const TEXT_MUTED: Color32 = Color32::from_rgb(160, 174, 196);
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

/// Builds the locked dark-glass [`egui::Visuals`] with guaranteed light foreground text.
#[must_use]
pub fn build_dark_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = PANEL_BG;
    visuals.window_fill = Color32::from_rgb(18, 25, 40);
    visuals.extreme_bg_color = Color32::from_rgb(11, 16, 27);
    visuals.faint_bg_color = Color32::from_rgb(24, 33, 51);
    visuals.selection.bg_fill = Color32::from_rgb(24, 88, 132);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    visuals.widgets.noninteractive.bg_fill = CARD_BG;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, CARD_BORDER);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 41, 62);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(26, 36, 54);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, CARD_BORDER);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(40, 56, 84);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(36, 50, 76);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = Color32::from_rgb(49, 71, 108);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(42, 62, 94);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = Color32::from_rgb(34, 48, 72);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);

    visuals
}

/// Applies the `AeroWall` Studio dark-glass visual theme, locks `egui 0.31` to Dark mode
/// regardless of Windows OS light/dark preference, and installs Windows Unicode system fonts.
pub fn configure_studio_theme_and_fonts(ctx: &egui::Context) {
    let visuals = build_dark_visuals();

    // Explicitly lock egui 0.31 theme preference to Dark AND install dark visuals in both
    // theme slots so Windows OS Light Mode can never reset CentralPanel to white or text to black.
    ctx.options_mut(|o| {
        o.theme_preference = egui::ThemePreference::Dark;
    });
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });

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

/// Renders a full-width dark-glass section card that fills the available panel width cleanly.
pub fn full_width_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let target_width = (ui.available_width() - 28.0).max(200.0);
    card_frame().show(ui, |ui| {
        ui.set_min_width(target_width);
        add_contents(ui);
    });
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
