//! Shared live runtime state for `aerowall-engine`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use aerowall_core::db::Storage;
use aerowall_core::ipc::{EngineRuntimeState, EngineStatusSnapshot};
use aerowall_core::models::{
    ArtStyle, AutoPauseMode, AutoPauseWhitelistEntry, LocationCache, MonitorProfile, PresetBundle,
    UserSettings, WeatherMode, WeatherOverride, WidgetLayout,
};
use aerowall_core::multimonitor::select_widgets_for_monitor;
use aerowall_core::weather::{
    LiveWeatherReading, ResolvedWeatherParams, map_location_cache_to_params, map_wmo_to_params,
    parse_sun_time_minutes,
};
use aerowall_win32::display::MonitorInfo;

use crate::config::{ArtStylePreview, WeatherPreview};

/// Live mutable state shared between the render loop and the Named Pipe IPC server.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct EngineState {
    /// Path to SQLite WAL database for config reload and preset switching.
    pub db_path: PathBuf,
    /// Current runtime state machine phase.
    pub runtime_state: EngineRuntimeState,
    /// Persisted singleton user settings.
    pub settings: UserSettings,
    /// Currently loaded global active preset aggregate.
    pub active_bundle: PresetBundle,
    /// Per-preset bundle cache for `MultiMonitorMode::Independent` surfaces.
    pub preset_bundles: HashMap<String, PresetBundle>,
    /// Synchronized monitor profiles from SQLite `monitor_profiles`.
    pub monitor_profiles: Vec<MonitorProfile>,
    /// Active live manual weather override (updated immediately by IPC sliders).
    pub live_weather: WeatherOverride,
    /// Latest live weather snapshot fetched from Open-Meteo (`WeatherMode::Realtime`).
    pub live_weather_reading: Option<LiveWeatherReading>,
    /// Cached SQLite `LocationCache` row for offline fallback and sunrise/sunset times.
    pub cached_location: Option<LocationCache>,
    /// Cached live widget layout updates received via IPC (rendered in Layer 3).
    pub live_widgets: Vec<WidgetLayout>,
    /// Monotonic revision incremented on any widget layout hot-reload.
    pub widget_revision: u64,
    /// Auto-Pause process whitelist loaded from SQLite (`autopause_whitelist`).
    pub whitelist: Vec<AutoPauseWhitelistEntry>,
    /// Per-monitor paused set when `AutoPauseMode::PerMonitor` is active.
    pub paused_monitors: HashSet<String>,
    /// Whether currently in `EditPreview` mode (immune to fullscreen Auto-Pause).
    pub in_edit_preview: bool,
    /// Target monitor ID when `EditPreview` is scoped to a single monitor (`None` = all).
    pub edit_preview_monitor: Option<String>,
    /// Whether explicitly paused by user (`SetPaused(true)`).
    pub paused_by_user: bool,
    /// Whether automatically paused by fullscreen/maximized watchdog.
    pub paused_by_fullscreen: bool,
    /// Whether currently running on battery power.
    pub on_battery: bool,
    /// Optional time-of-day override in hours (`0.0..=24.0`).
    pub time_override_hours: Option<f32>,
    /// True when the latest weather change came from a live manual slider (`0.08s` transition).
    pub last_update_was_slider: bool,
    /// Optional non-persisted storm flag for `--weather-preview storm`.
    pub preview_thunderstorm: bool,
    /// Set true whenever monitor topology, multi-monitor mode, or per-monitor presets change.
    pub topology_rebuild_requested: bool,
}

impl EngineState {
    /// Loads initial settings and active preset bundle from SQLite WAL storage.
    ///
    /// # Errors
    /// Returns an error if SQLite storage cannot be opened or no preset exists.
    pub fn load_from_db(
        db_path: PathBuf,
        time_override_hours: Option<f32>,
    ) -> anyhow::Result<Self> {
        let storage = Storage::open(&db_path)?;
        let (settings, bundle) = load_active_bundle(&storage)?;
        let cached_location = storage.get_active_location().ok().flatten();
        let whitelist = storage.list_whitelist().unwrap_or_default();
        let monitor_profiles = storage.list_monitor_profiles().unwrap_or_default();
        let preset_bundles = load_referenced_bundles(&storage, &bundle, &monitor_profiles);
        let live_weather = bundle.weather_override.clone();
        let live_widgets = bundle.widgets.clone();

        Ok(Self {
            db_path,
            runtime_state: EngineRuntimeState::Initializing,
            settings,
            active_bundle: bundle,
            preset_bundles,
            monitor_profiles,
            live_weather,
            live_weather_reading: None,
            cached_location,
            live_widgets,
            widget_revision: 1,
            whitelist,
            paused_monitors: HashSet::new(),
            in_edit_preview: false,
            edit_preview_monitor: None,
            paused_by_user: false,
            paused_by_fullscreen: false,
            on_battery: false,
            time_override_hours,
            last_update_was_slider: false,
            preview_thunderstorm: false,
            topology_rebuild_requested: false,
        })
    }

