#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, SystemTime};

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

struct ThemeColors {
    background: Color32,
    panel: Color32,
    header: Color32,
    accent: Color32,
    highlight: Color32,
    muted: Color32,
    danger: Color32,
    control: Color32,
    button_text: Color32,
    accent_text: Color32,
    text: Color32,
    table_header: Color32,
    row: Color32,
    error: Color32,
}

impl ThemeColors {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                background: Color32::from_rgb(14, 25, 35),
                panel: Color32::from_rgb(27, 45, 59),
                header: Color32::from_rgb(24, 40, 53),
                accent: Color32::from_rgb(112, 175, 216),
                highlight: Color32::from_rgb(255, 205, 91),
                muted: Color32::from_rgb(157, 180, 195),
                danger: Color32::from_rgb(220, 76, 80),
                control: Color32::from_rgb(44, 69, 91),
                button_text: Color32::WHITE,
                accent_text: Color32::from_rgb(14, 32, 45),
                text: Color32::from_rgb(226, 237, 244),
                table_header: Color32::from_rgb(19, 32, 44),
                row: Color32::from_rgb(34, 53, 68),
                error: Color32::from_rgb(252, 165, 165),
            }
        } else {
            Self {
                background: Color32::from_rgb(248, 248, 248),
                panel: Color32::WHITE,
                header: Color32::from_rgb(234, 244, 249),
                accent: Color32::from_rgb(112, 175, 216),
                highlight: Color32::from_rgb(39, 111, 148),
                muted: Color32::from_rgb(91, 107, 120),
                danger: Color32::from_rgb(190, 48, 54),
                control: Color32::from_rgb(226, 239, 246),
                button_text: Color32::from_rgb(31, 45, 57),
                accent_text: Color32::from_rgb(16, 43, 58),
                text: Color32::from_rgb(31, 45, 57),
                table_header: Color32::from_rgb(233, 242, 247),
                row: Color32::from_rgb(246, 249, 251),
                error: Color32::from_rgb(176, 38, 44),
            }
        }
    }
}

fn days(count: u64) -> Duration {
    Duration::from_secs(count * SECONDS_PER_DAY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeleteMode {
    All,
    OlderThan(Duration),
}

impl DeleteMode {
    fn setting_value(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::OlderThan(age) if age == days(30) => "30",
            Self::OlderThan(age) if age == days(90) => "90",
            Self::OlderThan(_) => "180",
        }
    }

    fn from_setting_value(value: &str) -> io::Result<Self> {
        match value {
            "all" => Ok(Self::All),
            "30" => Ok(Self::OlderThan(days(30))),
            "90" => Ok(Self::OlderThan(days(90))),
            "180" => Ok(Self::OlderThan(days(180))),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "critère de suppression enregistré invalide",
            )),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "Tous les fichiers",
            Self::OlderThan(age) if age == days(30) => "Plus d'un mois",
            Self::OlderThan(age) if age == days(90) => "Plus de 3 mois",
            Self::OlderThan(_) => "Plus de 6 mois",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::All => "tous les fichiers trouvés",
            Self::OlderThan(age) if age == days(30) => {
                "les fichiers modifiés il y a au moins 30 jours"
            }
            Self::OlderThan(age) if age == days(90) => {
                "les fichiers modifiés il y a au moins 90 jours"
            }
            Self::OlderThan(_) => "les fichiers modifiés il y a au moins 180 jours",
        }
    }
}

#[derive(Debug)]
struct FileMatch {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

struct ScanOutcome {
    files: Vec<FileMatch>,
    errors: Vec<String>,
}

struct DeleteOutcome {
    deleted: Vec<PathBuf>,
    errors: Vec<String>,
}

#[derive(serde::Deserialize)]
struct GitHubRelease {
    tag_name: String,
}

enum PatternAction {
    Save,
    Cancel,
    Remove(usize),
    Edit(usize),
}

struct AudioNdbApp {
    folder: String,
    dark_mode: bool,
    options_open: bool,
    help_open: bool,
    update_check_receiver: Option<Receiver<Result<String, String>>>,
    update_status: Option<String>,
    file_patterns: Vec<String>,
    new_pattern: String,
    editing_pattern: Option<usize>,
    pattern_draft: String,
    options_message: Option<(String, bool)>,
    settings_error: Option<String>,
    files: Vec<FileMatch>,
    scan_errors: Vec<String>,
    mode: DeleteMode,
    scan_receiver: Option<Receiver<ScanOutcome>>,
    delete_receiver: Option<Receiver<DeleteOutcome>>,
    confirm_delete: bool,
}

impl Default for AudioNdbApp {
    fn default() -> Self {
        let mut settings_errors = Vec::new();
        let folder = match load_last_scanned_folder() {
            Ok(Some(folder)) => folder,
            Ok(None) => default_folder().to_string_lossy().into_owned(),
            Err(error) => {
                settings_errors.push(format!(
                    "Impossible de charger le dernier dossier : {error}"
                ));
                default_folder().to_string_lossy().into_owned()
            }
        };
        let mode = match load_last_delete_mode() {
            Ok(Some(mode)) => mode,
            Ok(None) => DeleteMode::OlderThan(days(90)),
            Err(error) => {
                settings_errors.push(format!(
                    "Impossible de charger le dernier critère : {error}"
                ));
                DeleteMode::OlderThan(days(90))
            }
        };
        let file_patterns = match load_file_patterns() {
            Ok(Some(patterns)) => patterns,
            Ok(None) => default_file_patterns(),
            Err(error) => {
                settings_errors.push(format!(
                    "Impossible de charger les types de fichiers : {error}"
                ));
                default_file_patterns()
            }
        };
        let settings_error = (!settings_errors.is_empty()).then(|| settings_errors.join("\n"));
        Self {
            folder,
            dark_mode: true,
            options_open: false,
            help_open: false,
            update_check_receiver: None,
            update_status: None,
            file_patterns,
            new_pattern: String::new(),
            editing_pattern: None,
            pattern_draft: String::new(),
            options_message: None,
            settings_error,
            files: Vec::new(),
            scan_errors: Vec::new(),
            mode,
            scan_receiver: None,
            delete_receiver: None,
            confirm_delete: false,
        }
    }
}

fn default_folder() -> PathBuf {
    #[cfg(windows)]
    if let Some(user_profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(user_profile)
            .join("Documents")
            .join("Mes Enregistrements");
    }

    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn last_scanned_folder_file() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let config_dir = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|path| path.join("AppData").join("Roaming"))
    });

    #[cfg(target_os = "macos")]
    let config_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|path| path.join("Library").join("Application Support"));

    #[cfg(not(any(windows, target_os = "macos")))]
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|path| path.join(".config"))
        });

    config_dir
        .map(|path| path.join("CleaNox").join("last-folder.txt"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "répertoire de configuration utilisateur introuvable",
            )
        })
}

