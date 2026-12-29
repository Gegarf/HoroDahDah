use super::editors::{parse_euros, project_file_error};
use super::TrackerApp;
use crate::data::{
    Project, Settings, SubMission, can_restore_projects, create_projects, new_project_id,
    restore_projects, update_projects,
};
use std::io;

impl TrackerApp {
    pub(super) fn restore_backup(&mut self) {
        match restore_projects(&self.data_path) {
            Ok(projects) => {
                self.accept_projects(projects);
                self.show_message("Sauvegarde restaurée.", false);
            }
            Err(error) => {
                self.restore_available = can_restore_projects(&self.data_path, &error);
                self.show_message(
                    format!("Restauration impossible : {}", project_file_error(&error)),
                    true,
                );
            }
        }
    }

    // Enregistre une modification de projet et confirme sa réussite dans l’interface.
    pub(super) fn update_project(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
        match self.modify_project(id, change) {
            Ok(()) => self.show_message(
                "Modification enregistrée dans le fichier de projets.",
                false,
            ),
            Err(error) => self.show_message(
                format!("Modification impossible : {}", project_file_error(&error)),
                true,
            ),
        }
    }

    pub(super) fn modify_project(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Project) -> Result<(), String>,
    ) -> io::Result<()> {
        let projects = update_projects(&self.data_path, |projects| {
            let project = projects
                .iter_mut()
                .find(|project| project.id == id)
                .ok_or_else(|| "Ce projet n’existe plus dans le fichier de projets.".to_owned())?;
            change(project)
        })?;
        self.accept_projects(projects);
        Ok(())
    }

    // Attribue un identifiant unique et ajoute le projet au fichier de projets.
    pub(super) fn add_project_from_inputs(&mut self) {
        let name = self.new_name.trim();
        let Some(valuation) = parse_euros(&self.new_valuation).filter(|_| !name.is_empty()) else {
            return;
        };
        // Mémorise le chemin avant la première écriture pour reconnaître sa disparition au prochain lancement.
        if self.first_creation
            && let Err(error) = self.save_settings(&self.settings)
        {
            self.show_message(format!("Ajout impossible : {error}"), true);
            return;
        }
        let path = self.data_path.clone();
        let mut project = Project {
            name: name.to_owned(),
            valuation,
            ..Project::default()
        };
        let result = update_projects(&path, |projects| {
            self.first_creation = false;
            project.id = new_project_id(projects)?;
            projects.push(project.clone());
            Ok(())
        });
        let result = match result {
            Err(error) if self.first_creation && error.kind() == io::ErrorKind::NotFound => {
                new_project_id(&[])
                    .map_err(io::Error::other)
                    .and_then(|id| {
                        project.id = id;
                        let projects = vec![project];
                        create_projects(&path, &projects).map(|()| projects)
                    })
            }
            Err(error) => {
                self.first_creation = false;
                Err(error)
            }
            ok => ok,
        };
        match result {
            Ok(projects) => {
                self.accept_projects(projects);
                self.new_name.clear();
                self.new_valuation.clear();
                self.show_message("Projet ajouté dans le fichier de projets.", false);
            }
            Err(error) => {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    self.first_creation = false;
                }
                self.show_message(
                    format!("Ajout impossible : {}", project_file_error(&error)),
                    true,
                );
            }
        }
    }

    // Supprime le projet du fichier de projets et actualise la liste affichée.
    pub(super) fn remove_project(&mut self, expected: &Project) {
        let path = self.data_path.clone();
        match update_projects(&path, |projects| {
            let index = projects
                .iter()
                .position(|project| project.id == expected.id)
                .ok_or_else(|| "Ce projet n’existe plus dans le fichier de projets.".to_owned())?;
            if &projects[index] != expected {
                return Err("Le projet a changé depuis l’ouverture de la confirmation. Vérifiez-le avant de le supprimer.".to_owned());
            }
            projects.remove(index);
            Ok(())
        }) {
            Ok(projects) => {
                self.accept_projects(projects);
                self.show_message("Projet supprimé du fichier de projets.", false);
            }
            Err(error) => self.show_message(
                format!("Suppression impossible : {}", project_file_error(&error)),
                true,
            ),
        }
    }

    pub(super) fn remove_mission(&mut self, project_id: u64, expected: &SubMission) {
        self.update_project(project_id, |project| {
            let index = project.sub_missions.iter().position(|mission| mission.id == expected.id)
                .ok_or_else(|| "Cette mission n’existe plus dans le fichier de projets.".to_owned())?;
            if &project.sub_missions[index] != expected {
                return Err("La mission a changé depuis l’ouverture de la confirmation. Vérifiez-la avant de la retirer.".to_owned());
            }
            project.sub_missions.remove(index);
            Ok(())
        });
    }

    // Sauvegarde immédiatement les préférences modifiées dans la fenêtre Options.
    pub(super) fn save_live_options(&mut self) {
        let updated_settings = Settings {
            sort_descending: self.options_sort_descending,
            refresh_seconds: self.options_refresh_seconds,
            ..self.settings.clone()
        };
        match self.save_settings(&updated_settings) {
            Ok(()) => {
                self.settings = updated_settings;
                self.options_message = None;
            }
            Err(error) => {
                self.options_message = Some((
                    format!("Impossible d’enregistrer les options : {error}"),
                    true,
                ));
            }
        }
    }

}
