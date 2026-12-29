use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, TryLockError},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const PROJECT_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

// Mission individuelle d'un projet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct SubMission {
    pub(crate) stage: String,
    #[serde(default)]
    pub(crate) valuation: f64,
    #[serde(default)]
    pub(crate) hours: u32,
}

// Projet suivi par l'application.
// Les sous-missions prennent le pas sur les compteurs directs du projet lorsqu'elles existent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Project {
    #[serde(default)]
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) valuation: f64,
    pub(crate) hours: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) notes: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sub_missions: Vec<SubMission>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct ProjectTotals {
    pub(crate) hours: u64,
    pub(crate) valuation: f64,
    worked_valuation: f64,
}

impl ProjectTotals {
    pub(crate) fn hourly_rate(&self) -> Option<f64> {
        (self.hours > 0).then(|| self.worked_valuation / self.hours as f64)
    }
}

// Structures de compatibilité pour lire les fichiers XML des anciennes versions.
#[derive(Debug, Default, Deserialize)]
#[serde(rename = "projets")]
struct LegacyProjectStore {
    #[serde(rename = "projet", default)]
    projects: Vec<LegacyProject>,
}

#[derive(Debug, Default, Deserialize)]
struct LegacyProject {
    #[serde(default)]
    id: u64,
    #[serde(rename = "nom")]
    name: String,
    #[serde(rename = "valorisation")]
    valuation: f64,
    #[serde(rename = "heures")]
    hours: u32,
    #[serde(default)]
    notes: String,
    #[serde(default, rename = "sous_missions")]
    sub_missions: Vec<LegacySubMission>,
}

#[derive(Debug, Default, Deserialize)]
struct LegacySubMission {
    #[serde(rename = "etape")]
    stage: String,
    #[serde(default, rename = "valorisation")]
    valuation: f64,
    #[serde(default, rename = "heures")]
    hours: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Settings {
    pub(crate) data_path: String,
    #[serde(default)]
    pub(crate) dark_mode: bool,
    #[serde(default)]
    pub(crate) sort_descending: bool,
    #[serde(default)]
    pub(crate) maximized: bool,
}

impl Default for Settings {
    // Fournit les préférences initiales utilisées lors d’une première ouverture.
    fn default() -> Self {
        Self {
            data_path: "projets.json".to_owned(),
            dark_mode: false,
            sort_descending: false,
            maximized: false,
        }
    }
}

// Normalise les accents afin d'obtenir un classement alphabétique lisible en français.
fn alphabetical_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .fold(String::new(), |mut key, character| {
            match character {
                'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => key.push('a'),
                'æ' => key.push_str("ae"),
                'ç' => key.push('c'),
                'è' | 'é' | 'ê' | 'ë' => key.push('e'),
                'ì' | 'í' | 'î' | 'ï' => key.push('i'),
                'ñ' => key.push('n'),
                'ò' | 'ó' | 'ô' | 'ö' | 'õ' => key.push('o'),
                'œ' => key.push_str("oe"),
                'ù' | 'ú' | 'û' | 'ü' => key.push('u'),
                'ý' | 'ÿ' => key.push('y'),
                character => key.push(character),
            }
            key
        })
}

// Calcule en un parcours les compteurs d'un projet, en conservant la priorité des missions.
fn project_totals(project: &Project) -> ProjectTotals {
    if project.sub_missions.is_empty() {
        return ProjectTotals {
            hours: u64::from(project.hours),
            valuation: project.valuation,
            worked_valuation: if project.hours > 0 {
                project.valuation
            } else {
                0.0
            },
        };
    }

    project
        .sub_missions
        .iter()
        .fold(ProjectTotals::default(), |mut totals, mission| {
            totals.hours += u64::from(mission.hours);
            totals.valuation += mission.valuation;
            if mission.hours > 0 {
                totals.worked_valuation += mission.valuation;
            }
            totals
        })
}

// Agrège les valeurs et prépare l’ordre d’affichage pour un instantané des projets.
pub(crate) struct ProjectOverview {
    pub(crate) totals: ProjectTotals,
    rows: Vec<(usize, ProjectTotals)>,
}

impl ProjectOverview {
    pub(crate) fn new(projects: &[Project]) -> Self {
        let mut totals = ProjectTotals::default();
        let mut rows = Vec::with_capacity(projects.len());
        for (index, project) in projects.iter().enumerate() {
            let project_totals = project_totals(project);
            totals.hours += project_totals.hours;
            totals.valuation += project_totals.valuation;
            totals.worked_valuation += project_totals.worked_valuation;
            rows.push((index, project_totals));
        }
        rows.sort_by_cached_key(|(index, _)| alphabetical_key(&projects[*index].name));
        Self { totals, rows }
    }

