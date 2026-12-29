use std::{
    collections::HashSet,
    fs::{self, TryLockError},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

use super::{
    model::{Project, SubMission},
    paths::parent_dir,
};

// Conserve la première occurrence de chaque identifiant et répare les doublons ou les zéros.
fn normalize_project_ids(projects: &mut [Project]) {
    let mut used = HashSet::with_capacity(projects.len());
    let mut missing = Vec::new();
    for project in projects.iter_mut() {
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
        used.insert(next);
        next += 1;
    }
    for project in projects {
        normalize_sub_mission_ids(project);
    }
}

fn normalize_sub_mission_ids(project: &mut Project) {
    let mut used = HashSet::with_capacity(project.sub_missions.len());
    let mut missing = Vec::new();
    for (index, mission) in project.sub_missions.iter_mut().enumerate() {
        if mission.id == 0 || !used.insert(mission.id) {
            missing.push(index);
        }
    }

    let mut next = 1;
    for index in missing {
        while used.contains(&next) {
            next += 1;
        }
        project.sub_missions[index].id = next;
        used.insert(next);
        next += 1;
    }
}

pub(crate) fn new_sub_mission_id(missions: &[SubMission]) -> Result<u64, String> {
    missions
        .iter()
        .map(|mission| mission.id)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .map(|id| id.max(1))
        .ok_or_else(|| "Le compteur d’identifiants de missions a atteint sa limite.".to_owned())
}

fn decode_projects(contents: &[u8]) -> io::Result<Vec<Project>> {
    let mut projects = serde_json::from_slice::<Vec<Project>>(contents).map_err(json_error)?;
    normalize_project_ids(&mut projects);
    Ok(projects)
}

fn json_error(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

// Lit et décode le fichier JSON.
pub(crate) fn read_projects(path: &Path) -> io::Result<Vec<Project>> {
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

fn create_projects_from_contents(path: &Path, contents: &[u8]) -> io::Result<()> {
    let parent = parent_dir(path);
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

// Publie un nouveau fichier complet sans écraser un fichier créé entre-temps.
pub(crate) fn create_projects(path: &Path, projects: &[Project]) -> io::Result<()> {
    let contents = encode_projects(projects)?;
    create_projects_from_contents(path, &contents)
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

fn open_projects_for_update(path: &Path) -> io::Result<fs::File> {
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
    let file = file?;
    file.try_lock().map_err(lock_error)?;
    Ok(file)
}

fn write_projects_contents(
    file: &mut fs::File,
    previous: &[u8],
    contents: &[u8],
) -> io::Result<()> {
    let mut max_written_len = previous.len();
    write_with_rollback(previous, contents, |bytes| {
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
    })
}

fn projects_backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

fn read_restorable_projects(path: &Path) -> io::Result<(Vec<Project>, Vec<u8>)> {
    let projects = read_projects(path)?;
    let contents = encode_projects(&projects)?;
    Ok((projects, contents))
}

pub(crate) fn can_restore_projects(path: &Path, error: &io::Error) -> bool {
    if !matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::NotFound
    ) {
        return false;
    }
    read_restorable_projects(&projects_backup_path(path)).is_ok()
}

pub(crate) fn restore_projects(path: &Path) -> io::Result<Vec<Project>> {
    let (projects, contents) = read_restorable_projects(&projects_backup_path(path))?;
    let mut file = match open_projects_for_update(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_projects_from_contents(path, &contents)?;
            return Ok(projects);
        }
        Err(error) => return Err(error),
    };
    let mut previous = Vec::new();
    file.read_to_end(&mut previous)?;
    if decode_projects(&previous).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "le fichier de projets est à nouveau lisible ; actualisez la liste avant de restaurer",
        ));
    }
    write_projects_contents(&mut file, &previous, &contents)?;
    Ok(projects)
}