fn last_delete_mode_file() -> io::Result<PathBuf> {
    let mut file = last_scanned_folder_file()?;
    file.set_file_name("last-delete-mode.txt");
    Ok(file)
}

fn file_patterns_file() -> io::Result<PathBuf> {
    let mut file = last_scanned_folder_file()?;
    file.set_file_name("file-patterns.txt");
    Ok(file)
}

fn default_file_patterns() -> Vec<String> {
    vec!["audio.ndf".to_owned(), "*.wmv".to_owned()]
}

fn load_last_scanned_folder() -> io::Result<Option<String>> {
    read_saved_value(&last_scanned_folder_file()?)
}

fn load_last_delete_mode() -> io::Result<Option<DeleteMode>> {
    read_saved_value(&last_delete_mode_file()?)?
        .map(|value| DeleteMode::from_setting_value(value.trim()))
        .transpose()
}

fn load_file_patterns() -> io::Result<Option<Vec<String>>> {
    load_file_patterns_from(&file_patterns_file()?)
}

fn load_file_patterns_from(file: &Path) -> io::Result<Option<Vec<String>>> {
    let contents = match fs::read_to_string(file) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };

    let mut patterns = Vec::new();
    for (index, line) in contents.lines().enumerate() {
        let pattern = line.trim();
        if pattern.is_empty() {
            continue;
        }
        validate_file_pattern(pattern).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("motif invalide à la ligne {} : {error}", index + 1),
            )
        })?;
        patterns.push(pattern.to_owned());
    }
    Ok(Some(patterns))
}

fn save_file_patterns(patterns: &[String]) -> io::Result<()> {
    save_file_patterns_to(&file_patterns_file()?, patterns)
}

fn save_file_patterns_to(file: &Path, patterns: &[String]) -> io::Result<()> {
    for pattern in patterns {
        validate_file_pattern(pattern)?;
    }
    write_saved_value(file, &patterns.join("\n"))
}

fn validate_file_pattern(pattern: &str) -> io::Result<()> {
    if pattern.trim().is_empty()
        || pattern.chars().count() > 255
        || !pattern.chars().any(char::is_alphanumeric)
        || pattern
            .chars()
            .any(|character| character.is_control() || r#"/\?<>:"|"#.contains(character))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "saisissez un nom de fichier valide (255 caractères max., avec au moins une lettre ou un chiffre); * est le joker",
        ));
    }
    Ok(())
}

fn read_saved_value(file: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(file) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_saved_value(file: &Path, value: &str) -> io::Result<()> {
    let parent = file.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "chemin du fichier de configuration invalide",
        )
    })?;
    fs::create_dir_all(parent)?;
    fs::write(file, value.as_bytes())
}

fn save_last_scanned_folder(folder: &Path) -> io::Result<()> {
    write_saved_value(&last_scanned_folder_file()?, &folder.to_string_lossy())
}

fn save_last_delete_mode(mode: DeleteMode) -> io::Result<()> {
    write_saved_value(&last_delete_mode_file()?, mode.setting_value())
}

impl AudioNdbApp {
    fn is_busy(&self) -> bool {
        self.scan_receiver.is_some() || self.delete_receiver.is_some()
    }

    fn eligible_count(&self) -> usize {
        let now = SystemTime::now();
        self.files
            .iter()
            .filter(|file| {
                path_matches_patterns(&file.path, &self.file_patterns)
                    && is_eligible(file.modified, self.mode, now)
            })
            .count()
    }

