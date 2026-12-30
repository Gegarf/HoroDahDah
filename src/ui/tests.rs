use super::components::ThemePalette;
use super::editors::{EditProject, EditProjectNotes, parse_euros};
use super::TrackerApp;
use crate::data::{Project, SubMission, create_projects, read_projects, update_projects};
use eframe::egui;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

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
fn invalid_options_are_repaired_with_defaults() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("options.json"), br#"{"dark_mode":"invalid"}"#).unwrap();
    let app = test_app(&egui::Context::default(), dir.path());
    assert_eq!(app.data_path, dir.path().join("projets.json"));
    assert!(!app.settings.dark_mode);
    let backups = fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|e| e == "bak"))
        .count();
    assert_eq!(backups, 0);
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

// Lance une actualisation, attend la lecture en arrière-plan et l’applique.
// Échoue si aucune lecture n’a été relancée (fichier supposé inchangé à tort).
fn refresh_once(app: &mut TrackerApp, ctx: &egui::Context) -> bool {
    app.start_refresh(ctx);
    let result = app
        .refresh_receiver
        .take()
        .expect("la lecture doit être relancée à l’actualisation suivante")
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let succeeded = result.is_ok();
    app.apply_refresh_result(result);
    succeeded
}

#[test]
fn refresh_rereads_the_file_after_a_failure_even_with_the_same_modification_date() {
    let (dir, mut app, path) = setup_app(&[named_project("Projet")]);
    let ctx = egui::Context::default();
    let hidden_path = dir.path().join("projets_cache.json");

    // Lecture initiale réussie.
    assert!(refresh_once(&mut app, &ctx));
    assert!(app.refresh_error.is_none());

    // Le fichier disparaît : la lecture échoue et l’erreur s’affiche.
    fs::rename(&path, &hidden_path).unwrap();
    assert!(!refresh_once(&mut app, &ctx));
    assert!(app.refresh_error.is_some());

    // Le fichier revient avec la même date de modification (un renommage la conserve) :
    // il doit être relu pour effacer l’erreur.
    fs::rename(&hidden_path, &path).unwrap();
    assert!(refresh_once(&mut app, &ctx));
    assert!(app.refresh_error.is_none());
    assert_eq!(app.projects, [named_project("Projet")]);
}

#[test]
fn refresh_rereads_the_file_after_a_would_block_failure() {
    let (_dir, mut app, path) = setup_app(&[named_project("Projet")]);
    let ctx = egui::Context::default();
    assert!(refresh_once(&mut app, &ctx));

    // Verrouille le fichier en écriture : la lecture partagée échoue avec WouldBlock.
    // La date mémorisée est effacée pour simuler un fichier modifié.
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    file.try_lock().unwrap();
    app.last_file_modified = None;
    assert!(!refresh_once(&mut app, &ctx));

    // Après libération du verrou, le fichier est de nouveau relu.
    drop(file);
    assert!(refresh_once(&mut app, &ctx));
    assert!(app.refresh_error.is_none());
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
fn on_exit_saves_the_open_project_editor_name() {
    let project = Project {
        id: 1,
        name: "Original".to_owned(),
        ..Project::default()
    };
    let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
    let mut editor = EditProject::new(&project);
    editor.name = "Nom en cours de saisie".to_owned();
    app.editing_project = Some(editor);

    eframe::App::on_exit(&mut app, None);

    assert_eq!(
        read_projects(&path).unwrap()[0].name,
        "Nom en cours de saisie"
    );
}

#[test]
fn on_exit_saves_the_open_project_editor_valuation() {
    let project = Project {
        id: 1,
        name: "Projet".to_owned(),
        valuation: 100.0,
        ..Project::default()
    };
    let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
    let mut editor = EditProject::new(&project);
    editor.valuation = "250,75".to_owned();
    app.editing_project = Some(editor);

    eframe::App::on_exit(&mut app, None);

    assert_eq!(read_projects(&path).unwrap()[0].valuation, 250.75);
}

#[test]
fn on_exit_saves_the_open_notes_editor() {
    let project = Project {
        id: 1,
        name: "Projet".to_owned(),
        notes: "Note initiale".to_owned(),
        ..Project::default()
    };
    let (_dir, mut app, path) = setup_app(std::slice::from_ref(&project));
    let mut notes = EditProjectNotes::new(&project);
    notes.notes = "Note en cours de saisie".to_owned();
    app.editing_project_notes = Some(notes);

    eframe::App::on_exit(&mut app, None);

    assert_eq!(
        read_projects(&path).unwrap()[0].notes,
        "Note en cours de saisie"
    );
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
            egui::Shape::Text(text) => {
                let t = text.galley.text();
                t.contains("La valeur doit être un montant positif ou nul")
                    || t.contains("Le nom du projet ne peut pas être vide")
            }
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