    pub(crate) fn rows(&self, descending: bool) -> impl Iterator<Item = &(usize, ProjectTotals)> {
        let mut rows = self.rows.iter();
        std::iter::from_fn(move || {
            if descending {
                rows.next_back()
            } else {
                rows.next()
            }
        })
    }
}

fn decode_settings(contents: &[u8]) -> Result<Settings, String> {
    let settings: Settings = serde_json::from_slice(contents)
        .map_err(|error| format!("Fichier d’options illisible : {error}"))?;
    if settings.data_path.trim().is_empty() {
        return Err("Options invalides : les valeurs par défaut sont utilisées.".to_owned());
    }
    Ok(settings)
}

pub(crate) fn read_settings(path: &Path, legacy_path: &Path) -> Result<Option<Settings>, String> {
    let contents = fs::read(path).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound && path != legacy_path {
            fs::read(legacy_path)
        } else {
            Err(error)
        }
    });
    match contents {
        Ok(contents) => decode_settings(&contents).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Impossible de lire les options : {error}")),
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

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

// Localise les options dans le dossier APPDATA afin qu'elles survivent au lancement depuis un autre dossier.
pub(crate) fn settings_file_path() -> PathBuf {
    if let Some(app_data) = std::env::var_os("APPDATA") {
        return PathBuf::from(app_data)
            .join("SuiviStudio")
            .join("options.json");
    }
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("options.json")
}

// Décode l'ancien format XML et attribue un identifiant aux projets qui en sont dépourvus.
fn parse_xml(contents: &str) -> io::Result<Vec<Project>> {
    let store: LegacyProjectStore = quick_xml::de::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut projects: Vec<_> = store
        .projects
        .into_iter()
        .map(|project| Project {
            id: project.id,
            name: project.name,
            valuation: project.valuation,
            hours: project.hours,
            notes: project.notes,
            sub_missions: project
                .sub_missions
                .into_iter()
                .map(|mission| SubMission {
                    stage: mission.stage,
                    valuation: mission.valuation,
                    hours: mission.hours,
                })
                .collect(),
        })
        .collect();
    normalize_project_ids(&mut projects);
    Ok(projects)
}

// Conserve la première occurrence de chaque identifiant et répare les doublons ou les zéros.
fn normalize_project_ids(projects: &mut [Project]) {
    let mut used = HashSet::with_capacity(projects.len());
    let mut missing = Vec::new();
    for project in projects {
        if project.id == 0 || !used.insert(project.id) {
            missing.push(project);
        }
    }

    let mut next = 1;
    for project in missing {
        while used.contains(&next) {
            next += 1;
        }
        project.id = next;
        next += 1;
    }
}

fn decode_projects(contents: &[u8]) -> io::Result<Vec<Project>> {
    let mut projects = serde_json::from_slice::<Vec<Project>>(contents).map_err(json_error)?;
    normalize_project_ids(&mut projects);
    Ok(projects)
}

fn is_xml(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
}

fn json_error(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

// Lit et décode le fichier JSON ou l'ancien format XML.
pub(crate) fn read_projects(path: &Path) -> io::Result<Vec<Project>> {
    if is_xml(path) {
        return parse_xml(&fs::read_to_string(path)?);
    }
    let mut file = fs::File::open(path)?;
    file.try_lock_shared().map_err(lock_error)?;
    let mut contents = Vec::new();
    file.read_to_end(&mut contents)?;
    drop(file);
    decode_projects(&contents)
}

fn lock_error(error: TryLockError) -> io::Error {
    match error {
        TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
        TryLockError::Error(error) => error,
    }
}

fn encode_projects(projects: &[Project]) -> io::Result<Vec<u8>> {
    if projects.iter().any(|project| {
        !project.valuation.is_finite()
            || project
                .sub_missions
                .iter()
                .any(|mission| !mission.valuation.is_finite())
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "un montant de projet ou de mission est invalide",
        ));
    }
    let mut contents = serde_json::to_vec_pretty(projects).map_err(json_error)?;
    contents.push(b'\n');
    Ok(contents)
}

// Publie un nouveau fichier complet sans écraser un fichier créé entre-temps.
pub(crate) fn create_projects(path: &Path, projects: &[Project]) -> io::Result<()> {
    let contents = encode_projects(projects)?;
    let parent = parent_dir(path);
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&contents)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

// Convertit un ancien XML vers son fichier JSON voisin sans écraser un JSON existant.
pub(crate) fn migrate_legacy_projects(path: &Path) -> io::Result<(PathBuf, Vec<Project>)> {
    if !is_xml(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "le fichier source doit avoir l’extension .xml",
        ));
    }
    let json_path = path.with_extension("json");
    let projects = match read_projects(&json_path) {
        Ok(projects) => projects,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let projects = read_projects(path)?;
            match create_projects(&json_path, &projects) {
                Ok(()) => projects,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    read_projects(&json_path)?
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) => return Err(error),
    };
    Ok((json_path, projects))
}