    /// Reloads settings, active preset bundle, monitor profiles, and per-monitor bundles from SQLite WAL.
    ///
    /// # Errors
    /// Returns an error if database read fails.
    pub fn reload_from_db(&mut self) -> anyhow::Result<()> {
        let storage = Storage::open(&self.db_path)?;
        let (settings, bundle) = load_active_bundle(&storage)?;
        let mode_changed = settings.multi_monitor_mode != self.settings.multi_monitor_mode;
        self.cached_location = storage.get_active_location().ok().flatten();
        self.whitelist = storage.list_whitelist().unwrap_or_default();
        self.monitor_profiles = storage.list_monitor_profiles().unwrap_or_default();
        self.preset_bundles = load_referenced_bundles(&storage, &bundle, &self.monitor_profiles);
        self.settings = settings;
        self.live_weather = bundle.weather_override.clone();
        self.live_widgets.clone_from(&bundle.widgets);
        self.active_bundle = bundle;
        self.last_update_was_slider = false;
        self.preview_thunderstorm = false;
        if mode_changed {
            self.topology_rebuild_requested = true;
        }
        self.recompute_runtime_state();
        Ok(())
    }

    /// Synchronizes enumerated Windows monitors into SQLite `monitor_profiles` while preserving
    /// any user-assigned `active_preset_id` per monitor.
    pub fn sync_monitors_to_db(&mut self, monitors: &[MonitorInfo]) {
        let Ok(storage) = Storage::open(&self.db_path) else {
            return;
        };
        let existing = storage.list_monitor_profiles().unwrap_or_default();
        for mon in monitors {
            let assigned_preset = existing
                .iter()
                .find(|p| p.monitor_id == mon.monitor_id)
                .and_then(|p| p.active_preset_id.clone());
            let profile = mon.to_monitor_profile(assigned_preset);
            let _ = storage.upsert_monitor_profile(&profile);
        }
        if let Ok(updated) = storage.list_monitor_profiles() {
            self.preset_bundles = load_referenced_bundles(&storage, &self.active_bundle, &updated);
            self.monitor_profiles = updated;
        }
    }

    /// Switches active preset globally (`monitor_id == None`) or for a specific monitor
    /// (`monitor_id == Some(id)`) in `MultiMonitorMode::Independent`.
    ///
    /// # Errors
    /// Returns an error if the preset or monitor profile cannot be updated in SQLite.
    pub fn switch_preset_for_target(
        &mut self,
        preset_id: &str,
        monitor_id: Option<&str>,
    ) -> anyhow::Result<()> {
        if let Some(mid) = monitor_id {
            let storage = Storage::open(&self.db_path)?;
            let bundle = storage.get_preset_bundle(preset_id)?;
            storage.set_monitor_preset(mid, Some(&bundle.preset.preset_id))?;
            self.monitor_profiles = storage.list_monitor_profiles()?;
            self.preset_bundles
                .insert(bundle.preset.preset_id.clone(), bundle);
            self.topology_rebuild_requested = true;
            return Ok(());
        }
        self.switch_preset(preset_id)
    }

    /// Resolves the [`PresetBundle`] for `preset_id`, falling back to `active_bundle`.
    #[must_use]
    pub fn bundle_for_preset(&self, preset_id: &str) -> &PresetBundle {
        if preset_id == self.active_bundle.preset.preset_id {
            &self.active_bundle
        } else {
            self.preset_bundles
                .get(preset_id)
                .unwrap_or(&self.active_bundle)
        }
    }

    /// Resolves effective weather parameters for a specific surface's `preset_id`.
    #[must_use]
    pub fn effective_weather_params_for_preset(&self, preset_id: &str) -> ResolvedWeatherParams {
        if preset_id == self.active_bundle.preset.preset_id {
            return self.effective_weather_params();
        }
        let bundle = self.bundle_for_preset(preset_id);
        match bundle.preset.weather_mode {
            WeatherMode::Override => ResolvedWeatherParams::from_override(&bundle.weather_override),
            WeatherMode::Realtime => {
                if let Some(ref reading) = self.live_weather_reading {
                    map_wmo_to_params(reading)
                } else if let Some(ref cache) = self.cached_location {
                    map_location_cache_to_params(cache)
                } else {
                    ResolvedWeatherParams::default()
                }
            }
        }
    }

