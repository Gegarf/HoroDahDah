#![windows_subsystem = "windows"]

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
// Les noms d'attributs alternatifs assurent la compatibilité avec les anciens fichiers JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SubMission {
    #[serde(rename = "etape", alias = "stage")]
    stage: String,
    #[serde(rename = "description", alias = "mission")]
    description: String,
    #[serde(default, rename = "valorisation", alias = "valuation")]
    valuation: f64,
    #[serde(default, rename = "heures", alias = "hours")]
    hours: u32,
}

// Projet suivi par l'application.
// Les sous-missions prennent le pas sur les compteurs directs du projet lorsqu'elles existent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Project {
    #[serde(default)]
    id: u64,
    #[serde(rename = "nom", alias = "name")]
    name: String,
    #[serde(rename = "valorisation", alias = "valuation")]
    valuation: f64,
    #[serde(rename = "heures", alias = "hours")]
    hours: u32,
    #[serde(
        default,
        rename = "sous_missions",
        alias = "sub_missions",
        skip_serializing_if = "Vec::is_empty"
    )]
    sub_missions: Vec<SubMission>,
}

// Conteneur XML racine attendu lors de la lecture du fichier partagé.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename = "projets")]
struct ProjectStore {
    #[serde(rename = "projet", default)]
    projects: Vec<Project>,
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            data_path: "projets.xml".to_owned(),
            refresh_seconds: 30,
            dark_mode: false,
            sort_descending: false,
        }
    }
}

// Données temporaires utilisées pendant l'édition d'un projet.
struct EditProject {
    id: u64,
    name: String,
    valuation: String,
}

// Etat complet de l'interface et des préférences de l'application.
struct TrackerApp {
    projects: Vec<Project>,
    editing_project: Option<EditProject>,
    expanded_project: Option<u64>,
    new_sub_mission_stage: String,
    new_name: String,
    new_valuation: String,
    settings: Settings,
    settings_path: PathBuf,
    options_path: String,
    options_refresh: String,
    options_sort_descending: bool,
    options_open: bool,
    last_refresh: Instant,

    frame_count: u32,
    message: Option<(String, bool)>,
    pending_delete: Option<(u64, String)>,
    pending_mission_removal: Option<(u64, String)>,
}

