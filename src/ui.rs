use crate::data::{
    PROJECT_REFRESH_INTERVAL, Project, ProjectOverview, Settings, SubMission, create_projects,
    migrate_legacy_projects, new_project_id, read_projects, read_settings, settings_file_path,
    update_projects, write_settings_file,
};
use crate::update::{AvailableUpdate, check_latest_release, download_and_install_update};
use eframe::egui;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const ACCENT_COLOR: egui::Color32 = egui::Color32::from_rgb(183, 146, 0);

#[derive(Clone, Copy)]
struct ThemePalette {
    dark_mode: bool,
    panel_fill: egui::Color32,
    surface_fill: egui::Color32,
    foreground: egui::Color32,
    summary_stroke: egui::Color32,
    worked_hours_fill: egui::Color32,
    worked_hours_foreground: egui::Color32,
    low_rate: (egui::Color32, egui::Color32),
    valid_rate: (egui::Color32, egui::Color32),
    missing_rate: (egui::Color32, egui::Color32),
}

const DARK_THEME: ThemePalette = ThemePalette {
    dark_mode: true,
    panel_fill: egui::Color32::from_rgb(27, 27, 32),
    surface_fill: egui::Color32::from_rgb(39, 39, 45),
    foreground: egui::Color32::from_rgb(240, 235, 226),
    summary_stroke: egui::Color32::from_rgb(67, 65, 60),
    worked_hours_fill: egui::Color32::from_rgb(58, 53, 42),
    worked_hours_foreground: egui::Color32::from_rgb(247, 215, 136),
    low_rate: (
        egui::Color32::from_rgb(70, 35, 35),
        egui::Color32::from_rgb(255, 140, 140),
    ),
    valid_rate: (
        egui::Color32::from_rgb(34, 52, 42),
        egui::Color32::from_rgb(140, 230, 170),
    ),
    missing_rate: (
        egui::Color32::from_rgb(45, 45, 50),
        egui::Color32::from_gray(160),
    ),
};

const LIGHT_THEME: ThemePalette = ThemePalette {
    dark_mode: false,
    panel_fill: egui::Color32::from_rgb(249, 237, 230),
    surface_fill: egui::Color32::from_rgb(250, 245, 239),
    foreground: egui::Color32::from_rgb(35, 31, 27),
    summary_stroke: egui::Color32::from_rgb(230, 217, 203),
    worked_hours_fill: egui::Color32::from_rgb(244, 232, 208),
    worked_hours_foreground: egui::Color32::from_rgb(103, 79, 10),
    low_rate: (
        egui::Color32::from_rgb(255, 230, 230),
        egui::Color32::from_rgb(210, 40, 40),
    ),
    valid_rate: (
        egui::Color32::from_rgb(230, 246, 236),
        egui::Color32::from_rgb(24, 128, 56),
    ),
    missing_rate: (
        egui::Color32::from_rgb(240, 238, 235),
        egui::Color32::from_gray(120),
    ),
};

// Seuil utilisé pour signaler visuellement un taux horaire faible.
const LOW_HOURLY_RATE_EUR: f64 = 80.0;
// Étapes disponibles lors de l'ajout d'une mission à un projet.
const SUB_MISSION_STAGES: [&str; 5] = [
    "Esquisse",
    "Avant-Projet",
    "Projet",
    "Chantier",
    "Administratif",
];

// Données temporaires utilisées pendant l'édition d'un projet.
struct EditProject {
    id: u64,
    name: String,
    valuation: String,
    original_name: String,
    original_valuation: f64,
    save_error: Option<String>,
}

impl EditProject {
    fn new(project: &Project) -> Self {
        Self {
            id: project.id,
            name: project.name.clone(),
            valuation: project.valuation.to_string().replace('.', ","),
            original_name: project.name.clone(),
            original_valuation: project.valuation,
            save_error: None,
        }
    }

    fn validated_values(&self) -> Option<(&str, f64)> {
        let name = self.name.trim();
        parse_euros(&self.valuation)
            .filter(|_| !name.is_empty())
            .map(|value| (name, value))
    }

