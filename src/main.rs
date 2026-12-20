#![windows_subsystem = "windows"]

use eframe::egui;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::process::Command;
use std::{
    error::Error,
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

// Mission individuelle d'un projet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SubMission {
    stage: String,
    #[serde(default)]
    valuation: f64,
    #[serde(default)]
    hours: u32,
}

// Projet suivi par l'application.
// Les sous-missions prennent le pas sur les compteurs directs du projet lorsqu'elles existent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Project {
    #[serde(default)]
    id: u64,
    name: String,
    valuation: f64,
    hours: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notes: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sub_missions: Vec<SubMission>,
}

#[derive(Debug, Default, PartialEq)]
struct ProjectTotals {
    hours: u32,
    valuation: f64,
    worked_valuation: f64,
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

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    assets: Vec<GitHubReleaseAsset>,
}

#[derive(Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    browser_download_url: String,
}

struct AvailableUpdate {
    version: semver::Version,
    download_url: String,
}

// Préférences enregistrées localement sur le poste de l'utilisateur.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Settings {
    data_path: String,
    refresh_seconds: u64,
    #[serde(default)]
    dark_mode: bool,
    #[serde(default)]
    sort_descending: bool,
    #[serde(default)]
    maximized: bool,
}

impl Default for Settings {
    // Fournit les préférences initiales utilisées lors d’une première ouverture.
    fn default() -> Self {
        Self {
            data_path: "projets.json".to_owned(),
            refresh_seconds: 5,
            dark_mode: false,
            sort_descending: false,
            maximized: false,
        }
    }
}

// Données temporaires utilisées pendant l'édition d'un projet.
struct EditProject {
    id: u64,
    name: String,
    valuation: String,
}

struct EditProjectNotes {
    id: u64,
    project_name: String,
    notes: String,
}

// Etat complet de l'interface et des préférences de l'application.
struct TrackerApp {
    app_icon: egui::TextureHandle,
    projects: Vec<Project>,
    editing_project: Option<EditProject>,
    editing_project_notes: Option<EditProjectNotes>,
    expanded_project: Option<u64>,
    hovered_project: Option<u64>,
    new_sub_mission_stage: String,
    new_name: String,
    new_valuation: String,
    settings: Settings,
    settings_path: PathBuf,
    window_restore_pending: Option<bool>,
    window_restore_requested: bool,
    last_maximized: Option<bool>,
    options_path: String,
    options_refresh: u64,
    options_sort_descending: bool,
    options_path_dirty: bool,
    options_open: bool,
    options_message: Option<(String, bool)>,
    about_open: bool,
    update_check_receiver: Option<Receiver<Result<Option<AvailableUpdate>, String>>>,
    update_download_receiver: Option<Receiver<Result<(), String>>>,
    available_update: Option<AvailableUpdate>,
    update_status: Option<String>,
    update_should_exit: bool,
    last_refresh: Instant,

    frame_count: u32,
    message: Option<(String, bool)>,
    pending_delete: Option<(u64, String)>,
    pending_mission_removal: Option<(u64, String)>,
}

