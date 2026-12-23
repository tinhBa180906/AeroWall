//! Headless-testable `ViewModel` & SQLite WAL persistence controller for `aerowall-studio`,
//! including WCAG contrast verification (`NFR-USE-01`), Preset CRUD & `.awpreset`/Base64
//! codec (`FR-SYS-01`), Whitelist CRUD (`FR-SYS-03`), and debounced SQLite writes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aerowall_core::db::Storage;
use aerowall_core::models::{
    ArtStyle, AutoPauseWhitelistEntry, BgFitMode, LocationCache, MonitorProfile, Preset,
    PresetBundle, TempUnit, TextAlign, TimeFormat, UserSettings, WeatherMode, WeatherOverride,
    WhitelistMatchRule, WidgetAnchor, WidgetLayout, WidgetType, now_utc_rfc3339,
};
use aerowall_core::preset_codec::{PresetDocument, write_atomic};
use aerowall_core::weather::GeocodingCandidate;
use anyhow::Context;
use uuid::Uuid;

/// Delay after the last slider drag before flushing dirty override/widget state to SQLite.
pub const DEBOUNCE_SAVE_DELAY: Duration = Duration::from_millis(300);

/// WCAG 2.1 AA minimum contrast ratio for large display typography (`NFR-USE-01`).
pub const LOW_CONTRAST_THRESHOLD: f32 = 3.0;

/// Parses a strict `#RRGGBB` string into `[r, g, b]` bytes.
#[must_use]
pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
    let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
    let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
    Some([r, g, b])
}

/// Formats `[r, g, b]` bytes into uppercase `#RRGGBB`.
#[must_use]
pub fn format_rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Computes the WCAG 2.1 contrast ratio `(L1 + 0.05) / (L2 + 0.05)` in `[1.0, 21.0]`.
#[must_use]
pub fn compute_hex_contrast_ratio(fg_hex: &str, bg_hex: &str) -> Option<f32> {
    let fg = relative_luminance(parse_hex_rgb(fg_hex)?);
    let bg = relative_luminance(parse_hex_rgb(bg_hex)?);
    let (lighter, darker) = if fg >= bg { (fg, bg) } else { (bg, fg) };
    Some((lighter + 0.05) / (darker + 0.05))
}

/// Returns `true` if the foreground/background hex pair falls below [`LOW_CONTRAST_THRESHOLD`] (`3.0`).
#[must_use]
pub fn is_low_contrast(fg_hex: &str, bg_hex: &str) -> bool {
    compute_hex_contrast_ratio(fg_hex, bg_hex).is_some_and(|ratio| ratio < LOW_CONTRAST_THRESHOLD)
}

fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let linearize = |channel: u8| -> f32 {
        let s = f32::from(channel) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linearize(rgb[0]) + 0.7152 * linearize(rgb[1]) + 0.0722 * linearize(rgb[2])
}

/// Decoupled Studio `ViewModel` & SQLite WAL repository controller (runs without any GUI window).
#[derive(Debug)]
pub struct StudioController {
    storage: Storage,
    /// Persisted singleton user settings.
    pub settings: UserSettings,
    /// All available presets ordered by default/name.
    pub presets: Vec<Preset>,
    /// Currently active preset aggregate (metadata, weather override, widgets).
    pub active_bundle: PresetBundle,
    /// Persisted Auto-Pause whitelist entries.
    pub whitelist: Vec<AutoPauseWhitelistEntry>,
    /// Synchronized display monitor profiles from SQLite `monitor_profiles`.
    pub monitor_profiles: Vec<MonitorProfile>,
    /// Currently selected city/location row, if configured.
    pub active_location: Option<LocationCache>,
    /// Local Preview Time of Day slider value (`0.0..=23.98`).
    pub preview_time_hours: f32,
    dirty_override_since: Option<Instant>,
    dirty_widgets: BTreeMap<String, Instant>,
}

impl StudioController {
    /// Opens SQLite WAL storage at `db_path` and loads initial Studio state.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot be opened or migrated.
    pub fn open(db_path: &Path) -> anyhow::Result<Self> {
        let storage = Storage::open(db_path)
            .with_context(|| format!("failed opening Studio SQLite DB at {}", db_path.display()))?;
        Self::from_storage(storage)
    }