    fn save(&mut self, app: &mut TrackerApp) {
        let Some((name, valuation)) = self.validated_values() else {
            return;
        };
        let name_changed = name != self.original_name.trim();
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

struct EditProjectNotes {
    id: u64,
    project_name: String,
    notes: String,
    original_notes: String,
    save_error: Option<String>,
}

impl EditProjectNotes {
    fn new(project: &Project) -> Self {
        Self {
            id: project.id,
            project_name: project.name.clone(),
            notes: project.notes.clone(),
            original_notes: project.notes.clone(),
            save_error: None,
        }
    }

    fn save(&mut self, app: &mut TrackerApp) {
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
fn merge_field<T: PartialEq>(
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

// Etat complet de l'interface et des préférences de l'application.
struct TrackerApp {
    app_icon: egui::TextureHandle,
    projects: Vec<Project>,
    overview: ProjectOverview,
    editing_project: Option<EditProject>,
    editing_project_notes: Option<EditProjectNotes>,
    expanded_project: Option<u64>,
    hovered_project: Option<u64>,
    new_sub_mission_stage: String,
    new_name: String,
    new_valuation: String,
    settings: Settings,
    settings_path: PathBuf,
    first_creation: bool,
    refresh_error: Option<String>,
    window_restore_pending: Option<bool>,
    window_restore_requested: bool,
    last_maximized: Option<bool>,
    options_path: String,
    options_sort_descending: bool,
    options_path_dirty: bool,
    options_create_available: bool,
    options_open: bool,
    options_message: Option<(String, bool)>,
    about_open: bool,
    update_check_receiver: Option<Receiver<Result<Option<AvailableUpdate>, String>>>,
    update_download_receiver: Option<Receiver<Result<(), String>>>,
    available_update: Option<AvailableUpdate>,
    update_status: Option<String>,
    update_should_exit: bool,
    last_refresh: Instant,
    refresh_receiver: Option<Receiver<io::Result<Vec<Project>>>>,
    message: Option<(String, bool)>,
    pending_delete: Option<Project>,
    pending_mission_removal: Option<(u64, SubMission)>,
}

impl TrackerApp {
    // Charge les données et préférences, puis démarre la vérification des mises à jour.
    fn new(app_icon: egui::TextureHandle) -> Self {
        // Recherche d'abord les options du profil Windows, puis celles utilisées par les anciennes versions.
        let settings_path = settings_file_path();
        let legacy_settings_path = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("options.json");
        let mut app = Self::load(
            app_icon,
            settings_path,
            &legacy_settings_path,
            Settings::default(),
        );
        app.check_for_updates();
        app
    }

    fn load(
        app_icon: egui::TextureHandle,
        settings_path: PathBuf,
        legacy_path: &Path,
        defaults: Settings,
    ) -> Self {
        let (mut settings, mut message, new_install) =
            match read_settings(&settings_path, legacy_path) {
                Ok(Some(settings)) => (settings, None, false),
                Ok(None) => (defaults, None, true),
                Err(error) => (defaults, Some((error, true)), false),
            };
        let mut projects = Vec::new();
        let mut first_creation = false;
        let mut refresh_error = None;
        if settings.data_path.to_ascii_lowercase().ends_with(".xml") {
            match migrate_legacy_projects(Path::new(&settings.data_path)) {
                Ok((path, loaded)) => {
                    projects = loaded;
                    settings.data_path = path.to_string_lossy().into_owned();
                    if let Err(error) = write_settings_file(&settings_path, &settings) {
                        message = Some((
                            format!(
                                "Projets migrés en JSON, mais impossible d’enregistrer le nouveau chemin : {error}"
                            ),
                            true,
                        ));
                    }
                }
                Err(error) => {
                    message = Some((
                        format!(
                            "Migration des projets impossible : {}",
                            project_file_error(&error)
                        ),
                        true,
                    ));
                }
            }
        } else if message.is_none() {
            match read_projects(Path::new(&settings.data_path)) {
                Ok(loaded) => {
                    projects = loaded;
                    if new_install
                        && let Err(error) = write_settings_file(&settings_path, &settings)
                    {
                        message = Some((
                            format!("Impossible d’enregistrer le chemin des projets : {error}"),
                            true,
                        ));
                    }
                }
                Err(error) if new_install && error.kind() == io::ErrorKind::NotFound => {
                    first_creation = true;
                }
                Err(error) => {
                    refresh_error = Some(format!(
                        "Lecture impossible : {}",
                        project_file_error(&error)
                    ))
                }
            }
        }
        let options_path = settings.data_path.clone();
        let options_sort_descending = settings.sort_descending;
        let window_restore_pending = Some(settings.maximized);
        Self {
            app_icon,
            overview: ProjectOverview::new(&projects),
            projects,
            editing_project: None,
            editing_project_notes: None,
            expanded_project: None,
            hovered_project: None,
            new_sub_mission_stage: SUB_MISSION_STAGES[0].to_owned(),
            new_name: String::new(),
            new_valuation: String::new(),
            settings,
            settings_path,
            first_creation,
            refresh_error,
            window_restore_pending,
            window_restore_requested: false,
            last_maximized: None,
            options_path,
            options_sort_descending,
            options_path_dirty: false,
            options_create_available: false,
            options_open: false,
            options_message: None,
            about_open: false,
            update_check_receiver: None,
            update_download_receiver: None,
            available_update: None,
            update_status: None,
            update_should_exit: false,
            last_refresh: Instant::now(),
            refresh_receiver: None,
            message,
            pending_delete: None,
            pending_mission_removal: None,
        }
    }

    // Affiche un message de succès ou d’erreur dans l’interface principale.
    fn show_message(&mut self, text: impl Into<String>, is_error: bool) {
        self.message = Some((text.into(), is_error));
    }

    // Enregistre les options sur le poste courant.
    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        write_settings_file(&self.settings_path, settings)
    }

    // Restaure et mémorise uniquement l'état maximisé de la fenêtre.
    fn sync_maximized_state(&mut self, ctx: &egui::Context) {
        let current_maximized = ctx.input(|input| input.viewport().maximized);
        if let Some(expected) = self.window_restore_pending {
            if !self.window_restore_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(expected));
                self.window_restore_requested = true;
            }
            if current_maximized == Some(expected) {
                self.window_restore_pending = None;
                self.last_maximized = Some(expected);
            }
            return;
        }

        let Some(maximized) = current_maximized else {
            return;
        };
        if self.last_maximized == Some(maximized) {
            return;
        }
        self.last_maximized = Some(maximized);
        if self.settings.maximized == maximized {
            return;
        }

        let updated_settings = Settings {
            maximized,
            ..self.settings.clone()
        };
        self.settings = updated_settings.clone();
        if let Err(error) = self.save_settings(&updated_settings) {
            self.show_message(
                format!("Impossible d’enregistrer l’état de la fenêtre : {error}"),
                true,
            );
        }
    }

    // Lit le partage en arrière-plan pour garder l’interface réactive si le NAS tarde.
    fn start_refresh(&mut self, ctx: &egui::Context) {
        self.last_refresh = Instant::now();
        let path = PathBuf::from(&self.settings.data_path);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        match thread::Builder::new().spawn(move || {
            let _ = sender.send(read_projects(&path));
            ctx.request_repaint();
        }) {
            Ok(_) => self.refresh_receiver = Some(receiver),
            Err(error) => self.apply_refresh_result(Err(error)),
        }
    }

    fn poll_refresh(&mut self) {
        let Some(receiver) = &self.refresh_receiver else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("la lecture des projets a été interrompue"))
            }
        };
        self.refresh_receiver = None;
        self.apply_refresh_result(result);
    }

    fn apply_refresh_result(&mut self, result: io::Result<Vec<Project>>) {
        self.last_refresh = Instant::now();
        match result {
            Ok(projects) => {
                if self.first_creation
                    && let Err(error) = self.save_settings(&self.settings)
                {
                    self.show_message(
                        format!("Impossible d’enregistrer le chemin des projets : {error}"),
                        true,
                    );
                }
                self.accept_projects(projects);
            }

            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) if self.first_creation && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                self.first_creation = false;
                self.refresh_error = Some(format!(
                    "Actualisation impossible : {}",
                    project_file_error(&error)
                ));
            }
        }
    }

    fn accept_projects(&mut self, projects: Vec<Project>) {
        // Une écriture ou un changement de fichier prime sur une lecture déjà lancée.
        self.refresh_receiver = None;
        if self.projects != projects {
            self.overview = ProjectOverview::new(&projects);
            self.projects = projects;
        }
        self.first_creation = false;
        self.refresh_error = None;
        self.last_refresh = Instant::now();
    }

    // Enregistre une modification de projet et confirme sa réussite dans l’interface.
    fn update_project(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
        match self.modify_project(id, change) {
            Ok(()) => self.show_message("Modification enregistrée dans le fichier partagé.", false),
            Err(error) => self.show_message(
                format!("Modification impossible : {}", project_file_error(&error)),
                true,
            ),
        }
    }

    fn modify_project(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Project) -> Result<(), String>,
    ) -> io::Result<()> {
        let projects = update_projects(Path::new(&self.settings.data_path), |projects| {
            let project = projects
                .iter_mut()
                .find(|project| project.id == id)
                .ok_or_else(|| "Ce projet n’existe plus dans le fichier partagé.".to_owned())?;
            change(project)
        })?;
        self.accept_projects(projects);
        Ok(())
    }

    fn draw_add_project(
        ui: &mut egui::Ui,
        theme: ThemePalette,
        new_name: &mut String,
        new_valuation: &mut String,
    ) -> bool {
        egui::Frame::group(ui.style())
            .fill(theme.surface_fill)
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new("AJOUTER UN PROJET")
                        .size(11.0)
                        .strong()
                        .color(ACCENT_COLOR),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Nom");
                    ui.add(
                        egui::TextEdit::singleline(new_name)
                            .hint_text("000_Projet")
                            .desired_width(240.0),
                    );
                    ui.label("Valeur (€)");
                    ui.add(
                        egui::TextEdit::singleline(new_valuation)
                            .hint_text("1000")
                            .desired_width(100.0),
                    );
                    let valid = !new_name.trim().is_empty() && parse_euros(new_valuation).is_some();
                    ui.add_enabled(valid, egui::Button::new(" Ajouter ").fill(ACCENT_COLOR))
                        .clicked()
                })
                .inner
            })
            .inner
    }

    // Attribue un identifiant unique et ajoute le projet au fichier partagé.
    fn add_project_from_inputs(&mut self) {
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
        let path = PathBuf::from(&self.settings.data_path);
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
                self.show_message("Projet ajouté dans le fichier partagé.", false);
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

    // Supprime le projet du fichier partagé et actualise la liste affichée.
    fn remove_project(&mut self, expected: &Project) {
        let path = PathBuf::from(&self.settings.data_path);
        match update_projects(&path, |projects| {
            let index = projects
                .iter()
                .position(|project| project.id == expected.id)
                .ok_or_else(|| "Ce projet n’existe plus dans le fichier partagé.".to_owned())?;
            if &projects[index] != expected {
                return Err("Le projet a changé depuis l’ouverture de la confirmation. Vérifiez-le avant de le supprimer.".to_owned());
            }
            projects.remove(index);
            Ok(())
        }) {
            Ok(projects) => {
                self.accept_projects(projects);
                self.show_message("Projet supprimé du fichier partagé.", false);
            }
            Err(error) => self.show_message(
                format!("Suppression impossible : {}", project_file_error(&error)),
                true,
            ),
        }
    }

    fn remove_mission(&mut self, project_id: u64, expected: &SubMission) {
        self.update_project(project_id, |project| {
            let index = project.sub_missions.iter().position(|mission| mission.stage == expected.stage)
                .ok_or_else(|| "Cette mission n’existe plus dans le fichier partagé.".to_owned())?;
            if &project.sub_missions[index] != expected {
                return Err("La mission a changé depuis l’ouverture de la confirmation. Vérifiez-la avant de la retirer.".to_owned());
            }
            project.sub_missions.remove(index);
            Ok(())
        });
    }

    // Valide le nouveau fichier, migre les anciens XML et sauvegarde les préférences.
    fn apply_options(&mut self, create: bool) {
        self.options_create_available = false;
        let data_path = self.options_path.trim();
        let is_legacy_xml = data_path.to_ascii_lowercase().ends_with(".xml");
        if data_path.is_empty()
            || (!is_legacy_xml && !data_path.to_ascii_lowercase().ends_with(".json"))
        {
            self.options_message = Some((
                "Indiquez le chemin complet d’un fichier qui se termine par .json ou .xml."
                    .to_owned(),
                true,
            ));
            return;
        }
        let requested_path = PathBuf::from(data_path);
        let loaded = if is_legacy_xml {
            migrate_legacy_projects(&requested_path)
        } else if create {
            create_projects(&requested_path, &self.projects)
                .map(|()| (requested_path, self.projects.clone()))
        } else {
            read_projects(&requested_path).map(|projects| (requested_path, projects))
        };
        let (path, new_projects) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                let missing_json = !is_legacy_xml && error.kind() == io::ErrorKind::NotFound;
                self.options_create_available = missing_json;
                self.options_message = Some((project_file_error(&error), true));
                return;
            }
        };
        let updated_settings = Settings {
            data_path: path.to_string_lossy().into_owned(),
            dark_mode: self.settings.dark_mode,
            sort_descending: self.options_sort_descending,
            maximized: self.settings.maximized,
        };
        if let Err(error) = self.save_settings(&updated_settings) {
            self.options_message = Some((
                format!("Impossible d’enregistrer les options : {error}"),
                true,
            ));
            return;
        }
        if self.settings.data_path != updated_settings.data_path {
            // Les mêmes identifiants peuvent désigner d’autres projets dans le nouveau fichier.
            self.expanded_project = None;
            self.hovered_project = None;
            self.editing_project = None;
            self.editing_project_notes = None;
            self.pending_delete = None;
            self.pending_mission_removal = None;
        }
        self.options_path = updated_settings.data_path.clone();
        self.settings = updated_settings;
        self.accept_projects(new_projects);
        self.options_message = Some(("Modifications enregistrées.".to_owned(), false));
    }

    // Sauvegarde immédiatement les préférences modifiées dans la fenêtre Options.
    fn save_live_options(&mut self) {
        let updated_settings = Settings {
            data_path: self.settings.data_path.clone(),
            dark_mode: self.settings.dark_mode,
            sort_descending: self.options_sort_descending,
            maximized: self.settings.maximized,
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

    // Interroge les versions publiées en arrière-plan pour ne pas bloquer l’interface.
    fn check_for_updates(&mut self) {
        if self.update_check_receiver.is_some() || self.update_download_receiver.is_some() {
            return;
        }
        self.available_update = None;
        self.update_status = Some("Vérification en cours…".to_owned());
        let (sender, receiver) = mpsc::channel();
        self.update_check_receiver = Some(receiver);
        thread::spawn(move || {
            let result = check_latest_release();
            let _ = sender.send(result);
        });
    }

    // Récupère les résultats de vérification et de téléchargement sans attendre.
    fn poll_update_check(&mut self) {
        let result = self.update_check_receiver.as_ref().map(Receiver::try_recv);
        match result {
            Some(Ok(Ok(Some(update)))) => {
                self.update_check_receiver = None;
                self.available_update = Some(update);
                self.update_status = None;
            }
            Some(Ok(Ok(None))) => {
                self.update_check_receiver = None;
                self.available_update = None;
                self.update_status = Some("✓ HoroDahDah est à jour.".to_owned());
            }
            Some(Ok(Err(error))) => {
                self.update_check_receiver = None;
                self.available_update = None;
                self.update_status = Some(format!("Vérification impossible : {error}"));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.update_check_receiver = None;
                self.update_status = Some("La vérification des mises à jour a échoué.".to_owned());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }

        let result = self
            .update_download_receiver
            .as_ref()
            .map(Receiver::try_recv);
        match result {
            Some(Ok(Ok(()))) => {
                self.update_download_receiver = None;
                self.update_status =
                    Some("Mise à jour téléchargée. Redémarrage pour l’installer…".to_owned());
                self.update_should_exit = true;
            }
            Some(Ok(Err(error))) => {
                self.update_download_receiver = None;
                self.update_status = Some(format!("Échec de la mise à jour : {error}"));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.update_download_receiver = None;
                self.update_status =
                    Some("Le téléchargement de la mise à jour a échoué.".to_owned());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    // Lance le téléchargement et l’installation de la version disponible en arrière-plan.
    fn download_update(&mut self) {
        if self.update_download_receiver.is_some() {
            return;
        }
        let Some(update) = self.available_update.clone() else {
            return;
        };
        self.update_status = Some("Téléchargement de la mise à jour…".to_owned());
        let (sender, receiver) = mpsc::channel();
        self.update_download_receiver = Some(receiver);
        thread::spawn(move || {
            let result = download_and_install_update(&update);
            let _ = sender.send(result);
        });
    }

    // Affiche les informations de version et les actions de mise à jour.
    fn draw_about(&mut self, ctx: &egui::Context) {
        let mut open = self.about_open;
        let mut download_clicked = false;
        egui::Window::new("À propos de HoroDahDah")
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .frame(popup_frame(ctx))
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.vertical_centered(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(48.0, 48.0), egui::Sense::hover());
                    draw_about_icon(ui.painter(), icon_rect, ACCENT_COLOR);
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("HoroDahDah").size(25.0).strong());
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new("Votre suivi de projets, simplement.")
                            .size(13.0)
                            .color(egui::Color32::from_gray(145)),
                    );
                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(format!("VERSION {}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .strong()
                            .color(ACCENT_COLOR),
                    );
                    ui.add_space(14.0);
                    let checking = self.update_check_receiver.is_some();
                    let downloading = self.update_download_receiver.is_some();
                    if let Some(update) = &self.available_update {
                        ui.label(format!("La version {} est disponible.", update.version));
                        download_clicked = ui
                            .add_enabled(
                                !downloading,
                                egui::Button::new(if downloading {
                                    "Téléchargement…"
                                } else {
                                    "Mise à jour"
                                })
                                .fill(ACCENT_COLOR)
                                .min_size(egui::vec2(250.0, 38.0)),
                            )
                            .clicked();
                    } else if checking {
                        ui.add_enabled(
                            false,
                            egui::Button::new("Vérification en cours…")
                                .min_size(egui::vec2(250.0, 38.0)),
                        );
                    }
                    if let Some(status) = &self.update_status {
                        ui.add_space(8.0);
                        if let Some(message) = status.strip_prefix("✓ ") {
                            let color = egui::Color32::from_rgb(90, 170, 110);
                            let font_id = ui.style().text_styles[&egui::TextStyle::Body].clone();
                            let text_width = ui.fonts(|fonts| {
                                fonts
                                    .layout_no_wrap(message.to_owned(), font_id, color)
                                    .size()
                                    .x
                            });
                            let left_padding = ((ui.available_width()
                                - 16.0
                                - ui.spacing().item_spacing.x
                                - text_width)
                                / 2.0)
                                .max(0.0);
                            ui.horizontal(|ui| {
                                ui.add_space(left_padding);
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::hover(),
                                );
                                let stroke = egui::Stroke::new(2.0_f32, color);
                                ui.painter().line_segment(
                                    [
                                        icon_rect.left_top() + egui::vec2(2.0, 8.0),
                                        icon_rect.left_top() + egui::vec2(6.0, 12.0),
                                    ],
                                    stroke,
                                );
                                ui.painter().line_segment(
                                    [
                                        icon_rect.left_top() + egui::vec2(6.0, 12.0),
                                        icon_rect.left_top() + egui::vec2(14.0, 3.0),
                                    ],
                                    stroke,
                                );
                                ui.label(egui::RichText::new(message).color(color));
                            });
                        } else {
                            ui.label(status);
                        }
                    }
                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.hyperlink_to(
                        "Découvrir le projet sur GitHub",
                        "https://github.com/Gegarf/HoroDahDah",
                    );
                });
            });
        self.about_open = open;
        if download_clicked {
            self.download_update();
        }
    }

    // Affiche l’éditeur de projet et enregistre automatiquement les valeurs valides.
    fn draw_edit_project(&mut self, ctx: &egui::Context) {
        let Some(mut project) = self.editing_project.take() else {
            return;
        };
        let mut save_requested = false;
        let mut open = true;
        egui::Window::new("Modifier un projet")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .frame(popup_frame(ctx))
                .show(ctx, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        popup_heading(
                            ui,
                            "Modifier le projet",
                            "Ajustez les informations principales du projet.",
                        );
                        popup_section(ui, "INFORMATIONS DU PROJET");
                        ui.label(egui::RichText::new("Nom du projet").strong());
                        let name_response = ui.add(
                            egui::TextEdit::singleline(&mut project.name)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("Valeur du projet (€)").strong());
                        let valuation_response = ui.add(
                            egui::TextEdit::singleline(&mut project.valuation)
                                .desired_width(140.0),
                        );
                        if project.validated_values().is_some() {
                            save_requested = name_response.changed() || valuation_response.changed();
                        } else {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(
                                    "Saisissez un nom et une valeur valide pour appliquer les changements.",
                                )
                                .color(egui::Color32::from_rgb(210, 70, 70)),
                            );
                        }
                        save_requested |= draw_editor_error(ui, project.save_error.as_deref());
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Les modifications valides sont enregistrées automatiquement.")
                                .size(11.0)
                                .color(egui::Color32::from_gray(145)),
                        );
                    });
                });
        if save_requested {
            project.save(self);
        }
        if open {
            self.editing_project = Some(project);
        }
    }

    // Affiche l’éditeur de commentaires et enregistre chaque changement.
    fn draw_edit_project_notes(&mut self, ctx: &egui::Context) {
        let Some(mut notes) = self.editing_project_notes.take() else {
            return;
        };
        let mut save_requested = false;
        let mut open = true;
        egui::Window::new(format!("Notes — {}", notes.project_name))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable([true, true])
            .default_size(egui::vec2(460.0, 380.0))
            .frame(popup_frame(ctx))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    popup_heading(
                        ui,
                        "Notes du projet",
                        &format!("Projet : {}", notes.project_name),
                    );
                    popup_section(ui, "COMMENTAIRES");
                    let footer_height = if notes.save_error.is_some() {
                        96.0
                    } else {
                        32.0
                    };
                    let editor_height = (ui.available_height() - footer_height).max(140.0);
                    let response = ui.add_sized(
                        egui::vec2(ui.available_width(), editor_height),
                        egui::TextEdit::multiline(&mut notes.notes)
                            .desired_rows(7)
                            .desired_width(f32::INFINITY)
                            .hint_text("Écrivez vos commentaires ici…"),
                    );
                    save_requested = response.changed();
                    save_requested |= draw_editor_error(ui, notes.save_error.as_deref());
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Les commentaires sont enregistrés automatiquement.")
                            .size(11.0)
                            .color(egui::Color32::from_gray(145)),
                    );
                });
            });
        if save_requested {
            notes.save(self);
        }
        if open {
            self.editing_project_notes = Some(notes);
        }
    }
}

