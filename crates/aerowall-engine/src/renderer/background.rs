//! Custom static background image loader (`CUSTOM_BG`, `FR-RENDER-03`, `GAP-03`).
//!
//! Decodes PNG, JPEG, and WebP images safely into RGBA8 with strict dimension bounds
//! (`<= 8192x8192`) and graceful fallback on missing/corrupt files.

use std::path::Path;

use aerowall_core::models::BgFitMode;

/// Maximum permitted custom background dimension on either axis to prevent OOM `DoS`.
pub const MAX_BG_IMAGE_DIMENSION: u32 = 8_192;

/// Decoded RGBA8 background image ready for GPU texture upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedBackgroundImage {
    /// Image width in pixels (`1..=8192`).
    pub width: u32,
    /// Image height in pixels (`1..=8192`).
    pub height: u32,
    /// Tightly packed RGBA8 pixel bytes (`width * height * 4`).
    pub rgba8: Vec<u8>,
}

/// Loads and validates a PNG, JPEG, or WebP background image from `path`.
///
/// Rejects missing, unreadable, corrupt, zero-sized, or oversized (`> 8192x8192`) images
/// cleanly with an error so callers can log a warning and fall back to procedural sky.
///
/// # Errors
/// Returns an `anyhow::Error` if the image cannot be opened, decoded, or exceeds dimension bounds.
pub fn load_background_image(path: &Path) -> anyhow::Result<LoadedBackgroundImage> {
    let reader = image::ImageReader::open(path)?;
    let reader = reader.with_guessed_format()?;
    let (w, h) = reader.into_dimensions()?;

    if w == 0 || h == 0 {
        anyhow::bail!("background image has zero dimension ({w}x{h})");
    }
    if w > MAX_BG_IMAGE_DIMENSION || h > MAX_BG_IMAGE_DIMENSION {
        anyhow::bail!(
            "background image ({w}x{h}) exceeds maximum allowed dimension {MAX_BG_IMAGE_DIMENSION}x{MAX_BG_IMAGE_DIMENSION}"
        );
    }

    let decoded = image::ImageReader::open(path)?
        .with_guessed_format()?
        .decode()?
        .to_rgba8();

    let (width, height) = decoded.dimensions();
    Ok(LoadedBackgroundImage {
        width,
        height,
        rgba8: decoded.into_raw(),
    })
}

/// Computes `(uv_x, uv_y)` sampling coordinate for a normalized screen coordinate
/// `screen_uv` in `[0.0, 1.0]^2` (origin top-left) given `screen_size`, `img_size`,
/// and [`BgFitMode`].
///
/// Coordinates outside `[0.0, 1.0]` indicate letterbox/pillarbox regions where
/// procedural atmospheric sky should remain visible (`Fit` / `Center`).
#[must_use]
pub fn map_background_uv(
    screen_uv: [f32; 2],
    screen_size: [f32; 2],
    img_size: [f32; 2],
    fit_mode: BgFitMode,
) -> [f32; 2] {
    let sw = screen_size[0].max(1.0);
    let sh = screen_size[1].max(1.0);
    let iw = img_size[0].max(1.0);
    let ih = img_size[1].max(1.0);

    let screen_aspect = sw / sh;
    let img_aspect = iw / ih;
    let centered = [screen_uv[0] - 0.5, screen_uv[1] - 0.5];

    let mapped = match fit_mode {
        BgFitMode::Fill => {
            if screen_aspect > img_aspect {
                // Screen is wider: match width, crop top/bottom
                let scale_y = img_aspect / screen_aspect;
                [centered[0], centered[1] * scale_y]
            } else {
                // Screen is taller: match height, crop left/right
                let scale_x = screen_aspect / img_aspect;
                [centered[0] * scale_x, centered[1]]
            }
        }
        BgFitMode::Fit => {
            if screen_aspect > img_aspect {
                // Screen is wider: match height, pillarbox sides
                let scale_x = screen_aspect / img_aspect;
                [centered[0] * scale_x, centered[1]]
            } else {
                // Screen is taller: match width, letterbox top/bottom
                let scale_y = img_aspect / screen_aspect;
                [centered[0], centered[1] * scale_y]
            }
        }
        BgFitMode::Center => [centered[0] * (sw / iw), centered[1] * (sh / ih)],
    };

    [mapped[0] + 0.5, mapped[1] + 0.5]
}