impl TrackerApp {
    fn new() -> Self {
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
        let (settings, mut message) = match stored_settings {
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
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match import_legacy_projects(&settings.data_path) {
                        Ok(Some(loaded)) => projects = loaded,
                        Ok(None) => {}
                        Err(error) => {
                            message =
                                Some((format!("Impossible de lire les données : {error}"), true))
                        }
                    }
                }
                Err(error) => {
                    message = Some((format!("Impossible de lire le fichier XML : {error}"), true))
                }
            }
        }
        let options_path = settings.data_path.clone();
        let options_refresh = settings.refresh_seconds.to_string();
        let options_sort_descending = settings.sort_descending;
        Self {
            projects,
            editing_project: None,
            expanded_project: None,
            new_sub_mission_stage: SUB_MISSION_STAGES[0].to_owned(),
            new_name: String::new(),
            new_valuation: String::new(),
            settings,
            settings_path,
            options_path,
            options_refresh,
            options_sort_descending,
            options_open: false,
            last_refresh: Instant::now(),

            frame_count: 0,
            message,
            pending_delete: None,
            pending_mission_removal: None,
        }
    }

    fn show_message(&mut self, text: impl Into<String>, is_error: bool) {
        self.message = Some((text.into(), is_error));
    }

    // Enregistre les options sur le poste courant.
    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        write_settings_file(&self.settings_path, settings)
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

    fn update_project(&mut self, id: u64, change: impl FnOnce(&mut Project) -> Result<(), String>) {
        let path = PathBuf::from(&self.settings.data_path);
        // Cette opération lit, modifie puis réécrit intégralement le fichier XML partagé.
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
                self.message = Some((
                    "Modification enregistrée dans le fichier partagé.".into(),
                    false,
                ));
            }
            Err(error) => self.show_message(format!("Modification impossible : {error}"), true),
        }
    }

    fn add_project(&mut self, name: String, valuation: f64) {
        let path = PathBuf::from(&self.settings.data_path);
        let project = Project {
            id: 0,
            name,
            valuation,
            hours: 0,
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

    fn apply_options(&mut self) {
        let data_path = self.options_path.trim();
        if data_path.is_empty() || !data_path.to_ascii_lowercase().ends_with(".xml") {
            self.show_message(
                "Indiquez le chemin complet d’un fichier qui se termine par .xml.",
                true,
            );
            return;
        }
        let refresh_seconds = match self.options_refresh.trim().parse::<u64>() {
            Ok(seconds) if valid_refresh(seconds) => seconds,
            _ => {
                self.show_message(
                    "La fréquence doit être un nombre de secondes entre 5 et 3600.",
                    true,
                );
                return;
            }
        };
        let path = PathBuf::from(data_path);
        let new_projects = match read_projects(&path) {
            Ok(projects) => projects,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Err(error) = write_projects(&path, &self.projects) {
                    self.show_message(
                        format!("Chemin SMB inaccessible ou fichier XML invalide : {error}"),
                        true,
                    );
                    return;
                }
                self.projects.clone()
            }
            Err(error) => {
                self.show_message(
                    format!("Chemin SMB inaccessible ou fichier XML invalide : {error}"),
                    true,
                );
                return;
            }
        };
        let updated_settings = Settings {
            data_path: data_path.to_owned(),
            refresh_seconds,
            dark_mode: self.settings.dark_mode,
            sort_descending: self.options_sort_descending,
        };
        if let Err(error) = self.save_settings(&updated_settings) {
            self.show_message(
                format!("Impossible d’enregistrer les options : {error}"),
                true,
            );
            return;
        }
        self.settings = updated_settings;
        self.projects = new_projects;
        self.last_refresh = Instant::now();
        self.options_open = false;
        self.show_message("Options enregistrées", false);
    }
}

fn alphabetical_key(name: &str) -> String {
    // Normalise les accents afin d'obtenir un classement alphabétique lisible en français.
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

fn tracked_hours(project: &Project) -> u32 {
    // Les missions deviennent la source d'heure dès que le projet en contient une.
    if project.sub_missions.is_empty() {
        project.hours
    } else {
        project
            .sub_missions
            .iter()
            .map(|mission| mission.hours)
            .sum()
    }
}

fn tracked_valuation(project: &Project) -> f64 {
    if project.sub_missions.is_empty() {
        project.valuation
    } else {
        project
            .sub_missions
            .iter()
            .map(|mission| mission.valuation)
            .sum()
    }
}

fn worked_valuation(project: &Project) -> f64 {
    // Ne comptabilise que les missions ou projets dont le compteur d'heures est supérieur à zéro.
    if project.sub_missions.is_empty() {
        if project.hours > 0 {
            project.valuation
        } else {
            0.0
        }
    } else {
        project
            .sub_missions
            .iter()
            .filter(|mission| mission.hours > 0)
            .map(|mission| mission.valuation)
            .sum()
    }
}

fn projects_sorted(projects: &[Project], descending: bool) -> Vec<&Project> {
    let mut sorted: Vec<_> = projects.iter().collect();
    sorted.sort_by_cached_key(|project| alphabetical_key(&project.name));
    if descending {
        sorted.reverse();
    }
    sorted
}

fn worked_hours_label(hours: u32) -> String {
    if hours == 1 {
        "1 heure travaillée".to_owned()
    } else {
        format!("{hours} heures travaillées")
    }
}

fn draw_hourly_rate_value(ui: &mut egui::Ui, hourly_rate: Option<f64>, dark_mode: bool) {
    // Affiche le taux dans un badge coloré selon le thème et le seuil d'alerte.
    let rate_is_low = hourly_rate.is_some_and(is_below_hourly_rate);
    let rate_text = hourly_rate
        .map(format_rate)
        .unwrap_or_else(|| "—".to_owned());
    let (badge_bg, badge_fg) = if rate_is_low {
        if dark_mode {
            (
                egui::Color32::from_rgb(70, 35, 35),
                egui::Color32::from_rgb(255, 140, 140),
            )
        } else {
            (
                egui::Color32::from_rgb(255, 230, 230),
                egui::Color32::from_rgb(210, 40, 40),
            )
        }
    } else if hourly_rate.is_some() {
        if dark_mode {
            (
                egui::Color32::from_rgb(34, 52, 42),
                egui::Color32::from_rgb(140, 230, 170),
            )
        } else {
            (
                egui::Color32::from_rgb(230, 246, 236),
                egui::Color32::from_rgb(24, 128, 56),
            )
        }
    } else if dark_mode {
        (
            egui::Color32::from_rgb(45, 45, 50),
            egui::Color32::from_gray(160),
        )
    } else {
        (
            egui::Color32::from_rgb(240, 238, 235),
            egui::Color32::from_gray(120),
        )
    };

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

fn draw_project_hourly_rate(ui: &mut egui::Ui, hourly_rate: Option<f64>, dark_mode: bool) {
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new("TAUX HORAIRE")
                .size(9.0)
                .strong()
                .color(egui::Color32::from_gray(145)),
        );
        draw_hourly_rate_value(ui, hourly_rate, dark_mode);
    });
}

