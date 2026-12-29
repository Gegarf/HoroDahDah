use super::components::{
    ACCENT_COLOR, ThemePalette, draw_hourly_rate_value, draw_plus_minus_icon,
    draw_trash_icon, icon_action_button, worked_hours_label,
};
use super::editors::merge_field;
use super::{TrackerApp, UiActions};
use crate::data::{Project, MAX_VALUATION};
use eframe::egui;

// Étapes disponibles lors de l'ajout d'une mission à un projet.
pub(super) const SUB_MISSION_STAGES: [&str; 5] = [
    "Esquisse",
    "Avant-Projet",
    "Projet",
    "Chantier",
    "Administratif",
];

// Montant en cours de saisie pour une mission, avec sa valeur de référence.
pub(super) struct MissionValuationDraft {
    project_id: u64,
    mission_id: u64,
    original_valuation: f64,
    valuation: f64,
}

impl TrackerApp {
    // Enregistre une seule fois le brouillon avec sa valeur d’origine.
    pub(super) fn save_mission_valuation_draft(&mut self, draft: MissionValuationDraft) {
        let valuation = draft.valuation.clamp(0.0, MAX_VALUATION);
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

}

pub(super) fn draw_mission_panel(
    ui: &mut egui::Ui,
    project: &Project,
    theme: ThemePalette,
    new_sub_mission_stage: &mut String,
    actions: &mut UiActions,
) -> egui::Rect {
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
                        let draft_is_current = actions.mission_valuation_draft
                            .as_ref()
                            .is_some_and(|draft| {
                                draft.project_id == project.id
                                    && draft.mission_id == mission.id
                            });
                        let mut valuation = if draft_is_current {
                            actions.mission_valuation_draft
                                .as_ref()
                                .expect("le brouillon est présent")
                                .valuation
                        } else {
                            original_valuation
                        };
                        let response = ui.add(
                            egui::DragValue::new(&mut valuation)
                                .speed(1.0)
                                .range(0.0..=MAX_VALUATION)
                                .suffix(" € "),
                        );
                        let valuation = valuation.max(0.0);
                        let field_active = response.has_focus()
                            || response.dragged()
                            || response.clicked();
                        if draft_is_current {
                            if let Some(draft) = &mut actions.mission_valuation_draft {
                                draft.valuation = valuation;
                            }
                            actions.mission_valuation_draft_active |= field_active;
                        } else if field_active
                            || (actions.mission_valuation_draft.is_none()
                                && (response.changed()
                                    || response.drag_stopped()))
                        {
                            if let Some(previous) = actions.mission_valuation_draft.take() {
                                actions.finished_mission_valuation_drafts.push(previous);
                            }
                            actions.mission_valuation_draft = Some(MissionValuationDraft {
                                project_id: project.id,
                                mission_id: mission.id,
                                original_valuation,
                                valuation,
                            });
                            actions.mission_valuation_draft_active = field_active;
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
                                actions.project_action = Some((project.id, Some(mission.id), -1));
                            }
                            let plus = ui
                                .add_enabled(
                                    mission.hours < crate::data::MAX_HOURS,
                                    egui::Button::new("")
                                        .min_size(egui::vec2(30.0, 30.0))
                                        .fill(ACCENT_COLOR),
                                )
                                .on_hover_text("Ajouter une heure");
                            draw_plus_minus_icon(
                                ui.painter(),
                                plus.rect,
                                true,
                                egui::Color32::WHITE,
                            );
                            if plus.clicked() {
                                actions.project_action = Some((project.id, Some(mission.id), 1));
                            }
                            let remove = icon_action_button(ui, "Retirer la mission", 30.0);
                            draw_trash_icon(
                                ui.painter(),
                                remove.rect,
                                ui.visuals().error_fg_color,
                            );
                            if remove.clicked() {
                                actions.remove_sub_mission = Some((project.id, mission.clone()));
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
                if new_sub_mission_stage.is_empty()
                    || !available_stages
                        .contains(&new_sub_mission_stage.as_str())
                {
                    *new_sub_mission_stage = (*selected).to_owned();
                }
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("subproject-stage", project.id))
                        .selected_text(&*new_sub_mission_stage)
                        .show_ui(ui, |ui| {
                            for stage in &available_stages {
                                ui.selectable_value(&mut *new_sub_mission_stage, (*stage).to_owned(), *stage);
                            }
                        });
                    if ui.button(" Ajouter une mission ").clicked() {
                        actions.add_sub_mission = Some((project.id, new_sub_mission_stage.clone()));
                    }
                });
            }
            });
    });
    mission_panel.response.rect
}
