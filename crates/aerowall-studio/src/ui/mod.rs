//! `egui` UI modules for `aerowall-studio` (4 tabs + dark-glass theme).

pub mod presets_tab;
pub mod system_tab;
pub mod theme;
pub mod weather_tab;
pub mod widgets_tab;

use aerowall_core::models::{WhitelistMatchRule, WidgetType};

/// Top-level navigation tabs in `AeroWall` Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTab {
    /// Real-time city search, weather sliders, art styles, and custom background.
    Weather,
    /// Clock, Date, and Weather Badge typography inspector + Edit Overlay launcher.
    Widgets,
    /// Preset CRUD, `.awpreset` file import/export, and `AWP1:` Base64 sharing.
    Presets,
    /// FPS limit, Auto-Pause + Whitelist, Battery Eco Mode, Multi-Monitor, and HKCU Startup.
    System,
}

/// Ephemeral UI form buffers and feedback banners (kept separate from persisted `StudioController`).
#[derive(Debug)]
pub struct StudioUiState {
    /// Active navigation tab.
    pub active_tab: StudioTab,
    /// City search input box buffer (debounced at `400 ms`).
    pub city_query: String,
    /// Selected widget type in the Widgets inspector tab.
    pub selected_widget: WidgetType,
    /// Optional target monitor ID for per-monitor preset assignment & Edit Overlay launch.
    pub selected_monitor_id: Option<String>,
    /// New preset name input buffer.
    pub new_preset_name: String,
    /// Inline rename buffer for the active preset.
    pub rename_preset_buf: String,
    /// `AWP1:...` Base64 share string input/output buffer.
    pub share_code_buf: String,
    /// New Auto-Pause whitelist process pattern input.
    pub whitelist_process_input: String,
    /// Match rule for new whitelist entries.
    pub whitelist_rule_input: WhitelistMatchRule,
    /// Optional non-blocking status toast `(message, is_error)`.
    pub banner: Option<(String, bool)>,
    /// Notice banner shown when `--edit-layout` or "Launch Desktop Edit Overlay" is triggered.
    pub show_overlay_notice: bool,
}

impl StudioUiState {
    /// Initializes UI form state, focusing `Widgets` when `--edit-layout` was passed.
    #[must_use]
    pub fn new(edit_layout: bool, initial_preset_name: &str) -> Self {
        Self {
            active_tab: if edit_layout {
                StudioTab::Widgets
            } else {
                StudioTab::Weather
            },
            city_query: String::new(),
            selected_widget: WidgetType::Clock,
            selected_monitor_id: None,
            new_preset_name: String::new(),
            rename_preset_buf: initial_preset_name.to_owned(),
            share_code_buf: String::new(),
            whitelist_process_input: String::new(),
            whitelist_rule_input: WhitelistMatchRule::Exact,
            banner: None,
            show_overlay_notice: edit_layout,
        }
    }

    /// Sets an informational banner message.
    pub fn set_info(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), false));
    }

    /// Sets an error banner message.
    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), true));
    }
}