    /// Initializes a controller from an already-opened [`Storage`] (including in-memory DBs).
    ///
    /// # Errors
    /// Returns an error if initial settings or preset bundle cannot be loaded.
    pub fn from_storage(storage: Storage) -> anyhow::Result<Self> {
        let settings = storage.get_settings()?;
        let presets = storage.list_presets()?;
        let active_bundle = load_active_bundle(&storage, &settings, &presets)?;
        let whitelist = storage.list_whitelist()?;
        let monitor_profiles = storage.list_monitor_profiles().unwrap_or_default();
        let active_location = storage.get_active_location()?;

        Ok(Self {
            storage,
            settings,
            presets,
            active_bundle,
            whitelist,
            monitor_profiles,
            active_location,
            preview_time_hours: 12.0,
            dirty_override_since: None,
            dirty_widgets: BTreeMap::new(),
        })
    }

    /// Reloads all lists and the active bundle from SQLite WAL.
    ///
    /// # Errors
    /// Returns an error if any SQLite query fails.
    pub fn reload_all(&mut self) -> anyhow::Result<()> {
        self.settings = self.storage.get_settings()?;
        self.presets = self.storage.list_presets()?;
        self.active_bundle = load_active_bundle(&self.storage, &self.settings, &self.presets)?;
        self.whitelist = self.storage.list_whitelist()?;
        self.monitor_profiles = self.storage.list_monitor_profiles().unwrap_or_default();
        self.active_location = self.storage.get_active_location()?;
        Ok(())
    }

    /// Assigns `preset_id` to `monitor_id` in SQLite `monitor_profiles` (`Independent` mode).
    ///
    /// # Errors
    /// Returns an error if SQLite update fails.
    pub fn assign_monitor_preset(
        &mut self,
        monitor_id: &str,
        preset_id: Option<&str>,
    ) -> anyhow::Result<()> {
        self.storage.set_monitor_preset(monitor_id, preset_id)?;
        self.monitor_profiles = self.storage.list_monitor_profiles()?;
        Ok(())
    }

    /// Marks the active `weather_override` as dirty for debounced SQLite persistence (`300 ms`).
    pub fn mark_override_dirty(&mut self, now: Instant) {
        self.dirty_override_since = Some(now);
    }

    /// Marks a specific widget layout as dirty for debounced SQLite persistence (`300 ms`).
    pub fn mark_widget_dirty(&mut self, widget_id: &str, now: Instant) {
        self.dirty_widgets.insert(widget_id.to_owned(), now);
    }

    /// Flushes any dirty weather override or widget layouts whose `300 ms` debounce window elapsed.
    ///
    /// # Errors
    /// Returns an error if SQLite persistence fails.
    pub fn flush_due_saves(&mut self, now: Instant) -> anyhow::Result<bool> {
        let mut flushed = false;
        if let Some(since) = self.dirty_override_since
            && now.saturating_duration_since(since) >= DEBOUNCE_SAVE_DELAY
        {
            self.dirty_override_since = None;
            self.storage
                .upsert_weather_override(&self.active_bundle.weather_override)?;
            flushed = true;
        }

        let due_ids: Vec<String> = self
            .dirty_widgets
            .iter()
            .filter(|(_, since)| now.saturating_duration_since(**since) >= DEBOUNCE_SAVE_DELAY)
            .map(|(id, _)| id.clone())
            .collect();

        for id in due_ids {
            self.dirty_widgets.remove(&id);
            if let Some(widget) = self
                .active_bundle
                .widgets
                .iter()
                .find(|w| w.widget_id == id)
            {
                self.storage.upsert_widget_layout(widget)?;
                flushed = true;
            }
        }
        Ok(flushed)
    }