fn draw_editor_error(ui: &mut egui::Ui, error: Option<&str>) -> bool {
    let Some(error) = error else {
        return false;
    };
    ui.label(egui::RichText::new(error).color(ui.visuals().error_fg_color));
    ui.button("Réessayer l’enregistrement").clicked()
}

// Formate le compteur d’heures avec le singulier ou le pluriel approprié.
fn worked_hours_label(hours: u64) -> String {
    if hours == 1 {
        "1 heure travaillée".to_owned()
    } else {
        format!("{hours} heures travaillées")
    }
}

impl ThemePalette {
    fn for_mode(dark_mode: bool) -> Self {
        if dark_mode { DARK_THEME } else { LIGHT_THEME }
    }

    fn rate_colors(self, is_low: bool, has_rate: bool) -> (egui::Color32, egui::Color32) {
        if is_low {
            self.low_rate
        } else if has_rate {
            self.valid_rate
        } else {
            self.missing_rate
        }
    }
}

// Affiche un taux horaire ou un indicateur quand aucun calcul n’est possible.
fn draw_hourly_rate_value(ui: &mut egui::Ui, hourly_rate: Option<f64>, palette: ThemePalette) {
    // Affiche le taux dans un badge coloré selon le thème et le seuil d'alerte.
    let rate_is_low = hourly_rate.is_some_and(is_below_hourly_rate);
    let rate_text = hourly_rate
        .map(format_rate)
        .unwrap_or_else(|| "—".to_owned());
    let (badge_bg, badge_fg) = palette.rate_colors(rate_is_low, hourly_rate.is_some());

    egui::Frame::none()
        .fill(badge_bg)
        .rounding(egui::Rounding::same(16.0))
        .inner_margin(egui::Margin::symmetric(14.0, 7.0))
        .show(ui, |ui| {
            // On garde simplement rate_text, sans condition d'alerte
            let label = rate_text;

            ui.label(
                egui::RichText::new(label)
                    .size(14.0)
                    .strong()
                    .color(badge_fg),
            );
        });
}

// Présente le taux horaire d’un projet avec son libellé et son indicateur visuel.
fn draw_project_hourly_rate(ui: &mut egui::Ui, hourly_rate: Option<f64>, palette: ThemePalette) {
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new("TAUX HORAIRE")
                .size(9.0)
                .strong()
                .color(egui::Color32::from_gray(145)),
        );
        draw_hourly_rate_value(ui, hourly_rate, palette);
    });
}