// Évite de réutiliser l'identifiant d'un projet supprimé, même si sa fiche est encore ouverte ailleurs.
pub(crate) fn new_project_id(projects: &[Project]) -> Result<u64, String> {
    // Réserve une marge sous 2^53 pour les versions qui ajoutent encore 1 à l'identifiant maximal.
    const MAX_ID: u64 = (1 << 52) - 1;
    loop {
        let id = getrandom::u64()
            .map_err(|error| format!("Impossible de créer un identifiant : {error}"))?
            & MAX_ID;
        if id != 0 && projects.iter().all(|project| project.id != id) {
            return Ok(id);
        }
    }
}

fn write_with_rollback(
    previous: &[u8],
    next: &[u8],
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if previous == next {
        return Ok(());
    }
    let Err(error) = write(next) else {
        return Ok(());
    };
    match write(previous) {
        Ok(()) => Err(io::Error::new(
            error.kind(),
            format!(
                "la sauvegarde a échoué et les données précédentes ont été rétablies : {error}"
            ),
        )),
        Err(restore_error) => Err(io::Error::other(format!(
            "la sauvegarde a échoué ({error}) et le rétablissement du fichier a échoué ({restore_error})"
        ))),
    }
}

// Lit et modifie le fichier ouvert sans jamais recréer un chemin manquant.
pub(crate) fn update_projects(
    path: &Path,
    update: impl FnOnce(&mut Vec<Project>) -> Result<(), String>,
) -> io::Result<Vec<Project>> {
    if is_xml(path) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "le fichier XML doit être migré avant toute modification",
        ));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Bloque aussi l’ouverture en écriture par une ancienne version sous Windows.
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path);
    #[cfg(windows)]
    let file = file.map_err(|error| {
        const ERROR_SHARING_VIOLATION: i32 = 32;
        if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
            io::Error::from(io::ErrorKind::WouldBlock)
        } else {
            error
        }
    });
    let mut file = file?;
    file.try_lock().map_err(lock_error)?;
    let mut previous = Vec::new();
    file.read_to_end(&mut previous)?;
    let mut projects = decode_projects(&previous)?;
    update(&mut projects).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let contents = encode_projects(&projects)?;
    if previous != contents {
        let backup_path = path.with_extension("json.bak");
        let mut backup = fs::File::create(backup_path)?;
        backup.write_all(&previous)?;
        backup.sync_all()?;
    }
    let mut max_written_len = previous.len();
    write_with_rollback(&previous, &contents, |bytes| {
        file.rewind()?;
        let truncate = bytes.len() < max_written_len;
        // Même une écriture incomplète peut allonger le fichier avant un rétablissement.
        max_written_len = max_written_len.max(bytes.len());
        file.write_all(bytes)?;
        if truncate {
            file.set_len(bytes.len() as u64)?;
        }
        file.sync_all()?;
        Ok(())
    })?;
    Ok(projects)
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
    }

    #[test]
    fn project_totals_preserve_mission_priority_and_worked_value_rules() {
        let projects = [
            Project {
                name: "Zulu".to_owned(),
                valuation: 100.0,
                hours: 2,
                ..Project::default()
            },
            Project {
                name: "Alpha".to_owned(),
                valuation: 1_000.0,
                hours: 20,
                sub_missions: vec![
                    SubMission {
                        stage: "Esquisse".to_owned(),
                        valuation: 50.0,
                        hours: 1,
                    },
                    SubMission {
                        stage: "Projet".to_owned(),
                        valuation: 200.0,
                        hours: 0,
                    },
                ],
                ..Project::default()
            },
        ];

        assert_eq!(
            project_totals(&projects[0]),
            ProjectTotals {
                hours: 2,
                valuation: 100.0,
                worked_valuation: 100.0,
            }
        );
        assert_eq!(
            project_totals(&projects[1]),
            ProjectTotals {
                hours: 1,
                valuation: 250.0,
                worked_valuation: 50.0,
            }
        );
        assert_eq!(project_totals(&projects[1]).hourly_rate(), Some(50.0));
        assert_eq!(project_totals(&Project::default()).hourly_rate(), None);
        let overview = ProjectOverview::new(&projects);
        assert_eq!(overview.totals.hourly_rate(), Some(50.0));
        assert_eq!(
            overview.totals,
            ProjectTotals {
                hours: 3,
                valuation: 350.0,
                worked_valuation: 150.0,
            }
        );
        assert_eq!(
            overview
                .rows(false)
                .map(|(index, _)| projects[*index].name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "Zulu"]
        );
        assert_eq!(
            overview
                .rows(true)
                .map(|(index, _)| projects[*index].name.as_str())
                .collect::<Vec<_>>(),
            ["Zulu", "Alpha"]
        );
    }

    #[test]
    fn overview_handles_totals_larger_than_one_hours_counter() {
        let project = Project {
            sub_missions: vec![
                SubMission {
                    hours: u32::MAX,
                    valuation: 100.0,
                    ..SubMission::default()
                },
                SubMission {
                    hours: 2,
                    valuation: 50.0,
                    ..SubMission::default()
                },
            ],
            ..Project::default()
        };
        let projects = [project.clone(), project];
        let overview = ProjectOverview::new(&projects);
        let expected = u64::from(u32::MAX) + 2;
        assert_eq!(overview.rows(false).next().unwrap().1.hours, expected);
        assert_eq!(overview.totals.hours, expected * 2);
    }

    #[test]
    fn legacy_ids_are_repaired_without_reassigning_unique_ids() {
        let dir = tempfile::tempdir().unwrap();
        let json = dir.path().join("import.json");
        fs::write(
            &json,
            br#"[
            {"name":"Sans identifiant","valuation":0,"hours":0},
            {"id":1,"name":"Identifiant conserve","valuation":0,"hours":0},
            {"id":1,"name":"Doublon","valuation":0,"hours":0},
            {"id":4,"name":"Autre projet","valuation":0,"hours":0}
        ]"#,
        )
        .unwrap();
        let projects = read_projects(&json).unwrap();
        assert_eq!(
            projects
                .iter()
                .map(|project| project.id)
                .collect::<Vec<_>>(),
            [2, 1, 3, 4]
        );
        update_projects(&json, |projects| {
            projects
                .iter_mut()
                .find(|project| project.id == 3)
                .unwrap()
                .hours = 2;
            Ok(())
        })
        .unwrap();
        let saved = read_projects(&json).unwrap();
        assert_eq!(saved[1].hours, 0);
        assert_eq!(saved[2].hours, 2);

        let xml = parse_xml("<projets><projet><nom>Sans identifiant</nom><valorisation>0</valorisation><heures>0</heures></projet><projet><id>1</id><nom>Avec identifiant</nom><valorisation>0</valorisation><heures>0</heures></projet></projets>").unwrap();
        assert_eq!([xml[0].id, xml[1].id], [2, 1]);
    }

    #[test]
    fn existing_settings_default_to_windowed_and_persist_maximized_state() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"data_path":"projets.json","refresh_seconds":5}"#).unwrap();
        assert!(!settings.maximized);

        settings.maximized = true;
        let serialized = serde_json::to_value(settings).unwrap();
        assert_eq!(serialized["maximized"], true);
    }

    #[test]
    // Vérifie que les projets XML historiques et leurs sous-missions restent lisibles.
    fn legacy_xml_projects_remain_compatible_without_sub_mission_descriptions() {
        let projects = parse_xml(
            "<projets><projet><id>1</id><nom>Projet</nom><valorisation>100</valorisation><heures>2</heures><sous_missions><etape>Esquisse</etape><description>À ignorer</description><valorisation>50</valorisation><heures>1</heures></sous_missions></projet></projets>",
        )
        .unwrap();

        assert_eq!(projects[0].notes, "");
        assert_eq!(projects[0].sub_missions[0].stage, "Esquisse");
        assert_eq!(projects[0].sub_missions[0].valuation, 50.0);
    }

    #[test]
    // Vérifie que les données projets et missions sont conservées en JSON.
    fn projects_round_trip_through_json_without_sub_mission_description() {
        let projects = vec![Project {
            id: 1,
            name: "Projet".to_owned(),
            notes: "Repérage & conception\nÀ finaliser".to_owned(),
            sub_missions: vec![SubMission {
                stage: "Esquisse".to_owned(),
                valuation: 50.0,
                hours: 1,
            }],
            ..Project::default()
        }];
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "horodahdah-projects-{}-{}.json",
            std::process::id(),
            unique
        ));

        create_projects(&path, &projects).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        let decoded = read_projects(&path).unwrap();
        fs::remove_file(path).unwrap();

        assert_eq!(decoded, projects);
        assert!(!contents.contains("description"));
    }

    #[test]
    // Vérifie que le XML actif est converti en JSON et que le XML reste intact.
    fn legacy_xml_migrates_to_a_json_sibling() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "horodahdah-migration-{}-{}",
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&base).unwrap();
        let xml_path = base.join("projets.xml");
        let json_path = base.join("projets.json");
        fs::write(
            &xml_path,
            "<projets><projet><nom>Projet</nom><valorisation>100</valorisation><heures>2</heures></projet></projets>",
        )
        .unwrap();

        let (migrated_path, projects) = migrate_legacy_projects(&xml_path).unwrap();
        assert_eq!(migrated_path, json_path);
        assert_eq!(projects[0].id, 1);
        assert!(
            fs::read_to_string(&xml_path)
                .unwrap()
                .starts_with("<projets>")
        );
        assert_eq!(read_projects(&json_path).unwrap(), projects);

        fs::write(
            &xml_path,
            "<projets><projet><nom>Autre projet</nom><valorisation>200</valorisation><heures>4</heures></projet></projets>",
        )
        .unwrap();
        let (_, existing_projects) = migrate_legacy_projects(&xml_path).unwrap();
        assert_eq!(existing_projects, projects);

        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn invalid_options_are_preserved_byte_for_byte_before_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("options.json");
        let bad_utf8 = b"{\xff";
        let bad_values = br#"{"data_path":"   ","refresh_seconds":5}"#;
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

    #[test]
    fn project_creation_does_not_replace_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let existing = [Project {
            id: 1,
            ..Project::default()
        }];
        create_projects(&path, &existing).unwrap();
        assert_eq!(
            create_projects(&path, &[]).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(read_projects(&path).unwrap(), existing);
    }

    #[test]
    fn a_concurrent_writer_cannot_read_or_rewrite_the_snapshot_during_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        create_projects(
            &path,
            &[Project {
                id: 1,
                ..Project::default()
            }],
        )
        .unwrap();
        update_projects(&path, |projects| {
            assert_eq!(
                read_projects(&path).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            let error =
                update_projects(&path, |_| panic!("le fichier est déjà verrouillé")).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            projects[0].hours += 1;
            Ok(())
        })
        .unwrap();
        update_projects(&path, |projects| {
            projects[0].hours += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(read_projects(&path).unwrap()[0].hours, 2);
    }

    #[test]
    fn update_projects_keeps_a_backup_of_the_previous_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        create_projects(
            &path,
            &[Project {
                id: 1,
                ..Project::default()
            }],
        )
        .unwrap();
        let previous = fs::read(&path).unwrap();

        update_projects(&path, |projects| {
            projects[0].hours = 1;
            Ok(())
        })
        .unwrap();

        assert_eq!(fs::read(path.with_extension("json.bak")).unwrap(), previous);
        assert_eq!(read_projects(&path).unwrap()[0].hours, 1);
    }

    #[test]
    fn failed_partial_write_restores_the_original_bytes() {
        let previous = b"ancien JSON";
        let mut disk = previous.to_vec();
        let error = write_with_rollback(previous, b"nouveau JSON", |bytes| {
            if bytes == b"nouveau JSON" {
                disk[..3].copy_from_slice(&bytes[..3]);
                Err(io::Error::other("écriture interrompue"))
            } else {
                disk = bytes.to_vec();
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(disk, previous);
        assert!(
            error
                .to_string()
                .contains("données précédentes ont été rétablies")
        );
    }

    #[test]
    fn failed_restore_reports_both_io_errors() {
        let error = write_with_rollback(b"avant", "après".as_bytes(), |bytes| {
            if bytes == b"avant" {
                Err(io::Error::other("rétablissement interrompu"))
            } else {
                Err(io::Error::other("écriture interrompue"))
            }
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("rétablissement interrompu"));
        assert!(error.contains("écriture interrompue"));
    }

    #[test]
    fn non_finite_amounts_cannot_damage_existing_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        create_projects(
            &path,
            &[Project {
                id: 1,
                ..Project::default()
            }],
        )
        .unwrap();
        let previous = fs::read(&path).unwrap();
        let error = update_projects(&path, |projects| {
            projects[0].sub_missions.push(SubMission {
                valuation: f64::INFINITY,
                ..SubMission::default()
            });
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(path).unwrap(), previous);
    }

    #[test]
    fn missing_xml_source_does_not_create_an_empty_json() {
        let dir = tempfile::tempdir().unwrap();
        let xml = dir.path().join("projets.xml");
        assert_eq!(
            migrate_legacy_projects(&xml).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(!xml.with_extension("json").exists());
    }
}