impl TrackerApp {
    // Charge les données et préférences, puis démarre la vérification des mises à jour.
    fn new(app_icon: egui::TextureHandle) -> Self {
        // Recherche d'abord les options du profil Windows, puis celles utilisées par les anciennes versions.
        let settings_path = settings_file_path();
        let legacy_settings_path = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("options.json");
        let stored_settings = fs::read_to_string(&settings_path).or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound && legacy_settings_path != settings_path {
                fs::read_to_string(&legacy_settings_path)
            } else {
                Err(error)
            }
        });
        let (mut settings, mut message) = match stored_settings {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(settings)
                    if valid_refresh(settings.refresh_seconds)
                        && !settings.data_path.trim().is_empty() =>
                {
                    (settings, None)
                }
                Ok(_) => (
                    Settings::default(),
                    Some((
                        "Options invalides : les valeurs par défaut ont été rétablies.".into(),
                        true,
                    )),
                ),
                Err(error) => (
                    Settings::default(),
                    Some((format!("Fichier d’options illisible : {error}"), true)),
                ),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Settings::default(), None),
            Err(error) => (
                Settings::default(),
                Some((format!("Impossible de lire les options : {error}"), true)),
            ),
        };
        let mut projects = Vec::new();
        if message.as_ref().is_none_or(|(_, is_error)| !is_error) {
            match read_projects(Path::new(&settings.data_path)) {
                Ok(loaded) => projects = loaded,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    message = Some((format!("Impossible de lire les projets : {error}"), true))
                }
            }
        }
        if settings.data_path.to_ascii_lowercase().ends_with(".xml") {
            match migrate_legacy_projects(Path::new(&settings.data_path), &projects) {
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
                    message = Some((format!("Migration des projets impossible : {error}"), true))
                }
            }
        }
        let options_path = settings.data_path.clone();
        let options_refresh = settings.refresh_seconds;
        let options_sort_descending = settings.sort_descending;
        let window_restore_pending = Some(settings.maximized);
        let mut app = Self {
            app_icon,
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
            window_restore_pending,
            window_restore_requested: false,
            last_maximized: None,
            options_path,
            options_refresh,
            options_sort_descending,
            options_path_dirty: false,
            options_open: false,
            options_message: None,
            about_open: false,
            update_check_receiver: None,
            update_download_receiver: None,
            available_update: None,
            update_status: None,
            update_should_exit: false,
            last_refresh: Instant::now(),

            frame_count: 0,
            message,
            pending_delete: None,
            pending_mission_removal: None,
        };
        app.check_for_updates();
        app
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

    // Recharge les données depuis le fichier partagé configuré.
    fn refresh_projects(&mut self) {
        match read_projects(Path::new(&self.settings.data_path)) {
            Ok(projects) => {
                self.projects = projects;
                self.last_refresh = Instant::now();
                self.message = None;
            }
            Err(error) => self.show_message(format!("Actualisation impossible : {error}"), true),
        }
    }

    // Enregistre une modification de projet et confirme sa réussite dans l’interface.
    fn update_project(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
        self.update_project_with_feedback(id, change, true);
    }

    // Enregistre une modification immédiate sans ajouter de message de confirmation.
    fn update_project_live(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
        self.update_project_with_feedback(id, change, false);
    }

    // Centralise l’écriture du fichier partagé et la mise à jour de l’état affiché.
    fn update_project_with_feedback(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Project) -> Result<(), String>,
        show_success: bool,
    ) {
        let path = PathBuf::from(&self.settings.data_path);
        // Cette opération lit, modifie puis réécrit intégralement le fichier partagé.
        match update_projects(&path, |projects| {
            let project = projects
                .iter_mut()
                .find(|project| project.id == id)
                .ok_or_else(|| "Ce projet n’existe plus dans le fichier partagé.".to_owned())?;
            change(project)?;
            Ok(())
        }) {
            Ok(projects) => {
                self.projects = projects;
                self.last_refresh = Instant::now();
                if show_success {
                    self.message = Some((
                        "Modification enregistrée dans le fichier partagé.".into(),
                        false,
                    ));
                }
            }
            Err(error) => self.show_message(format!("Modification impossible : {error}"), true),
        }
    }

    // Attribue un identifiant unique et ajoute le projet au fichier partagé.
    fn add_project(&mut self, name: String, valuation: f64) {
        let path = PathBuf::from(&self.settings.data_path);
        let project = Project {
            id: 0,
            name,
            valuation,
            hours: 0,
            notes: String::new(),
            sub_missions: Vec::new(),
        };
        match update_projects(&path, |projects| {
            let id = projects
                .iter()
                .map(|project| project.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or_else(|| "Nombre maximal de projets atteint.".to_owned())?;
            let mut project = project;
            project.id = id;
            projects.push(project);
            Ok(())
        }) {
            Ok(projects) => {
                self.projects = projects;
                self.last_refresh = Instant::now();
                self.show_message("Projet ajouté dans le fichier partagé.", false);
            }
            Err(error) => self.show_message(format!("Ajout impossible : {error}"), true),
        }
    }

    // Supprime le projet du fichier partagé et actualise la liste affichée.
    fn remove_project(&mut self, id: u64) {
        let path = PathBuf::from(&self.settings.data_path);
        match update_projects(&path, |projects| {
            let before = projects.len();
            projects.retain(|project| project.id != id);
            if projects.len() == before {
                return Err("Ce projet n’existe plus dans le fichier partagé.".into());
            }
            Ok(())
        }) {
            Ok(projects) => {
                self.projects = projects;
                self.last_refresh = Instant::now();
                self.show_message("Projet supprimé du fichier partagé.", false);
            }
            Err(error) => self.show_message(format!("Suppression impossible : {error}"), true),
        }
    }

    // Valide le nouveau fichier, migre les anciens XML et sauvegarde les préférences.
    fn apply_options(&mut self) {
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
        let refresh_seconds = self.options_refresh;
        let requested_path = PathBuf::from(data_path);
        let (path, new_projects) = if is_legacy_xml {
            match migrate_legacy_projects(&requested_path, &self.projects) {
                Ok(migrated) => migrated,
                Err(error) => {
                    self.options_message = Some((
                        format!("Chemin inaccessible ou fichier XML invalide : {error}"),
                        true,
                    ));
                    return;
                }
            }
        } else {
            match read_projects(&requested_path) {
                Ok(projects) => (requested_path, projects),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if let Err(error) = write_projects(&requested_path, &self.projects) {
                        self.options_message = Some((
                            format!("Chemin SMB inaccessible ou fichier JSON invalide : {error}"),
                            true,
                        ));
                        return;
                    }
                    (requested_path, self.projects.clone())
                }
                Err(error) => {
                    self.options_message = Some((
                        format!("Chemin SMB inaccessible ou fichier JSON invalide : {error}"),
                        true,
                    ));
                    return;
                }
            }
        };
        let updated_settings = Settings {
            data_path: path.to_string_lossy().into_owned(),
            refresh_seconds,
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
        self.options_path = updated_settings.data_path.clone();
        self.settings = updated_settings;
        self.projects = new_projects;
        self.last_refresh = Instant::now();
        self.options_message = Some(("Modifications enregistrées.".to_owned(), false));
    }

    // Sauvegarde immédiatement les préférences modifiées dans la fenêtre Options.
    fn save_live_options(&mut self) {
        let refresh_seconds = self.options_refresh;
        let updated_settings = Settings {
            data_path: self.settings.data_path.clone(),
            refresh_seconds,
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
        let Some(download_url) = self
            .available_update
            .as_ref()
            .map(|update| update.download_url.clone())
        else {
            return;
        };
        self.update_status = Some("Téléchargement de la mise à jour…".to_owned());
        let (sender, receiver) = mpsc::channel();
        self.update_download_receiver = Some(receiver);
        thread::spawn(move || {
            let result = download_and_install_update(&download_url);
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
                    draw_about_icon(
                        ui.painter(),
                        icon_rect,
                        ACCENT_COLOR,
                    );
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
                            let font_id =
                                ui.style().text_styles[&egui::TextStyle::Body].clone();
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
        let mut project_change = None;
        let mut open = true;
        {
            let Some(project) = self.editing_project.as_mut() else {
                return;
            };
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
                        if name_response.changed() || valuation_response.changed() {
                            if let Some(value) = parse_euros(&project.valuation)
                                && !project.name.trim().is_empty()
                            {
                                project_change =
                                    Some((project.id, project.name.trim().to_owned(), value));
                            } else {
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Saisissez un nom et une valeur valide pour appliquer les changements.",
                                    )
                                    .color(egui::Color32::from_rgb(210, 70, 70)),
                                );
                            }
                        }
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
        }
        if let Some((id, name, valuation)) = project_change {
            self.update_project_live(id, move |project| {
                project.name = name;
                project.valuation = valuation;
                Ok(())
            });
        }
        if !open {
            self.editing_project = None;
        }
    }

    // Affiche l’éditeur de commentaires et enregistre chaque changement.
    fn draw_edit_project_notes(&mut self, ctx: &egui::Context) {
        let mut notes_change = None;
        let mut open = true;
        {
            let Some(notes) = self.editing_project_notes.as_mut() else {
                return;
            };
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
                        let editor_height = (ui.available_height() - 32.0).max(140.0);
                        let response = ui.add_sized(
                            egui::vec2(ui.available_width(), editor_height),
                            egui::TextEdit::multiline(&mut notes.notes)
                                .desired_rows(7)
                                .desired_width(f32::INFINITY)
                                .hint_text("Écrivez vos commentaires ici…"),
                        );
                        if response.changed() {
                            notes_change = Some((notes.id, notes.notes.clone()));
                        }
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(
                                "Les commentaires sont enregistrés automatiquement.",
                            )
                            .size(11.0)
                            .color(egui::Color32::from_gray(145)),
                        );
                    });
                });
        }
        if let Some((id, notes)) = notes_change {
            self.update_project_live(id, move |project| {
                project.notes = notes;
                Ok(())
            });
        }
        if !open {
            self.editing_project_notes = None;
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
            hours: project.hours,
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
            totals.hours += mission.hours;
            totals.valuation += mission.valuation;
            if mission.hours > 0 {
                totals.worked_valuation += mission.valuation;
            }
            totals
        })
}

