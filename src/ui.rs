mod components;
mod dialogs;
mod projects;

use components::{
    ACCENT_COLOR, DANGER_COLOR, EDIT_ERROR_COLOR, ERROR_COLOR, LIGHT_MUTED_COLOR, MUTED_COLOR,
    SUB_MISSION_STAGES, SUCCESS_CHECK_COLOR, SUCCESS_COLOR, ThemePalette, WINDOW_RESTORE_TIMEOUT,
    apply_visuals, draw_about_icon, draw_app_icon, draw_comment_icon, draw_edit_icon,
    draw_gear_icon, draw_hourly_rate_value, draw_plus_minus_icon, draw_project_hourly_rate,
    draw_theme_icon, draw_trash_icon, format_number, format_rate, icon_action_button,
    icon_action_button_with_fill, install_calibri_font, is_below_hourly_rate, make_window_icon,
    popup_frame, summary_card, worked_hours_label,
};

use projects::{EditProject, EditProjectNotes, merge_field, parse_euros, project_file_error};

use crate::data::{
    PROJECT_REFRESH_INTERVAL, Project, ProjectOverview, Settings, SubMission, can_restore_projects,
    create_projects, data_file_path, new_project_id, new_sub_mission_id, read_projects,
    read_settings, restore_projects, settings_file_path, update_projects, write_settings_file,
};
use crate::update::{AvailableUpdate, check_latest_release, download_and_install_update};
use eframe::egui;
use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

