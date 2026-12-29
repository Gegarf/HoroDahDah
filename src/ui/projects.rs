use super::TrackerApp;
use crate::data::Project;
use std::io;

// Données temporaires utilisées pendant l'édition d'un projet.
pub(super) struct EditProject {
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) valuation: String,
    pub(super) original_name: String,
    pub(super) original_valuation: f64,
    pub(super) save_error: Option<String>,
}

impl EditProject {
    pub(super) fn new(project: &Project) -> Self {
        Self {
            id: project.id,
            name: project.name.clone(),
            valuation: project.valuation.to_string().replace('.', ","),
            original_name: project.name.clone(),
            original_valuation: project.valuation,
            save_error: None,
        }
    }

    pub(super) fn validated_values(&self) -> Option<(&str, f64)> {
        let name = self.name.trim();
        parse_euros(&self.valuation)
            .filter(|_| !name.is_empty())
            .map(|value| (name, value))
    }

    pub(super) fn save(&mut self, app: &mut TrackerApp) {
        let Some((name, valuation)) = self.validated_values() else {
            return;
        };
        let name_changed = self.name != self.original_name;
        let valuation_changed = valuation != self.original_valuation;
        if !name_changed && !valuation_changed {
            self.save_error = None;
            return;
        }
        let result = app.modify_project(self.id, |project| {
            if name_changed {
                merge_field(
                    &mut project.name,
                    &self.original_name,
                    name.to_owned(),
                    "Le nom du projet",
                )?;
            }
            if valuation_changed {
                merge_field(
                    &mut project.valuation,
                    &self.original_valuation,
                    valuation,
                    "Le montant du projet",
                )?;
            }
            Ok(())
        });
        self.save_error = result.err().map(|error| project_file_error(&error));
        if self.save_error.is_none()
            && let Some(project) = app.projects.iter().find(|project| project.id == self.id)
        {
            if project.name != self.name.trim() {
                self.name.clone_from(&project.name);
            }
            if project.valuation != valuation {
                self.valuation = project.valuation.to_string().replace('.', ",");
            }
            self.original_name.clone_from(&project.name);
            self.original_valuation = project.valuation;
        }
    }
}

pub(super) struct EditProjectNotes {
    pub(super) id: u64,
    pub(super) project_name: String,
    pub(super) notes: String,
    pub(super) original_notes: String,
    pub(super) save_error: Option<String>,
}

impl EditProjectNotes {
    pub(super) fn new(project: &Project) -> Self {
        Self {
            id: project.id,
            project_name: project.name.clone(),
            notes: project.notes.clone(),
            original_notes: project.notes.clone(),
            save_error: None,
        }
    }

    pub(super) fn save(&mut self, app: &mut TrackerApp) {
        if self.notes == self.original_notes {
            self.save_error = None;
            return;
        }
        let result = app.modify_project(self.id, |project| {
            merge_field(
                &mut project.notes,
                &self.original_notes,
                self.notes.clone(),
                "Le commentaire",
            )
        });
        self.save_error = result.err().map(|error| project_file_error(&error));
        if self.save_error.is_none() {
            self.original_notes.clone_from(&self.notes);
        }
    }
}

// Compare la valeur relue sous verrou avec celle que l'éditeur avait chargée.
pub(super) fn merge_field<T: PartialEq>(
    current: &mut T,
    original: &T,
    edited: T,
    field: &str,
) -> Result<(), String> {
    if &*current != original && *current != edited {
        return Err(format!(
            "{field} a changé sur un autre poste. Rouvrez l’éditeur pour voir la version enregistrée."
        ));
    }
    *current = edited;
    Ok(())
}

pub(super) fn project_file_error(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "Fichier de projets introuvable à côté de l’exécutable. Restaurez-le avant de reprendre la saisie.".to_owned(),
        io::ErrorKind::InvalidData => "Les données du fichier de projets sont invalides. Vérifiez le JSON ou restaurez projets.json.bak si nécessaire.".to_owned(),
        io::ErrorKind::WouldBlock => "Le fichier de projets est momentanément occupé. Réessayez dans un instant.".to_owned(),
        _ => error.to_string(),
    }
}

// Accepte les virgules et les points comme séparateurs décimaux.
pub(super) fn parse_euros(value: &str) -> Option<f64> {
    value
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|amount| amount.is_finite() && *amount >= 0.0)
}