// Configure les couleurs et arrondis communs à toute l'interface.
fn apply_visuals(ctx: &egui::Context, palette: ThemePalette) {
    let mut visuals = if palette.dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = palette.panel_fill;
    visuals.window_fill = palette.surface_fill;
    visuals.override_text_color = Some(palette.foreground);
    let rounding = egui::Rounding::same(12.0);
    visuals.window_rounding = rounding;
    visuals.menu_rounding = rounding;
    visuals.widgets.noninteractive.rounding = rounding;
    visuals.widgets.inactive.rounding = rounding;
    visuals.widgets.hovered.rounding = rounding;
    visuals.widgets.active.rounding = rounding;
    ctx.set_visuals(visuals);
}

// Crée le cadre commun des fenêtres modales avec le thème courant.
fn popup_frame(ctx: &egui::Context) -> egui::Frame {
    let visuals = ctx.style().visuals.clone();
    egui::Frame::none()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .rounding(visuals.window_rounding)
        .inner_margin(egui::Margin::same(16.0))
        .shadow(visuals.window_shadow)
}

// Affiche le titre, le sous-titre et le séparateur des fenêtres modales.
fn popup_heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(egui::RichText::new(title).size(22.0).strong());
    ui.add_space(3.0);
    ui.label(
        egui::RichText::new(subtitle)
            .size(12.0)
            .color(egui::Color32::from_gray(145)),
    );
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
}

// Affiche un en-tête de section réutilisable dans les fenêtres de dialogue.
fn popup_section(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(11.0)
            .strong()
            .color(ACCENT_COLOR),
    );
    ui.add_space(8.0);
}

// Charge Calibri sur Windows; en cas d'échec, egui conserve sa police intégrée.
fn install_calibri_font(ctx: &egui::Context) {
    let windows_dir = std::env::var_os("WINDIR").map(PathBuf::from);
    let font_path = windows_dir
        .map(|path| path.join("Fonts").join("calibri.ttf"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts\calibri.ttf"));
    let Ok(font_bytes) = fs::read(font_path) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("calibri".to_owned(), egui::FontData::from_owned(font_bytes));
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "calibri".to_owned());
    ctx.set_fonts(fonts);
}

// Affiche l’icône du logiciel à sa taille actuelle dans l’en-tête principal.
fn draw_app_icon(ui: &mut egui::Ui, icon: &egui::TextureHandle) {
    ui.image((icon.id(), egui::vec2(38.0, 38.0)));
}

// Dessine le symbole d’information du bouton « À propos ».
fn draw_about_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let center = rect.center();
    painter.circle_stroke(center, 9.0, egui::Stroke::new(1.8_f32, color));
    painter.circle_filled(center + egui::vec2(0.0, -4.0), 1.2, color);
    painter.line_segment(
        [
            center + egui::vec2(0.0, -1.0),
            center + egui::vec2(0.0, 5.0),
        ],
        egui::Stroke::new(2.0_f32, color),
    );
}

// Dessine l’icône de roue dentée du bouton des paramètres.
fn draw_gear_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: egui::Color32,
    center_color: egui::Color32,
) {
    let center = rect.center();
    let teeth: Vec<_> = (0..32)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 32.0;
            let radius = if index % 4 < 2 { 8.5 } else { 6.5 };
            center + egui::vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    let mut outline = teeth;
    outline.push(outline[0]);
    let stroke = egui::Stroke::new(1.8_f32, color);
    painter.add(egui::Shape::line(outline, stroke));
    painter.circle_filled(center, 2.1, center_color);
    painter.circle_stroke(center, 3.0, stroke);
}

// Représente le changement de thème par un soleil ou une lune.
fn draw_theme_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    theme: ThemePalette,
    color: egui::Color32,
    button_fill: egui::Color32,
) {
    let center = rect.center();
    if theme.dark_mode {
        painter.circle_filled(center, 5.0, color);
        for step in 0..8 {
            let angle = step as f32 * std::f32::consts::TAU / 8.0;
            let direction = egui::vec2(angle.cos(), angle.sin());
            painter.line_segment(
                [center + direction * 8.0, center + direction * 11.0],
                egui::Stroke::new(1.8_f32, color),
            );
        }
    } else {
        painter.circle_filled(center, 7.0, color);
        painter.circle_filled(center + egui::vec2(3.5, -2.5), 6.0, button_fill);
    }
}

// Dessine le signe d’ajout ou de retrait dans un bouton d’heures.
fn draw_plus_minus_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    plus: bool,
    color: egui::Color32,
) {
    let center = rect.center();
    painter.line_segment(
        [
            center + egui::vec2(-5.0, 0.0),
            center + egui::vec2(5.0, 0.0),
        ],
        egui::Stroke::new(2.2_f32, color),
    );
    if plus {
        painter.line_segment(
            [
                center + egui::vec2(0.0, -5.0),
                center + egui::vec2(0.0, 5.0),
            ],
            egui::Stroke::new(2.2_f32, color),
        );
    }
}

// Crée un bouton d’action carré et lui associe son infobulle.
fn icon_action_button(ui: &mut egui::Ui, tooltip: &str, size: f32) -> egui::Response {
    let fill = ui.visuals().widgets.inactive.bg_fill;
    ui.add(
        egui::Button::new("")
            .fill(fill)
            .min_size(egui::vec2(size, size)),
    )
    .on_hover_text(tooltip)
}

// Dessine un crayon en contour en utilisant le fond du bouton pour son détail.
fn draw_edit_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: egui::Color32,
    button_fill: egui::Color32,
) {
    let center = rect.center();
    let body = [
        center + egui::vec2(-5.0, 3.0),
        center + egui::vec2(3.0, -6.0),
        center + egui::vec2(6.0, -3.0),
        center + egui::vec2(-2.0, 6.0),
    ];
    let mut outline = body.to_vec();
    outline.push(body[0]);
    painter.add(egui::Shape::line(
        outline,
        egui::Stroke::new(1.8_f32, color),
    ));
    painter.add(egui::Shape::line(
        vec![body[0], center + egui::vec2(-7.0, 8.0), body[3]],
        egui::Stroke::new(1.8_f32, color),
    ));
    painter.line_segment(
        [
            center + egui::vec2(-1.5, -1.5),
            center + egui::vec2(1.5, 1.5),
        ],
        egui::Stroke::new(1.2_f32, button_fill),
    );
}