    fn add_file_pattern(&mut self) {
        let pattern = self.new_pattern.trim().to_owned();
        if let Err(error) = validate_file_pattern(&pattern) {
            self.options_message = Some((error.to_string(), true));
            return;
        }
        if self
            .file_patterns
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&pattern))
        {
            self.options_message = Some(("Ce motif existe déjà.".to_owned(), true));
            return;
        }

        let mut patterns = self.file_patterns.clone();
        patterns.push(pattern);
        if self.store_file_patterns(patterns) {
            self.new_pattern.clear();
        }
    }

    fn save_file_pattern_edit(&mut self) {
        let Some(index) = self.editing_pattern else {
            return;
        };
        let pattern = self.pattern_draft.trim().to_owned();
        if let Err(error) = validate_file_pattern(&pattern) {
            self.options_message = Some((error.to_string(), true));
            return;
        }
        if self
            .file_patterns
            .iter()
            .enumerate()
            .any(|(other_index, existing)| {
                other_index != index && existing.eq_ignore_ascii_case(&pattern)
            })
        {
            self.options_message = Some(("Ce motif existe déjà.".to_owned(), true));
            return;
        }

        let mut patterns = self.file_patterns.clone();
        patterns[index] = pattern;
        if self.store_file_patterns(patterns) {
            self.editing_pattern = None;
            self.pattern_draft.clear();
        }
    }

    fn remove_file_pattern(&mut self, index: usize) {
        let mut patterns = self.file_patterns.clone();
        patterns.remove(index);
        if self.store_file_patterns(patterns) {
            self.editing_pattern = match self.editing_pattern {
                Some(editing) if editing == index => None,
                Some(editing) if editing > index => Some(editing - 1),
                editing => editing,
            };
            if self.editing_pattern.is_none() {
                self.pattern_draft.clear();
            }
        }
    }

    fn store_file_patterns(&mut self, patterns: Vec<String>) -> bool {
        match save_file_patterns(&patterns) {
            Ok(()) => {
                self.file_patterns = patterns;
                self.files
                    .retain(|file| path_matches_patterns(&file.path, &self.file_patterns));
                self.clear_settings_error("Impossible de charger les types de fichiers :");
                self.options_message = Some((
                    "Motifs enregistrés. Relancez l’analyse pour actualiser les résultats."
                        .to_owned(),
                    false,
                ));
                true
            }
            Err(error) => {
                self.options_message = Some((
                    format!("Impossible d’enregistrer les motifs : {error}"),
                    true,
                ));
                false
            }
        }
    }

    fn clear_settings_error(&mut self, prefix: &str) {
        let Some(settings_error) = &self.settings_error else {
            return;
        };
        let remaining_errors: Vec<String> = settings_error
            .lines()
            .filter(|error| !error.starts_with(prefix))
            .map(str::to_owned)
            .collect();
        self.settings_error = (!remaining_errors.is_empty()).then(|| remaining_errors.join("\n"));
    }

    /// Vérifie le dossier choisi puis lance son analyse en arrière-plan.
    fn start_scan(&mut self) {
        let root = PathBuf::from(self.folder.trim());
        match fs::metadata(&root) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                self.settings_error = Some(format!(
                    "Le chemin « {} » n'est pas un dossier.",
                    root.display()
                ));
                return;
            }
            Err(error) => {
                self.settings_error = Some(format!("Impossible d'ouvrir le dossier : {error}"));
                return;
            }
        }

        self.settings_error = save_last_scanned_folder(&root)
            .err()
            .map(|error| format!("Impossible d'enregistrer le dernier dossier : {error}"));
        self.files.clear();
        self.scan_errors.clear();
        let (sender, receiver) = mpsc::channel();
        self.scan_receiver = Some(receiver);
        let patterns = self.file_patterns.clone();
        thread::spawn(move || {
            let mut outcome = ScanOutcome {
                files: Vec::new(),
                errors: Vec::new(),
            };
            scan_directory(&root, &patterns, &mut outcome.files, &mut outcome.errors);
            outcome
                .files
                .sort_by(|left, right| left.path.cmp(&right.path));
            let _ = sender.send(outcome);
        });
    }

    /// Supprime en arrière-plan les fichiers éligibles, après une nouvelle vérification.
    fn start_delete(&mut self) {
        let mode = self.mode;
        let patterns = self.file_patterns.clone();
        let now = SystemTime::now();
        let paths: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|file| {
                path_matches_patterns(&file.path, &patterns)
                    && is_eligible(file.modified, mode, now)
            })
            .map(|file| file.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }

        let (sender, receiver) = mpsc::channel();
        self.delete_receiver = Some(receiver);
        thread::spawn(move || {
            let mut outcome = DeleteOutcome {
                deleted: Vec::new(),
                errors: Vec::new(),
            };
            for path in paths {
                match delete_if_still_eligible(&path, mode, &patterns) {
                    Ok(true) => outcome.deleted.push(path),
                    Ok(false) => {}
                    Err(error) => outcome.errors.push(format!("{} : {error}", path.display())),
                }
            }
            let _ = sender.send(outcome);
        });
    }

    /// Récupère les résultats des tâches de fond et met à jour l'état affiché.
    fn poll_workers(&mut self) {
        let update_result = self.update_check_receiver.as_ref().map(Receiver::try_recv);
        match update_result {
            Some(Ok(Ok(status))) => {
                self.update_check_receiver = None;
                self.update_status = Some(status);
            }
            Some(Ok(Err(error))) => {
                self.update_check_receiver = None;
                self.update_status = Some(format!("Vérification impossible : {error}"));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.update_check_receiver = None;
                self.update_status =
                    Some("La vérification s'est interrompue de façon inattendue.".to_owned());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }

        let scan_result = self.scan_receiver.as_ref().map(Receiver::try_recv);
        match scan_result {
            Some(Ok(outcome)) => {
                self.scan_receiver = None;
                self.files = outcome.files;
                self.scan_errors = outcome.errors;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.scan_receiver = None;
                self.scan_errors
                    .push("L'analyse s'est interrompue de façon inattendue.".to_owned());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }

        let delete_result = self.delete_receiver.as_ref().map(Receiver::try_recv);
        match delete_result {
            Some(Ok(outcome)) => {
                self.delete_receiver = None;
                self.files
                    .retain(|file| !outcome.deleted.contains(&file.path));
                self.scan_errors = outcome.errors;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.delete_receiver = None;
                self.scan_errors
                    .push("La suppression s'est interrompue de façon inattendue.".to_owned());
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    fn check_for_updates(&mut self) {
        if self.update_check_receiver.is_some() {
            return;
        }

        self.update_status = Some("Vérification en cours…".to_owned());
        let (sender, receiver) = mpsc::channel();
        self.update_check_receiver = Some(receiver);
        thread::spawn(move || {
            let result = check_latest_release();
            let _ = sender.send(result);
        });
    }

    /// Ouvre le sélecteur de dossier, en partant du dossier actuellement saisi.
    fn choose_folder(&mut self) {
        let mut picker = rfd::FileDialog::new();
        let current = PathBuf::from(self.folder.trim());
        if current.is_dir() {
            picker = picker.set_directory(current);
        }
        if let Some(path) = picker.pick_folder() {
            self.folder = path.to_string_lossy().into_owned();
        }
    }
}

impl eframe::App for AudioNdbApp {
    /// Dessine l'interface et traite les interactions de l'utilisateur.
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        //       ctx.style_mut(|style| style.spacing.item_spacing.x = 22.0); //Taille entre les colonnes

        self.poll_workers();
        ctx.request_repaint_after(Duration::from_millis(100));

        let now = SystemTime::now();
        let eligible_count = self.eligible_count();
        let total_size: u64 = self.files.iter().map(|file| file.size).sum();
        let colors = ThemeColors::new(self.dark_mode);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.background)
                    .inner_margin(egui::Margin {
                        left: 20,
                        right: 20,
                        top: 20,
                        bottom: 20,
                    }),
            )
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    egui::Frame::new()
                        .fill(colors.header)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(
                                        RichText::new("CleaNox")
                                            .size(16.0)
                                            .strong()
                                            .color(colors.highlight),
                                    );
                                    ui.label(
                                        RichText::new(
                                            "repère des médias volumineux comme les fichiers audio et video puis vous aide à les supprimer.",
                                        )
                                        .color(colors.muted),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let help_response = ui
                                            .add(
                                                egui::Button::new("")
                                                .fill(colors.control)
                                                .min_size(egui::vec2(38.0, 38.0)),
                                            )
                                            .on_hover_text("À propos de");
                                        paint_about_icon(
                                            ui.painter(),
                                            help_response.rect,
                                            colors.text,
                                        );
                                        if help_response.clicked() {
                                            self.help_open = true;
                                        }
                                        let (icon, tooltip) = if self.dark_mode {
                                            (true, "Passer en mode clair")
                                        } else {
                                            (false, "Passer en mode sombre")
                                        };
                                        let response = ui
                                            .add(
                                                egui::Button::new("")
                                                    .fill(colors.control)
                                                    .min_size(egui::vec2(38.0, 38.0)),
                                            )
                                            .on_hover_text(tooltip);
                                        paint_theme_icon(
                                            ui.painter(),
                                            response.rect,
                                            icon,
                                            if icon {
                                                colors.highlight
                                            } else {
                                                colors.accent
                                            },
                                            colors.control,
                                        );
                                        if response.clicked() {
                                            self.dark_mode = !self.dark_mode;
                                            apply_theme(ctx, self.dark_mode);
                                        }
                                        let options_response = ui
                                            .add(
                                                egui::Button::new("")
                                                    .fill(colors.control)
                                                    .min_size(egui::vec2(38.0, 38.0)),
                                            )
                                            .on_hover_text("Options des fichiers");
                                        paint_gear_icon(
                                            ui.painter(),
                                            options_response.rect,
                                            colors.text,
                                            colors.control,
                                        );
                                        if options_response.clicked() {
                                            self.options_open = true;
                                        }
                                    },
                                );
                            });
                        });

                    ui.add_space(14.0);
                    egui::Frame::new()
                        .fill(colors.panel)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(16))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("DOSSIER À ANALYSER")
                                    .size(11.0)
                                    .strong()
                                    .color(colors.muted),
                            );
                            ui.add_space(7.0);
                            ui.horizontal(|ui| {
                                let width = (ui.available_width()
                                    - 124.0
                                    - ui.spacing().item_spacing.x)
                                    .max(180.0);
                                ui.add_sized(
                                    [width, 36.0],
                                    egui::TextEdit::singleline(&mut self.folder)
                                        .hint_text("Sélectionnez un dossier…")
                                        .vertical_align(egui::Align::Center),
                                );
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        action_button(
                                            "Parcourir…",
                                            colors.control,
                                            colors.button_text,
                                            124.0,
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.choose_folder();
                                }
                            });
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        action_button(
                                            "Analyser le dossier",
                                            colors.accent,
                                            colors.accent_text,
                                            180.0,
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.start_scan();
                                }
                                if self.scan_receiver.is_some() {
                                    ui.spinner();
                                }
                                ui.add_space(8.0);
                                ui.label(RichText::new("Supprimer :").color(colors.muted));
                                let previous_mode = self.mode;
                                egui::ComboBox::from_id_salt("delete_mode")
                                    .selected_text(self.mode.label())
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.mode,
                                            DeleteMode::OlderThan(days(180)),
                                            "Plus de 6 mois",
                                        );
                                        ui.selectable_value(
                                            &mut self.mode,
                                            DeleteMode::OlderThan(days(90)),
                                            "Plus de 3 mois",
                                        );
                                        ui.selectable_value(
                                            &mut self.mode,
                                            DeleteMode::OlderThan(days(30)),
                                            "Plus d'un mois",
                                        );
                                        ui.selectable_value(
                                            &mut self.mode,
                                            DeleteMode::All,
                                            "Tous les fichiers",
                                        );
                                    });
                                if self.mode != previous_mode {
                                    match save_last_delete_mode(self.mode) {
                                        Ok(()) => {
                                            self.clear_settings_error(
                                                "Impossible d'enregistrer le dernier critère :",
                                            );
                                        }
                                        Err(error) => {
                                            self.settings_error = Some(format!(
                                                "Impossible d'enregistrer le dernier critère : {error}"
                                            ));
                                        }
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !self.is_busy() && eligible_count > 0,
                                        action_button(
                                            &format!("Supprimer ({eligible_count})"),
                                            colors.danger,
                                            colors.button_text,
                                            150.0,
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.confirm_delete = true;
                                }
                            });
                        });

                    ui.add_space(14.0);
                    ui.columns(3, |columns| {
                        stat_card(
                            &mut columns[0],
                            "FICHIERS TROUVÉS",
                            self.files.len().to_string(),
                            "correspondances dans l'arborescence",
                            colors.accent,
                            &colors,
                        );
                        stat_card(
                            &mut columns[1],
                            "À SUPPRIMER",
                            eligible_count.to_string(),
                            self.mode.label(),
                            colors.highlight,
                            &colors,
                        );
                        stat_card(
                            &mut columns[2],
                            "ESPACE OCCUPÉ",
                            format_size(total_size),
                            "par les fichiers trouvés",
                            colors.accent,
                            &colors,
                        );
                    });

                    ui.add_space(14.0);
                    let results_height = (ui.available_height() - 96.0).max(80.0);
                    egui::Frame::new()
                        .fill(colors.panel)
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.heading(RichText::new("Résultats").size(17.0).strong());
                                ui.label(
                                    RichText::new(format!("{} élément(s)", self.files.len()))
                                        .color(colors.muted),
                                );
                            });
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(colors.table_header)
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    file_table_header(ui, &colors);
                                });
                            egui::ScrollArea::both()
                                .auto_shrink([false, false])
                                .max_height(results_height)
                                .show(ui, |ui| {
                                    if self.files.is_empty() {
                                        ui.label(
                                            RichText::new(if self.scan_receiver.is_some() {
                                                "Analyse en cours…"
                                            } else {
                                                "Aucun résultat à afficher, lancez une analyse."
                                            })
                                            .color(colors.muted),
                                        );
                                    } else {
                                        for (index, file) in self.files.iter().enumerate() {
                                            let old = is_eligible(file.modified, self.mode, now);
                                            egui::Frame::new()
                                                .fill(if index % 2 == 0 {
                                                    colors.row
                                                } else {
                                                    colors.panel
                                                })
                                                .inner_margin(egui::Margin::symmetric(10, 7))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(file.path.display().to_string())
                                                                .color(colors.text),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add_sized(
                                                                    [110.0, 18.0],
                                                                    egui::Label::new(
                                                                        RichText::new(format_size(file.size))
                                                                            .color(colors.muted),
                                                                    ),
                                                                );
                                                                ui.add_sized(
                                                                    [155.0, 18.0],
                                                                    egui::Label::new(
                                                                        RichText::new(format_time(file.modified))
                                                                            .color(if old { colors.muted } else { colors.text }),
                                                                    ),
                                                                );
                                                            },
                                                        );
                                                    });
                                                });
                                        }
                                    }
                                });
                        });

                    if let Some(error) = &self.settings_error {
                        ui.label(
                            RichText::new(error)
                                .small()
                                .color(colors.error),
                        );
                    }
                    if !self.scan_errors.is_empty() {
                        egui::CollapsingHeader::new(format!(
                            "Détails des erreurs ({})",
                            self.scan_errors.len()
                        ))
                        .show(ui, |ui| {
                            for error in &self.scan_errors {
                                ui.label(
                                    RichText::new(error)
                                        .small()
                                        .color(colors.error),
                                );
                            }
                        });
                    }
                });
            });

        if self.confirm_delete {
            let mut is_open = self.confirm_delete;
            let mut confirmed = false;
            let mut close_requested = false;
            let count = eligible_count;
            egui::Window::new("Confirmer la suppression")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .fixed_size(egui::vec2(430.0, 300.0))
                .open(&mut is_open)
                .frame(
                    egui::Frame::new()
                        .fill(colors.panel)
                        .stroke(egui::Stroke::new(1.0_f32, colors.control))
                        .corner_radius(egui::CornerRadius::same(16))
                        .inner_margin(egui::Margin::same(20))
                        .shadow(egui::Shadow {
                            offset: [0, 8],
                            blur: 24,
                            spread: 2,
                            color: Color32::from_black_alpha(if self.dark_mode { 110 } else { 45 }),
                        }),
                )
                .show(ctx, |ui| {
                    ui.set_min_width(390.0);
                    ui.horizontal(|ui| {
                        let icon_rect =
                            egui::Rect::from_min_size(ui.cursor().min, egui::vec2(44.0, 44.0));
                        paint_warning_icon(ui.painter(), icon_rect, colors.danger);
                        ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());

                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Confirmer la suppression")
                                    .size(18.0)
                                    .strong()
                                    .color(colors.text),
                            );
                            ui.label(
                                RichText::new(format!("{} fichier(s) concerné(s)", count))
                                    .size(13.0)
                                    .color(colors.muted),
                            );
                        });
                    });

                    ui.add_space(14.0);
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(
                            colors.danger.r(),
                            colors.danger.g(),
                            colors.danger.b(),
                            if self.dark_mode { 28 } else { 18 },
                        ))
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            colors.danger.gamma_multiply(0.55),
                        ))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(format!("{count}"))
                                    .size(28.0)
                                    .strong()
                                    .color(colors.danger),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Vous allez supprimer {}.",
                                    self.mode.description()
                                ))
                                .strong()
                                .color(colors.text),
                            );
                        });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Cette action est irréversible.")
                                .size(12.0)
                                .color(colors.error),
                        );
                    });

                    ui.add_space(18.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(action_button(
                                "Supprimer définitivement",
                                colors.danger,
                                colors.button_text,
                                220.0,
                            ))
                            .clicked()
                        {
                            confirmed = true;
                            close_requested = true;
                        }
                        if ui
                            .add(action_button(
                                "Annuler",
                                colors.control,
                                colors.button_text,
                                120.0,
                            ))
                            .clicked()
                        {
                            close_requested = true;
                        }
                    });
                });
            if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                close_requested = true;
            }
            if close_requested {
                is_open = false;
            }
            self.confirm_delete = is_open;
            if confirmed {
                self.start_delete();
            }
        }

        if self.options_open {
            let mut is_open = self.options_open;
            egui::Window::new("Options des fichiers")
                .collapsible(false)
                .fixed_size(egui::vec2(480.0, 480.0))
                .open(&mut is_open)
                .frame(
                    egui::Frame::new()
                        .fill(colors.background)
                        .stroke(egui::Stroke::new(1.0_f32, colors.control))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Types de fichiers")
                                .size(17.0)
                                .strong()
                                .color(colors.accent),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} motif(s)",
                                        self.file_patterns.len()
                                    ))
                                    .small()
                                    .color(colors.muted),
                                );
                            },
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Ajoutez des noms ou motifs de fichiers à détecter.")
                            .color(colors.muted),
                    );
                    ui.add_space(12.0);
                    let control_height = ui.spacing().interact_size.y;
                    let pattern_width = 220.0;
                    let action_width = 96.0;
                    let add_input_width =
                        pattern_width + action_width + ui.spacing().item_spacing.x;
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [add_input_width, control_height],
                            egui::TextEdit::singleline(&mut self.new_pattern)
                                .hint_text("ex: pneumotachographe.ndf")
                                .vertical_align(egui::Align::Center),
                        );
                        if ui
                            .add_sized(
                                [action_width, control_height],
                                action_button(
                                    "Ajouter",
                                    colors.accent,
                                    colors.accent_text,
                                    action_width,
                                ),
                            )
                            .clicked()
                        {
                            self.add_file_pattern();
                        }
                    });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Motifs enregistrés")
                                .strong()
                                .color(colors.text),
                        );
                    });
                    ui.add_space(6.0);

                    if self.file_patterns.is_empty() {
                        ui.label(
                            RichText::new("Aucun motif configuré.")
                                .color(colors.muted),
                        );
                    } else {
                        let mut action = None;
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, true])
                                    .max_height(210.0)
                                    .show(ui, |ui| {
                                        for (index, pattern) in
                                            self.file_patterns.iter().enumerate()
                                        {
                                            let is_editing =
                                                self.editing_pattern == Some(index);
                                            ui.horizontal(|ui| {
                                                    if is_editing {
                                                        ui.add_sized(
                                                            [pattern_width, control_height],
                                                            egui::TextEdit::singleline(
                                                                &mut self.pattern_draft,
                                                            )
                                                            .vertical_align(egui::Align::Center),
                                                        );
                                                        if ui
                                                            .add_sized(
                                                                [action_width, control_height],
                                                                action_button(
                                                                    "Enregistrer",
                                                                    colors.accent,
                                                                    colors.accent_text,
                                                                    action_width,
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            action = Some(PatternAction::Save);
                                                        }
                                                        if ui
                                                            .add_sized(
                                                                [action_width, control_height],
                                                                action_button(
                                                                    "Annuler",
                                                                    colors.control,
                                                                    colors.button_text,
                                                                    action_width,
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            action = Some(PatternAction::Cancel);
                                                        }
                                                    } else {
                                                        ui.add_sized(
                                                            [pattern_width, control_height],
                                                            egui::Label::new(
                                                                RichText::new(pattern)
                                                                    .monospace()
                                                                    .color(colors.text),
                                                            ),
                                                        );
                                                        if ui
                                                            .add_sized(
                                                                [action_width, control_height],
                                                                action_button(
                                                                    "Modifier",
                                                                    colors.control,
                                                                    colors.button_text,
                                                                    action_width,
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            action =
                                                                Some(PatternAction::Edit(index));
                                                        }
                                                        if ui
                                                            .add_sized(
                                                                [action_width, control_height],
                                                                action_button(
                                                                    "Retirer",
                                                                    colors.control,
                                                                    colors.button_text,
                                                                    action_width,
                                                                ),
                                                            )
                                                            .clicked()
                                                        {
                                                            action =
                                                                Some(PatternAction::Remove(index));
                                                        }
                                                    }
                                            });
                                        }
                                    });
                        match action {
                            Some(PatternAction::Save) => self.save_file_pattern_edit(),
                            Some(PatternAction::Cancel) => {
                                self.editing_pattern = None;
                                self.pattern_draft.clear();
                                self.options_message = None;
                            }
                            Some(PatternAction::Remove(index)) => {
                                self.remove_file_pattern(index);
                            }
                            Some(PatternAction::Edit(index)) => {
                                self.editing_pattern = Some(index);
                                self.pattern_draft = self.file_patterns[index].clone();
                                self.options_message = None;
                            }
                            None => {}
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("* remplace une suite de caractères. Les modifications sont sauvegardées automatiquement.")
                                .small()
                                .color(colors.muted),
                        );
                    });
                    if let Some((message, is_error)) = &self.options_message {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(message).color(if *is_error {
                                colors.error
                            } else {
                                colors.muted
                            }));
                        });
                    }
                });
            self.options_open = is_open;
        }

        if self.help_open {
            let mut is_open = self.help_open;
            egui::Window::new("À propos de CleaNox")
                .collapsible(false)
                .fixed_size(egui::vec2(480.0, 260.0))
                .open(&mut is_open)
                .frame(
                    egui::Frame::new()
                        .fill(colors.background)
                        .stroke(egui::Stroke::new(1.0_f32, colors.control))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("CleaNox")
                            .size(18.0)
                            .strong()
                            .color(colors.accent),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                                .strong()
                                .color(colors.text),
                        );
                        let checking = self.update_check_receiver.is_some();
                        if ui
                            .add_enabled(
                                !checking,
                                action_button(
                                    "Vérifier les mises à jour",
                                    colors.accent,
                                    colors.accent_text,
                                    190.0,
                                ),
                            )
                            .clicked()
                        {
                            self.check_for_updates();
                        }
                    });
                    if let Some(status) = &self.update_status {
                        ui.add_space(4.0);
                        ui.label(RichText::new(status).color(colors.muted));
                    }
                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);
                    ui.hyperlink_to(
                        "Projet et versions sur GitHub",
                        "https://github.com/Gegarf/CleaNox",
                    );
                });
            self.help_open = is_open;
        }
    }
}

