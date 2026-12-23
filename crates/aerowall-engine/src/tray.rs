//! Process 1 System Tray Controller (`tray-icon`) and `aerowall-studio.exe` spawner
//! (`GAP-01`, `FR-SYS-02`).

use std::fmt;
use std::process::{Command, Stdio};

use anyhow::Context;
use tracing::{info, warn};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::event_loop::EventLoopProxy;

use crate::ipc_bridge::EngineUserEvent;

/// Width and height in pixels of the procedurally generated system tray icon.
pub const TRAY_ICON_SIZE: u32 = 32;

const MENU_ID_OPEN_STUDIO: &str = "aerowall.open_studio";
const MENU_ID_EDIT_LAYOUT: &str = "aerowall.edit_layout";
const MENU_ID_TOGGLE_WIDGETS: &str = "aerowall.toggle_widgets";
const MENU_ID_TOGGLE_PAUSE: &str = "aerowall.toggle_pause";
const MENU_ID_TOGGLE_STARTUP: &str = "aerowall.toggle_startup";
const MENU_ID_QUIT: &str = "aerowall.quit";
const MENU_ID_PRESET_PREFIX: &str = "aerowall.preset:";

/// High-level action dispatched from the Windows System Tray menu to the `winit` event loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    /// Launch or focus `aerowall-studio.exe`.
    OpenStudio,
    /// Launch `aerowall-studio.exe --edit-layout` for Transparent Edit Overlay.
    EditLayout,
    /// 1-click toggle for showing/hiding the desktop Clock & Widgets.
    ToggleWidgetsVisibility,
    /// Toggle manual user pause/resume.
    TogglePause,
    /// Switch active preset by UUID.
    SwitchPreset(String),
    /// Toggle `HKEY_CURRENT_USER` Launch at Windows Startup.
    ToggleStartup,
    /// Cleanly detach wallpaper, drop tray icon, and exit `aerowall-engine`.
    Quit,
}

/// Parses a `tray-icon` / `muda` `MenuId` string into a typed [`TrayAction`].
#[must_use]
pub fn parse_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        MENU_ID_OPEN_STUDIO => Some(TrayAction::OpenStudio),
        MENU_ID_EDIT_LAYOUT => Some(TrayAction::EditLayout),
        MENU_ID_TOGGLE_WIDGETS => Some(TrayAction::ToggleWidgetsVisibility),
        MENU_ID_TOGGLE_PAUSE => Some(TrayAction::TogglePause),
        MENU_ID_TOGGLE_STARTUP => Some(TrayAction::ToggleStartup),
        MENU_ID_QUIT => Some(TrayAction::Quit),
        other => other
            .strip_prefix(MENU_ID_PRESET_PREFIX)
            .filter(|preset_id| !preset_id.is_empty())
            .map(|preset_id| TrayAction::SwitchPreset(preset_id.to_owned())),
    }
}

/// Generates a crisp 32x32 RGBA8 in-memory `AeroWall` tray icon (sky-blue atmospheric orb
/// with soft cloud/sun highlight and anti-aliased alpha edge; zero external image files).
#[must_use]
pub fn generate_tray_icon_rgba() -> Vec<u8> {
    let size = TRAY_ICON_SIZE as usize;
    let mut rgba = vec![0_u8; size * size * 4];
    #[allow(clippy::cast_precision_loss)]
    let half = (TRAY_ICON_SIZE as f32) * 0.5;
    let radius = half - 1.5;

    for y in 0..size {
        for x in 0..size {
            #[allow(clippy::cast_precision_loss)]
            let fx = (x as f32) + 0.5 - half;
            #[allow(clippy::cast_precision_loss)]
            let fy = (y as f32) + 0.5 - half;
            let dist = fx.hypot(fy);
            let edge_alpha = (radius + 0.75 - dist).clamp(0.0, 1.0);
            if edge_alpha <= 0.0 {
                continue;
            }

            #[allow(clippy::cast_precision_loss)]
            let v = (y as f32) / (TRAY_ICON_SIZE as f32);
            // Sky gradient: deep cerulean zenith to bright cyan-blue horizon.
            let mut r = 28.0 + 44.0 * v;
            let mut g = 110.0 + 96.0 * v;
            let mut b = 220.0 + 30.0 * v;

            // Warm solar highlight in upper-right quadrant.
            let sun_dist = (fx - 5.5).hypot(fy + 5.0);
            if sun_dist < 5.5 {
                let sun_t = (1.0 - sun_dist / 5.5).clamp(0.0, 1.0);
                r += (255.0 - r) * sun_t * 0.9;
                g += (228.0 - g) * sun_t * 0.85;
                b += (140.0 - b) * sun_t * 0.45;
            }

            // Soft minimalist cloud puff across lower center.
            let c1 = (fx + 3.0).hypot((fy - 4.0) * 1.25);
            let c2 = (fx - 2.5).hypot((fy - 3.5) * 1.25);
            let c3 = fx.hypot((fy - 1.8) * 1.15);
            let cloud_d = c1.min(c2).min(c3);
            if cloud_d < 5.2 {
                let cloud_t = ((5.2 - cloud_d) / 1.8).clamp(0.0, 1.0);
                r += (250.0 - r) * cloud_t * 0.92;
                g += (252.0 - g) * cloud_t * 0.92;
                b += (255.0 - b) * cloud_t * 0.92;
            }

            let idx = (y * size + x) * 4;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                rgba[idx] = r.clamp(0.0, 255.0).round() as u8;
                rgba[idx + 1] = g.clamp(0.0, 255.0).round() as u8;
                rgba[idx + 2] = b.clamp(0.0, 255.0).round() as u8;
                rgba[idx + 3] = (edge_alpha * 255.0).round() as u8;
            }
        }
    }

    rgba
}