// Dessine la corbeille du bouton de suppression.
fn draw_trash_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let center = rect.center();
    let stroke = egui::Stroke::new(1.8_f32, color);
    painter.line_segment(
        [
            center + egui::vec2(-6.0, -4.5),
            center + egui::vec2(6.0, -4.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(-2.0, -6.5),
            center + egui::vec2(2.0, -6.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(-4.5, -2.5),
            center + egui::vec2(-3.5, 6.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(4.5, -2.5),
            center + egui::vec2(3.5, 6.5),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(-3.5, 6.5),
            center + egui::vec2(3.5, 6.5),
        ],
        stroke,
    );
    for x in [-1.5, 1.5] {
        painter.line_segment(
            [center + egui::vec2(x, -1.0), center + egui::vec2(x, 4.0)],
            egui::Stroke::new(1.2_f32, color),
        );
    }
}

// Dessine la bulle utilisée pour ouvrir les commentaires d’un projet.
fn draw_comment_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let center = rect.center();
    let bubble = egui::Rect::from_center_size(center, egui::vec2(16.0, 12.0));
    painter.rect_stroke(
        bubble,
        egui::Rounding::same(3.0),
        egui::Stroke::new(1.8_f32, color),
    );
    painter.add(egui::Shape::line(
        vec![
            center + egui::vec2(-4.0, 6.0),
            center + egui::vec2(-6.0, 9.0),
            center + egui::vec2(0.0, 6.0),
        ],
        egui::Stroke::new(1.8_f32, color),
    ));
    painter.line_segment(
        [
            center + egui::vec2(-4.0, -1.0),
            center + egui::vec2(4.0, -1.0),
        ],
        egui::Stroke::new(1.2_f32, color),
    );
    painter.line_segment(
        [
            center + egui::vec2(-4.0, 2.0),
            center + egui::vec2(2.0, 2.0),
        ],
        egui::Stroke::new(1.2_f32, color),
    );
}

// Génère l’icône de l’application intégrée à la fenêtre native.
fn make_window_icon() -> egui::IconData {
    // Génère directement une icône 64 x 64 représentant une horloge dorée.
    let size = 64_u32;
    let mut rgba = vec![0_u8; (size * size * 4) as usize];
    let gold = [183, 146, 0, 255];
    let dark = [43, 39, 33, 255];
    let cream = [250, 245, 239, 255];
    let center = (32.0_f32, 32.0_f32);
    for y in 0..size {
        for x in 0..size {
            let px = x as f32;
            let py = y as f32;
            let dx = (px - center.0).abs();
            let dy = (py - center.1).abs();
            let corner_x = (dx - 20.0).max(0.0);
            let corner_y = (dy - 20.0).max(0.0);
            let rounded_background = corner_x * corner_x + corner_y * corner_y <= 12.0 * 12.0;
            if !rounded_background {
                continue;
            }
            let radius = ((px - center.0).powi(2) + (py - center.1).powi(2)).sqrt();
            let mut color = gold;
            if radius <= 21.0 {
                color = dark;
            }
            if radius <= 18.0 {
                color = cream;
            }
            if point_segment_distance(px, py, 32.0, 32.0, 32.0, 20.0) <= 1.4
                || point_segment_distance(px, py, 32.0, 32.0, 42.0, 35.0) <= 1.4
            {
                color = dark;
            }
            let index = ((y * size + x) * 4) as usize;
            rgba[index..index + 4].copy_from_slice(&color);
        }
    }
    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

// Calcule la distance entre un point et le segment défini par ses deux extrémités.
fn point_segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    let t = (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0);
    ((px - (ax + t * dx)).powi(2) + (py - (ay + t * dy)).powi(2)).sqrt()
}

// Indique si le taux est inférieur au seuil d’alerte défini par l’application.
fn is_below_hourly_rate(rate: f64) -> bool {
    rate < LOW_HOURLY_RATE_EUR
}

impl eframe::App for TrackerApp {
    // Traite les entrées, dessine l’interface et applique les actions de la frame.
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Une frame représente un rendu de l'interface.
        // Les actions sont collectées pendant le rendu puis appliquées ensuite au modèle.
        self.sync_maximized_state(ctx);
        let theme = ThemePalette::for_mode(self.settings.dark_mode);

        if !self.options_open {
            self.poll_refresh();
            if self.refresh_receiver.is_none()
                && self.last_refresh.elapsed() >= PROJECT_REFRESH_INTERVAL
            {
                self.start_refresh(ctx);
            }
        }

        self.poll_update_check();
        if self.update_should_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let mut add_requested = false;
        let mut project_action: Option<(u64, Option<String>, i32)> = None;
        let mut project_click: Option<u64> = None;
        let mut valuation_change: Option<(u64, String, f64)> = None;
        let mut add_sub_mission: Option<(u64, String)> = None;
        let mut remove_sub_mission = None;
        let mut delete_request = None;
        let mut edit_request: Option<EditProject> = None;
        let mut notes_request: Option<EditProjectNotes> = None;
        let mut hovered_project = None;
        let mut open_options = false;
        let mut open_about = false;
        let mut toggle_dark_mode = false;
        let mut expanded_project_areas = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin {
                        left: 20.0,
                        right: 20.0,
                        top: 20.0,
                        bottom: 0.0,
                    }),
            )
            .show(ctx, |ui| {
            egui::Frame::group(ui.style())
                .fill(theme.surface_fill)
                .inner_margin(egui::Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        draw_app_icon(ui, &self.app_icon);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.heading(
                                egui::RichText::new("HoroDahDah")
                                    .size(24.0)
                                    .strong()
                                    .color(ACCENT_COLOR),
                            );
                            ui.label(
                                egui::RichText::new("Suivi des projets et du temps de travail")
                                    .size(12.0)
                                    .color(egui::Color32::from_gray(145)),
                            );
                        });
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let control = ui.visuals().widgets.inactive.bg_fill;
                                let update_available = self.available_update.is_some();
                                let about_fill = if update_available {
                                    ACCENT_COLOR
                                } else {
                                    control
                                };
                                let icon_color = if update_available {
                                    egui::Color32::WHITE
                                } else {
                                    theme.foreground
                                };
                                let about = ui
                                    .add(
                                        egui::Button::new("")
                                            .fill(about_fill)
                                            .min_size(egui::vec2(38.0, 38.0)),
                                    )
                                    .on_hover_text("À propos de");
                                draw_about_icon(ui.painter(), about.rect, icon_color);
                                if about.clicked() {
                                    open_about = true;
                                }
                                let theme_tooltip = if theme.dark_mode {
                                    "Passer en mode clair"
                                } else {
                                    "Passer en mode sombre"
                                };
                                let theme_button = ui
                                    .add(
                                        egui::Button::new("")
                                            .fill(control)
                                            .min_size(egui::vec2(38.0, 38.0)),
                                    )
                                    .on_hover_text(theme_tooltip);
                                draw_theme_icon(
                                    ui.painter(),
                                    theme_button.rect,
                                    theme,
                                    ACCENT_COLOR,
                                    control,
                                );
                                if theme_button.clicked() {
                                    toggle_dark_mode = true;
                                }
                                let options = ui
                                    .add(
                                        egui::Button::new("")
                                            .fill(control)
                                            .min_size(egui::vec2(38.0, 38.0)),
                                    )
                                    .on_hover_text("Options");
                                draw_gear_icon(ui.painter(), options.rect, icon_color, control);
                                if options.clicked() {
                                    open_options = true;
                                }
                            },
                        );
                    });
                });
            ui.add_space(14.0);
            let totals = &self.overview.totals;
            let average_rate = totals.hourly_rate();
            let rate = average_rate.map(format_rate).unwrap_or_else(|| "—".to_owned());
            let rate_is_low = average_rate.is_some_and(is_below_hourly_rate);
            ui.columns(3, |columns| {
                summary_card(&mut columns[0], "TAUX HORAIRE MOYEN", &rate, "Valeur travaillée ÷ heures", rate_is_low);
                summary_card(&mut columns[1], "HEURES TRAVAILLÉES", &format!("{} h", totals.hours), "Tous les projets", false);
                summary_card(&mut columns[2], "PROJETS", &self.projects.len().to_string(), &format!("Valeur : {} €", format_number(totals.valuation)), false);
            });
            ui.add_space(15.0);

            add_requested = Self::draw_add_project(ui, theme, &mut self.new_name, &mut self.new_valuation);

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("PROJETS EN COURS").size(11.0).strong().color(ACCENT_COLOR));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.settings.data_path).size(10.0).color(egui::Color32::from_gray(145)));
                });
            });
            ui.add_space(5.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.projects.is_empty() {
                    egui::Frame::group(ui.style()).fill(theme.surface_fill).inner_margin(egui::Margin::same(22.0)).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("Votre espace est prêt").size(18.0).strong());
                            ui.label(egui::RichText::new("Ajoutez un projet, ou choisissez le fichier JSON du NAS dans Options.").color(egui::Color32::from_gray(165)));
                        });
                    });
                }
                for (index, project_totals) in self.overview.rows(self.settings.sort_descending) {
                    let project = &self.projects[*index];
                    let has_sub_missions = !project.sub_missions.is_empty();
                    let hours = project_totals.hours;
                    let valuation = project_totals.valuation;
                    let hourly_rate = project_totals.hourly_rate();
                    let project_row = egui::Frame::group(ui.style()).fill(theme.surface_fill).inner_margin(egui::Margin::same(11.0)).show(ui, |ui| {
                        ui.set_min_height(58.0);
                        ui.set_max_height(58.0);
                        ui.columns(4, |columns| {
                            columns[0].vertical(|ui| {
                                ui.add_space(4.0);


                            // --- Titre du projet avec flèche vectorielle dynamique ---
                            let is_open = self.expanded_project == Some(project.id);
                            let title_is_hovered = self.hovered_project == Some(project.id);
                            let (arrow_rect, title_rect) = ui
                                .allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        let arrow_rect = ui
                                            .allocate_exact_size(
                                                egui::vec2(20.0, 24.0),
                                                egui::Sense::hover(),
                                            )
                                            .0;
                                        let title_rect = ui
                                            .add(
                                                egui::Label::new(
                                                    egui::RichText::new(&project.name)
                                                        .size(16.0)
                                                        .strong()
                                                        .color(if title_is_hovered || is_open {
                                                            ACCENT_COLOR
                                                        } else {
                                                            theme.foreground
                                                        }),
                                                )
                                                .truncate(),
                                            )
                                            .rect;
                                        (arrow_rect, title_rect)
                                    },
                                )
                                .inner;
                            let project_title = ui.interact(
                                arrow_rect.union(title_rect),
                                ui.make_persistent_id(("project-title", project.id)),
                                egui::Sense::click(),
                            );
                            let title_is_pointed = project_title.hovered();
                            if title_is_pointed {
                                hovered_project = Some(project.id);
                            }

                            let arrow_center = arrow_rect.center();

                            let triangle_points = if is_open || title_is_pointed {

                                vec![
                                    arrow_center + egui::vec2(-4.0, -2.0),
                                    arrow_center + egui::vec2(4.0, -2.0),
                                    arrow_center + egui::vec2(0.0, 4.0),
                                ]
                            } else {

                                vec![
                                    arrow_center + egui::vec2(-2.0, -4.0),
                                    arrow_center + egui::vec2(-2.0, 4.0),
                                    arrow_center + egui::vec2(4.0, 0.0),


                                ]
                            };

                            ui.painter().add(egui::Shape::convex_polygon(
                                triangle_points,
                                if is_open || title_is_pointed {
                                    ACCENT_COLOR
                                } else {
                                    ui.style().visuals.text_color()
                                },
                                egui::Stroke::NONE,
                            ));


                                project_title.clone().on_hover_text("Cliquer pour afficher/masquer les Missions");
                                if project_title.clicked() {
                                    project_click = Some(project.id);
                                }
                                ui.horizontal(|ui| {
                                    ui.allocate_exact_size(
                                        egui::vec2(20.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} €",
                                            format_number(valuation)
                                        ))
                                        .color(egui::Color32::from_gray(165)),
                                    );
                                });
                            });
                            columns[1].vertical_centered(|ui| {
                                ui.label(egui::RichText::new(if has_sub_missions { "HEURES DES MISSIONS" } else { "HEURES TRAVAILLÉES" }).size(9.0).strong().color(egui::Color32::from_gray(145)));
                                let hours_label = worked_hours_label(hours);
                                egui::Frame::none()
                                    .fill(theme.worked_hours_fill)
                                    .rounding(egui::Rounding::same(16.0))
                                    .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.label(egui::RichText::new(hours_label).size(14.0).strong().color(theme.worked_hours_foreground));
                                    });
                            });
                            columns[2].vertical_centered(|ui| {
                                draw_project_hourly_rate(ui, hourly_rate, theme);
                            });
                            columns[3].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let delete = icon_action_button(ui, "Supprimer le projet", 34.0);
                                draw_trash_icon(ui.painter(), delete.rect, ui.visuals().error_fg_color);
                                if delete.clicked() {
                                    delete_request = Some(project.clone());
                                }
                                let edit = icon_action_button(ui, "Modifier le projet", 34.0);
                                draw_edit_icon(
                                    ui.painter(),
                                    edit.rect,
                                    theme.foreground,
                                    ui.visuals().widgets.inactive.bg_fill,
                                );
                                if edit.clicked() {
                                    edit_request = Some(EditProject::new(project));
                                }
                                let has_comments = !project.notes.trim().is_empty();
                                let notes_tooltip = if has_comments {
                                    "Modifier les commentaires"
                                } else {
                                    "Ajouter des commentaires"
                                };
                                let notes_fill = if has_comments {
                                    ACCENT_COLOR
                                } else {
                                    ui.visuals().widgets.inactive.bg_fill
                                };
                                let notes = ui
                                    .add(
                                        egui::Button::new("")
                                            .fill(notes_fill)
                                            .min_size(egui::vec2(34.0, 34.0)),
                                    )
                                    .on_hover_text(notes_tooltip);
                                draw_comment_icon(
                                    ui.painter(),
                                    notes.rect,
                                    if has_comments {
                                        egui::Color32::WHITE
                                    } else {
                                        theme.foreground
                                    },
                                );
                                if notes.clicked() {
                                    notes_request = Some(EditProjectNotes::new(project));
                                }
                                if !has_sub_missions {
                                    let plus = ui
                                        .add(
                                            egui::Button::new("")
                                                .fill(ACCENT_COLOR)
                                                .min_size(egui::vec2(34.0, 34.0)),
                                        )
                                        .on_hover_text("Ajouter une heure");
                                    draw_plus_minus_icon(ui.painter(), plus.rect, true, egui::Color32::WHITE);
                                    if plus.clicked() {
                                        project_action = Some((project.id, None, 1));
                                    }
                                    let minus = ui
                                        .add_enabled(
                                            project.hours > 0,
                                            egui::Button::new("")
                                                .min_size(egui::vec2(34.0, 34.0)),
                                        )
                                        .on_hover_text("Retirer une heure");
                                    draw_plus_minus_icon(
                                        ui.painter(),
                                        minus.rect,
                                        false,
                                        theme.foreground,
                                    );
                                    if minus.clicked() {
                                        project_action = Some((project.id, None, -1));
                                    }
                                }
                            });
                        });
                    });
                    if self.expanded_project == Some(project.id) {
                        let panel_width = ui.available_width().min(880.0);
                        let panel_height = 104.0 + project.sub_missions.len() as f32 * 46.0;
                        let mission_panel = ui.allocate_ui(egui::vec2(panel_width, panel_height), |ui| {
                            egui::Frame::group(ui.style())
                                .fill(theme.surface_fill)
                                .inner_margin(egui::Margin::same(8.0))
                                .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                                ui.label(egui::RichText::new("MISSIONS").size(10.0).strong().color(ACCENT_COLOR));
                                if project.sub_missions.is_empty() {
                                    ui.label("Aucune mission. Vous pouvez en ajouter ci-dessous.");
                                }

//--------------------------------------------------------------------------------------------MISSIONS-------------------------------------------------------------------------------

                                egui::Grid::new(("mission-grid", project.id))
                                    .num_columns(5) // 1. Passer à 5 colonnes
                                    .spacing([8.0, 4.0])
                                    .show(ui, |ui| {
                                        for mission in &project.sub_missions {
                                            // Colonne 1 : Nom de l'étape
                                            //ui.label(egui::RichText::new(&mission.stage).strong());
                                            // Colonne de l'étape / nom de la mission avec largeur fixe
                                            ui.allocate_ui(egui::vec2(80.0, ui.spacing().interact_size.y), |ui| {
                                                ui.set_min_width(80.0);
                                                ui.set_max_width(80.0);
                                                ui.label(egui::RichText::new(&mission.stage).strong());
                                            });

                                            // Colonne 2 : Champ de valorisation (isole le DragValue pour un alignement parfait)
                                            let mut valuation = mission.valuation;
                                            if ui.add(egui::DragValue::new(&mut valuation).speed(1.0).suffix(" € ")).changed() {
                                                valuation_change = Some((project.id, mission.stage.clone(), valuation.max(0.0)));
                                            }

                                            // Colonne 3 : Heures travaillées avec largeur fixe stricte
                                            ui.allocate_ui(egui::vec2(120.0, ui.spacing().interact_size.y), |ui| {
                                                ui.set_min_width(120.0);
                                                ui.set_max_width(120.0);
                                                ui.label(worked_hours_label(u64::from(mission.hours)));
                                            });

                                            // Colonne 4 : MANIERE FIXE
                                            let mission_rate = (mission.hours > 0)
                                                .then(|| mission.valuation / f64::from(mission.hours));

                                            // On utilise un conteneur avec un ID unique ou scope pour éviter les fuites de taille
                                            ui.scope(|ui| {
                                                ui.set_width(115.0);
                                                draw_hourly_rate_value(ui, mission_rate, theme);
                                            });


                                            // Colonne 5 : Boutons d'action (-1h, +1h, Retirer)
                                            ui.horizontal(|ui| {
                                                let minus = ui
                                                    .add_enabled(
                                                        mission.hours > 0,
                                                        egui::Button::new("")
                                                            .min_size(egui::vec2(30.0, 30.0)),
                                                    )
                                                    .on_hover_text("Retirer une heure");
                                                draw_plus_minus_icon(
                                                    ui.painter(),
                                                    minus.rect,
                                                    false,
                                                    theme.foreground,
                                                );
                                                if minus.clicked() {
                                                    project_action = Some((project.id, Some(mission.stage.clone()), -1));
                                                }
                                                let plus = ui
                                                    .add(
                                                        egui::Button::new("")
                                                            .fill(ACCENT_COLOR)
                                                            .min_size(egui::vec2(30.0, 30.0)),
                                                    )
                                                    .on_hover_text("Ajouter une heure");
                                                draw_plus_minus_icon(
                                                    ui.painter(),
                                                    plus.rect,
                                                    true,
                                                    egui::Color32::WHITE,
                                                );
                                                if plus.clicked() {
                                                    project_action = Some((project.id, Some(mission.stage.clone()), 1));
                                                }
                                                let remove = icon_action_button(ui, "Retirer la mission", 30.0);
                                                draw_trash_icon(
                                                    ui.painter(),
                                                    remove.rect,
                                                    ui.visuals().error_fg_color,
                                                );
                                                if remove.clicked() {
                                                    remove_sub_mission = Some((project.id, mission.clone()));
                                                }
                                            });

                                            ui.end_row(); // Fin de la ligne (5 éléments au total)
                                        }
                                    });

   //-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------

                                let available_stages: Vec<_> = SUB_MISSION_STAGES
                                    .iter()
                                    .filter(|stage| {
                                        !project
                                            .sub_missions
                                            .iter()
                                            .any(|mission| mission.stage == **stage)
                                    })
                                    .copied()
                                    .collect();
                                if let Some(selected) = available_stages.first() {
                                    if self.new_sub_mission_stage.is_empty()
                                        || !available_stages
                                            .contains(&self.new_sub_mission_stage.as_str())
                                    {
                                        self.new_sub_mission_stage = (*selected).to_owned();
                                    }
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt(("subproject-stage", project.id))
                                            .selected_text(&self.new_sub_mission_stage)
                                            .show_ui(ui, |ui| {
                                                for stage in &available_stages {
                                                    ui.selectable_value(&mut self.new_sub_mission_stage, (*stage).to_owned(), *stage);
                                                }
                                            });
                                        if ui.button(" Ajouter une mission ").clicked() {
                                            add_sub_mission = Some((project.id, self.new_sub_mission_stage.clone()));
                                        }
                                    });
                                }
                                });
                        });
                        expanded_project_areas = Some((
                            project_row.response.rect.expand(5.0),
                            mission_panel.response.rect.expand(5.0),
                        ));
                    }
                    ui.add_space(5.0);
                }
            });
            if let Some(text) = &self.refresh_error {
                ui.add_space(5.0);
                ui.label(egui::RichText::new(text).color(egui::Color32::from_rgb(238, 154, 137)));
            }
            if let Some((text, is_error)) = &self.message {
                ui.add_space(5.0);
                let color = if *is_error { egui::Color32::from_rgb(238, 154, 137) } else { egui::Color32::from_rgb(150, 203, 169) };
                ui.label(egui::RichText::new(text).color(color));
            }
        });
        if hovered_project.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if self.hovered_project != hovered_project {
            self.hovered_project = hovered_project;
            ctx.request_repaint();
        }
        let clicked_outside_expanded_project = self.expanded_project.is_some()
            && ctx.input(|input| {
                input.pointer.any_click()
                    && input.pointer.interact_pos().is_some_and(|position| {
                        expanded_project_areas.is_none_or(|(row, panel)| {
                            !row.contains(position) && !panel.contains(position)
                        })
                    })
            });
        if clicked_outside_expanded_project {
            self.expanded_project = None;
        }
        if toggle_dark_mode {
            let updated_settings = Settings {
                dark_mode: !self.settings.dark_mode,
                ..self.settings.clone()
            };
            match self.save_settings(&updated_settings) {
                Ok(()) => {
                    self.settings = updated_settings;
                    apply_visuals(ctx, ThemePalette::for_mode(self.settings.dark_mode));
                }
                Err(error) => {
                    self.show_message(format!("Impossible d’enregistrer le thème : {error}"), true)
                }
            }
        }
        if open_options {
            self.options_path = self.settings.data_path.clone();
            self.options_sort_descending = self.settings.sort_descending;
            self.options_path_dirty = false;
            self.options_create_available = false;
            self.options_message = None;
            self.options_open = true;
        }
        if open_about {
            self.about_open = true;
        }
        if add_requested {
            self.add_project_from_inputs();
        }
        if let Some((id, sub_mission_stage, change)) = project_action {
            self.update_project(id, move |project| {
                let hours = if let Some(stage) = sub_mission_stage {
                    &mut project
                        .sub_missions
                        .iter_mut()
                        .find(|mission| mission.stage == stage)
                        .ok_or_else(|| "Cette mission n’existe plus.".to_owned())?
                        .hours
                } else {
                    &mut project.hours
                };
                if change > 0 {
                    *hours = hours
                        .checked_add(1)
                        .ok_or_else(|| "Le compteur d’heures a atteint sa limite.".to_owned())?;
                } else if *hours == 0 {
                    return Err("Le compteur est déjà à zéro.".into());
                } else {
                    *hours -= 1;
                }
                Ok(())
            });
        }
        if let Some((id, stage, valuation)) = valuation_change {
            self.update_project(id, move |project| {
                let mission = project
                    .sub_missions
                    .iter_mut()
                    .find(|mission| mission.stage == stage)
                    .ok_or_else(|| "Cette mission n’existe plus.".to_owned())?;
                mission.valuation = valuation;
                Ok(())
            });
        }
        if let Some((id, stage)) = add_sub_mission {
            self.update_project(id, move |project| {
                if project
                    .sub_missions
                    .iter()
                    .any(|mission| mission.stage == stage)
                {
                    return Err("Cette étape existe déjà dans le projet.".to_owned());
                }
                project.sub_missions.push(SubMission {
                    stage,
                    valuation: 0.0,
                    hours: 0,
                });
                Ok(())
            });
        }
        if let Some(request) = remove_sub_mission {
            self.pending_mission_removal = Some(request);
        }
        if let Some(id) = project_click {
            self.expanded_project = (self.expanded_project != Some(id)).then_some(id);
        }
        if let Some(request) = edit_request {
            self.editing_project = Some(request);
        }
        if let Some(request) = notes_request {
            self.editing_project_notes = Some(request);
        }
        if let Some(request) = delete_request {
            self.pending_delete = Some(request);
        }
        if let Some(project) = &self.pending_delete {
            let mut confirm = false;
            let mut open = true;
            egui::Window::new("Confirmer la suppression")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .frame(popup_frame(ctx))
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Suppression définitive")
                                .size(18.0)
                                .strong()
                                .color(egui::Color32::from_rgb(190, 45, 45)),
                        );
                        ui.add_space(8.0);
                        ui.label(format!(
                            "Le projet « {} » et ses missions seront supprimés.",
                            project.name
                        ));
                        ui.label(
                            egui::RichText::new("Cette action est irréversible.")
                                .size(11.0)
                                .color(egui::Color32::from_gray(145)),
                        );
                        ui.add_space(16.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Supprimer définitivement")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(egui::Color32::from_rgb(190, 45, 45))
                                .min_size(egui::vec2(210.0, 40.0)),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
            if confirm {
                if let Some(expected) = self.pending_delete.take() {
                    self.remove_project(&expected);
                }
            } else if !open {
                self.pending_delete = None;
            }
        }
        if let Some((_, mission)) = &self.pending_mission_removal {
            let mut confirm = false;
            let mut open = true;
            egui::Window::new("Confirmer le retrait")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .frame(popup_frame(ctx))
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Retrait de la mission")
                                .size(18.0)
                                .strong()
                                .color(egui::Color32::from_rgb(190, 45, 45)),
                        );
                        ui.add_space(8.0);
                        ui.label(format!(
                            "Retirer la mission « {} » de ce projet ?",
                            mission.stage
                        ));
                        ui.label(
                            egui::RichText::new("Cette action est irréversible.")
                                .size(11.0)
                                .color(egui::Color32::from_gray(145)),
                        );
                        ui.add_space(16.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Retirer la mission")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(egui::Color32::from_rgb(190, 45, 45))
                                .min_size(egui::vec2(210.0, 40.0)),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
            if confirm {
                if let Some((id, expected)) = self.pending_mission_removal.take() {
                    self.remove_mission(id, &expected);
                }
            } else if !open {
                self.pending_mission_removal = None;
            }
        }
        if self.editing_project.is_some() {
            self.draw_edit_project(ctx);
        }
        if self.editing_project_notes.is_some() {
            self.draw_edit_project_notes(ctx);
        }
        if self.options_open {
            self.draw_options(ctx);
        }
        if self.about_open {
            self.draw_about(ctx);
        }
        if self.update_check_receiver.is_some() || self.update_download_receiver.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if !self.options_open && self.refresh_receiver.is_none() {
            let wait = PROJECT_REFRESH_INTERVAL.saturating_sub(self.last_refresh.elapsed());
            ctx.request_repaint_after(wait);
        }
    }
}