fn check_latest_release() -> Result<String, String> {
    let release = reqwest::blocking::Client::builder()
        .user_agent(concat!("CleaNox/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| error.to_string())?
        .get("https://api.github.com/repos/Gegarf/CleaNox/releases/latest")
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(|response| response.json::<GitHubRelease>())
        .map_err(|error| error.to_string())?;

    let latest = semver::Version::parse(release.tag_name.trim_start_matches('v'))
        .map_err(|error| format!("version publiée invalide : {error}"))?;
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))
        .expect("la version définie dans Cargo.toml doit être valide");

    Ok(match latest.cmp(&current) {
        std::cmp::Ordering::Greater => {
            format!("Une mise à jour est disponible : version {latest}.")
        }
        std::cmp::Ordering::Equal => "CleaNox est à jour.".to_owned(),
        std::cmp::Ordering::Less => {
            format!("Cette installation est plus récente que la version publiée ({latest}).")
        }
    })
}

fn stat_card(
    ui: &mut egui::Ui,
    title: &str,
    value: String,
    note: &str,
    accent: Color32,
    colors: &ThemeColors,
) {
    egui::Frame::new()
        .fill(colors.panel)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(15))
        .show(ui, |ui| {
            ui.set_min_height(94.0);
            ui.label(RichText::new(title).size(10.0).strong().color(colors.muted));
            ui.add_space(4.0);
            ui.label(RichText::new(value).size(23.0).strong().color(accent));
            ui.label(RichText::new(note).small().color(colors.muted));
        });
}