/// Process 1 System Tray controller owning the Windows notification area icon and menu.
pub struct TrayController {
    tray_icon: Option<TrayIcon>,
    widgets_item: CheckMenuItem,
    pause_item: MenuItem,
    startup_item: CheckMenuItem,
    preset_submenu: Submenu,
    preset_items: Vec<MenuItem>,
}

impl fmt::Debug for TrayController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrayController")
            .field("active", &self.tray_icon.is_some())
            .field("preset_count", &self.preset_items.len())
            .finish_non_exhaustive()
    }
}

impl TrayController {
    /// Initializes the Windows System Tray icon and context menu on the `winit` UI thread.
    ///
    /// # Errors
    /// Returns an error if icon creation, menu assembly, or `Shell_NotifyIconW` fails.
    pub fn new(
        proxy: EventLoopProxy<EngineUserEvent>,
        paused: bool,
        widgets_visible: bool,
        startup_enabled: bool,
        presets: &[(String, String)],
        active_preset_id: &str,
    ) -> anyhow::Result<Self> {
        let open_studio = MenuItem::with_id(MENU_ID_OPEN_STUDIO, "Open Studio UI", true, None);
        let edit_layout =
            MenuItem::with_id(MENU_ID_EDIT_LAYOUT, "Move Clock / Edit Layout", true, None);
        let widgets_item = CheckMenuItem::with_id(
            MENU_ID_TOGGLE_WIDGETS,
            "Show Clock & Widgets",
            true,
            widgets_visible,
            None,
        );
        let pause_item = MenuItem::with_id(MENU_ID_TOGGLE_PAUSE, pause_label(paused), true, None);
        let preset_submenu = Submenu::new("Switch Preset", true);
        let preset_items = populate_preset_submenu(&preset_submenu, presets, active_preset_id)?;

        let startup_item = CheckMenuItem::with_id(
            MENU_ID_TOGGLE_STARTUP,
            "Launch at Windows Startup",
            true,
            startup_enabled,
            None,
        );
        let quit_item = MenuItem::with_id(MENU_ID_QUIT, "Quit AeroWall", true, None);

        let menu = Menu::new();
        menu.append(&open_studio)
            .context("failed appending Open Studio menu item")?;
        menu.append(&edit_layout)
            .context("failed appending Move Clock / Edit Layout menu item")?;
        menu.append(&widgets_item)
            .context("failed appending Show Clock & Widgets checkbox item")?;
        menu.append(&PredefinedMenuItem::separator())
            .context("failed appending tray menu separator")?;
        menu.append(&pause_item)
            .context("failed appending Pause/Resume menu item")?;
        menu.append(&preset_submenu)
            .context("failed appending Switch Preset submenu")?;
        menu.append(&PredefinedMenuItem::separator())
            .context("failed appending tray menu separator")?;
        menu.append(&startup_item)
            .context("failed appending Startup checkbox menu item")?;
        menu.append(&PredefinedMenuItem::separator())
            .context("failed appending tray menu separator")?;
        menu.append(&quit_item)
            .context("failed appending Quit menu item")?;

        let menu_proxy = proxy.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(action) = parse_menu_id(event.id.as_ref()) {
                let _ = menu_proxy.send_event(EngineUserEvent::TrayAction(action));
            }
        }));

        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                let _ = proxy.send_event(EngineUserEvent::TrayAction(TrayAction::OpenStudio));
            }
        }));

        let icon = Icon::from_rgba(generate_tray_icon_rgba(), TRAY_ICON_SIZE, TRAY_ICON_SIZE)
            .context("failed building procedural 32x32 tray RGBA icon")?;

        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("AeroWall — Live Weather Wallpaper")
            .with_icon(icon)
            .build()
            .context("failed creating Windows System Tray icon")?;

        info!(
            preset_count = preset_items.len(),
            startup_enabled, "Process 1 System Tray controller initialized"
        );

        Ok(Self {
            tray_icon: Some(tray_icon),
            widgets_item,
            pause_item,
            startup_item,
            preset_submenu,
            preset_items,
        })
    }

    /// Updates the `Show Clock & Widgets` checkbox state.
    pub fn sync_widgets_checked(&self, visible: bool) {
        self.widgets_item.set_checked(visible);
    }

    /// Updates the Pause/Resume menu item label to reflect current user pause state.
    pub fn sync_pause_label(&self, paused: bool) {
        self.pause_item.set_text(pause_label(paused));
    }

    /// Updates the Launch at Windows Startup checkbox state.
    pub fn sync_startup_checked(&self, enabled: bool) {
        self.startup_item.set_checked(enabled);
    }

    /// Rebuilds the `Switch Preset` submenu to reflect updated presets or active preset selection.
    pub fn sync_presets(&mut self, presets: &[(String, String)], active_preset_id: &str) {
        for item in self.preset_items.drain(..) {
            let _ = self.preset_submenu.remove(&item);
        }
        match populate_preset_submenu(&self.preset_submenu, presets, active_preset_id) {
            Ok(items) => self.preset_items = items,
            Err(err) => warn!("failed refreshing Switch Preset tray submenu: {err}"),
        }
    }

    /// Explicitly removes the Windows System Tray icon immediately so no ghost icon lingers.
    pub fn shutdown(&mut self) {
        if self.tray_icon.take().is_some() {
            MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
            TrayIconEvent::set_event_handler(None::<fn(TrayIconEvent)>);
            info!("Process 1 System Tray icon removed cleanly");
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Spawns sibling `aerowall-studio.exe` on demand (`GAP-01`).
///
/// Logs a clean warning without panicking if `aerowall-studio.exe` is not yet built or missing.
pub fn spawn_studio_app(edit_layout: bool) {
    let Ok(current_exe) = std::env::current_exe() else {
        warn!("unable to resolve current executable path for spawning aerowall-studio.exe");
        return;
    };
    let Some(dir) = current_exe.parent() else {
        warn!("current executable has no parent directory; cannot locate aerowall-studio.exe");
        return;
    };

    let studio_exe = dir.join("aerowall-studio.exe");
    if !studio_exe.is_file() {
        warn!(
            path = %studio_exe.display(),
            edit_layout,
            "aerowall-studio.exe not found next to aerowall-engine.exe"
        );
        return;
    }

    let mut cmd = Command::new(&studio_exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if edit_layout {
        cmd.arg("--edit-layout");
    }

    match cmd.spawn() {
        Ok(child) => {
            info!(
                pid = child.id(),
                edit_layout,
                path = %studio_exe.display(),
                "spawned aerowall-studio.exe"
            );
        }
        Err(err) => {
            warn!(
                path = %studio_exe.display(),
                "failed spawning aerowall-studio.exe: {err}"
            );
        }
    }
}

const fn pause_label(paused: bool) -> &'static str {
    if paused {
        "Resume Wallpaper"
    } else {
        "Pause Wallpaper"
    }
}

fn populate_preset_submenu(
    submenu: &Submenu,
    presets: &[(String, String)],
    active_preset_id: &str,
) -> anyhow::Result<Vec<MenuItem>> {
    let mut items = Vec::with_capacity(presets.len());
    for (preset_id, name) in presets {
        let label = if preset_id == active_preset_id {
            format!("● {name}")
        } else {
            name.clone()
        };
        let item = MenuItem::with_id(
            format!("{MENU_ID_PRESET_PREFIX}{preset_id}"),
            label,
            true,
            None,
        );
        submenu
            .append(&item)
            .with_context(|| format!("failed appending preset '{name}' to tray submenu"))?;
        items.push(item);
    }
    Ok(items)
}
