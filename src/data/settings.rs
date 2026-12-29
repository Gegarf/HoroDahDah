use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};

use super::paths::parent_dir;

pub(crate) const PROJECT_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Settings {
    #[serde(default)]
    pub(crate) dark_mode: bool,
    #[serde(default)]
    pub(crate) sort_descending: bool,
    #[serde(default)]
    pub(crate) maximized: bool,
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
            .map(Some)
            .map_err(SettingsReadError::Decode),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(SettingsReadError::Io(error)),
    }
}

// Préserve les octets d'origine avant de remplacer des préférences invalides.
pub(crate) fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
    // Les anciennes versions exigent ce champ dans options.json.
    #[derive(Serialize)]
    struct CompatibleSettings<'a> {
        #[serde(flatten)]
        settings: &'a Settings,
        refresh_seconds: u64,
    }
    let contents = serde_json::to_vec_pretty(&CompatibleSettings {
        settings,
        refresh_seconds: PROJECT_REFRESH_INTERVAL.as_secs(),
    })
    .map_err(|error| error.to_string())?;
    let parent = parent_dir(path);
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let mut next = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    next.write_all(&contents)
        .map_err(|error| error.to_string())?;
    next.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    match fs::read(path) {
        Ok(previous) if decode_settings(&previous).is_err() => {
            let backup = || -> io::Result<()> {
                let mut file = tempfile::Builder::new()
                    .prefix("options.json.")
                    .suffix(".bak")
                    .tempfile_in(parent)?;
                file.write_all(&previous)?;
                file.as_file().sync_all()?;
                file.keep().map_err(|error| error.error)?;
                Ok(())
            };
            backup().map_err(|error| {
                format!("Impossible de sauvegarder les anciennes options : {error}")
            })?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Impossible de lire les options à sauvegarder : {error}"
            ));
        }
    }
    next.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_is_fixed_but_saved_options_remain_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("options.json");
        fs::write(
            &path,
            br#"{"data_path":"projets.json","refresh_seconds":60,"dark_mode":true}"#,
        )
        .unwrap();
        let settings = read_settings(&path, &path).unwrap().unwrap();
        assert!(settings.dark_mode);
        assert_eq!(PROJECT_REFRESH_INTERVAL, Duration::from_secs(1));

        write_settings_file(&path, &settings).unwrap();
        let contents: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(contents["refresh_seconds"], 1);
        assert_eq!(contents["dark_mode"], true);
        assert!(contents.get("data_path").is_none());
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

    #[test]
    fn invalid_options_are_preserved_byte_for_byte_before_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("options.json");
        let bad_utf8 = b"{\xff";
        let bad_values = br#"{"dark_mode":"invalid","refresh_seconds":5}"#;
        for broken in [bad_utf8.as_slice(), bad_values.as_slice()] {
            fs::write(&path, broken).unwrap();
            assert!(read_settings(&path, &path).is_err());
            write_settings_file(
                &path,
                &Settings {
                    dark_mode: true,
                    maximized: true,
                    ..Settings::default()
                },
            )
            .unwrap();
            let restored = read_settings(&path, &path).unwrap().unwrap();
            assert!(restored.dark_mode && restored.maximized);
        }
        let backups = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|file| file.extension().is_some_and(|ext| ext == "bak"))
            .map(|file| fs::read(file).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 2);
        assert!(backups.contains(&bad_utf8.to_vec()));
        assert!(backups.contains(&bad_values.to_vec()));
    }
}
