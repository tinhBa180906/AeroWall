//! `.awpreset` Import/Export codec (JSON, TOML, Base64) and crash-safe atomic file writer.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::models::{Preset, PresetBundle, WeatherOverride, WidgetLayout};

/// Current `.awpreset` envelope schema version.
pub const CURRENT_PRESET_SCHEMA_VERSION: u32 = 1;

/// Prefix identifying an `AeroWall` v1 Base64 share string.
pub const PRESET_BASE64_PREFIX: &str = "AWP1:";

/// Portable `.awpreset` document envelope (`FR-SYS-01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetDocument {
    /// Document schema version for forward/backward compatibility checks.
    pub schema_version: u32,
    /// Preset metadata.
    pub preset: Preset,
    /// Manual weather override parameters (defaults safely when omitted).
    #[serde(default)]
    pub weather_override: WeatherOverride,
    /// Widget layouts (defaults to empty when omitted).
    #[serde(default)]
    pub widgets: Vec<WidgetLayout>,
}

impl PresetDocument {
    /// Wraps a [`PresetBundle`] in a versioned [`PresetDocument`].
    #[must_use]
    pub fn from_bundle(bundle: PresetBundle) -> Self {
        Self {
            schema_version: CURRENT_PRESET_SCHEMA_VERSION,
            preset: bundle.preset,
            weather_override: bundle.weather_override,
            widgets: bundle.widgets,
        }
    }

    /// Converts this document into a [`PresetBundle`] after validating schema version and fields.
    ///
    /// # Errors
    /// Returns [`CoreError::UnsupportedSchemaVersion`] or [`CoreError::Validation`].
    pub fn into_validated_bundle(mut self) -> CoreResult<PresetBundle> {
        self.validate_and_normalize()?;
        Ok(PresetBundle {
            preset: self.preset,
            weather_override: self.weather_override,
            widgets: self.widgets,
        })
    }

    /// Validates `schema_version`, synchronizes child `preset_id` fields, and validates all models.
    ///
    /// # Errors
    /// Returns [`CoreError::UnsupportedSchemaVersion`] or [`CoreError::Validation`].
    pub fn validate_and_normalize(&mut self) -> CoreResult<()> {
        if self.schema_version == 0 {
            return Err(CoreError::Validation(
                "preset schema_version must be >= 1".to_owned(),
            ));
        }
        if self.schema_version > CURRENT_PRESET_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchemaVersion {
                found: self.schema_version,
                max_supported: CURRENT_PRESET_SCHEMA_VERSION,
            });
        }

        self.preset.validate()?;

        if self.weather_override.preset_id.trim().is_empty() {
            self.weather_override
                .preset_id
                .clone_from(&self.preset.preset_id);
        }
        self.weather_override.validate()?;

        for widget in &mut self.widgets {
            if widget.preset_id.trim().is_empty() {
                widget.preset_id.clone_from(&self.preset.preset_id);
            }
            widget.validate()?;
        }

        Ok(())
    }

    /// Serializes this preset document to pretty-printed JSON (`.awpreset` default).
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Serialization`].
    pub fn to_json_pretty(&self) -> CoreResult<String> {
        let mut copy = self.clone();
        copy.validate_and_normalize()?;
        serde_json::to_string_pretty(&copy)
            .map_err(|e| CoreError::Serialization(format!("JSON encode failed: {e}")))
    }

    /// Deserializes and validates a preset document from JSON.
    ///
    /// # Errors
    /// Returns [`CoreError::Serialization`], [`CoreError::UnsupportedSchemaVersion`], or [`CoreError::Validation`].
    pub fn from_json(input: &str) -> CoreResult<Self> {
        let mut doc: Self = serde_json::from_str(input)
            .map_err(|e| CoreError::Serialization(format!("JSON decode failed: {e}")))?;
        doc.validate_and_normalize()?;
        Ok(doc)
    }

    /// Serializes this preset document to TOML.
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Serialization`].
    pub fn to_toml_string(&self) -> CoreResult<String> {
        let mut copy = self.clone();
        copy.validate_and_normalize()?;
        toml::to_string_pretty(&copy)
            .map_err(|e| CoreError::Serialization(format!("TOML encode failed: {e}")))
    }

    /// Deserializes and validates a preset document from TOML.
    ///
    /// # Errors
    /// Returns [`CoreError::Serialization`], [`CoreError::UnsupportedSchemaVersion`], or [`CoreError::Validation`].
    pub fn from_toml(input: &str) -> CoreResult<Self> {
        let mut doc: Self = toml::from_str(input)
            .map_err(|e| CoreError::Serialization(format!("TOML decode failed: {e}")))?;
        doc.validate_and_normalize()?;
        Ok(doc)
    }

    /// Encodes this preset document as a prefixed Base64 share string (`AWP1:...`).
    ///
    /// # Errors
    /// Returns [`CoreError::Validation`] or [`CoreError::Serialization`].
    pub fn to_base64_share(&self) -> CoreResult<String> {
        let mut copy = self.clone();
        copy.validate_and_normalize()?;
        let compact_json = serde_json::to_vec(&copy)
            .map_err(|e| CoreError::Serialization(format!("JSON encode failed: {e}")))?;
        let encoded = URL_SAFE_NO_PAD.encode(compact_json);
        Ok(format!("{PRESET_BASE64_PREFIX}{encoded}"))
    }

    /// Decodes and validates a prefixed Base64 share string (`AWP1:...`).
    ///
    /// # Errors
    /// Returns [`CoreError::Serialization`], [`CoreError::UnsupportedSchemaVersion`], or [`CoreError::Validation`].
    pub fn from_base64_share(share: &str) -> CoreResult<Self> {
        let trimmed = share.trim();
        let payload = trimmed.strip_prefix(PRESET_BASE64_PREFIX).ok_or_else(|| {
            CoreError::Serialization(format!(
                "invalid Base64 preset share string: missing '{PRESET_BASE64_PREFIX}' prefix"
            ))
        })?;
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|e| CoreError::Serialization(format!("Base64 decode failed: {e}")))?;
        let json_str = String::from_utf8(bytes)
            .map_err(|e| CoreError::Serialization(format!("UTF-8 decode failed: {e}")))?;
        Self::from_json(&json_str)
    }
}

/// Writes `bytes` to `path` atomically by writing to a sibling temporary file in
/// the same directory, calling `sync_all()`, and atomically renaming into place
/// (`NFR-REL-02`).
///
/// Cleans up the temporary file if any step fails before rename.
///
/// # Errors
/// Returns [`CoreError::Io`] on filesystem failure.
pub fn write_atomic(path: impl AsRef<Path>, bytes: &[u8]) -> CoreResult<()> {
    let target = path.as_ref();
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;

    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("preset");
    let temp_name = format!(".{file_name}.tmp.{}", Uuid::new_v4());
    let temp_path = parent.join(temp_name);

    let write_result = (|| -> std::io::Result<()> {
        let mut file = File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    if let Err(err) = fs::rename(&temp_path, target) {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    Ok(())
}
