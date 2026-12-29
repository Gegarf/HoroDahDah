use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use super::paths::parent_dir;

pub(crate) const DEFAULT_REFRESH_SECONDS: u64 = 1;
pub(crate) const MAX_REFRESH_SECONDS: u64 = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Settings {
    #[serde(default)]
    pub(crate) dark_mode: bool,
    #[serde(default)]
    pub(crate) sort_descending: bool,
    #[serde(default)]
    pub(crate) maximized: bool,
    #[serde(default = "default_refresh_seconds")]
    pub(crate) refresh_seconds: u64,
}

fn default_refresh_seconds() -> u64 {
    DEFAULT_REFRESH_SECONDS
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            sort_descending: false,
            maximized: false,
            refresh_seconds: DEFAULT_REFRESH_SECONDS,
        }
    }
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        if self.refresh_seconds == 0 || self.refresh_seconds > MAX_REFRESH_SECONDS {
            self.refresh_seconds = DEFAULT_REFRESH_SECONDS;
        }
    }
}

fn decode_settings(contents: &[u8]) -> Result<Settings, String> {
    serde_json::from_slice(contents)
        .map_err(|error| format!("Fichier d’options illisible : {error}"))
}

#[derive(Debug)]
pub(crate) enum SettingsReadError {
    Io(io::Error),
    Decode(String),
}

impl SettingsReadError {
    pub(crate) fn is_decode(&self) -> bool {
        matches!(self, Self::Decode(_))
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::Io(error) => format!("Impossible de lire les options : {error}"),
            Self::Decode(message) => message.clone(),
        }
    }
}

pub(crate) fn read_settings(
    path: &Path,
    legacy_path: &Path,
) -> Result<Option<Settings>, SettingsReadError> {
    let contents = fs::read(path).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound && path != legacy_path {
            fs::read(legacy_path)
        } else {
            Err(error)
        }
    });
    match contents {
        Ok(contents) => decode_settings(&contents)
            .map(|mut settings| {
                settings.normalize();
                Some(settings)
            })
            .map_err(SettingsReadError::Decode),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(SettingsReadError::Io(error)),
    }
}

pub(crate) fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
    let contents = serde_json::to_vec_pretty(settings)
        .map_err(|error| error.to_string())?;
    let parent = parent_dir(path);
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let mut next = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    next.write_all(&contents)
        .map_err(|error| error.to_string())?;
    next.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    next.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn setup(contents: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("options.json");
        fs::write(&path, contents).unwrap();
        (dir, path)
    }

    #[test]
    fn refresh_seconds_is_configurable_and_normalized() {
        let (_dir, path) = setup(br#"{"data_path":"projets.json","refresh_seconds":60,"dark_mode":true}"#);
        let settings = read_settings(&path, &path).unwrap().unwrap();
        assert!(settings.dark_mode);
        assert_eq!(settings.refresh_seconds, DEFAULT_REFRESH_SECONDS);

        write_settings_file(&path, &settings).unwrap();
        let contents: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(contents["refresh_seconds"], DEFAULT_REFRESH_SECONDS);
        assert_eq!(contents["dark_mode"], true);
        assert!(contents.get("data_path").is_none());
    }

    #[test]
    fn refresh_seconds_accepts_valid_values() {
        let (_dir, path) = setup(br#"{"refresh_seconds":15}"#);
        let settings = read_settings(&path, &path).unwrap().unwrap();
        assert_eq!(settings.refresh_seconds, 15);
    }

    #[test]
    fn existing_settings_default_to_windowed_and_persist_maximized_state() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"data_path":"projets.json","refresh_seconds":5}"#).unwrap();
        assert!(!settings.maximized);
        settings.maximized = true;
        let serialized = serde_json::to_value(settings).unwrap();
        assert_eq!(serialized["maximized"], true);
        assert!(serialized.get("data_path").is_none());
    }
}