fn action_button(label: &str, fill: Color32, text_color: Color32, width: f32) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).strong().color(text_color))
        .fill(fill)
        .min_size(egui::vec2(width, 38.0))
}

fn paint_warning_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    painter.circle_filled(
        rect.center(),
        rect.width().min(rect.height()) * 0.5,
        color.gamma_multiply(0.18),
    );
    painter.circle_stroke(
        rect.center(),
        rect.width().min(rect.height()) * 0.38,
        egui::Stroke::new(2.0_f32, color),
    );

    let center = rect.center();
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        "!",
        egui::FontId::proportional(22.0),
        color,
    );
}

fn paint_about_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let center = rect.center();
    painter.circle_filled(center, 9.0, color.gamma_multiply(0.16));
    painter.circle_stroke(center, 8.0, egui::Stroke::new(1.6_f32, color));
    painter.circle_filled(center + egui::vec2(0.0, -3.2), 1.1, color);
    painter.line_segment(
        [
            center + egui::vec2(0.0, -0.5),
            center + egui::vec2(0.0, 4.0),
        ],
        egui::Stroke::new(1.8_f32, color),
    );
}

fn paint_gear_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: Color32,
    center_color: Color32,
) {
    let center = rect.center();
    let teeth: Vec<egui::Pos2> = (0..32)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 32.0;
            let radius = if index % 4 < 2 { 8.5 } else { 6.5 };
            center + egui::vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(
        teeth,
        color,
        egui::Stroke::NONE,
    ));
    painter.circle_filled(center, 3.0, center_color);
}