// Lit et modifie le fichier ouvert sans jamais recréer un chemin manquant.
pub(crate) fn update_projects(
    path: &Path,
    update: impl FnOnce(&mut Vec<Project>) -> Result<(), String>,
) -> io::Result<Vec<Project>> {
    let mut file = open_projects_for_update(path)?;
    let mut previous = Vec::new();
    file.read_to_end(&mut previous)?;
    let mut projects = decode_projects(&previous)?;
    update(&mut projects).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let contents = encode_projects(&projects)?;
    if previous != contents {
        let backup_path = projects_backup_path(path);
        let mut backup = tempfile::Builder::new()
            .prefix("projets.json.")
            .suffix(".bak")
            .tempfile_in(parent_dir(path))?;
        backup.write_all(&previous)?;
        backup.as_file().sync_all()?;
        backup.persist(&backup_path).map_err(|error| error.error)?;
    }
    write_projects_contents(&mut file, &previous, &contents)?;
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn mission_ids_are_repaired_without_reassigning_unique_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("import.json");
        fs::write(
            &path,
            br#"[{"name":"Projet","valuation":0,"hours":0,"sub_missions":[
                {"id":1,"stage":"Esquisse","valuation":10,"hours":1},
                {"id":1,"stage":"Esquisse","valuation":20,"hours":2},
                {"stage":"Projet","valuation":30,"hours":3}
            ]}]"#,
        )
        .unwrap();

        let projects = read_projects(&path).unwrap();
        let ids = projects[0]
            .sub_missions
            .iter()
            .map(|mission| mission.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [1, 2, 3]);
        assert_eq!(
            projects[0].sub_missions[0].stage,
            projects[0].sub_missions[1].stage
        );
    }

    #[test]
    // Vérifie que les données projets et missions sont conservées en JSON.
    fn projects_round_trip_through_json_without_sub_mission_description() {
        let projects = vec![Project {
            id: 1,
            name: "Projet".to_owned(),
            notes: "Repérage & conception\nÀ finaliser".to_owned(),
            sub_missions: vec![SubMission {
                id: 1,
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

        let previous = fs::read(&path).unwrap();
        update_projects(&path, |projects| {
            projects[0].hours = 2;
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(path.with_extension("json.bak")).unwrap(), previous);
        assert_eq!(read_projects(&path).unwrap()[0].hours, 2);
    }

    #[test]
    fn restore_projects_uses_a_valid_backup_without_modifying_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let backup_path = projects_backup_path(&path);
        let expected = Project {
            id: 7,
            name: "Projet sauvegardé".to_owned(),
            hours: 3,
            ..Project::default()
        };
        create_projects(&backup_path, std::slice::from_ref(&expected)).unwrap();
        let backup_contents = fs::read(&backup_path).unwrap();
        fs::write(&path, b"JSON corrompu").unwrap();

        let error = read_projects(&path).unwrap_err();
        assert!(can_restore_projects(&path, &error));
        let restored = restore_projects(&path).unwrap();

        assert_eq!(restored, vec![expected]);
        assert_eq!(read_projects(&path).unwrap(), restored);
        assert_eq!(fs::read(&backup_path).unwrap(), backup_contents);

        let restored_contents = fs::read(&path).unwrap();
        assert!(restore_projects(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), restored_contents);
    }

    #[test]
    fn restore_projects_recreates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let backup_path = projects_backup_path(&path);
        let expected = Project {
            id: 4,
            name: "Projet absent".to_owned(),
            ..Project::default()
        };
        create_projects(&backup_path, std::slice::from_ref(&expected)).unwrap();
        let backup_contents = fs::read(&backup_path).unwrap();
        assert!(!path.exists());

        let error = read_projects(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(can_restore_projects(&path, &error));
        let restored = restore_projects(&path).unwrap();

        assert!(path.exists());
        assert_eq!(restored, vec![expected]);
        assert_eq!(read_projects(&path).unwrap(), restored);
        assert_eq!(fs::read(&backup_path).unwrap(), backup_contents);
    }

    #[test]
    fn restore_projects_does_not_create_a_file_for_an_invalid_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        fs::write(projects_backup_path(&path), b"sauvegarde corrompue").unwrap();
        assert!(!path.exists());

        let error = read_projects(&path).unwrap_err();
        assert!(!can_restore_projects(&path, &error));
        assert!(restore_projects(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn restore_projects_rejects_an_invalid_backup_without_touching_main() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let main_contents = b"principal corrompu";
        fs::write(&path, main_contents).unwrap();
        fs::write(projects_backup_path(&path), b"sauvegarde corrompue").unwrap();

        let error = read_projects(&path).unwrap_err();
        assert!(!can_restore_projects(&path, &error));
        assert!(restore_projects(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), main_contents);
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
}
