use super::components::{
    ACCENT_COLOR, ERROR_COLOR, LIGHT_MUTED_COLOR, MUTED_COLOR, SUCCESS_COLOR, ThemePalette,
    draw_comment_icon, draw_edit_icon, draw_plus_minus_icon, draw_project_hourly_rate,
    draw_trash_icon, format_number, icon_action_button, icon_action_button_with_fill,
    worked_hours_label,
};
use super::editors::{EditProject, EditProjectNotes, parse_euros};
use super::{TrackerApp, UiActions, missions};
use eframe::egui;

impl TrackerApp {
    pub(super) fn draw_add_project(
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
                        // « 100000,99 » : 100 000 € avec centimes, soit 9 caractères.
                        egui::TextEdit::singleline(new_valuation)
                            .hint_text("1000")
                            .desired_width(100.0)
                            .char_limit(9),
                    );
                    let valid = !new_name.trim().is_empty() && parse_euros(new_valuation).is_some();
                    ui.add_enabled(valid, egui::Button::new(" Ajouter ").fill(ACCENT_COLOR))
                        .clicked()
                })
                .inner
            })
            .inner
    }

}

pub(super) fn draw_project_list(
    ui: &mut egui::Ui,
    app: &mut TrackerApp,
    theme: ThemePalette,
    mut actions: UiActions,
) -> UiActions {
    actions.add_requested = TrackerApp::draw_add_project(ui, theme, &mut app.new_name, &mut app.new_valuation);

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("PROJETS EN COURS").size(11.0).strong().color(ACCENT_COLOR));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(app.data_path.display().to_string()).size(10.0).color(MUTED_COLOR));
        });
    });
    ui.add_space(5.0);
    egui::ScrollArea::vertical().show(ui, |ui| {
        if app.projects.is_empty() {
            egui::Frame::group(ui.style()).fill(theme.surface_fill).inner_margin(egui::Margin::same(22.0)).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Votre espace est prêt").size(18.0).strong());
                    ui.label(egui::RichText::new("Ajoutez un projet pour commencer.").color(LIGHT_MUTED_COLOR));
                });
            });
        }
        for (index, project_totals) in app.overview.rows(app.settings.sort_descending) {
            let project = &app.projects[*index];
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
                    let is_open = app.expanded_project == Some(project.id);
                    let title_is_hovered = app.hovered_project == Some(project.id);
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
                        actions.hovered_project = Some(project.id);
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
                            actions.project_click = Some(project.id);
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
                            actions.delete_request = Some(project.clone());
                        }
                        let edit = icon_action_button(ui, "Modifier le projet", 34.0);
                        draw_edit_icon(
                            ui.painter(),
                            edit.rect,
                            theme.foreground,
                            ui.visuals().widgets.inactive.bg_fill,
                        );
                        if edit.clicked() {
                            actions.edit_request = Some(EditProject::new(project));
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
                            actions.notes_request = Some(EditProjectNotes::new(project));
                        }
                        if !has_sub_missions {
                            let plus = ui
                                .add(
                                    egui::Button::new("")
                                        .min_size(egui::vec2(34.0, 34.0))
                                        .fill(ACCENT_COLOR),
                                )
                                .on_hover_text("Ajouter une heure");
                            draw_plus_minus_icon(ui.painter(), plus.rect, true, egui::Color32::WHITE);
                            if plus.clicked() {
                                actions.project_action = Some((project.id, None, 1));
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
                                actions.project_action = Some((project.id, None, -1));
                            }
                        }
                    });
                });
            });
            if app.expanded_project == Some(project.id) {
                let mission_panel_rect = missions::draw_mission_panel(
                    ui,
                    project,
                    theme,
                    &mut app.new_sub_mission_stage,
                    &mut actions,
                );
                actions.expanded_project_areas = Some((
                    project_row.response.rect.expand(5.0),
                    mission_panel_rect.expand(5.0),
                ));
            }
            ui.add_space(5.0);
        }
    });
    if let Some(text) = &app.refresh_error {
        ui.add_space(5.0);
        ui.label(egui::RichText::new(text).color(ERROR_COLOR));
        if app.restore_available {
            ui.add_space(5.0);
            if ui.button("Restaurer projets.json.bak").clicked() {
                actions.restore_requested = true;
            }
        }
    }
    if let Some((text, is_error)) = &app.message {
        ui.add_space(5.0);
        let color = if *is_error { ERROR_COLOR } else { SUCCESS_COLOR };
        ui.label(egui::RichText::new(text).color(color));
    }
    actions
}