fn paint_theme_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    show_sun: bool,
    icon_color: Color32,
    cutout_color: Color32,
) {
    let center = rect.center();
    if show_sun {
        painter.circle_filled(center, 5.0, icon_color);
        for ray in 0..8 {
            let angle = std::f32::consts::TAU * ray as f32 / 8.0;
            let direction = egui::vec2(angle.cos(), angle.sin());
            painter.line_segment(
                [center + direction * 8.0, center + direction * 11.0],
                egui::Stroke::new(1.8_f32, icon_color),
            );
        }
    } else {
        painter.circle_filled(center, 7.0, icon_color);
        painter.circle_filled(center + egui::vec2(3.5, -2.5), 6.0, cutout_color);
    }
}

fn file_table_header(ui: &mut egui::Ui, colors: &ThemeColors) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("CHEMIN")
                .size(10.0)
                .strong()
                .color(colors.muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_sized(
                [110.0, 18.0],
                egui::Label::new(
                    RichText::new("TAILLE")
                        .size(10.0)
                        .strong()
                        .color(colors.muted),
                ),
            );
            ui.add_sized(
                [155.0, 18.0],
                egui::Label::new(
                    RichText::new("MODIFIÉ")
                        .size(10.0)
                        .strong()
                        .color(colors.muted),
                ),
            );
        });
    });
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    let colors = ThemeColors::new(dark);
    let mut style = (*ctx.style()).clone();
    style.visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);
    style.visuals.widgets.noninteractive.bg_fill = colors.panel;
    style.visuals.widgets.inactive.bg_fill = colors.row;
    style.visuals.widgets.hovered.bg_fill = colors.control;
    style.visuals.widgets.active.bg_fill = colors.accent;
    style.visuals.selection.bg_fill = if dark {
        Color32::from_rgb(53, 100, 129)
    } else {
        Color32::from_rgb(188, 222, 239)
    };
    ctx.set_style(style);
}