// Montant en cours de saisie pour une mission, avec sa valeur de référence.
struct MissionValuationDraft {
    project_id: u64,
    mission_id: u64,
    original_valuation: f64,
    valuation: f64,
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
    data_path: PathBuf,
    first_creation: bool,
    refresh_error: Option<String>,
    restore_available: bool,
    restore_confirmation: bool,
    window_restore_pending: Option<bool>,
    window_restore_requested: bool,
    window_restore_started: Instant,
    last_maximized: Option<bool>,
    options_sort_descending: bool,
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
    mission_valuation_draft: Option<MissionValuationDraft>,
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
            data_file_path(),
        );
        app.check_for_updates();
        app
    }

    fn load(
        app_icon: egui::TextureHandle,
        settings_path: PathBuf,
        legacy_path: &Path,
        data_path: PathBuf,
    ) -> Self {
        let defaults = Settings::default();
        let (settings, mut message, mut new_install, repair_settings) =
            match read_settings(&settings_path, legacy_path) {
                Ok(Some(settings)) => (settings, None, false, false),
                Ok(None) => (defaults.clone(), None, true, false),
                Err(error) if error.is_decode() => {
                    (defaults.clone(), Some((error.message(), true)), false, true)
                }
                Err(error) => (
                    defaults.clone(),
                    Some((error.message(), true)),
                    false,
                    false,
                ),
            };
        if repair_settings && let Some((previous_error, _)) = message.take() {
            let repair_result = write_settings_file(&settings_path, &defaults);
            new_install = true;
            let repair_message = match repair_result {
                Ok(()) => {
                    format!("{previous_error} Les valeurs par défaut ont été restaurées.")
                }
                Err(error) => format!("{previous_error} Réparation impossible : {error}"),
            };
            message = Some((repair_message, true));
        }
        let mut projects = Vec::new();
        let mut first_creation = false;
        let mut refresh_error = None;
        let mut restore_available = false;
        let mut file_ready = false;
        match read_projects(&data_path) {
            Ok(loaded) => {
                projects = loaded;
                file_ready = true;
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && !can_restore_projects(&data_path, &error) =>
            {
                // Ni le fichier ni sa sauvegarde n’existent : recrée un fichier vide pour démarrer.
                match create_projects(&data_path, &[]) {
                    Ok(()) => file_ready = true,
                    Err(create_error) => {
                        first_creation = new_install;
                        refresh_error = Some(format!(
                            "Création impossible : {}",
                            project_file_error(&create_error)
                        ));
                    }
                }
            }
            Err(error) if new_install && error.kind() == io::ErrorKind::NotFound => {
                first_creation = true;
                restore_available = can_restore_projects(&data_path, &error);
                if restore_available {
                    refresh_error = Some(format!(
                        "Lecture impossible : {}",
                        project_file_error(&error)
                    ));
                }
            }
            Err(error) => {
                restore_available = can_restore_projects(&data_path, &error);
                refresh_error = Some(format!(
                    "Lecture impossible : {}",
                    project_file_error(&error)
                ))
            }
        }
        if file_ready && new_install && let Err(error) = write_settings_file(&settings_path, &settings)
        {
            message = Some((
                format!("Impossible d’enregistrer les préférences : {error}"),
                true,
            ));
        }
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
            data_path,
            first_creation,
            refresh_error,
            restore_available,
            restore_confirmation: false,
            window_restore_pending,
            window_restore_requested: false,
            window_restore_started: Instant::now(),
            last_maximized: None,
            options_sort_descending,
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
            mission_valuation_draft: None,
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
                return;
            }
            if self.window_restore_started.elapsed() < WINDOW_RESTORE_TIMEOUT {
                return;
            }
            self.window_restore_pending = None;
            self.last_maximized = current_maximized;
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

    // Lit le fichier local en arrière-plan pour garder l’interface réactive.
    fn start_refresh(&mut self, ctx: &egui::Context) {
        self.last_refresh = Instant::now();
        let path = self.data_path.clone();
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
                        format!("Impossible d’enregistrer les préférences : {error}"),
                        true,
                    );
                }
                self.accept_projects(projects);
            }

            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) if self.first_creation && error.kind() == io::ErrorKind::NotFound => {
                self.restore_available = can_restore_projects(&self.data_path, &error);
                self.refresh_error = self
                    .restore_available
                    .then(|| format!("Actualisation impossible : {}", project_file_error(&error)));
            }
            Err(error) => {
                self.first_creation = false;
                self.restore_available = can_restore_projects(&self.data_path, &error);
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
        self.restore_available = false;
        self.restore_confirmation = false;
        self.last_refresh = Instant::now();
    }

    fn restore_backup(&mut self) {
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
    fn update_project(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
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

    // Enregistre une seule fois le brouillon avec sa valeur d’origine.
    fn save_mission_valuation_draft(&mut self, draft: MissionValuationDraft) {
        let valuation = draft.valuation.max(0.0);
        if valuation == draft.original_valuation {
            return;
        }
        self.update_project(draft.project_id, move |project| {
            let mission = project
                .sub_missions
                .iter_mut()
                .find(|mission| mission.id == draft.mission_id)
                .ok_or_else(|| "Cette mission n’existe plus dans le fichier de projets.".to_owned())?;
            merge_field(
                &mut mission.valuation,
                &draft.original_valuation,
                valuation,
                "La valorisation de la mission",
            )?;
            Ok(())
        });
    }

    fn modify_project(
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
    fn remove_project(&mut self, expected: &Project) {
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

    fn remove_mission(&mut self, project_id: u64, expected: &SubMission) {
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
    fn save_live_options(&mut self) {
        let updated_settings = Settings {
            sort_descending: self.options_sort_descending,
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
}

impl TrackerApp {
    // Traite les entrées, dessine l’interface et applique les actions de la frame.
    fn update_ui(&mut self, ctx: &egui::Context) {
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
        let mut restore_requested = false;
        let mut project_action: Option<(u64, Option<u64>, i32)> = None;
        let mut project_click: Option<u64> = None;
        let mut mission_valuation_draft = self.mission_valuation_draft.take();
        let mut mission_valuation_draft_active = false;
        let mut finished_mission_valuation_drafts = Vec::new();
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
                                    .color(MUTED_COLOR),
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
                                let about = icon_action_button_with_fill(ui, "À propos de", 38.0, about_fill);
                                draw_about_icon(ui.painter(), about.rect, icon_color);
                                if about.clicked() {
                                    open_about = true;
                                }
                                let theme_tooltip = if theme.dark_mode {
                                    "Passer en mode clair"
                                } else {
                                    "Passer en mode sombre"
                                };
                                let theme_button = icon_action_button_with_fill(ui, theme_tooltip, 38.0, control);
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
                                let options = icon_action_button_with_fill(ui, "Options", 38.0, control);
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
                    ui.label(egui::RichText::new(self.data_path.display().to_string()).size(10.0).color(MUTED_COLOR));
                });
            });
            ui.add_space(5.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.projects.is_empty() {
                    egui::Frame::group(ui.style()).fill(theme.surface_fill).inner_margin(egui::Margin::same(22.0)).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("Votre espace est prêt").size(18.0).strong());
                            ui.label(egui::RichText::new("Ajoutez un projet pour commencer.").color(LIGHT_MUTED_COLOR));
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
                                        .color(LIGHT_MUTED_COLOR),
                                    );
                                });
                            });
                            columns[1].vertical_centered(|ui| {
                                ui.label(egui::RichText::new(if has_sub_missions { "HEURES DES MISSIONS" } else { "HEURES TRAVAILLÉES" }).size(9.0).strong().color(MUTED_COLOR));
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
                                let notes = icon_action_button_with_fill(ui, notes_tooltip, 34.0, notes_fill);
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
                                    let plus = icon_action_button_with_fill(ui, "Ajouter une heure", 34.0, ACCENT_COLOR);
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

                                egui::Grid::new(("mission-grid", project.id))
                                    .num_columns(5)
                                    .spacing([8.0, 4.0])
                                    .show(ui, |ui| {
                                        for mission in &project.sub_missions {
                                            ui.allocate_ui(egui::vec2(80.0, ui.spacing().interact_size.y), |ui| {
                                                ui.set_min_width(80.0);
                                                ui.set_max_width(80.0);
                                                ui.label(egui::RichText::new(&mission.stage).strong());
                                            });

                                            // Pendant la saisie, le brouillon devient la source du champ.
                                            let original_valuation = mission.valuation;
                                            let draft_is_current = mission_valuation_draft
                                                .as_ref()
                                                .is_some_and(|draft| {
                                                    draft.project_id == project.id
                                                        && draft.mission_id == mission.id
                                                });
                                            let mut valuation = if draft_is_current {
                                                mission_valuation_draft
                                                    .as_ref()
                                                    .expect("le brouillon est présent")
                                                    .valuation
                                            } else {
                                                original_valuation
                                            };
                                            let response = ui.add(
                                                egui::DragValue::new(&mut valuation)
                                                    .speed(1.0)
                                                    .range(0.0..=f64::MAX)
                                                    .suffix(" € "),
                                            );
                                            let valuation = valuation.max(0.0);
                                            let field_active = response.has_focus()
                                                || response.dragged()
                                                || response.clicked();
                                            if draft_is_current {
                                                if let Some(draft) = &mut mission_valuation_draft {
                                                    draft.valuation = valuation;
                                                }
                                                mission_valuation_draft_active |= field_active;
                                            } else if field_active
                                                || (mission_valuation_draft.is_none()
                                                    && (response.changed()
                                                        || response.drag_stopped()))
                                            {
                                                if let Some(previous) = mission_valuation_draft.take() {
                                                    finished_mission_valuation_drafts.push(previous);
                                                }
                                                mission_valuation_draft = Some(MissionValuationDraft {
                                                    project_id: project.id,
                                                    mission_id: mission.id,
                                                    original_valuation,
                                                    valuation,
                                                });
                                                mission_valuation_draft_active = field_active;
                                            }

                                            ui.allocate_ui(egui::vec2(120.0, ui.spacing().interact_size.y), |ui| {
                                                ui.set_min_width(120.0);
                                                ui.set_max_width(120.0);
                                                ui.label(worked_hours_label(u64::from(mission.hours)));
                                            });

                                            let mission_rate = (mission.hours > 0)
                                                .then(|| mission.valuation / f64::from(mission.hours));

                                            ui.scope(|ui| {
                                                ui.set_width(115.0);
                                                draw_hourly_rate_value(ui, mission_rate, theme);
                                            });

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
                                                    project_action = Some((project.id, Some(mission.id), -1));
                                                }
                                                let plus = icon_action_button_with_fill(ui, "Ajouter une heure", 30.0, ACCENT_COLOR);
                                                draw_plus_minus_icon(
                                                    ui.painter(),
                                                    plus.rect,
                                                    true,
                                                    egui::Color32::WHITE,
                                                );
                                                if plus.clicked() {
                                                    project_action = Some((project.id, Some(mission.id), 1));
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
                ui.label(egui::RichText::new(text).color(ERROR_COLOR));
                if self.restore_available {
                    ui.add_space(5.0);
                    if ui.button("Restaurer projets.json.bak").clicked() {
                        restore_requested = true;
                    }
                }
            }
            if let Some((text, is_error)) = &self.message {
                ui.add_space(5.0);
                let color = if *is_error { ERROR_COLOR } else { SUCCESS_COLOR };
                ui.label(egui::RichText::new(text).color(color));
            }
        });
        if restore_requested {
            self.restore_confirmation = true;
        }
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
            self.options_sort_descending = self.settings.sort_descending;
            self.options_message = None;
            self.options_open = true;
        }
        if open_about {
            self.about_open = true;
        }
        if add_requested {
            self.add_project_from_inputs();
        }
        if let Some((id, sub_mission_id, change)) = project_action {
            self.update_project(id, move |project| {
                let hours = if let Some(mission_id) = sub_mission_id {
                    &mut project
                        .sub_missions
                        .iter_mut()
                        .find(|mission| mission.id == mission_id)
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
        // Sauvegarde un brouillon une seule fois, dès que son champ n’est plus utilisé.
        self.mission_valuation_draft = mission_valuation_draft;
        for draft in finished_mission_valuation_drafts {
            self.save_mission_valuation_draft(draft);
        }
        if !mission_valuation_draft_active
            && let Some(draft) = self.mission_valuation_draft.take()
        {
            self.save_mission_valuation_draft(draft);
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
                let id = new_sub_mission_id(&project.sub_missions)?;
                project.sub_missions.push(SubMission {
                    id,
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
            let message = format!(
                "Le projet « {} » et ses missions seront supprimés.",
                project.name
            );
            match dialogs::danger_confirm_dialog(
                ctx,
                "Confirmer la suppression",
                "Suppression définitive",
                &message,
                "Supprimer définitivement",
            ) {
                Some(true) => {
                    if let Some(expected) = self.pending_delete.take() {
                        self.remove_project(&expected);
                    }
                }
                Some(false) => self.pending_delete = None,
                None => {}
            }
        }
        if let Some((_, mission)) = &self.pending_mission_removal {
            let message = format!(
                "Retirer la mission « {} » de ce projet ?",
                mission.stage
            );
            match dialogs::danger_confirm_dialog(
                ctx,
                "Confirmer le retrait",
                "Retrait de la mission",
                &message,
                "Retirer la mission",
            ) {
                Some(true) => {
                    if let Some((id, expected)) = self.pending_mission_removal.take() {
                        self.remove_mission(id, &expected);
                    }
                }
                Some(false) => self.pending_mission_removal = None,
                None => {}
            }
        }
        if self.restore_confirmation {
            self.draw_restore_confirmation(ctx);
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

impl eframe::App for TrackerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(draft) = self.mission_valuation_draft.take() {
            self.save_mission_valuation_draft(draft);
        }
    }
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
    use std::fs;

    fn test_app(ctx: &egui::Context, base: &Path) -> TrackerApp {
        let icon = ctx.load_texture(
            "test",
            egui::ColorImage::new([1, 1], egui::Color32::WHITE),
            egui::TextureOptions::default(),
        );
        let options = base.join("options.json");
        TrackerApp::load(icon, options.clone(), &options, base.join("projets.json"))
    }

    fn setup_app(projects: &[Project]) -> (tempfile::TempDir, TrackerApp, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let path = dir.path().join("projets.json");
        if !projects.is_empty() {
            // Crée le fichier avant le chargement, qui recrée un fichier vide s’il est absent.
            create_projects(&path, projects).unwrap();
        }
        let app = test_app(&ctx, dir.path());
        (dir, app, path)
    }

    fn named_project(name: &str) -> Project {
        Project {
            id: 1,
            name: name.to_owned(),
            ..Project::default()
        }
    }

    fn project_with_missions(valuation: f64, mission_valuations: &[f64]) -> Project {
        Project {
            id: 1,
            name: "Projet".to_owned(),
            valuation,
            sub_missions: mission_valuations
                .iter()
                .enumerate()
                .map(|(index, valuation)| SubMission {
                    id: index as u64 + 1,
                    stage: format!("Mission {}", index + 1),
                    valuation: *valuation,
                    hours: 1,
                })
                .collect(),
            ..Project::default()
        }
    }

    fn run_app(
        app: &mut TrackerApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 760.0),
            )),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.update_ui(ctx))
    }

    fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }
    }

    fn find_text_rect(shape: &egui::Shape, needle: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text().contains(needle) => {
                Some(text.visual_bounding_rect())
            }
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| find_text_rect(shape, needle)),
            _ => None,
        }
    }

    fn rendered_text_rect(output: &egui::FullOutput, needle: &str) -> egui::Rect {
        output
            .shapes
            .iter()
            .find_map(|clipped| find_text_rect(&clipped.shape, needle))
            .unwrap_or_else(|| panic!("texte rendu introuvable : {needle}"))
    }

    fn output_contains_text(output: &egui::FullOutput, needle: &str) -> bool {
        output
            .shapes
            .iter()
            .any(|clipped| find_text_rect(&clipped.shape, needle).is_some())
    }

    fn draw_project_editor(app: &mut TrackerApp, ctx: &egui::Context) -> egui::FullOutput {
        // La fenêtre egui a besoin d’une frame pour être positionnée.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.draw_edit_project(ctx)
        });
        ctx.run(egui::RawInput::default(), |ctx| {
            app.draw_edit_project(ctx)
        })
    }

    struct MissionFixture {
        _dir: tempfile::TempDir,
        app: TrackerApp,
        path: PathBuf,
        ctx: egui::Context,
        field: egui::Pos2,
        stage: egui::Pos2,
        title: egui::Pos2,
    }

    impl MissionFixture {
        fn new() -> Self {
            let project = Project {
                id: 1,
                name: "Projet".to_owned(),
                sub_missions: vec![SubMission {
                    id: 2,
                    stage: "Esquisse".to_owned(),
                    valuation: 123.45,
                    hours: 1,
                }],
                ..Project::default()
            };
            let (dir, mut app, path) = setup_app(&[project]);
            let ctx = egui::Context::default();
            app.expanded_project = Some(1);
            let output = run_app(&mut app, &ctx, Vec::new());
            let field = rendered_text_rect(&output, "123.45").center();
            let stage = rendered_text_rect(&output, "Esquisse").center();
            let title = rendered_text_rect(&output, "Projet").center();
            Self {
                _dir: dir,
                app,
                path,
                ctx,
                field,
                stage,
                title,
            }
        }

        fn click(&mut self, pos: egui::Pos2) {
            run_app(
                &mut self.app,
                &self.ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    pointer_button(pos, true),
                ],
            );
            run_app(&mut self.app, &self.ctx, vec![pointer_button(pos, false)]);
            run_app(&mut self.app, &self.ctx, Vec::new());
        }

        fn replace_value(&mut self, value: &str) {
            let events = (0..20)
                .map(|_| key(egui::Key::Backspace))
                .collect::<Vec<_>>();
            run_app(&mut self.app, &self.ctx, events);
            for character in value.chars() {
                run_app(
                    &mut self.app,
                    &self.ctx,
                    vec![egui::Event::Text(character.to_string())],
                );
            }
        }

        fn press(&mut self, key_code: egui::Key) {
            run_app(&mut self.app, &self.ctx, vec![key(key_code)]);
            run_app(&mut self.app, &self.ctx, Vec::new());
        }

        fn saved_valuation(&self) -> f64 {
            read_projects(&self.path).unwrap()[0].sub_missions[0].valuation
        }
    }

    #[test]
    fn missing_file_and_backup_are_recreated_at_startup_but_not_by_add() {
        let (dir, mut app, path) = setup_app(&[]);
        let backup_path = path.with_extension("json.bak");
        assert!(path.exists());
        assert!(!backup_path.exists());
        assert!(app.projects.is_empty());
        assert!(app.refresh_error.is_none());

        app.new_name = "Premier projet".to_owned();
        app.new_valuation = "100,50".to_owned();
        app.add_project_from_inputs();
        assert_eq!(read_projects(&path).unwrap()[0].valuation, 100.50);
        assert!(app.new_name.is_empty() && app.new_valuation.is_empty());

        // Sans fichier ni sauvegarde, la session en cours ne recrée rien à l’ajout.
        fs::remove_file(&path).unwrap();
        fs::remove_file(&backup_path).unwrap();
        app.apply_refresh_result(read_projects(&path));
        assert_eq!(app.projects[0].name, "Premier projet");
        assert!(app.refresh_error.is_some());

        app.new_name = "Second projet".to_owned();
        app.new_valuation = "200".to_owned();
        app.add_project_from_inputs();
        assert!(!path.exists());
        assert_eq!(
            (app.new_name.as_str(), app.new_valuation.as_str()),
            ("Second projet", "200")
        );
        assert!(
            app.message
                .as_ref()
                .is_some_and(|(text, error)| *error && text.contains("introuvable"))
        );

        // Au prochain lancement, le fichier vide est recréé automatiquement.
        let ctx = egui::Context::default();
        let relaunched = test_app(&ctx, dir.path());
        assert!(path.exists());
        assert_eq!(read_projects(&path).unwrap(), []);
        assert!(relaunched.projects.is_empty());
        assert!(relaunched.refresh_error.is_none());
        assert!(!relaunched.restore_available);
    }

    #[test]
    fn invalid_options_are_repaired_with_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("options.json"), br#"{"dark_mode":"invalid"}"#).unwrap();
        let app = test_app(&egui::Context::default(), dir.path());
        assert_eq!(app.data_path, dir.path().join("projets.json"));
        let backups = fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|e| e == "bak"))
            .count();
        assert!(backups >= 1);
    }

    #[test]
    fn invalid_projects_can_be_restored_from_a_valid_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let project = named_project("Projet restauré");
        create_projects(&path.with_extension("json.bak"), std::slice::from_ref(&project)).unwrap();
        fs::write(&path, b"JSON corrompu").unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());

        assert!(app.restore_available);
        app.restore_backup();
        assert!(!app.restore_available && app.refresh_error.is_none());
        assert_eq!(app.projects, [project]);
    }

    #[test]
    fn missing_projects_can_be_restored_from_a_valid_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projets.json");
        let project = named_project("Projet absent restauré");
        create_projects(&path.with_extension("json.bak"), std::slice::from_ref(&project)).unwrap();
        let mut app = test_app(&egui::Context::default(), dir.path());

        assert!(app.first_creation && app.restore_available && app.refresh_error.is_some());
        app.restore_backup();
        assert!(path.exists());
        assert!(!app.restore_available && app.refresh_error.is_none());
        assert_eq!(app.projects, [project]);
    }

    #[test]
    fn refresh_recovery_preserves_an_action_error() {
        let (_dir, mut app, path) = setup_app(&[Project::default()]);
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
    fn periodic_refresh_reads_in_the_background_and_updates_the_overview() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = test_app(&ctx, dir.path());
        let path = dir.path().join("projets.json");
        update_projects(&path, |projects| {
            projects.push(Project {
                id: 1,
                hours: 2,
                ..Project::default()
            });
            Ok(())
        })
        .unwrap();

        app.start_refresh(&ctx);
        let result = app.refresh_receiver.take().unwrap()
            .recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(app.projects.is_empty());
        app.apply_refresh_result(result);
        assert_eq!(app.projects[0].hours, 2);
        assert_eq!(app.overview.totals.hours, 2);
    }

    #[test]
    fn editing_one_field_preserves_an_external_change_to_another() {
        let project = Project {
            id: 1,
            name: "Original".to_owned(),
            valuation: 12.345,
            ..Project::default()
        };
        let mut editor = EditProject::new(&project);
        let (_dir, mut app, path) = setup_app(&[project]);

        update_projects(&path, |p| {
            p[0].valuation = 24.678;
            Ok(())
        })
        .unwrap();
        editor.name = "Nouveau nom".to_owned();
        editor.save(&mut app);
        let saved = read_projects(&path).unwrap();
        assert_eq!((saved[0].name.as_str(), saved[0].valuation), ("Nouveau nom", 24.678));
        assert_eq!(editor.valuation, "24,678");
        assert!(editor.save_error.is_none());

        update_projects(&path, |p| {
            p[0].name = "Nom de l’autre poste".to_owned();
            Ok(())
        })
        .unwrap();
        editor.name = "Nom en cours de saisie".to_owned();
        editor.save(&mut app);
        assert_eq!(read_projects(&path).unwrap()[0].name, "Nom de l’autre poste");
        assert_eq!(editor.name, "Nom en cours de saisie");
        assert!(editor.save_error.as_deref().unwrap().contains("autre poste"));
    }

    #[test]
    fn an_unsaved_comment_can_be_retried_after_a_write_conflict() {
        let project = Project {
            id: 1,
            notes: "Note initiale".to_owned(),
            ..Project::default()
        };
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
        let mut editor = EditProjectNotes::new(&project);
        editor.notes = "Saisie conservée".to_owned();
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

        update_projects(&path, |p| {
            p[0].notes = "Note de l’autre poste".to_owned();
            Ok(())
        })
        .unwrap();
        editor.notes = "Autre saisie locale".to_owned();
        editor.save(&mut app);
        assert!(editor.save_error.as_deref().unwrap().contains("autre poste"));
        assert_eq!(read_projects(&path).unwrap()[0].notes, "Note de l’autre poste");
    }

    #[test]
    fn editing_a_name_can_remove_surrounding_spaces() {
        let project = Project {
            id: 1,
            name: "  Projet  ".to_owned(),
            ..Project::default()
        };
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
        let mut editor = EditProject::new(&project);
        editor.name = "Projet".to_owned();
        editor.save(&mut app);
        assert!(editor.save_error.is_none());
        assert_eq!(read_projects(&path).unwrap()[0].name, "Projet");
    }

    #[test]
    fn project_editor_with_missions_displays_sum_and_saves_only_name() {
        let project = project_with_missions(1_000.0, &[100.0, 200.0]);
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
        app.editing_project = Some(EditProject::new(&project));
        let ctx = egui::Context::default();

        let output = draw_project_editor(&mut app, &ctx);
        assert_eq!(
            parse_euros(&app.editing_project.as_ref().unwrap().valuation),
            Some(300.0)
        );
        assert!(output_contains_text(&output, "Calculée à partir des missions"));

        update_projects(&path, |projects| {
            projects[0].sub_missions[0].valuation = 150.0;
            projects[0].sub_missions[1].valuation = 250.0;
            Ok(())
        })
        .unwrap();
        app.accept_projects(read_projects(&path).unwrap());
        let _ = draw_project_editor(&mut app, &ctx);
        assert_eq!(
            parse_euros(&app.editing_project.as_ref().unwrap().valuation),
            Some(400.0)
        );

        let mut editor = app.editing_project.take().unwrap();
        editor.name = "Nouveau nom".to_owned();
        editor.valuation = "400".to_owned();
        editor.save(&mut app);
        let saved = read_projects(&path).unwrap();
        assert_eq!(saved[0].name, "Nouveau nom");
        assert_eq!(saved[0].valuation, 1_000.0);
        assert_eq!(saved[0].sub_missions[0].valuation, 150.0);
        assert_eq!(saved[0].sub_missions[1].valuation, 250.0);
    }

    #[test]
    fn project_editor_without_missions_keeps_own_valuation_editable() {
        let project = Project {
            id: 1,
            name: "Projet".to_owned(),
            valuation: 125.5,
            ..Project::default()
        };
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
        app.editing_project = Some(EditProject::new(&project));
        let ctx = egui::Context::default();

        let output = draw_project_editor(&mut app, &ctx);
        assert_eq!(
            parse_euros(&app.editing_project.as_ref().unwrap().valuation),
            Some(125.5)
        );
        assert!(!output_contains_text(&output, "Calculée à partir des missions"));

        let mut editor = app.editing_project.take().unwrap();
        editor.valuation = "250".to_owned();
        editor.save(&mut app);
        assert_eq!(read_projects(&path).unwrap()[0].valuation, 250.0);
    }

    #[test]
    fn project_editor_restores_own_valuation_after_last_mission_is_removed() {
        let project = project_with_missions(500.0, &[100.0]);
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
        let mut editor = EditProject::new(&project);
        editor.valuation = "100".to_owned();
        app.editing_project = Some(editor);
        let ctx = egui::Context::default();

        update_projects(&path, |projects| {
            projects[0].valuation = 750.0;
            projects[0].sub_missions.clear();
            Ok(())
        })
        .unwrap();
        app.accept_projects(read_projects(&path).unwrap());
        let _ = draw_project_editor(&mut app, &ctx);

        assert_eq!(
            parse_euros(&app.editing_project.as_ref().unwrap().valuation),
            Some(750.0)
        );
        let mut editor = app.editing_project.take().unwrap();
        editor.valuation = "800".to_owned();
        editor.save(&mut app);
        assert_eq!(read_projects(&path).unwrap()[0].valuation, 800.0);
    }

    #[test]
    fn deletion_requires_a_new_confirmation_after_the_project_changes() {
        let original = named_project("Projet");
        let (_dir, mut app, path) = setup_app(std::slice::from_ref(&original));
        let changed = update_projects(&path, |p| {
            p[0].hours = 3;
            Ok(())
        })
        .unwrap();
        app.remove_project(&original);
        assert_eq!(read_projects(&path).unwrap(), changed);
        assert!(
            app.message
                .as_ref()
                .is_some_and(|(m, e)| *e && m.contains("a changé"))
        );
        app.remove_project(&changed[0]);
        assert!(read_projects(&path).unwrap().is_empty());
    }

    #[test]
    fn a_mission_with_new_hours_cannot_be_removed_by_an_old_confirmation() {
        let mission = SubMission {
            id: 1,
            stage: "Esquisse".to_owned(),
            ..SubMission::default()
        };
        let project = Project {
            id: 1,
            sub_missions: vec![mission.clone()],
            ..Project::default()
        };
        let (_dir, mut app, path) = setup_app(&[project]);
        let changed = update_projects(&path, |p| {
            p[0].sub_missions[0].hours = 3;
            Ok(())
        })
        .unwrap();
        app.remove_mission(1, &mission);
        assert_eq!(read_projects(&path).unwrap(), changed);
        app.remove_mission(1, &changed[0].sub_missions[0]);
        assert!(read_projects(&path).unwrap()[0].sub_missions.is_empty());
    }

    #[test]
    fn mission_valuation_is_saved_on_enter() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");
        assert_eq!(fixture.saved_valuation(), 123.45);
        fixture.press(egui::Key::Enter);

        assert_eq!(fixture.saved_valuation(), 456.0);
        assert!(fixture.app.mission_valuation_draft.is_none());
        let saved = fs::read(&fixture.path).unwrap();
        run_app(&mut fixture.app, &fixture.ctx, Vec::new());
        assert_eq!(fs::read(&fixture.path).unwrap(), saved);
    }

    #[test]
    fn mission_valuation_is_saved_on_tab() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");
        fixture.press(egui::Key::Tab);

        assert_eq!(fixture.saved_valuation(), 456.0);
    }

    #[test]
    fn mission_valuation_is_saved_on_click_elsewhere() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");
        fixture.click(fixture.stage);

        assert_eq!(fixture.saved_valuation(), 456.0);
        assert_eq!(fixture.app.expanded_project, Some(1));
    }

    #[test]
    fn mission_valuation_is_saved_when_panel_closes() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");
        fixture.click(fixture.title);

        assert_eq!(fixture.saved_valuation(), 456.0);
        assert_eq!(fixture.app.expanded_project, None);
    }

    #[test]
    fn mission_valuation_is_saved_when_panel_is_not_drawn() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");

        fixture.app.expanded_project = None;
        run_app(&mut fixture.app, &fixture.ctx, Vec::new());

        assert_eq!(fixture.saved_valuation(), 456.0);
        assert!(fixture.app.mission_valuation_draft.is_none());
    }

    #[test]
    fn mission_valuation_is_saved_on_application_exit() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");

        eframe::App::on_exit(&mut fixture.app, None);

        assert_eq!(fixture.saved_valuation(), 456.0);
        assert!(fixture.app.mission_valuation_draft.is_none());
    }

    #[test]
    fn mission_valuation_is_saved_after_dragging() {
        let mut fixture = MissionFixture::new();
        let start = fixture.field;
        let end = start + egui::vec2(80.0, 0.0);
        run_app(
            &mut fixture.app,
            &fixture.ctx,
            vec![
                egui::Event::PointerMoved(start),
                pointer_button(start, true),
            ],
        );
        run_app(
            &mut fixture.app,
            &fixture.ctx,
            vec![egui::Event::PointerMoved(start + egui::vec2(40.0, 0.0))],
        );
        run_app(
            &mut fixture.app,
            &fixture.ctx,
            vec![egui::Event::PointerMoved(end)],
        );
        assert_eq!(fixture.saved_valuation(), 123.45);
        run_app(
            &mut fixture.app,
            &fixture.ctx,
            vec![pointer_button(end, false)],
        );
        run_app(&mut fixture.app, &fixture.ctx, Vec::new());

        assert!(fixture.saved_valuation() > 123.45);
        assert!(fixture.app.mission_valuation_draft.is_none());
    }

    #[test]
    fn mission_valuation_cannot_be_negative() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("-50");
        fixture.press(egui::Key::Enter);

        assert_eq!(fixture.saved_valuation(), 0.0);
    }

    #[test]
    fn mission_valuation_merge_uses_the_original_amount() {
        let mut fixture = MissionFixture::new();
        fixture.click(fixture.field);
        fixture.replace_value("456");
        update_projects(&fixture.path, |projects| {
            projects[0].sub_missions[0].valuation = 999.0;
            Ok(())
        })
        .unwrap();

        fixture.press(egui::Key::Enter);

        assert_eq!(fixture.saved_valuation(), 999.0);
        assert!(
            fixture
                .app
                .message
                .as_ref()
                .is_some_and(|(message, is_error)| *is_error && message.contains("autre poste"))
        );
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