fn surface_color(dark_mode: bool) -> egui::Color32 {
    if dark_mode {
        egui::Color32::from_rgb(39, 39, 45)
    } else {
        egui::Color32::from_rgb(250, 245, 239)
    }
}

fn foreground_color(dark_mode: bool) -> egui::Color32 {
    if dark_mode {
        egui::Color32::from_rgb(240, 235, 226)
    } else {
        egui::Color32::from_rgb(35, 31, 27)
    }
}

fn apply_visuals(ctx: &egui::Context, dark_mode: bool) {
    // Configure les couleurs et arrondis communs à toute l'interface.
    let mut visuals = if dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = if dark_mode {
        egui::Color32::from_rgb(27, 27, 32)
    } else {
        egui::Color32::from_rgb(249, 237, 230)
    };
    visuals.window_fill = surface_color(dark_mode);
    visuals.override_text_color = Some(foreground_color(dark_mode));
    let rounding = egui::Rounding::same(12.0);
    visuals.window_rounding = rounding;
    visuals.menu_rounding = rounding;
    visuals.widgets.noninteractive.rounding = rounding;
    visuals.widgets.inactive.rounding = rounding;
    visuals.widgets.hovered.rounding = rounding;
    visuals.widgets.active.rounding = rounding;
    ctx.set_visuals(visuals);
}

fn install_calibri_font(ctx: &egui::Context) {
    // Charge Calibri sur Windows; en cas d'échec, egui conserve sa police intégrée.
    let windows_dir = std::env::var_os("WINDIR").map(PathBuf::from);
    let font_path = windows_dir
        .map(|path| path.join("Fonts").join("calibri.ttf"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts\calibri.ttf"));
    let Ok(font_bytes) = fs::read(font_path) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "calibri".to_owned(),
        egui::FontData::from_owned(font_bytes).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "calibri".to_owned());
    ctx.set_fonts(fonts);
}

fn draw_clock_icon(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let gold = egui::Color32::from_rgb(183, 146, 0);
    painter.circle_filled(center, 18.0, gold);
    painter.circle_stroke(
        center,
        12.0,
        egui::Stroke::new(1.8_f32, egui::Color32::WHITE),
    );
    painter.line_segment(
        [center, center + egui::vec2(0.0, -7.0)],
        egui::Stroke::new(2.0_f32, egui::Color32::WHITE),
    );
    painter.line_segment(
        [center, center + egui::vec2(6.0, 3.0)],
        egui::Stroke::new(2.0_f32, egui::Color32::WHITE),
    );
}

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

fn point_segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    let t = (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0);
    ((px - (ax + t * dx)).powi(2) + (py - (ay + t * dy)).powi(2)).sqrt()
}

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