// Calcule les totaux une fois, puis trie les lignes comme dans l'affichage existant.
fn projects_with_totals(
    projects: &[Project],
    descending: bool,
) -> (ProjectTotals, Vec<(&Project, ProjectTotals)>) {
    let mut totals = ProjectTotals::default();
    let mut sorted = Vec::with_capacity(projects.len());
    for project in projects {
        let project_totals = project_totals(project);
        totals.hours += project_totals.hours;
        totals.valuation += project_totals.valuation;
        totals.worked_valuation += project_totals.worked_valuation;
        sorted.push((project, project_totals));
    }
    sorted.sort_by_cached_key(|(project, _)| alphabetical_key(&project.name));
    if descending {
        sorted.reverse();
    }
    (totals, sorted)
}

// Formate le compteur d’heures avec le singulier ou le pluriel approprié.
fn worked_hours_label(hours: u32) -> String {
    if hours == 1 {
        "1 heure travaillée".to_owned()
    } else {
        format!("{hours} heures travaillées")
    }
}

impl ThemePalette {
    fn for_mode(dark_mode: bool) -> Self {
        if dark_mode {
            DARK_THEME
        } else {
            LIGHT_THEME
        }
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

// Décide si la validation du formulaire doit ajouter le projet.
fn should_add_project(
    valid: bool,
    button_clicked: bool,
    enter_pressed: bool,
    input_focused: bool,
) -> bool {
    valid && (button_clicked || (enter_pressed && input_focused))
}

// Sérialise les préférences locales au format JSON.
fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
    let contents = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, contents).map_err(|error| error.to_string())
}