    /// Resolves widgets for a specific surface (`preset_id` + optional `monitor_id`).
    #[must_use]
    pub fn widgets_for_surface(
        &self,
        preset_id: &str,
        monitor_id: Option<&str>,
    ) -> Vec<WidgetLayout> {
        if preset_id == self.active_bundle.preset.preset_id {
            select_widgets_for_monitor(&self.live_widgets, monitor_id)
        } else {
            let bundle = self.bundle_for_preset(preset_id);
            select_widgets_for_monitor(&bundle.widgets, monitor_id)
        }
    }

    /// Switches active preset by UUID from SQLite WAL.
    ///
    /// # Errors
    /// Returns an error if the preset is not found in SQLite.
    pub fn switch_preset(&mut self, preset_id: &str) -> anyhow::Result<()> {
        let storage = Storage::open(&self.db_path)?;
        let bundle = storage.get_preset_bundle(preset_id)?;
        let mut settings = storage.get_settings()?;
        settings.active_preset_id = Some(bundle.preset.preset_id.clone());
        storage.update_settings(&settings)?;

        self.settings = settings;
        self.live_weather = bundle.weather_override.clone();
        self.live_widgets.clone_from(&bundle.widgets);
        self.active_bundle = bundle;
        self.last_update_was_slider = false;
        self.preview_thunderstorm = false;
        Ok(())
    }

    /// Applies an immediate live manual weather override without blocking the render loop.
    pub fn apply_live_weather(&mut self, override_cfg: WeatherOverride) {
        self.live_weather = override_cfg;
        self.active_bundle.preset.weather_mode = WeatherMode::Override;
        self.last_update_was_slider = true;
        self.preview_thunderstorm = false;
    }

    /// Applies non-persisted CLI preview overrides strictly in memory (never mutates SQLite).
    pub fn apply_cli_previews(
        &mut self,
        weather: Option<WeatherPreview>,
        art_style: Option<ArtStylePreview>,
    ) {
        if let Some(style) = art_style {
            self.active_bundle.preset.art_style = match style {
                ArtStylePreview::Minimal => ArtStyle::MinimalAtmosphere,
                ArtStylePreview::Pixel => ArtStyle::PixelArt,
            };
        }
        if let Some(preview) = weather {
            let (ov, storm) = match preview {
                WeatherPreview::Clear => (
                    WeatherOverride {
                        cloud_density: 0.08,
                        rain_intensity: 0.0,
                        snow_intensity: 0.0,
                        wind_speed: 0.10,
                        wind_angle: 0,
                        fog_level: 0.0,
                        sky_tint: "#4A90E2".to_owned(),
                        ..WeatherOverride::default()
                    },
                    false,
                ),
                WeatherPreview::Cloudy => (
                    WeatherOverride {
                        cloud_density: 0.82,
                        rain_intensity: 0.0,
                        snow_intensity: 0.0,
                        wind_speed: 0.30,
                        wind_angle: 12,
                        fog_level: 0.15,
                        sky_tint: "#7C8EA3".to_owned(),
                        ..WeatherOverride::default()
                    },
                    false,
                ),
                WeatherPreview::Rain => (
                    WeatherOverride {
                        cloud_density: 0.88,
                        rain_intensity: 0.75,
                        snow_intensity: 0.0,
                        wind_speed: 0.55,
                        wind_angle: -18,
                        fog_level: 0.30,
                        sky_tint: "#43586E".to_owned(),
                        ..WeatherOverride::default()
                    },
                    false,
                ),
                WeatherPreview::Snow => (
                    WeatherOverride {
                        cloud_density: 0.80,
                        rain_intensity: 0.0,
                        snow_intensity: 0.85,
                        wind_speed: 0.25,
                        wind_angle: 10,
                        fog_level: 0.35,
                        sky_tint: "#8EA5BC".to_owned(),
                        ..WeatherOverride::default()
                    },
                    false,
                ),
                WeatherPreview::Storm => (
                    WeatherOverride {
                        cloud_density: 1.0,
                        rain_intensity: 1.0,
                        snow_intensity: 0.0,
                        wind_speed: 0.85,
                        wind_angle: -28,
                        fog_level: 0.45,
                        sky_tint: "#222B3B".to_owned(),
                        ..WeatherOverride::default()
                    },
                    true,
                ),
            };
            self.live_weather = ov;
            self.active_bundle.preset.weather_mode = WeatherMode::Override;
            self.preview_thunderstorm = storm;
            self.last_update_was_slider = false;
        }
    }