    /// Immediately flushes all pending debounced writes (called on window close or preset switch).
    ///
    /// # Errors
    /// Returns an error if SQLite persistence fails.
    pub fn flush_all_pending_saves(&mut self) -> anyhow::Result<()> {
        if self.dirty_override_since.take().is_some() {
            self.storage
                .upsert_weather_override(&self.active_bundle.weather_override)?;
        }
        let pending_ids: Vec<String> = self.dirty_widgets.keys().cloned().collect();
        self.dirty_widgets.clear();
        for id in pending_ids {
            if let Some(widget) = self
                .active_bundle
                .widgets
                .iter()
                .find(|w| w.widget_id == id)
            {
                self.storage.upsert_widget_layout(widget)?;
            }
        }
        Ok(())
    }

    /// Persists the active `Preset` metadata (art style, weather mode, custom bg path/fit mode).
    ///
    /// # Errors
    /// Returns an error if validation or SQLite update fails.
    pub fn save_active_preset_metadata(&mut self) -> anyhow::Result<()> {
        self.active_bundle.preset.updated_at = now_utc_rfc3339();
        self.storage.update_preset(&self.active_bundle.preset)?;
        self.presets = self.storage.list_presets()?;
        Ok(())
    }

    /// Persists singleton `UserSettings`.
    ///
    /// # Errors
    /// Returns an error if validation or SQLite update fails.
    pub fn save_settings(&mut self) -> anyhow::Result<()> {
        self.storage.update_settings(&self.settings)?;
        Ok(())
    }

    /// Saves a chosen [`GeocodingCandidate`] into `location_cache` and updates `active_location_id`.
    ///
    /// # Errors
    /// Returns an error if SQLite insert or settings update fails.
    pub fn select_geocoding_candidate(
        &mut self,
        candidate: &GeocodingCandidate,
    ) -> anyhow::Result<LocationCache> {
        let display_name = match (&candidate.admin1, &candidate.country) {
            (Some(admin), Some(country)) if !admin.is_empty() && !country.is_empty() => {
                format!("{}, {}, {}", candidate.name, admin, country)
            }
            (_, Some(country)) if !country.is_empty() => {
                format!("{}, {}", candidate.name, country)
            }
            _ => candidate.name.clone(),
        };

        let existing_id = self
            .active_location
            .as_ref()
            .map_or(0, |loc| loc.location_id);

        let cache = LocationCache {
            location_id: existing_id,
            city_name: display_name,
            latitude: candidate.latitude,
            longitude: candidate.longitude,
            wmo_code: 0,
            temp_c: 22.0,
            wind_kph: 5.0,
            sunrise: "06:00".to_owned(),
            sunset: "18:00".to_owned(),
            // Use an old timestamp so aerowall-engine immediately fetches fresh live data.
            fetched_at: "2000-01-01T00:00:00Z".to_owned(),
        };

        let location_id = self.storage.upsert_location_cache(&cache)?;
        let saved = self.storage.get_location(location_id)?;
        self.settings.active_location_id = Some(location_id);
        self.storage.update_settings(&self.settings)?;
        self.active_location = Some(saved.clone());
        Ok(saved)
    }

    /// Switches active preset and updates `user_settings.active_preset_id`.
    ///
    /// # Errors
    /// Returns an error if the preset does not exist or DB update fails.
    pub fn select_active_preset(&mut self, preset_id: &str) -> anyhow::Result<()> {
        self.flush_all_pending_saves()?;
        let bundle = self.storage.get_preset_bundle(preset_id)?;
        self.settings.active_preset_id = Some(bundle.preset.preset_id.clone());
        self.storage.update_settings(&self.settings)?;
        self.active_bundle = bundle;
        self.presets = self.storage.list_presets()?;
        Ok(())
    }

    /// Creates a new preset with sensible default override and widgets, and selects it.
    ///
    /// # Errors
    /// Returns an error if validation or SQLite insert fails.
    pub fn create_preset(&mut self, name: &str) -> anyhow::Result<Preset> {
        let trimmed = name.trim();
        let now = now_utc_rfc3339();
        let preset_id = Uuid::new_v4().to_string();
        let preset = Preset {
            preset_id: preset_id.clone(),
            name: trimmed.to_owned(),
            art_style: ArtStyle::MinimalAtmosphere,
            weather_mode: WeatherMode::Realtime,
            bg_image_path: None,
            bg_fit_mode: BgFitMode::Fill,
            is_default: false,
            created_at: now.clone(),
            updated_at: now,
        };
        let weather_override = WeatherOverride {
            preset_id: preset_id.clone(),
            ..WeatherOverride::default()
        };
        let widgets = default_widgets_for_preset(&preset_id);
        let bundle = PresetBundle {
            preset: preset.clone(),
            weather_override,
            widgets,
        };

        self.storage.create_preset(&bundle)?;
        self.select_active_preset(&preset_id)?;
        Ok(preset)
    }