/// Parcourt récursivement un dossier et collecte les fichiers ciblés et les erreurs d'accès.
fn scan_directory(
    directory: &Path,
    patterns: &[String],
    files: &mut Vec<FileMatch>,
    errors: &mut Vec<String>,
) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(format!("'{}' : {error}", directory.display()));
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!(
                    "lecture d'une entrée dans '{}' : {error}",
                    directory.display()
                ));
                continue;
            }
        };
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                errors.push(format!("type de '{}' : {error}", path.display()));
                continue;
            }
        };

        if file_type.is_dir() {
            scan_directory(&path, patterns, files, errors);
        } else if file_type.is_file()
            && path
                .file_name()
                .is_some_and(|name| is_target_file_name(name, patterns))
        {
            match fs::metadata(&path) {
                Ok(metadata) => match metadata.modified() {
                    Ok(modified) => files.push(FileMatch {
                        path,
                        size: metadata.len(),
                        modified,
                    }),
                    Err(error) => errors.push(format!(
                        "date de modification de '{}' : {error}",
                        path.display()
                    )),
                },
                Err(error) => errors.push(format!("métadonnées de '{}' : {error}", path.display())),
            }
        }
    }
}

fn is_target_file_name(name: &std::ffi::OsStr, patterns: &[String]) -> bool {
    let name = name.to_string_lossy();
    patterns
        .iter()
        .any(|pattern| wildcard_matches(pattern, name.as_ref()))
}

