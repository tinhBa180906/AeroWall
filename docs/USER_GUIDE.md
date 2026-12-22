# AeroWall v1.0.0 — User Guide

Welcome to **AeroWall** — a lightweight, local-first live weather and widget desktop wallpaper for Windows 10 (21H2+) and Windows 11 (22H2–24H2+).

---

## 1. Installation

### Option A: Portable ZIP (Recommended for Quick Try)
1. Download `AeroWall-v1.0.0-win64-portable.zip` and verify its SHA-256 checksum against `SHA256SUMS.txt`.
2. Extract to a user-writable directory such as `%LOCALAPPDATA%\Programs\AeroWall`.
3. Double-click **`aerowall-engine.exe`**. No Administrator privileges are required.

### Option B: Per-User Windows Installer (`AeroWall-v1.0.0-win64-setup.exe`)
1. Run the installer (installs into `%LOCALAPPDATA%\Programs\AeroWall` without UAC).
2. Optionally check **Launch AeroWall automatically when Windows starts**.

---

## 2. System Tray Controls

AeroWall runs silently in the background via **`aerowall-engine.exe`** and places a sky-orb icon in the Windows notification area:
- **Double-click tray icon** or select **Open Studio UI** to open Settings Studio.
- **Edit Layout (Overlay)** launches the Transparent Desktop Edit Overlay directly.
- **Pause / Resume Wallpaper** halts rendering immediately (`0 FPS` / `0%` GPU).
- **Switch Preset** lets you switch saved presets with one click.
- **Launch at Windows Startup** toggles the per-user `HKCU\...\Run` entry.
- **Quit AeroWall** cleanly detaches the wallpaper, restores your previous static Windows wallpaper, removes the tray icon, and exits.

> **Tip:** Closing **AeroWall Studio** frees 100% of UI memory immediately while your live wallpaper and System Tray keep running.

---

## 3. Weather, Art Styles & Custom Backgrounds

Open **AeroWall Studio → Weather & Scene**:
- **Real-Time Mode (Open-Meteo):** Type at least 2 characters in **Search City** (supports full Unicode, e.g., `Hà Nội`, `Đà Nẵng`, `Tokyo`, `London`). Results appear automatically after a `400 ms` debounce. Click a city to save it and start live weather & sunrise/sunset synchronization.
- **Manual Override Mode:** Click quick scene chips (**Clear**, **Cloudy**, **Rain**, **Snow**) or drag **Cloud Density**, **Rain Intensity**, and **Snow Intensity** sliders for instant live desktop preview (`< 50 ms`).
- **Advanced Atmosphere & Style (collapsible):** Fine-tune **Wind Speed**, **Wind Angle (`-45°..+45°`)**, **Fog Level**, **Sky Tint**, **Art Style** (`Minimal Atmosphere`, `Pixel Art`, or `Custom Background` with PNG/JPG/WebP file picker and `Fill`/`Fit`/`Center`), and **Preview Time of Day**.

---

## 4. Widgets & Transparent Desktop Edit Overlay

Open **AeroWall Studio → Widgets** or click **Edit Layout (Overlay)** from the System Tray:
- Customize **Clock** (`12H`/`24H`, optional seconds), **Date** (custom `strftime` format), and **Weather Badge** (`°C`/`°F`).
- Adjust font family (any installed Windows `.ttf`/`.otf` font), size (`16–240 pt`), weight (`100–900`), alignment, color, opacity, anchor, and Drop Shadow. A **Low Contrast** warning appears automatically if your text color is too close to the active sky tint.
- **Desktop Edit Overlay shortcuts:**
  - **Drag** any bounding box directly on top of your live wallpaper.
  - Hold **`Shift`** (or toggle **Snap**) to magnet-snap to grid lines and center alignment guides (`X = 50%`, `Y = 50%`).
  - Use **Arrow keys** (`1 px`) or **`Shift + Arrow`** (`10 px`) for pixel-accurate nudging.
  - Press **`Enter`** (or click **Save**) to save to SQLite.
  - Press **`Esc`** (or click **Cancel**) to discard all unsaved drags and revert cleanly.

---

## 5. Presets & Sharing (`.awpreset` & `AWP1:` Codes)

Open **AeroWall Studio → Presets**:
- Create, Duplicate, Rename, Set Default, or Delete presets (the last remaining preset is protected from accidental deletion).
- **Export / Import `.awpreset`:** Save or load portable JSON or TOML preset files via native Windows file dialogs.
- **Share Codes (`AWP1:...`):** Click **Generate Share Code** to copy a compact Base64 string to your clipboard, or paste a friend's `AWP1:...` code and click **Import**.

---

## 6. Multi-Monitor, Auto-Pause & Battery Eco Mode

Open **AeroWall Studio → System & Power**:
- **Multi-Monitor Mode:** Choose **Independent** (assign different presets per display in the Presets tab), **Clone** (same preset on every display), or **Span** (one continuous canvas across all monitors).
- **Auto-Pause Watchdog:** Automatically pauses rendering (`0 FPS` / `0%` GPU) when a non-whitelisted app runs in **Fullscreen / Borderless**, **Maximized**, or **Per-Monitor** mode. Add apps (e.g., `spotify.exe`) to the **Whitelist** using `EXACT`, `PREFIX`, or `CONTAINS` rules so they never pause your wallpaper.
- **Battery Eco Mode:** Automatically caps rendering to `<= 30 FPS` and reduces weather particles by `40%` while running on laptop battery.

---

## 7. Troubleshooting & Clean Uninstall

- **Switch Graphics Backend:** By default AeroWall uses `GL → Vulkan → DX12` for lowest RAM usage. If a specific GPU driver has issues, launch with `--graphics-backend vulkan` or `--graphics-backend dx12`.
- **Logs & Local Data:** All settings, presets, and rolling daily logs are stored locally under `%LOCALAPPDATA%\AeroWall\` (`aerowall.db` and `logs\`).
- **Clean Uninstall:**
  1. Right-click the tray icon and select **Quit AeroWall** (or run Uninstall from Windows Settings if installed via Setup).
  2. Delete the extracted folder (portable mode).
  3. Optionally delete `%LOCALAPPDATA%\AeroWall` to remove all saved presets and logs.