    /// Updates live Open-Meteo weather snapshot and optional persisted `LocationCache`.
    pub fn apply_live_weather_reading(
        &mut self,
        reading: LiveWeatherReading,
        updated_cache: Option<LocationCache>,
    ) {
        self.live_weather_reading = Some(reading);
        self.last_update_was_slider = false;
        if let Some(cache) = updated_cache {
            self.cached_location = Some(cache);
        }
    }

    /// Applies an offline fresh `LocationCache` snapshot for immediate rendering.
    pub fn apply_cached_location(&mut self, cache: LocationCache) {
        self.cached_location = Some(cache);
        self.last_update_was_slider = false;
    }

    /// Resolves unified renderer-ready atmospheric parameters for the active preset mode:
    /// - `WeatherMode::Override` -> `ResolvedWeatherParams::from_override(&self.live_weather)`
    /// - `WeatherMode::Realtime` -> mapped live Open-Meteo reading, or fresh cached location,
    ///   or safe default clear-sky parameters if no location is configured yet.
    #[must_use]
    pub fn effective_weather_params(&self) -> ResolvedWeatherParams {
        match self.active_bundle.preset.weather_mode {
            WeatherMode::Override => {
                let mut p = ResolvedWeatherParams::from_override(&self.live_weather);
                if self.preview_thunderstorm {
                    p.is_thunderstorm = true;
                }
                p
            }
            WeatherMode::Realtime => {
                if let Some(ref reading) = self.live_weather_reading {
                    map_wmo_to_params(reading)
                } else if let Some(ref cache) = self.cached_location {
                    map_location_cache_to_params(cache)
                } else {
                    ResolvedWeatherParams::default()
                }
            }
        }
    }

    /// Returns parsed `(sunrise_minutes, sunset_minutes)` from the latest live reading
    /// or cached location for solar day-progress mapping (`FR-WEATHER-02`).
    #[must_use]
    pub fn active_sunrise_sunset_minutes(&self) -> (Option<f32>, Option<f32>) {
        if let Some(ref reading) = self.live_weather_reading {
            let sr = parse_sun_time_minutes(&reading.sunrise);
            let ss = parse_sun_time_minutes(&reading.sunset);
            if sr.is_some() && ss.is_some() {
                return (sr, ss);
            }
        }
        if let Some(ref cache) = self.cached_location {
            return (
                parse_sun_time_minutes(&cache.sunrise),
                parse_sun_time_minutes(&cache.sunset),
            );
        }
        (None, None)
    }

    /// Updates or inserts a live widget layout in memory (matching by `widget_id` or `widget_type`)
    /// and bumps `widget_revision` for immediate hot-reload.
    pub fn apply_live_widget(&mut self, widget: WidgetLayout) {
        if let Some(existing) = self
            .live_widgets
            .iter_mut()
            .find(|w| w.widget_id == widget.widget_id || w.widget_type == widget.widget_type)
        {
            *existing = widget;
        } else {
            self.live_widgets.push(widget);
        }
        self.widget_revision = self.widget_revision.wrapping_add(1);
    }

    /// Returns active widgets sorted deterministically by `widget_type` and `widget_id`.
    #[must_use]
    pub fn active_widgets(&self) -> Vec<WidgetLayout> {
        let mut widgets = self.live_widgets.clone();
        widgets.sort_by(|a, b| {
            a.widget_type
                .as_str()
                .cmp(b.widget_type.as_str())
                .then_with(|| a.widget_id.cmp(&b.widget_id))
        });
        widgets
    }

    /// Returns `true` if any widget in the active preset is currently enabled.
    #[must_use]
    pub fn any_widget_enabled(&self) -> bool {
        self.live_widgets.iter().any(|w| w.enabled)
    }