    /// Duplicates `source_preset_id` under `new_name` and selects the duplicate.
    ///
    /// # Errors
    /// Returns an error if the source preset is missing or name is invalid.
    pub fn duplicate_preset(
        &mut self,
        source_preset_id: &str,
        new_name: &str,
    ) -> anyhow::Result<Preset> {
        self.flush_all_pending_saves()?;
        let duplicated = self
            .storage
            .duplicate_preset(source_preset_id, new_name.trim())?;
        let preset = duplicated.preset.clone();
        self.select_active_preset(&preset.preset_id)?;
        Ok(preset)
    }

    /// Renames `preset_id` to `new_name`.
    ///
    /// # Errors
    /// Returns an error if the name is invalid or preset is missing.
    pub fn rename_preset(&mut self, preset_id: &str, new_name: &str) -> anyhow::Result<()> {
        self.storage.rename_preset(preset_id, new_name.trim())?;
        self.reload_all()?;
        Ok(())
    }

    /// Marks `preset_id` as the default preset.
    ///
    /// # Errors
    /// Returns an error if the preset is missing.
    pub fn set_default_preset(&mut self, preset_id: &str) -> anyhow::Result<()> {
        self.storage.set_default_preset(preset_id)?;
        self.reload_all()?;
        Ok(())
    }

    /// Deletes `preset_id` (enforcing `aerowall-core`'s last-preset guard).
    ///
    /// # Errors
    /// Returns an error if attempting to delete the last remaining preset or DB fails.
    pub fn delete_preset(&mut self, preset_id: &str) -> anyhow::Result<()> {
        self.flush_all_pending_saves()?;
        self.storage.delete_preset(preset_id)?;
        self.reload_all()?;
        Ok(())
    }

    /// Exports `preset_id` to a `.awpreset` (JSON) or `.toml` file using `write_atomic` (`NFR-REL-02`).
    ///
    /// # Errors
    /// Returns an error if serialization or atomic file write fails.
    pub fn export_preset_to_file(&mut self, preset_id: &str, path: &Path) -> anyhow::Result<()> {
        self.flush_all_pending_saves()?;
        let bundle = self.storage.get_preset_bundle(preset_id)?;
        let doc = PresetDocument::from_bundle(bundle);
        let is_toml = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
        let serialized = if is_toml {
            doc.to_toml_string()?
        } else {
            doc.to_json_pretty()?
        };
        write_atomic(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Imports a `.awpreset` (JSON or TOML) file, validates `schema_version` & constraints,
    /// assigns fresh UUIDs to avoid ID collisions, inserts into SQLite, and activates it.
    ///
    /// # Errors
    /// Returns an error on I/O, malformed syntax, unsupported `schema_version`, or validation failure.
    pub fn import_preset_from_file(&mut self, path: &Path) -> anyhow::Result<Preset> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("failed reading preset file {}", path.display()))?;
        let is_toml = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"));

        let doc = if is_toml {
            PresetDocument::from_toml(&content)?
        } else {
            PresetDocument::from_json(&content).or_else(|_| PresetDocument::from_toml(&content))?
        };
        self.import_validated_document(doc)
    }

    /// Exports `preset_id` as an `AWP1:` prefixed Base64 share string (`FR-SYS-01`).
    ///
    /// # Errors
    /// Returns an error if serialization fails.
    pub fn export_preset_base64(&mut self, preset_id: &str) -> anyhow::Result<String> {
        self.flush_all_pending_saves()?;
        let bundle = self.storage.get_preset_bundle(preset_id)?;
        let doc = PresetDocument::from_bundle(bundle);
        Ok(doc.to_base64_share()?)
    }