// Localise les options dans le dossier APPDATA afin qu'elles survivent au lancement depuis un autre dossier.
fn settings_file_path() -> PathBuf {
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

// Indique si le taux est inférieur au seuil d’alerte défini par l’application.
fn is_below_hourly_rate(rate: f64) -> bool {
    rate < LOW_HOURLY_RATE_EUR
}

// Limite la fréquence d’actualisation aux valeurs prises en charge par l’interface.
fn valid_refresh(seconds: u64) -> bool {
    (1..=60).contains(&seconds)
}

// Décode l'ancien format XML et attribue un identifiant aux projets qui en sont dépourvus.
fn parse_xml(contents: &str) -> io::Result<Vec<Project>> {
    let store: LegacyProjectStore = quick_xml::de::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(store
        .projects
        .into_iter()
        .enumerate()
        .map(|(index, project)| Project {
            id: if project.id == 0 {
                index as u64 + 1
            } else {
                project.id
            },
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
        .collect())
}

// Lit et décode le fichier JSON ou, temporairement, l'ancien format XML.
fn read_projects(path: &Path) -> io::Result<Vec<Project>> {
    let contents = fs::read_to_string(path)?;
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    {
        parse_xml(&contents)
    } else {
        serde_json::from_str(&contents)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

// Sérialise les projets au format JSON partagé.
fn write_projects(path: &Path, projects: &[Project]) -> io::Result<()> {
    let contents = serde_json::to_string_pretty(projects)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, format!("{contents}\n"))
}

// Convertit un ancien XML vers son fichier JSON voisin sans écraser un JSON existant.
fn migrate_legacy_projects(
    path: &Path,
    fallback_projects: &[Project],
) -> io::Result<(PathBuf, Vec<Project>)> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "le fichier source doit avoir l’extension .xml",
        ));
    }
    let json_path = path.with_extension("json");
    if json_path.exists() {
        return Ok((json_path.clone(), read_projects(&json_path)?));
    }
    let projects = match read_projects(path) {
        Ok(projects) => projects,
        Err(error) if error.kind() == io::ErrorKind::NotFound => fallback_projects.to_vec(),
        Err(error) => return Err(error),
    };
    write_projects(&json_path, &projects)?;
    Ok((json_path, projects))
}

