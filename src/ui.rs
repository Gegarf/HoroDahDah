mod actions;
mod components;
mod dialogs;
mod editors;
mod header;
mod missions;
mod project_list;

use components::{
    ThemePalette, apply_visuals, install_calibri_font, make_window_icon,
};

use editors::{EditProject, EditProjectNotes, project_file_error};
use missions::{MissionValuationDraft, SUB_MISSION_STAGES};

use crate::data::{
    Project, ProjectOverview, Settings, SubMission, can_restore_projects,
    create_projects, data_file_path, new_sub_mission_id, read_projects, read_settings,
    settings_file_path, write_settings_file,
};
use crate::update::{
    AvailableUpdate, ReleaseAvailability, check_latest_release, download_and_install_update,
};
use eframe::egui;
use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant, SystemTime},
};

const WINDOW_RESTORE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct UiActions {
    add_requested: bool,
    restore_requested: bool,
    project_action: Option<(u64, Option<u64>, i32)>,
    project_click: Option<u64>,
    mission_valuation_draft: Option<MissionValuationDraft>,
    mission_valuation_draft_active: bool,
    finished_mission_valuation_drafts: Vec<MissionValuationDraft>,
    add_sub_mission: Option<(u64, String)>,
    remove_sub_mission: Option<(u64, SubMission)>,
    delete_request: Option<Project>,
    edit_request: Option<EditProject>,
    notes_request: Option<EditProjectNotes>,
    hovered_project: Option<u64>,
    open_options: bool,
    open_about: bool,
    toggle_dark_mode: bool,
    expanded_project_areas: Option<(egui::Rect, egui::Rect)>,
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
    options_refresh_seconds: u64,
    options_open: bool,
    options_message: Option<(String, bool)>,
    about_open: bool,
    update_check_receiver: Option<Receiver<Result<ReleaseAvailability, String>>>,
    update_download_receiver: Option<Receiver<Result<(), String>>>,
    available_update: Option<AvailableUpdate>,
    update_status: Option<String>,
    update_should_exit: bool,
    last_refresh: Instant,
    last_file_modified: Option<SystemTime>,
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
            let repair_message = match repair_result {
                Ok(()) => {
                    new_install = true;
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
        let options_refresh_seconds = settings.refresh_seconds;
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
            options_refresh_seconds,
            options_open: false,
            options_message: None,
            about_open: false,
            update_check_receiver: None,
            update_download_receiver: None,
            available_update: None,
            update_status: None,
            update_should_exit: false,
            last_refresh: Instant::now(),
            last_file_modified: None,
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
        // Vérifie si le fichier a été modifié depuis la dernière lecture.
        if let Ok(metadata) = std::fs::metadata(&self.data_path)
            && let Ok(modified) = metadata.modified()
        {
            if self.last_file_modified == Some(modified) {
                // Fichier inchangé, pas besoin de relire.
                return;
            }
            self.last_file_modified = Some(modified);
        }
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
        if result.is_err() {
            // Après tout échec de lecture, le fichier est relu à l’actualisation suivante,
            // même si sa date de modification ne change pas.
            self.last_file_modified = None;
        }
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
            Some(Ok(Ok(ReleaseAvailability::Available(update)))) => {
                self.update_check_receiver = None;
                self.available_update = Some(update);
                self.update_status = None;
            }
            Some(Ok(Ok(ReleaseAvailability::UpToDate))) => {
                self.update_check_receiver = None;
                self.available_update = None;
                self.update_status = Some("✓ HoroDahDah est à jour.".to_owned());
            }
            Some(Ok(Ok(ReleaseAvailability::Pending(version)))) => {
                self.update_check_receiver = None;
                self.available_update = None;
                self.update_status = Some(format!(
                    "Mise à jour pas encore disponible. Les fichiers de la version {version} sont en cours de publication."
                ));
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
            let refresh_interval = Duration::from_secs(self.settings.refresh_seconds);
            if self.refresh_receiver.is_none()
                && self.last_refresh.elapsed() >= refresh_interval
            {
                self.start_refresh(ctx);
            }
        }

        self.poll_update_check();
        if self.update_should_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let mut actions = UiActions {
            mission_valuation_draft: self.mission_valuation_draft.take(),
            ..UiActions::default()
        };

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
            actions = header::draw_header(ui, self, theme, std::mem::take(&mut actions));

            actions = project_list::draw_project_list(
                ui,
                self,
                theme,
                std::mem::take(&mut actions),
            );
        });
        if actions.restore_requested {
            self.restore_confirmation = true;
        }
        if actions.hovered_project.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if self.hovered_project != actions.hovered_project {
            self.hovered_project = actions.hovered_project;
            ctx.request_repaint();
        }
        let clicked_outside_expanded_project = self.expanded_project.is_some()
            && ctx.input(|input| {
                input.pointer.any_click()
                    && input.pointer.interact_pos().is_some_and(|position| {
                        actions.expanded_project_areas.is_none_or(|(row, panel)| {
                            !row.contains(position) && !panel.contains(position)
                        })
                    })
            });
        if clicked_outside_expanded_project {
            self.expanded_project = None;
        }
        if actions.toggle_dark_mode {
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
        if actions.open_options {
            self.options_sort_descending = self.settings.sort_descending;
            self.options_refresh_seconds = self.settings.refresh_seconds;
            self.options_message = None;
            self.options_open = true;
        }
        if actions.open_about {
            self.about_open = true;
        }
        if actions.add_requested {
            self.add_project_from_inputs();
        }
        if let Some((id, sub_mission_id, change)) = actions.project_action {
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
        self.mission_valuation_draft = actions.mission_valuation_draft;
        for draft in actions.finished_mission_valuation_drafts {
            self.save_mission_valuation_draft(draft);
        }
        if !actions.mission_valuation_draft_active
            && let Some(draft) = self.mission_valuation_draft.take()
        {
            self.save_mission_valuation_draft(draft);
        }
        if let Some((id, stage)) = actions.add_sub_mission {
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
        if let Some(request) = actions.remove_sub_mission {
            self.pending_mission_removal = Some(request);
        }
        if let Some(id) = actions.project_click {
            self.expanded_project = (self.expanded_project != Some(id)).then_some(id);
        }
        if let Some(request) = actions.edit_request {
            self.editing_project = Some(request);
        }
        if let Some(request) = actions.notes_request {
            self.editing_project_notes = Some(request);
        }
        if let Some(request) = actions.delete_request {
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
            let refresh_interval = Duration::from_secs(self.settings.refresh_seconds);
            let wait = refresh_interval.saturating_sub(self.last_refresh.elapsed());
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
        // Enregistre aussi les éditeurs ouverts : leur méthode save ignore
        // les saisies invalides ou inchangées.
        if let Some(mut editor) = self.editing_project.take() {
            editor.save(self);
        }
        if let Some(mut notes) = self.editing_project_notes.take() {
            notes.save(self);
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
mod tests;
