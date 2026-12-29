use std::path::{Path, PathBuf};

fn executable_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

// Le fichier de projets reste à côté de l’exécutable, avec sa sauvegarde .bak.
pub(crate) fn data_file_path() -> PathBuf {
    executable_dir().join("projets.json")
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

// Localise les options dans le dossier APPDATA afin qu'elles survivent au lancement depuis un autre dossier.
pub(crate) fn settings_file_path() -> PathBuf {
    if let Some(app_data) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
        return PathBuf::from(app_data)
            .join("SuiviStudio")
            .join("options.json");
    }
    executable_dir().join("options.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_path_is_next_to_the_executable() {
        let executable = std::env::current_exe().unwrap();
        let expected = executable.parent().unwrap().join("projets.json");
        assert_eq!(data_file_path(), expected);
    }
}