// Ouvre le fichier partagé, applique une modification en mémoire puis sauvegarde le JSON.
fn update_projects(
    path: &Path,
    update: impl FnOnce(&mut Vec<Project>) -> Result<(), String>,
) -> Result<Vec<Project>, Box<dyn Error>> {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "le fichier XML doit être migré avant toute modification",
        )
        .into());
    }
    let mut projects = match read_projects(path) {
        Ok(projects) => projects,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    update(&mut projects).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_projects(path, &projects)?;
    Ok(projects)
}

impl eframe::App for TrackerApp {
    // Traite les entrées, dessine l’interface et applique les actions de la frame.
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Une frame représente un rendu de l'interface.
        // Les actions sont collectées pendant le rendu puis appliquées ensuite au modèle.
        self.frame_count += 1;
        self.sync_maximized_state(ctx);
        let theme = ThemePalette::for_mode(self.settings.dark_mode);

        if !self.options_open
            && self.last_refresh.elapsed() >= Duration::from_secs(self.settings.refresh_seconds)
        {
            self.refresh_projects();
        }

        let enter_pressed = ctx.input(|input| input.key_pressed(egui::Key::Enter));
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
        let mut remove_sub_mission: Option<(u64, String)> = None;
        let mut delete_request: Option<(u64, String)> = None;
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
            let (totals, sorted_projects) =
                projects_with_totals(&self.projects, self.settings.sort_descending);
            let average_rate =
                (totals.hours > 0).then(|| totals.worked_valuation / f64::from(totals.hours));
            let rate = average_rate.map(format_rate).unwrap_or_else(|| "—".to_owned());
            let rate_is_low = average_rate.is_some_and(is_below_hourly_rate);
            ui.columns(3, |columns| {
                summary_card(&mut columns[0], "TAUX HORAIRE MOYEN", &rate, "Valeur travaillée ÷ heures", rate_is_low);
                summary_card(&mut columns[1], "HEURES TRAVAILLÉES", &format!("{} h", totals.hours), "Tous les projets", false);
                summary_card(&mut columns[2], "PROJETS", &self.projects.len().to_string(), &format!("Valeur : {} €", format_number(totals.valuation)), false);
            });
            ui.add_space(15.0);

        egui::Frame::group(ui.style())
            .fill(theme.surface_fill)
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width()); // <--- Force le cadre à prendre toute la largeur

                ui.label(egui::RichText::new("AJOUTER UN PROJET").size(11.0).strong().color(ACCENT_COLOR));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Nom");
                    let name_response = ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("000_Projet").desired_width(240.0));
                    ui.label("Valeur (€)");
                    let value_response = ui.add(egui::TextEdit::singleline(&mut self.new_valuation).hint_text("1000").desired_width(100.0));

                    let valid = !self.new_name.trim().is_empty() && parse_euros(&self.new_valuation).is_some();
                    let add_clicked = ui.add_enabled(valid, egui::Button::new(" Ajouter ").fill(ACCENT_COLOR)).clicked();
                    if should_add_project(valid, add_clicked, enter_pressed, name_response.has_focus() || value_response.has_focus()) {
                        add_requested = true;
                    }
                });
            });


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
                for (project, project_totals) in &sorted_projects {
                    let has_sub_missions = !project.sub_missions.is_empty();
                    let hours = project_totals.hours;
                    let valuation = project_totals.valuation;
                    let hourly_rate = (hours > 0).then(|| valuation / f64::from(hours));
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
                                    delete_request = Some((project.id, project.name.clone()));
                                }
                                let edit = icon_action_button(ui, "Modifier le projet", 34.0);
                                draw_edit_icon(
                                    ui.painter(),
                                    edit.rect,
                                    theme.foreground,
                                    ui.visuals().widgets.inactive.bg_fill,
                                );
                                if edit.clicked() {
                                    edit_request = Some(EditProject {
                                        id: project.id,
                                        name: project.name.clone(),
                                        valuation: format_number(project.valuation),
                                    });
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
                                    notes_request = Some(EditProjectNotes {
                                        id: project.id,
                                        project_name: project.name.clone(),
                                        notes: project.notes.clone(),
                                    });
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
                                                ui.label(worked_hours_label(mission.hours));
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
                                                    remove_sub_mission = Some((project.id, mission.stage.clone()));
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
            self.options_refresh = self.settings.refresh_seconds;
            self.options_sort_descending = self.settings.sort_descending;
            self.options_path_dirty = false;
            self.options_message = None;
            self.options_open = true;
        }
        if open_about {
            self.about_open = true;
        }
        if add_requested && let Some(value) = parse_euros(&self.new_valuation) {
            let name = self.new_name.trim().to_owned();
            self.add_project(name, value);
            self.new_name.clear();
            self.new_valuation.clear();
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
        if let Some((id, name)) = self.pending_delete.clone() {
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
                        ui.label(format!("Le projet « {name} » et ses missions seront supprimés."));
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
                self.pending_delete = None;
                self.remove_project(id);
            } else if !open {
                self.pending_delete = None;
            }
        }
        if let Some((project_id, stage)) = self.pending_mission_removal.clone() {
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
                        ui.label(format!("Retirer la mission « {stage} » de ce projet ?"));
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
                self.pending_mission_removal = None;
                self.update_project(project_id, move |project| {
                    project
                        .sub_missions
                        .retain(|mission| mission.stage != stage);
                    Ok(())
                });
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
        if !self.options_open {
            let wait = Duration::from_secs(self.settings.refresh_seconds)
                .saturating_sub(self.last_refresh.elapsed());
            ctx.request_repaint_after(wait);
        }
    }
}

