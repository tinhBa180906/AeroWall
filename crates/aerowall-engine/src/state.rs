//! Shared live runtime state for `aerowall-engine`.

use std::path::PathBuf;

use aerowall_core::db::Storage;
use aerowall_core::ipc::{EngineRuntimeState, EngineStatusSnapshot};
use aerowall_core::models::{
    PresetBundle, UserSettings, WeatherMode, WeatherOverride, WidgetLayout,
};

/// Live mutable state shared between the render loop and the Named Pipe IPC server.
#[derive(Debug)]
pub struct EngineState {
    /// Path to SQLite WAL database for config reload and preset switching.
    pub db_path: PathBuf,
    /// Current runtime state machine phase.
    pub runtime_state: EngineRuntimeState,
    /// Persisted singleton user settings.
    pub settings: UserSettings,
    /// Currently loaded preset aggregate.
    pub active_bundle: PresetBundle,
    /// Active live weather override (updated immediately by IPC sliders).
    pub live_weather: WeatherOverride,
    /// Cached live widget layout updates received via IPC (rendered in Phase 3).
    pub live_widgets: Vec<WidgetLayout>,
    /// Whether explicitly paused by user (`SetPaused(true)`).
    pub paused_by_user: bool,
    /// Whether automatically paused by fullscreen/maximized watchdog.
    pub paused_by_fullscreen: bool,
    /// Whether currently running on battery power.
    pub on_battery: bool,
    /// Optional time-of-day override in hours (`0.0..=24.0`).
    pub time_override_hours: Option<f32>,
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
        let live_weather = bundle.weather_override.clone();
        let live_widgets = bundle.widgets.clone();

        Ok(Self {
            db_path,
            runtime_state: EngineRuntimeState::Initializing,
            settings,
            active_bundle: bundle,
            live_weather,
            live_widgets,
            paused_by_user: false,
            paused_by_fullscreen: false,
            on_battery: false,
            time_override_hours,
        })
    }

    /// Reloads settings and active preset bundle from SQLite WAL.
    ///
    /// # Errors
    /// Returns an error if database read fails.
    pub fn reload_from_db(&mut self) -> anyhow::Result<()> {
        let storage = Storage::open(&self.db_path)?;
        let (settings, bundle) = load_active_bundle(&storage)?;
        self.settings = settings;
        self.live_weather = bundle.weather_override.clone();
        self.live_widgets.clone_from(&bundle.widgets);
        self.active_bundle = bundle;
        Ok(())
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
        Ok(())
    }

    /// Applies an immediate live weather override without blocking the render loop.
    pub fn apply_live_weather(&mut self, override_cfg: WeatherOverride) {
        self.live_weather = override_cfg;
        self.active_bundle.preset.weather_mode = WeatherMode::Override;
    }

    /// Updates or inserts a live widget layout in memory.
    pub fn apply_live_widget(&mut self, widget: WidgetLayout) {
        if let Some(existing) = self
            .live_widgets
            .iter_mut()
            .find(|w| w.widget_id == widget.widget_id)
        {
            *existing = widget;
        } else {
            self.live_widgets.push(widget);
        }
    }

    /// Updates user pause state and transitions `runtime_state` accordingly.
    pub fn set_user_paused(&mut self, paused: bool) {
        self.paused_by_user = paused;
        self.recompute_runtime_state();
    }

    /// Enters `EditPreview` mode.
    pub fn enter_edit_mode(&mut self) {
        self.runtime_state = EngineRuntimeState::EditPreview;
    }

    /// Exits `EditPreview` mode, optionally reloading persisted config from SQLite.
    ///
    /// # Errors
    /// Returns an error if `commit_reload` is true and database reload fails.
    pub fn exit_edit_mode(&mut self, commit_reload: bool) -> anyhow::Result<()> {
        if commit_reload {
            self.reload_from_db()?;
        }
        self.recompute_runtime_state();
        Ok(())
    }

    /// Recomputes active vs paused runtime state.
    pub fn recompute_runtime_state(&mut self) {
        if self.paused_by_user || self.paused_by_fullscreen {
            self.runtime_state = EngineRuntimeState::Paused;
        } else if self.on_battery && self.settings.battery_eco_mode {
            self.runtime_state = EngineRuntimeState::EcoMode;
        } else {
            self.runtime_state = EngineRuntimeState::ActiveRender;
        }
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