    /// Toggles visibility (`enabled`) for all widgets in the active preset, persisting immediately
    /// to SQLite WAL and bumping `widget_revision` for `< 50 ms` live desktop update.
    ///
    /// Returns the new `enabled` state (`true` = shown, `false` = hidden).
    ///
    /// # Errors
    /// Returns an error if SQLite persistence fails.
    pub fn toggle_all_widgets_visibility(&mut self) -> anyhow::Result<bool> {
        let new_enabled = !self.any_widget_enabled();
        let storage = Storage::open(&self.db_path)?;
        for w in &mut self.live_widgets {
            w.enabled = new_enabled;
            storage.upsert_widget_layout(w)?;
        }
        for w in &mut self.active_bundle.widgets {
            w.enabled = new_enabled;
        }
        self.widget_revision = self.widget_revision.wrapping_add(1);
        Ok(new_enabled)
    }

    /// Returns latest temperature (°C) and active city name from live reading or SQLite cache.
    #[must_use]
    pub fn active_temperature_and_city(&self) -> (Option<f32>, Option<String>) {
        let temp_c = self
            .live_weather_reading
            .as_ref()
            .map(|r| r.temp_c)
            .or_else(|| self.cached_location.as_ref().map(|c| c.temp_c));
        let city = self.cached_location.as_ref().map(|c| c.city_name.clone());
        (temp_c, city)
    }

    /// Updates user pause state and transitions `runtime_state` accordingly.
    pub fn set_user_paused(&mut self, paused: bool) {
        self.paused_by_user = paused;
        self.recompute_runtime_state();
    }

    /// Enters `EditPreview` mode (immune to fullscreen Auto-Pause per SRS State Machine).
    pub fn enter_edit_mode(&mut self) {
        self.enter_edit_mode_for_monitor(None);
    }

    /// Enters `EditPreview` mode optionally scoped to `monitor_id`.
    pub fn enter_edit_mode_for_monitor(&mut self, monitor_id: Option<String>) {
        self.in_edit_preview = true;
        self.edit_preview_monitor = monitor_id;
        self.recompute_runtime_state();
    }

    /// Exits `EditPreview` mode, optionally reloading persisted config from SQLite.
    ///
    /// # Errors
    /// Returns an error if `commit_reload` is true and database reload fails.
    pub fn exit_edit_mode(&mut self, commit_reload: bool) -> anyhow::Result<()> {
        self.in_edit_preview = false;
        self.edit_preview_monitor = None;
        if commit_reload {
            self.reload_from_db()?;
        } else {
            self.recompute_runtime_state();
        }
        Ok(())
    }

    /// Applies updated watchdog flags (`paused_by_fullscreen`, `on_battery`) and recomputes
    /// `runtime_state`. Returns `true` ONLY when an observable state transition occurred.
    pub fn apply_watchdog_status(&mut self, paused_by_fullscreen: bool, on_battery: bool) -> bool {
        self.apply_watchdog_status_multi(paused_by_fullscreen, HashSet::new(), on_battery)
    }

    /// Applies multi-monitor watchdog flags (`paused_by_fullscreen`, `paused_monitors`, `on_battery`)
    /// and returns `true` ONLY when an observable transition occurred.
    pub fn apply_watchdog_status_multi(
        &mut self,
        paused_by_fullscreen: bool,
        paused_monitors: HashSet<String>,
        on_battery: bool,
    ) -> bool {
        let prev = (
            self.paused_by_fullscreen,
            self.paused_monitors.clone(),
            self.on_battery,
            self.runtime_state,
        );
        self.paused_by_fullscreen = paused_by_fullscreen;
        self.paused_monitors = paused_monitors;
        self.on_battery = on_battery;
        self.recompute_runtime_state();
        prev != (
            self.paused_by_fullscreen,
            self.paused_monitors.clone(),
            self.on_battery,
            self.runtime_state,
        )
    }

    /// Returns `true` if a specific monitor surface covering `monitor_ids` should skip rendering.
    ///
    /// Enforces true `AutoPauseMode::PerMonitor` isolation: when Monitor 2 is covered by a
    /// fullscreen app, Monitor 1 continues rendering smoothly!
    #[must_use]
    pub fn is_surface_paused(&self, monitor_ids: &[String]) -> bool {
        if self.paused_by_user {
            return true;
        }
        if self.in_edit_preview {
            match self.edit_preview_monitor.as_deref() {
                None => return false,
                Some(target) if monitor_ids.iter().any(|id| id == target) => return false,
                Some(_) => {}
            }
        }
        if self.settings.autopause_mode == AutoPauseMode::PerMonitor && !monitor_ids.is_empty() {
            return monitor_ids
                .iter()
                .all(|id| self.paused_monitors.contains(id));
        }
        self.paused_by_fullscreen
    }