impl TrackerApp {
    // Affiche les préférences et applique les changements demandés par l’utilisateur.
    fn draw_options(&mut self, ctx: &egui::Context) {
        let mut open = self.options_open;
        let mut apply_path = false;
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
                    }
                    let enter_pressed = path_response.has_focus()
                        && ctx.input(|input| input.key_pressed(egui::Key::Enter));
                    if self.options_path_dirty && (path_response.lost_focus() || enter_pressed) {
                        self.options_path_dirty = false;
                        apply_path = true;
                    }
                    ui.label(egui::RichText::new("Le chemin est appliqué lorsque vous quittez ce champ.").size(10.0).color(egui::Color32::from_gray(145)));
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);
                    popup_section(ui, "ACTUALISATION AUTOMATIQUE");
                    ui.horizontal(|ui| {
                        ui.label("Toutes les");
                        ui.label(
                            egui::RichText::new(format!("{} secondes", self.options_refresh))
                                .strong()
                                .color(ACCENT_COLOR),
                        );
                        ui.label("— réglable de 1 à 60 secondes");
                    });
                    let refresh_response = ui
                        .scope(|ui| {
                            ui.spacing_mut().slider_width = ui.available_width();
                            ui.add(
                                egui::Slider::new(&mut self.options_refresh, 1..=60)
                                    .show_value(false)
                                    .step_by(1.0),
                            )
                        })
                        .inner;
                    if refresh_response.changed() {
                        save_live_options = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("1 s").size(10.0).color(egui::Color32::from_gray(150)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("60 s").size(10.0).color(egui::Color32::from_gray(150)));
                        });
                    });
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);
                    popup_section(ui, "ORDRE DES PROJETS");
                    ui.horizontal(|ui| {
                        let ascending = ui.radio_value(&mut self.options_sort_descending, false, "Ascendant (A à Z)");
                        let descending = ui.radio_value(&mut self.options_sort_descending, true, "Descendant (Z à A)");
                        if ascending.changed() || descending.changed() {
                            save_live_options = true;
                        }
                    });
                    if let Some((message, is_error)) = &self.options_message {
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(message).color(if *is_error {
                                egui::Color32::from_rgb(238, 154, 137)
                            } else {
                                egui::Color32::from_rgb(150, 203, 169)
                            }),
                        );
                    }
                });
            });
        if save_live_options {
            self.save_live_options();
        }
        if apply_path {
            self.apply_options();
        }
        self.options_open = open && self.options_open;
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