fn is_below_hourly_rate(rate: f64) -> bool {
    rate < LOW_HOURLY_RATE_EUR
}

fn valid_refresh(seconds: u64) -> bool {
    (5..=3600).contains(&seconds)
}

// Décode le fichier XML partagé et attribue un identifiant aux anciens projets sans identifiant.
fn parse_xml(contents: &str) -> io::Result<Vec<Project>> {
    let mut store: ProjectStore = quick_xml::de::from_str(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    for (index, project) in store.projects.iter_mut().enumerate() {
        if project.id == 0 {
            project.id = index as u64 + 1;
        }
    }
    Ok(store.projects)
}

fn read_projects(path: &Path) -> io::Result<Vec<Project>> {
    parse_xml(&fs::read_to_string(path)?)
}

fn write_projects(path: &Path, projects: &[Project]) -> io::Result<()> {
    let contents = quick_xml::se::to_string(&ProjectStore {
        projects: projects.to_vec(),
    })
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{contents}\n");
    fs::write(path, xml)
}

// Ouvre le fichier partagé, applique une modification atomique en mémoire puis sauvegarde le XML.
fn update_projects(
    path: &Path,
    update: impl FnOnce(&mut Vec<Project>) -> Result<(), String>,
) -> Result<Vec<Project>, Box<dyn Error>> {
    let mut projects = match read_projects(path) {
        Ok(projects) => projects,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    update(&mut projects).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_projects(path, &projects)?;
    Ok(projects)
}

// Migre l'ancien fichier JSON local vers le nouveau format XML lorsqu'aucun XML n'existe encore.
fn import_legacy_projects(configured_path: &str) -> io::Result<Option<Vec<Project>>> {
    if configured_path != "projets.xml" {
        return Ok(None);
    }
    let legacy_path = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("projets.json");
    let contents = match fs::read_to_string(legacy_path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut projects: Vec<Project> = serde_json::from_str(&contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    for (index, project) in projects.iter_mut().enumerate() {
        if project.id == 0 {
            project.id = index as u64 + 1;
        }
    }
    write_projects(Path::new(configured_path), &projects)?;
    Ok(Some(projects))
}

impl eframe::App for TrackerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Une frame représente un rendu de l'interface.
        // Les actions sont collectées pendant le rendu puis appliquées ensuite au modèle.
        self.frame_count += 1;

        if !self.options_open
            && self.last_refresh.elapsed() >= Duration::from_secs(self.settings.refresh_seconds)
        {
            self.refresh_projects();
        }

        let enter_pressed = ctx.input(|input| input.key_pressed(egui::Key::Enter));
        let mut add_requested = false;
        let mut project_action: Option<(u64, Option<String>, i32)> = None;
        let mut project_click: Option<u64> = None;
        let mut valuation_change: Option<(u64, String, f64)> = None;
        let mut add_sub_mission: Option<(u64, String)> = None;
        let mut remove_sub_mission: Option<(u64, String)> = None;
        let mut delete_request: Option<(u64, String)> = None;
        let mut edit_request: Option<EditProject> = None;
        let mut open_options = false;
        let mut toggle_dark_mode = false;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.horizontal(|ui| {
                    draw_clock_icon(ui);
                    ui.heading(egui::RichText::new("HoroDahDah").size(29.0).strong());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(" Options ").clicked() { open_options = true; }
                    if ui.button(" Actualiser ").clicked() { self.refresh_projects(); }
                    let theme_label = if self.settings.dark_mode { " 🌞 " } else { " 🌙 "  };




                    if ui.button(theme_label).clicked() { toggle_dark_mode = true; }
                });
            });
            ui.add_space(14.0);
            let total_hours: u32 = self.projects.iter().map(tracked_hours).sum();
            let worked_value: f64 = self.projects.iter().map(worked_valuation).sum();
            let average_rate = (total_hours > 0).then(|| worked_value / f64::from(total_hours));
            let rate = average_rate.map(format_rate).unwrap_or_else(|| "—".to_owned());
            let rate_is_low = average_rate.is_some_and(is_below_hourly_rate);
            ui.columns(3, |columns| {
                summary_card(&mut columns[0], "TAUX HORAIRE MOYEN", &rate, "Valeur travaillée ÷ heures", rate_is_low);
                summary_card(&mut columns[1], "HEURES TRAVAILLÉES", &format!("{total_hours} h"), "Tous les projets", false);
                let total_value: f64 = self.projects.iter().map(tracked_valuation).sum();
                summary_card(&mut columns[2], "PROJETS", &self.projects.len().to_string(), &format!("Valeur : {} €", format_number(total_value)), false);
            });
            ui.add_space(15.0);

        egui::Frame::group(ui.style())
            .fill(surface_color(self.settings.dark_mode))
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width()); // <--- Force le cadre à prendre toute la largeur

                ui.label(egui::RichText::new("AJOUTER UN PROJET").size(11.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Nom");
                    let name_response = ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("000_Projet").desired_width(240.0));
                    ui.label("Valeur (€)");
                    let value_response = ui.add(egui::TextEdit::singleline(&mut self.new_valuation).hint_text("1000").desired_width(100.0));

                    let valid = !self.new_name.trim().is_empty() && parse_euros(&self.new_valuation).is_some();
                    let add_clicked = ui.add_enabled(valid, egui::Button::new(" Ajouter ").fill(egui::Color32::from_rgb(183, 146, 0))).clicked();
                    if should_add_project(valid, add_clicked, enter_pressed, name_response.has_focus() || value_response.has_focus()) {
                        add_requested = true;
                    }
                });
            });


            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("PROJETS EN COURS").size(11.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(self.settings.data_path.clone()).size(10.0).color(egui::Color32::from_gray(145)));
                });
            });
            ui.add_space(5.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.projects.is_empty() {
                    egui::Frame::group(ui.style()).fill(surface_color(self.settings.dark_mode)).inner_margin(egui::Margin::same(22.0)).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("Votre espace est prêt").size(18.0).strong());
                            ui.label(egui::RichText::new("Ajoutez un projet, ou choisissez le fichier XML du NAS dans Options.").color(egui::Color32::from_gray(165)));
                        });
                    });
                }
                for project in projects_sorted(&self.projects, self.settings.sort_descending) {
                    let has_sub_missions = !project.sub_missions.is_empty();
                    let hours = tracked_hours(project);
                    let valuation = tracked_valuation(project);
                    let hourly_rate = (hours > 0).then(|| valuation / f64::from(hours));
                    egui::Frame::group(ui.style()).fill(surface_color(self.settings.dark_mode)).inner_margin(egui::Margin::same(11.0)).show(ui, |ui| {
                        ui.set_min_height(58.0);
                        ui.set_max_height(58.0);
                        ui.columns(4, |columns| {
                            columns[0].vertical(|ui| {
                                ui.add_space(4.0);


                            // --- Titre du projet avec flèche vectorielle dynamique ---
                            let display_text = format!("      {}", project.name);
                            let project_title = ui.add(
                                egui::Label::new(egui::RichText::new(display_text).size(16.0).strong())
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            );

                            let rect = project_title.rect;
                            let arrow_center = egui::pos2(rect.min.x + 10.0, rect.center().y);

                            // Utilisation du champ correct de votre TrackerApp
                            let is_open = self.expanded_project == Some(project.id);

                            let triangle_points = if is_open {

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
                                ui.style().visuals.text_color(),
                                egui::Stroke::NONE,
                            ));


                                project_title.clone().on_hover_text("Cliquer pour afficher/masquer les Missions");
                                if project_title.clicked() {
                                    project_click = Some(project.id);
                                }
                                ui.label(egui::RichText::new(format!("        {} €", format_number(valuation))).color(egui::Color32::from_gray(165)));
                            });
                            columns[1].vertical_centered(|ui| {
                                ui.label(egui::RichText::new(if has_sub_missions { "HEURES DES MISSIONS" } else { "HEURES TRAVAILLÉES" }).size(9.0).strong().color(egui::Color32::from_gray(145)));
                                let hours_label = worked_hours_label(hours);
                                egui::Frame::none()
                                    .fill(if self.settings.dark_mode { egui::Color32::from_rgb(58, 53, 42) } else { egui::Color32::from_rgb(244, 232, 208) })
                                    .rounding(egui::Rounding::same(16.0))
                                    .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                                    .show(ui, |ui| {
                                        ui.label(egui::RichText::new(hours_label).size(14.0).strong().color(if self.settings.dark_mode { egui::Color32::from_rgb(247, 215, 136) } else { egui::Color32::from_rgb(103, 79, 10) }));
                                    });
                            });
                            columns[2].vertical_centered(|ui| {
                                draw_project_hourly_rate(ui, hourly_rate, self.settings.dark_mode);
                            });
                            columns[3].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let delete_fill = if self.settings.dark_mode {
                                    egui::Color32::from_rgb(91, 48, 52)
                                } else {
                                    egui::Color32::from_rgb(255, 230, 230)
                                };
                                if ui.add(egui::Button::new(" Supprimer ").fill(delete_fill)).clicked() {
                                    delete_request = Some((project.id, project.name.clone()));
                                }
                                if ui.button(" Modifier ").clicked() {
                                    edit_request = Some(EditProject {
                                        id: project.id,
                                        name: project.name.clone(),
                                        valuation: format_number(project.valuation),
                                    });
                                }
                                if !has_sub_missions {
                                     if ui.add(egui::Button::new("+ 1 h").fill(egui::Color32::from_rgb(183, 146, 0))).clicked() { project_action = Some((project.id, None, 1)); }
                                  if ui.add_enabled(project.hours > 0, egui::Button::new("− 1 h")).clicked() { project_action = Some((project.id, None, -1)); }


                                }
                            });
                        });
                    });
                    if self.expanded_project == Some(project.id) {
                        let panel_width = ui.available_width().min(880.0);
                        let panel_height = 104.0 + project.sub_missions.len() as f32 * 46.0;
                        ui.allocate_ui(egui::vec2(panel_width, panel_height), |ui| {
                            egui::Frame::group(ui.style())
                                .fill(surface_color(self.settings.dark_mode))
                                .inner_margin(egui::Margin::same(8.0))
                                .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                                ui.label(egui::RichText::new("MISSIONS").size(10.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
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
                                                draw_hourly_rate_value(ui, mission_rate, self.settings.dark_mode);
                                            });


                                            // Colonne 5 : Boutons d'action (-1h, +1h, Retirer)
                                            ui.horizontal(|ui| {
                                                if ui.add_enabled(mission.hours > 0, egui::Button::new("− 1 h")).clicked() {
                                                    project_action = Some((project.id, Some(mission.stage.clone()), -1));
                                                }
                                                if ui.add(egui::Button::new("+ 1 h").fill(egui::Color32::from_rgb(183, 146, 0))).clicked() {
                                                    project_action = Some((project.id, Some(mission.stage.clone()), 1));
                                                }
                                                if ui.small_button(" Retirer ").clicked() {
                                                    remove_sub_mission = Some((project.id, mission.stage.clone()));
                                                }
                                            });

                                            ui.end_row(); // Fin de la ligne (5 éléments au total)
                                        }
                                    });

   //-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------

                                if let Some(selected) = SUB_MISSION_STAGES.iter().find(|stage| !project.sub_missions.iter().any(|mission| mission.stage == **stage)) {
                                    if self.new_sub_mission_stage.is_empty() || project.sub_missions.iter().any(|mission| mission.stage == self.new_sub_mission_stage) {
                                        self.new_sub_mission_stage = (*selected).to_string();
                                    }
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt(("subproject-stage", project.id))
                                            .selected_text(&self.new_sub_mission_stage)
                                            .show_ui(ui, |ui| {
                                                for stage in SUB_MISSION_STAGES.iter().filter(|stage| !project.sub_missions.iter().any(|mission| mission.stage == **stage)) {
                                                    ui.selectable_value(&mut self.new_sub_mission_stage, (*stage).to_string(), *stage);
                                                }
                                            });
                                        if ui.button(" Ajouter une mission ").clicked() {
                                            add_sub_mission = Some((project.id, self.new_sub_mission_stage.clone()));
                                        }
                                    });
                                }
                                });
                        });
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

        if toggle_dark_mode {
            let updated_settings = Settings {
                dark_mode: !self.settings.dark_mode,
                ..self.settings.clone()
            };
            match self.save_settings(&updated_settings) {
                Ok(()) => {
                    self.settings = updated_settings;
                    apply_visuals(ctx, self.settings.dark_mode);
                }
                Err(error) => {
                    self.show_message(format!("Impossible d’enregistrer le thème : {error}"), true)
                }
            }
        }
        if open_options {
            self.options_path = self.settings.data_path.clone();
            self.options_refresh = self.settings.refresh_seconds.to_string();
            self.options_sort_descending = self.settings.sort_descending;
            self.options_open = true;
        }
        if add_requested {
            if let Some(value) = parse_euros(&self.new_valuation) {
                let name = self.new_name.trim().to_owned();
                self.add_project(name, value);
                self.new_name.clear();
                self.new_valuation.clear();
            }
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
                    description: String::new(),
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
        if let Some(request) = delete_request {
            self.pending_delete = Some(request);
        }
        if let Some((id, name)) = self.pending_delete.clone() {
            let mut confirm = false;
            let mut cancel = false;
            egui::Window::new("Confirmer la suppression")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.add_space(8.0);
                    ui.label(format!("Supprimer « {name} » définitivement ?"));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(" Annuler ").clicked() {
                            cancel = true;
                        }
                        if ui.button(" Supprimer définitivement ").clicked() {
                            confirm = true;
                        }
                    });
                });
            if confirm {
                self.pending_delete = None;
                self.remove_project(id);
            } else if cancel {
                self.pending_delete = None;
            }
        }
        if let Some((project_id, stage)) = self.pending_mission_removal.clone() {
            let mut confirm = false;
            let mut cancel = false;
            egui::Window::new("Confirmer le retrait")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.add_space(8.0);
                    ui.label(format!("Retirer la mission « {stage} » de ce projet ?"));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            cancel = true;
                        }
                        if ui.button("Retirer la mission").clicked() {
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
            } else if cancel {
                self.pending_mission_removal = None;
            }
        }
        if self.editing_project.is_some() {
            self.draw_edit_project(ctx);
        }
        if self.options_open {
            self.draw_options(ctx);
        }
        if !self.options_open {
            let wait = Duration::from_secs(self.settings.refresh_seconds)
                .saturating_sub(self.last_refresh.elapsed());
            ctx.request_repaint_after(wait);
        }
    }
}