impl TrackerApp {
    // Affiche les préférences et applique les changements demandés par l’utilisateur.
    fn draw_options(&mut self, ctx: &egui::Context) {
        let mut open = self.options_open;
        let mut apply_path = false;
        let mut create_path = false;
        let mut save_live_options = false;
        egui::Window::new("Options")
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .frame(popup_frame(ctx))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    popup_heading(
                        ui,
                        "Préférences",
                        "Personnalisez le partage et le comportement de l’application.",
                    );
                    popup_section(ui, "FICHIER DE DONNÉES PARTAGÉ");
                    ui.label("Chemin vers le fichier des projets.");
                    let path_response = ui.add(
                        egui::TextEdit::singleline(&mut self.options_path)
                            .hint_text(r"\\NAS\Partage\projets.json")
                            .desired_width(f32::INFINITY),
                    );
                    if path_response.changed() {
                        self.options_path_dirty = true;
                        self.options_create_available = false;
                    }
                    if self.options_path_dirty && path_response.lost_focus() {
                        self.options_path_dirty = false;
                        apply_path = true;
                    }
                    ui.label(
                        egui::RichText::new(
                            "Le chemin est appliqué lorsque vous quittez ce champ.",
                        )
                        .size(10.0)
                        .color(egui::Color32::from_gray(145)),
                    );
                    if self.options_create_available {
                        create_path = ui.button("Créer un nouveau fichier à ce chemin").clicked();
                    } else if ui.button("Ouvrir ce fichier").clicked() {
                        apply_path = true;
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);
                    popup_section(ui, "ORDRE DES PROJETS");
                    ui.horizontal(|ui| {
                        let ascending = ui.radio_value(
                            &mut self.options_sort_descending,
                            false,
                            "Ascendant (A à Z)",
                        );
                        let descending = ui.radio_value(
                            &mut self.options_sort_descending,
                            true,
                            "Descendant (Z à A)",
                        );
                        if ascending.changed() || descending.changed() {
                            save_live_options = true;
                        }
                    });
                    if let Some((message, is_error)) = &self.options_message {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new(message).color(if *is_error {
                            egui::Color32::from_rgb(238, 154, 137)
                        } else {
                            egui::Color32::from_rgb(150, 203, 169)
                        }));
                    }
                });
            });
        if save_live_options {
            self.save_live_options();
        }
        if create_path || apply_path {
            self.apply_options(create_path);
        }
        self.options_open = open && self.options_open;
    }
}