    /// Recomputes active vs eco vs paused runtime state while enforcing `EditPreview` immunity.
    pub fn recompute_runtime_state(&mut self) {
        if self.paused_by_user {
            self.runtime_state = EngineRuntimeState::Paused;
        } else if self.in_edit_preview {
            self.runtime_state = EngineRuntimeState::EditPreview;
        } else if self.paused_by_fullscreen {
            self.runtime_state = EngineRuntimeState::Paused;
        } else if self.on_battery && self.settings.battery_eco_mode {
            self.runtime_state = EngineRuntimeState::EcoMode;
        } else {
            self.runtime_state = EngineRuntimeState::ActiveRender;
        }
    }

    /// Returns particle density multiplier (`0.60` in `EcoMode` = 40% reduction per `UC-05`, `1.0` otherwise).
    #[must_use]
    pub const fn particle_density_scale(&self) -> f32 {
        match self.runtime_state {
            EngineRuntimeState::EcoMode => 0.60,
            _ => 1.0,
        }
    }

    /// Lists `(preset_id, preset_name)` pairs from SQLite for the System Tray submenu.
    #[must_use]
    pub fn list_preset_summaries(&self) -> Vec<(String, String)> {
        let Ok(storage) = Storage::open(&self.db_path) else {
            return vec![(
                self.active_bundle.preset.preset_id.clone(),
                self.active_bundle.preset.name.clone(),
            )];
        };
        match storage.list_presets() {
            Ok(presets) if !presets.is_empty() => {
                presets.into_iter().map(|p| (p.preset_id, p.name)).collect()
            }
            _ => vec![(
                self.active_bundle.preset.preset_id.clone(),
                self.active_bundle.preset.name.clone(),
            )],
        }
    }

    /// Persists updated `auto_start` preference to SQLite `user_settings`.
    ///
    /// # Errors
    /// Returns an error if SQLite update fails.
    pub fn set_auto_start_persisted(&mut self, enabled: bool) -> anyhow::Result<()> {
        let storage = Storage::open(&self.db_path)?;
        let mut settings = storage.get_settings()?;
        settings.auto_start = enabled;
        storage.update_settings(&settings)?;
        self.settings.auto_start = enabled;
        Ok(())
    }

    /// Returns `true` when rendering should be completely halted (`0 FPS`, `0%` GPU).
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        matches!(self.runtime_state, EngineRuntimeState::Paused)
    }

    /// Returns the effective target FPS cap.
    #[must_use]
    pub const fn effective_target_fps(&self) -> u32 {
        match self.runtime_state {
            EngineRuntimeState::Paused => 0,
            EngineRuntimeState::EcoMode => {
                if self.settings.fps_limit < 30 {
                    self.settings.fps_limit
                } else {
                    30
                }
            }
            _ => self.settings.fps_limit,
        }
    }

    /// Builds an [`EngineStatusSnapshot`] for `IpcRequest::GetEngineStatus`.
    #[must_use]
    pub fn to_status_snapshot(&self) -> EngineStatusSnapshot {
        EngineStatusSnapshot {
            state: self.runtime_state,
            active_preset_id: Some(self.active_bundle.preset.preset_id.clone()),
            target_fps: self.effective_target_fps(),
            weather_mode: self.active_bundle.preset.weather_mode,
            paused_by_user: self.paused_by_user,
            paused_by_fullscreen: self.paused_by_fullscreen,
            on_battery: self.on_battery,
        }
    }
}

fn load_active_bundle(storage: &Storage) -> anyhow::Result<(UserSettings, PresetBundle)> {
    let settings = storage.get_settings()?;
    if let Some(ref active_id) = settings.active_preset_id
        && let Ok(bundle) = storage.get_preset_bundle(active_id)
    {
        return Ok((settings, bundle));
    }

    let presets = storage.list_presets()?;
    let first = presets
        .first()
        .ok_or_else(|| anyhow::anyhow!("database contains zero presets after migration"))?;
    let bundle = storage.get_preset_bundle(&first.preset_id)?;
    Ok((settings, bundle))
}

fn load_referenced_bundles(
    storage: &Storage,
    active_bundle: &PresetBundle,
    profiles: &[MonitorProfile],
) -> HashMap<String, PresetBundle> {
    let mut map = HashMap::new();
    map.insert(
        active_bundle.preset.preset_id.clone(),
        active_bundle.clone(),
    );
    for profile in profiles {
        if let Some(ref pid) = profile.active_preset_id
            && !map.contains_key(pid)
            && let Ok(bundle) = storage.get_preset_bundle(pid)
        {
            map.insert(pid.clone(), bundle);
        }
    }
    map
}