impl TrackerApp {
    fn draw_edit_project(&mut self, ctx: &egui::Context) {
        // Fenêtre modale locale permettant de modifier le nom et la valeur d'un projet.
        let mut save = None;
        let mut cancel = false;
        let mut open = true;
        {
            let Some(project) = self.editing_project.as_mut() else {
                return;
            };
            egui::Window::new("Modifier un projet")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Nom du projet");
                    ui.add(egui::TextEdit::singleline(&mut project.name).desired_width(300.0));
                    ui.add_space(8.0);
                    ui.label("Valeur (€)");
                    ui.add(egui::TextEdit::singleline(&mut project.valuation).desired_width(140.0));
                    let valid = !project.name.trim().is_empty()
                        && parse_euros(&project.valuation).is_some();
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(valid, egui::Button::new(" Enregistrer "))
                            .clicked()
                        {
                            if let Some(value) = parse_euros(&project.valuation) {
                                save = Some((project.id, project.name.trim().to_owned(), value));
                            }
                        }
                    });
                });
        }
        if let Some((id, name, valuation)) = save {
            self.update_project(id, move |project| {
                project.name = name;
                project.valuation = valuation;
                Ok(())
            });
            self.editing_project = None;
        } else if cancel || !open {
            self.editing_project = None;
        }
    }

    fn draw_options(&mut self, ctx: &egui::Context) {
        let mut open = self.options_open;
        let mut close_requested = false;
        egui::Window::new("Options du suivi")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("FICHIER DE DONNÉES PARTAGÉ").size(11.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
                ui.add_space(6.0);
                ui.label("Chemin SMB vers le fichier XML");
                ui.add(egui::TextEdit::singleline(&mut self.options_path).hint_text(r"\\NAS\Partage\projets.xml").desired_width(f32::INFINITY));
                ui.label(egui::RichText::new(r"Exemple Windows : \\NAS\Partage\projets.xml · tous les utilisateurs doivent pouvoir lire et modifier le fichier.").size(11.0).color(egui::Color32::from_gray(160)));
                ui.add_space(14.0);
                ui.label(egui::RichText::new("ACTUALISATION AUTOMATIQUE").size(11.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
                ui.horizontal(|ui| {
                    ui.label("Toutes les");
                    ui.add(egui::TextEdit::singleline(&mut self.options_refresh).desired_width(70.0));
                    ui.label("secondes (de 5 à 3600 ; valeur par défaut : 30).");
                });
                ui.add_space(14.0);
                ui.label(egui::RichText::new("ORDRE DES PROJETS").size(11.0).strong().color(egui::Color32::from_rgb(183, 146, 0)));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.options_sort_descending, false, "Ascendant (A à Z)");
                    ui.radio_value(&mut self.options_sort_descending, true, "Descendant (Z à A)");
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.button("Annuler").clicked() { close_requested = true; }
                    if ui.button(egui::RichText::new(" Enregistrer ").strong()).clicked() { self.apply_options(); }
                });
            });
        self.options_open = open && self.options_open && !close_requested;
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

fn format_number(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}
fn format_rate(value: f64) -> String {
    format!("{} €/h", format_number(value))
}

fn summary_card(ui: &mut egui::Ui, label: &str, value: &str, detail: &str, rate_is_low: bool) {
    egui::Frame::group(ui.style())
        .fill(surface_color(ui.visuals().dark_mode))
        .stroke(egui::Stroke::new(
            1.0_f32,
            if ui.visuals().dark_mode {
                egui::Color32::from_rgb(67, 65, 60)
            } else {
                egui::Color32::from_rgb(230, 217, 203)
            },
        ))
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
                        foreground_color(ui.visuals().dark_mode)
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
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([820.0, 600.0])
            .with_icon(std::sync::Arc::new(make_window_icon()))
            .with_title("HoroDahDah"),
        ..Default::default()
    };

    eframe::run_native(
        "HoroDahDah",
        options,
        Box::new(move |creation_context| {
            install_calibri_font(&creation_context.egui_ctx);
            let app = TrackerApp::new();

            apply_visuals(&creation_context.egui_ctx, app.settings.dark_mode);
            Ok(Box::new(app))
        }),
    )
}