    /// Decodes an `AWP1:` Base64 share string, validates it, inserts into SQLite, and activates it.
    ///
    /// # Errors
    /// Returns an error on invalid prefix, Base64/JSON error, unsupported `schema_version`, or validation error.
    pub fn import_preset_base64(&mut self, code: &str) -> anyhow::Result<Preset> {
        let doc = PresetDocument::from_base64_share(code)?;
        self.import_validated_document(doc)
    }

    fn import_validated_document(&mut self, doc: PresetDocument) -> anyhow::Result<Preset> {
        let mut bundle = doc.into_validated_bundle()?;
        let now = now_utc_rfc3339();
        let new_preset_id = Uuid::new_v4().to_string();

        bundle.preset.preset_id.clone_from(&new_preset_id);
        bundle.preset.is_default = false;
        bundle.preset.created_at.clone_from(&now);
        bundle.preset.updated_at = now;
        bundle.weather_override.preset_id.clone_from(&new_preset_id);
        for w in &mut bundle.widgets {
            w.widget_id = Uuid::new_v4().to_string();
            w.preset_id.clone_from(&new_preset_id);
        }

        self.storage.create_preset(&bundle)?;
        let preset = bundle.preset;
        self.select_active_preset(&preset.preset_id)?;
        Ok(preset)
    }

    /// Adds a process pattern to `autopause_whitelist` (`FR-SYS-03`).
    ///
    /// # Errors
    /// Returns an error on empty pattern or duplicate conflict.
    pub fn add_whitelist_entry(
        &mut self,
        process_name: &str,
        match_rule: WhitelistMatchRule,
    ) -> anyhow::Result<i64> {
        let id = self.storage.add_whitelist_entry(process_name, match_rule)?;
        self.whitelist = self.storage.list_whitelist()?;
        Ok(id)
    }

    /// Removes a whitelist entry by `whitelist_id`.
    ///
    /// # Errors
    /// Returns an error if the ID does not exist.
    pub fn remove_whitelist_entry(&mut self, whitelist_id: i64) -> anyhow::Result<()> {
        self.storage.remove_whitelist_entry(whitelist_id)?;
        self.whitelist = self.storage.list_whitelist()?;
        Ok(())
    }

    /// Updates HKCU `Launch at Windows Startup` for sibling `aerowall-engine.exe` and persists
    /// `user_settings.auto_start` to SQLite (`FR-SYS-03`, `NFR-SEC-01`).
    ///
    /// # Errors
    /// Returns an error if HKCU Registry update or SQLite persistence fails.
    pub fn set_auto_start(&mut self, enabled: bool) -> anyhow::Result<()> {
        let engine_exe = resolve_engine_exe_path();
        aerowall_win32::startup::set_startup_enabled(enabled, &engine_exe)?;
        self.settings.auto_start = enabled;
        self.storage.update_settings(&self.settings)?;
        Ok(())
    }
}

fn resolve_engine_exe_path() -> PathBuf {
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        return dir.join("aerowall-engine.exe");
    }
    PathBuf::from("aerowall-engine.exe")
}

fn load_active_bundle(
    storage: &Storage,
    settings: &UserSettings,
    presets: &[Preset],
) -> anyhow::Result<PresetBundle> {
    if let Some(ref active_id) = settings.active_preset_id
        && let Ok(bundle) = storage.get_preset_bundle(active_id)
    {
        return Ok(bundle);
    }
    let first = presets
        .first()
        .ok_or_else(|| anyhow::anyhow!("database contains zero presets"))?;
    Ok(storage.get_preset_bundle(&first.preset_id)?)
}

