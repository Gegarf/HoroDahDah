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
    calculated_valuation: Option<f64>,
    pub(super) save_error: Option<String>,
}

impl EditProject {
    pub(super) fn new(project: &Project) -> Self {
        let calculated_valuation = Self::missions_valuation(project);
        let valuation = calculated_valuation.unwrap_or(project.valuation);
        Self {
            id: project.id,
            name: project.name.clone(),
            valuation: Self::format_valuation(valuation),
            original_name: project.name.clone(),
            original_valuation: project.valuation,
            calculated_valuation,
            save_error: None,
        }
    }

    fn format_valuation(value: f64) -> String {
        value.to_string().replace('.', ",")
    }

    fn missions_valuation(project: &Project) -> Option<f64> {
        if project.sub_missions.is_empty() {
            None
        } else {
            Some(
                project
                    .sub_missions
                    .iter()
                    .map(|mission| mission.valuation)
                    .sum(),
            )
        }
    }

    pub(super) fn valuation_is_editable(&self) -> bool {
        self.calculated_valuation.is_none()
    }

    // Resynchronise la valeur affichée avec les données actuelles du projet.
    pub(super) fn sync_with_project(&mut self, project: &Project) {
        if let Some(valuation) = Self::missions_valuation(project) {
            self.calculated_valuation = Some(valuation);
            self.valuation = Self::format_valuation(valuation);
            self.original_valuation = project.valuation;
            return;
        }

        let was_calculated = self.calculated_valuation.take().is_some();
        if was_calculated || !self.valuation_is_modified() {
            self.original_valuation = project.valuation;
            self.valuation = Self::format_valuation(project.valuation);
        }
    }

    fn valuation_is_modified(&self) -> bool {
        match parse_euros(&self.valuation) {
            Some(valuation) => valuation != self.original_valuation,
            None => self.valuation != Self::format_valuation(self.original_valuation),
        }
    }

    pub(super) fn validated_values(&self) -> Option<(&str, Option<f64>)> {
        let name = self.name.trim();
        if self.calculated_valuation.is_some() {
            return (!name.is_empty()).then_some((name, None));
        }
        parse_euros(&self.valuation)
            .filter(|_| !name.is_empty())
            .map(|value| (name, Some(value)))
    }

    pub(super) fn save(&mut self, app: &mut TrackerApp) {
        if let Some(project) = app.projects.iter().find(|project| project.id == self.id) {
            self.sync_with_project(project);
        }
        let Some((name, valuation)) = self.validated_values() else {
            return;
        };
        let name_changed = self.name != self.original_name;
        let valuation_changed = valuation.is_some_and(|value| value != self.original_valuation);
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
            // Si des missions existent, leur somme reste calculée et ne s’enregistre pas.
            if valuation_changed
                && project.sub_missions.is_empty()
                && let Some(valuation) = valuation
            {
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
            if let Some(valuation) = valuation
                && project.valuation != valuation
            {
                self.valuation = Self::format_valuation(project.valuation);
            }
            self.original_name.clone_from(&project.name);
            self.original_valuation = project.valuation;
            self.sync_with_project(project);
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