fn project_file_error(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "Fichier de projets introuvable. Vérifiez le chemin, la connexion au NAS ou restaurez le fichier s’il a disparu.".to_owned(),
        io::ErrorKind::WouldBlock => "Le fichier de projets est momentanément occupé. Réessayez dans un instant.".to_owned(),
        _ => error.to_string(),
    }
}

// Accepte les virgules et les points comme séparateurs décimaux.
fn parse_euros(value: &str) -> Option<f64> {
    value
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|amount| amount.is_finite() && *amount >= 0.0)
}

// Formate un montant avec deux décimales et une virgule comme séparateur.
fn format_number(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}

// Ajoute l’unité €/h à une valeur formatée.
fn format_rate(value: f64) -> String {
    format!("{} €/h", format_number(value))
}

// Construit une carte récapitulative avec le style commun du tableau de bord.
fn summary_card(ui: &mut egui::Ui, label: &str, value: &str, detail: &str, rate_is_low: bool) {
    let palette = ThemePalette::for_mode(ui.visuals().dark_mode);
    egui::Frame::group(ui.style())
        .fill(palette.surface_fill)
        .stroke(egui::Stroke::new(1.0_f32, palette.summary_stroke))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_min_height(70.0);
            ui.label(
                egui::RichText::new(label)
                    .size(10.0)
                    .strong()
                    .color(egui::Color32::from_gray(160)),
            );
            ui.label(
                egui::RichText::new(value)
                    .size(20.0)
                    .strong()
                    .color(if rate_is_low {
                        egui::Color32::from_rgb(240, 80, 80)
                    } else {
                        palette.foreground
                    }),
            );
            if rate_is_low {
                ui.label(
                    egui::RichText::new("ALERTE : taux sous 80 €/h")
                        .size(10.0)
                        .strong()
                        .color(egui::Color32::from_rgb(240, 80, 80)),
                );
            }
            ui.label(
                egui::RichText::new(detail)
                    .size(10.0)
                    .color(egui::Color32::from_gray(145)),
            );
        });
}