fn default_widgets_for_preset(preset_id: &str) -> Vec<WidgetLayout> {
    vec![
        WidgetLayout {
            widget_id: Uuid::new_v4().to_string(),
            preset_id: preset_id.to_owned(),
            widget_type: WidgetType::Clock,
            enabled: true,
            pos_x_pct: 0.5,
            pos_y_pct: 0.28,
            anchor: WidgetAnchor::Center,
            font_family: "Segoe UI".to_owned(),
            font_size: 96,
            font_weight: 600,
            text_align: TextAlign::Center,
            color_hex: "#FFFFFF".to_owned(),
            opacity: 0.95,
            shadow_enabled: true,
            shadow_color: "#000000".to_owned(),
            time_format: TimeFormat::H24,
            show_seconds: false,
            date_format: "%A, %d %B".to_owned(),
            temp_unit: TempUnit::C,
        },
        WidgetLayout {
            widget_id: Uuid::new_v4().to_string(),
            preset_id: preset_id.to_owned(),
            widget_type: WidgetType::Date,
            enabled: true,
            pos_x_pct: 0.5,
            pos_y_pct: 0.38,
            anchor: WidgetAnchor::Center,
            font_family: "Segoe UI".to_owned(),
            font_size: 28,
            font_weight: 400,
            text_align: TextAlign::Center,
            color_hex: "#F0F4F8".to_owned(),
            opacity: 0.90,
            shadow_enabled: true,
            shadow_color: "#000000".to_owned(),
            time_format: TimeFormat::H24,
            show_seconds: false,
            date_format: "%A, %d %B %Y".to_owned(),
            temp_unit: TempUnit::C,
        },
        WidgetLayout {
            widget_id: Uuid::new_v4().to_string(),
            preset_id: preset_id.to_owned(),
            widget_type: WidgetType::WeatherBadge,
            enabled: true,
            pos_x_pct: 0.5,
            pos_y_pct: 0.44,
            anchor: WidgetAnchor::Center,
            font_family: "Segoe UI".to_owned(),
            font_size: 24,
            font_weight: 500,
            text_align: TextAlign::Center,
            color_hex: "#E2ECF5".to_owned(),
            opacity: 0.92,
            shadow_enabled: true,
            shadow_color: "#000000".to_owned(),
            time_format: TimeFormat::H24,
            show_seconds: false,
            date_format: "%A, %d %B".to_owned(),
            temp_unit: TempUnit::C,
        },
    ]
}

/// 1-click desktop widget positioning presets (`FEAT-1.2.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetPositionPreset {
    /// Upper-left safe-area corner.
    TopLeft,
    /// Upper-center Apple Lock-Screen position.
    TopCenter,
    /// Upper-right safe-area corner.
    TopRight,
    /// Centered on the desktop.
    Center,
    /// Lower-left safe-area corner (above taskbar).
    BottomLeft,
    /// Lower-right safe-area corner (above taskbar).
    BottomRight,
}

impl WidgetPositionPreset {
    /// All 6 position presets in display order.
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::Center,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    /// Human-readable label for UI buttons.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopCenter => "Top Center",
            Self::TopRight => "Top Right",
            Self::Center => "Center",
            Self::BottomLeft => "Bottom Left",
            Self::BottomRight => "Bottom Right",
        }
    }

    /// Returns safe-area normalized `(pos_x_pct, pos_y_pct, anchor, text_align)`.
    #[must_use]
    pub const fn layout_coords(self) -> (f32, f32, WidgetAnchor, TextAlign) {
        match self {
            Self::TopLeft => (0.06, 0.12, WidgetAnchor::TopLeft, TextAlign::Left),
            Self::TopCenter => (0.50, 0.24, WidgetAnchor::Center, TextAlign::Center),
            Self::TopRight => (0.94, 0.12, WidgetAnchor::TopRight, TextAlign::Right),
            Self::Center => (0.50, 0.50, WidgetAnchor::Center, TextAlign::Center),
            Self::BottomLeft => (0.06, 0.86, WidgetAnchor::BottomLeft, TextAlign::Left),
            Self::BottomRight => (0.94, 0.86, WidgetAnchor::BottomRight, TextAlign::Right),
        }
    }
}

/// Applies a [`WidgetPositionPreset`] cleanly to `widget`.
pub fn apply_widget_position_preset(widget: &mut WidgetLayout, preset: WidgetPositionPreset) {
    let (x, y, anchor, align) = preset.layout_coords();
    widget.pos_x_pct = x;
    widget.pos_y_pct = y;
    widget.anchor = anchor;
    widget.text_align = align;
}