// Compare la dernière version publiée sur GitHub à la version installée.
fn check_latest_release() -> Result<Option<AvailableUpdate>, String> {
    let release = reqwest::blocking::Client::builder()
        .user_agent(concat!("HoroDahDah/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| error.to_string())?
        .get("https://api.github.com/repos/Gegarf/HoroDahDah/releases/latest")
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<GitHubRelease>())
        .map_err(|error| error.to_string())?;
    let latest = semver::Version::parse(release.tag_name.trim_start_matches('v'))
        .map_err(|error| format!("version publiée invalide : {error}"))?;
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("la version définie dans Cargo.toml doit être valide");
    if latest <= current {
        return Ok(None);
    }
    let download_url = release
        .assets
        .into_iter()
        .find(|asset| asset.name == "HoroDahDah.exe")
        .map(|asset| asset.browser_download_url)
        .ok_or_else(|| {
            "le fichier HoroDahDah.exe est absent de la dernière publication".to_owned()
        })?;
    Ok(Some(AvailableUpdate {
        version: latest,
        download_url,
    }))
}

#[cfg(windows)]
// Télécharge l’exécutable et planifie son remplacement au redémarrage.
fn download_and_install_update(url: &str) -> Result<(), String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;

    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let executable_name = executable
        .file_name()
        .ok_or_else(|| "nom de l’exécutable introuvable".to_owned())?
        .to_string_lossy();
    let parent = executable
        .parent()
        .ok_or_else(|| "dossier de l’exécutable introuvable".to_owned())?;
    let process_id = std::process::id();
    let downloaded = parent.join(format!("{executable_name}.download-{process_id}"));
    let updater = parent.join(format!("{executable_name}.update-{process_id}.ps1"));
    let response = reqwest::blocking::Client::builder()
        .user_agent(concat!("HoroDahDah/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| error.to_string())?
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    let mut file = fs::File::create(&downloaded).map_err(|error| error.to_string())?;
    let mut response = response;
    io::copy(&mut response, &mut file).map_err(|error| {
        let _ = fs::remove_file(&downloaded);
        error.to_string()
    })?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    let mut signature = [0; 2];
    fs::File::open(&downloaded)
        .and_then(|mut file| file.read_exact(&mut signature))
        .map_err(|error| error.to_string())?;
    if signature != *b"MZ" {
        let _ = fs::remove_file(&downloaded);
        return Err("le fichier téléchargé n’est pas un exécutable Windows valide".to_owned());
    }

    let script = r#"
param([int]$processId, [string]$downloadedPath, [string]$targetPath)
$ErrorActionPreference = 'Stop'
try {
    Wait-Process -Id $processId -ErrorAction SilentlyContinue
    Move-Item -LiteralPath $downloadedPath -Destination $targetPath -Force
    Start-Process -FilePath $targetPath
    Remove-Item -LiteralPath $PSCommandPath -Force
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'HoroDahDah - mise à jour') | Out-Null
}
"#;
    fs::write(&updater, script).map_err(|error| error.to_string())?;
    let spawn_result = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&updater)
        .arg(process_id.to_string())
        .arg(&downloaded)
        .arg(&executable)
        .creation_flags(0x08000000)
        .spawn();
    if let Err(error) = spawn_result {
        let _ = fs::remove_file(&downloaded);
        let _ = fs::remove_file(&updater);
        return Err(error.to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
// Signale clairement que l’installation automatique n’est pas prise en charge.
fn download_and_install_update(_url: &str) -> Result<(), String> {
    Err("l’installation automatique est disponible uniquement sous Windows".to_owned())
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

    #[test]
    // Vérifie que l’intervalle d’actualisation reste dans les limites autorisées.
    fn refresh_interval_is_limited_to_one_through_sixty_seconds() {
        assert!(valid_refresh(1));
        assert!(valid_refresh(60));
        assert!(!valid_refresh(0));
        assert!(!valid_refresh(61));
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
        let (totals, sorted_projects) = projects_with_totals(&projects, false);
        assert_eq!(
            totals,
            ProjectTotals {
                hours: 3,
                valuation: 350.0,
                worked_valuation: 150.0,
            }
        );
        assert_eq!(
            sorted_projects
                .iter()
                .map(|(project, _)| project.name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "Zulu"]
        );
        let (_, descending_projects) = projects_with_totals(&projects, true);
        assert_eq!(
            descending_projects
                .iter()
                .map(|(project, _)| project.name.as_str())
                .collect::<Vec<_>>(),
            ["Zulu", "Alpha"]
        );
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

        write_projects(&path, &projects).unwrap();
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

        let (migrated_path, projects) = migrate_legacy_projects(&xml_path, &[]).unwrap();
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
        let (_, existing_projects) = migrate_legacy_projects(&xml_path, &[]).unwrap();
        assert_eq!(existing_projects, projects);

        fs::remove_dir_all(base).unwrap();
    }
}

// Configure la fenêtre native, installe la police et lance l'application egui.
fn main() -> eframe::Result<()> {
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