fn path_matches_patterns(path: &Path, patterns: &[String]) -> bool {
    path.file_name()
        .is_some_and(|name| is_target_file_name(name, patterns))
}

fn wildcard_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let value: Vec<char> = value.to_lowercase().chars().collect();
    let (mut pattern_index, mut value_index) = (0, 0);
    let mut star_index = None;
    let mut star_match_index = 0;

    while value_index < value.len() {
        if pattern_index < pattern.len()
            && pattern[pattern_index] != '*'
            && pattern[pattern_index] == value[value_index]
        {
            pattern_index += 1;
            value_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star_index = Some(pattern_index);
            pattern_index += 1;
            star_match_index = value_index;
        } else if let Some(star_index) = star_index {
            pattern_index = star_index + 1;
            star_match_index += 1;
            value_index = star_match_index;
        } else {
            return false;
        }
    }

    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

/// Détermine si la date de modification correspond au critère de suppression.
fn is_eligible(modified: SystemTime, mode: DeleteMode, now: SystemTime) -> bool {
    match mode {
        DeleteMode::All => true,
        DeleteMode::OlderThan(age) => now
            .checked_sub(age)
            .is_some_and(|cutoff| modified <= cutoff),
    }
}

/// Revalide le fichier juste avant sa suppression pour éviter une suppression obsolète.
fn delete_if_still_eligible(
    path: &Path,
    mode: DeleteMode,
    patterns: &[String],
) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() || !path_matches_patterns(path, patterns) {
        return Ok(false);
    }

    let modified = metadata.modified()?;
    if !is_eligible(modified, mode, SystemTime::now()) {
        return Ok(false);
    }

    fs::remove_file(path)?;
    Ok(true)
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} octets")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} Ko", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} Mo", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_time(time: SystemTime) -> String {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(duration) => {
            let seconds = duration.as_secs();
            let days_since_epoch = (seconds / SECONDS_PER_DAY) as i64;
            let day_seconds = seconds % SECONDS_PER_DAY;
            let (year, month, day) = civil_from_days(days_since_epoch);
            format!(
                "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
                day_seconds / 3_600,
                (day_seconds % 3_600) / 60
            )
        }
        Err(_) => "date inconnue".to_owned(),
    }
}

fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let shifted_days = days_since_epoch + 719_468;
    let era = if shifted_days >= 0 {
        shifted_days
    } else {
        shifted_days - 146_096
    } / 146_097;
    let day_of_era = shifted_days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

/// Configure puis démarre la fenêtre native de CleaNox.
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 900.0])
            .with_min_inner_size([900.0, 760.0])
            .with_title("CleaNox"),
        ..Default::default()
    };
    eframe::run_native(
        "CleaNox",
        options,
        Box::new(|creation_context| {
            let mut style = egui::Style::default();
            style.spacing.item_spacing = egui::vec2(10.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 8.0);
            style.spacing.interact_size = egui::vec2(40.0, 38.0);
            creation_context.egui_ctx.set_style(style);
            apply_theme(&creation_context.egui_ctx, true);
            Ok(Box::new(AudioNdbApp::default()))
        }),
    )
}