// Configure la fenêtre native, installe la police et lance l'application egui.
pub(crate) fn lancer() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([820.0, 600.0])
            .with_icon(std::sync::Arc::new(make_window_icon()))
            .with_title("HoroDahDah"),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "HoroDahDah",
        options,
        Box::new(move |creation_context| {
            install_calibri_font(&creation_context.egui_ctx);
            let icon_image = image::load_from_memory(include_bytes!("../icon.ico"))?.to_rgba8();
            let icon_size = [icon_image.width() as usize, icon_image.height() as usize];
            let app_icon = creation_context.egui_ctx.load_texture(
                "app_icon",
                egui::ColorImage::from_rgba_unmultiplied(icon_size, icon_image.as_raw()),
                egui::TextureOptions::LINEAR,
            );
            let app = TrackerApp::new(app_icon);

            apply_visuals(
                &creation_context.egui_ctx,
                ThemePalette::for_mode(app.settings.dark_mode),
            );
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_palettes_keep_rate_states_distinct_in_both_modes() {
        for dark_mode in [false, true] {
            let palette = ThemePalette::for_mode(dark_mode);
            assert_ne!(palette.surface_fill, palette.panel_fill);
            assert_eq!(palette.rate_colors(true, true), palette.low_rate);
            assert_eq!(palette.rate_colors(false, true), palette.valid_rate);
            assert_eq!(palette.rate_colors(false, false), palette.missing_rate);
        }
    }

    fn test_app(ctx: &egui::Context, base: &Path) -> TrackerApp {
        let icon = ctx.load_texture(
            "test",
            egui::ColorImage::new([1, 1], egui::Color32::WHITE),
            egui::TextureOptions::default(),
        );
        let options = base.join("options.json");
        TrackerApp::load(
            icon,
            options.clone(),
            &options,
            Settings {
                data_path: base.join("projets.json").to_string_lossy().into_owned(),
                ..Settings::default()
            },
        )
    }

    #[test]
    fn first_add_creates_the_file_but_a_missing_configured_file_is_never_recreated_by_add() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = test_app(&ctx, dir.path());
        let path = dir.path().join("projets.json");
        assert!(app.first_creation);
        app.new_name = "Premier projet".to_owned();
        app.new_valuation = "100,50".to_owned();
        app.add_project_from_inputs();
        assert_eq!(read_projects(&path).unwrap()[0].valuation, 100.50);
        assert!(app.new_name.is_empty());
        assert!(app.new_valuation.is_empty());

        fs::remove_file(&path).unwrap();
        app.apply_refresh_result(read_projects(&path));
        assert_eq!(app.projects[0].name, "Premier projet");
        assert!(app.refresh_error.is_some());
        let mut relaunched = test_app(&ctx, dir.path());
        assert!(relaunched.refresh_error.is_some());
        for app in [&mut app, &mut relaunched] {
            app.new_name = "Second projet".to_owned();
            app.new_valuation = "200".to_owned();
            app.add_project_from_inputs();
            assert!(!path.exists());
            assert_eq!(app.new_name, "Second projet");
            assert_eq!(app.new_valuation, "200");
            assert!(
                app.message
                    .as_ref()
                    .is_some_and(|(text, error)| *error && text.contains("introuvable"))
            );
        }
    }

    #[test]
    fn changing_the_path_requires_an_explicit_action_to_create_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());
        let path = dir.path().join("partage.json");
        app.options_path = path.to_string_lossy().into_owned();
        app.apply_options(false);
        assert!(!path.exists());
        assert!(app.options_create_available);
        app.apply_options(true);
        assert!(read_projects(&path).unwrap().is_empty());
        assert_eq!(app.settings.data_path, app.options_path);
    }

    #[test]
    fn refresh_recovery_preserves_an_action_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());
        let path = dir.path().join("projets.json");
        create_projects(&path, &[]).unwrap();
        app.apply_refresh_result(read_projects(&path));
        fs::remove_file(&path).unwrap();
        app.apply_refresh_result(read_projects(&path));
        assert!(app.refresh_error.is_some());
        app.show_message("Impossible d’enregistrer le thème", true);

        create_projects(&path, &[Project::default()]).unwrap();
        app.apply_refresh_result(read_projects(&path));
        assert_eq!(app.projects.len(), 1);
        assert!(app.refresh_error.is_none());
        assert_eq!(
            app.message,
            Some(("Impossible d’enregistrer le thème".to_owned(), true))
        );
    }

    #[test]
    fn switching_files_discards_project_actions_and_a_pending_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = test_app(&ctx, dir.path());
        let next = dir.path().join("autre.json");
        create_projects(
            &next,
            &[Project {
                id: 1,
                hours: 12,
                ..Project::default()
            }],
        )
        .unwrap();
        app.expanded_project = Some(1);
        app.pending_delete = Some(Project {
            id: 1,
            name: "Ancien projet".to_owned(),
            ..Project::default()
        });
        app.editing_project = Some(EditProject::new(&Project {
            id: 1,
            name: "Ancien projet".to_owned(),
            valuation: 25.0,
            ..Project::default()
        }));
        let (sender, receiver) = mpsc::channel();
        app.refresh_receiver = Some(receiver);
        sender
            .send(Ok(vec![Project {
                id: 1,
                hours: 1,
                ..Project::default()
            }]))
            .unwrap();

        app.options_path = next.to_string_lossy().into_owned();
        app.apply_options(false);
        app.poll_refresh();
        assert_eq!(app.projects[0].hours, 12);
        assert_eq!(app.overview.totals.hours, 12);
        assert!(app.expanded_project.is_none());
        assert!(app.pending_delete.is_none());
        assert!(app.editing_project.is_none());
    }

    #[test]
    fn periodic_refresh_reads_in_the_background_and_updates_the_overview() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = test_app(&ctx, dir.path());
        let path = dir.path().join("projets.json");
        create_projects(
            &path,
            &[Project {
                id: 1,
                hours: 2,
                ..Project::default()
            }],
        )
        .unwrap();

        app.start_refresh(&ctx);
        let result = app
            .refresh_receiver
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(app.projects.is_empty());
        app.apply_refresh_result(result);
        assert_eq!(app.projects[0].hours, 2);
        assert_eq!(app.overview.totals.hours, 2);
    }

    #[test]
    fn editing_one_field_preserves_an_external_change_to_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let project = Project {
            id: 1,
            name: "Original".to_owned(),
            valuation: 12.345,
            ..Project::default()
        };
        let mut editor = EditProject::new(&project);
        create_projects(&path, &[project]).unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());

        update_projects(&path, |projects| {
            projects[0].valuation = 24.678;
            Ok(())
        })
        .unwrap();
        editor.name = "Nouveau nom".to_owned();
        editor.save(&mut app);
        let saved = read_projects(&path).unwrap();
        assert_eq!(saved[0].name, "Nouveau nom");
        assert_eq!(saved[0].valuation, 24.678);
        assert_eq!(editor.valuation, "24,678");
        assert!(editor.save_error.is_none());

        update_projects(&path, |projects| {
            projects[0].name = "Nom de l’autre poste".to_owned();
            Ok(())
        })
        .unwrap();
        editor.name = "Nom en cours de saisie".to_owned();
        editor.save(&mut app);
        assert_eq!(
            read_projects(&path).unwrap()[0].name,
            "Nom de l’autre poste"
        );
        assert_eq!(editor.name, "Nom en cours de saisie");
        assert!(
            editor
                .save_error
                .as_deref()
                .unwrap()
                .contains("autre poste")
        );
    }

    #[test]
    fn an_unsaved_comment_can_be_retried_after_a_write_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let mut app = test_app(&egui::Context::default(), dir.path());
        let project = Project {
            id: 1,
            notes: "Note initiale".to_owned(),
            ..Project::default()
        };
        let mut editor = EditProjectNotes::new(&project);
        editor.notes = "Saisie conservée".to_owned();
        create_projects(&path, &[project]).unwrap();
        update_projects(&path, |_| {
            editor.save(&mut app);
            assert!(editor.save_error.is_some());
            assert_eq!(editor.notes, "Saisie conservée");
            Ok(())
        })
        .unwrap();

        editor.save(&mut app);
        assert!(editor.save_error.is_none());
        assert_eq!(read_projects(&path).unwrap()[0].notes, "Saisie conservée");

        update_projects(&path, |projects| {
            projects[0].notes = "Note de l’autre poste".to_owned();
            Ok(())
        })
        .unwrap();
        editor.notes = "Autre saisie locale".to_owned();
        editor.save(&mut app);
        assert!(
            editor
                .save_error
                .as_deref()
                .unwrap()
                .contains("autre poste")
        );
        assert_eq!(
            read_projects(&path).unwrap()[0].notes,
            "Note de l’autre poste"
        );
    }

    #[test]
    fn deletion_requires_a_new_confirmation_after_the_project_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let original = Project {
            id: 1,
            name: "Projet".to_owned(),
            ..Project::default()
        };
        create_projects(&path, std::slice::from_ref(&original)).unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());

        let changed = update_projects(&path, |projects| {
            projects[0].hours = 3;
            Ok(())
        })
        .unwrap();
        app.remove_project(&original);
        assert_eq!(read_projects(&path).unwrap(), changed);
        assert!(
            app.message
                .as_ref()
                .is_some_and(|(message, error)| *error && message.contains("a changé"))
        );

        app.remove_project(&changed[0]);
        assert!(read_projects(&path).unwrap().is_empty());
    }

    #[test]
    fn a_mission_with_new_hours_cannot_be_removed_by_an_old_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let mission = SubMission {
            stage: "Esquisse".to_owned(),
            ..SubMission::default()
        };
        let project = Project {
            id: 1,
            sub_missions: vec![mission.clone()],
            ..Project::default()
        };
        create_projects(&path, &[project]).unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());

        let changed = update_projects(&path, |projects| {
            projects[0].sub_missions[0].hours = 3;
            Ok(())
        })
        .unwrap();
        app.remove_mission(1, &mission);
        assert_eq!(read_projects(&path).unwrap(), changed);

        app.remove_mission(1, &changed[0].sub_missions[0]);
        assert!(read_projects(&path).unwrap()[0].sub_missions.is_empty());
    }

    #[test]
    fn invalid_editor_message_is_drawn_on_consecutive_frames() {
        fn contains_error(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Text(text) => text
                    .galley
                    .text()
                    .contains("Saisissez un nom et une valeur valide"),
                egui::Shape::Vec(shapes) => shapes.iter().any(contains_error),
                _ => false,
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut app = test_app(&ctx, dir.path());
        let mut draft = EditProject::new(&Project {
            id: 1,
            name: "Projet".to_owned(),
            ..Project::default()
        });
        draft.valuation = "-".to_owned();
        app.editing_project = Some(draft);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw_edit_project(ctx));
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| app.draw_edit_project(ctx));
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| contains_error(&shape.shape))
            );
        }
        app.editing_project.as_mut().unwrap().valuation = "100".to_owned();
        let output = ctx.run(egui::RawInput::default(), |ctx| app.draw_edit_project(ctx));
        assert!(
            !output
                .shapes
                .iter()
                .any(|shape| contains_error(&shape.shape))
        );
    }
}
