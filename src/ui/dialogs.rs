use super::components::{draw_editor_error, popup_heading, popup_section};
use super::*;

impl TrackerApp {
    pub(super) fn draw_restore_confirmation(&mut self, ctx: &egui::Context) {
        let mut open = self.restore_confirmation;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Restaurer la sauvegarde")
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .frame(popup_frame(ctx))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("Restaurer la sauvegarde")
                        .size(18.0)
                        .strong(),
                );
                ui.add_space(8.0);
                ui.label("Le fichier projets.json sera recréé ou remplacé par le contenu valide de projets.json.bak.");
                ui.label("La sauvegarde restera inchangée.");
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui.button("Restaurer").clicked() {
                        confirm = true;
                    }
                    if ui.button("Annuler").clicked() {
                        cancel = true;
                    }
                });
            });
        self.restore_confirmation = open && !cancel;
        if confirm {
            self.restore_confirmation = false;
            self.restore_backup();
        }
    }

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

    // Affiche les informations de version et les actions de mise à jour.
    pub(super) fn draw_about(&mut self, ctx: &egui::Context) {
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
                            .color(MUTED_COLOR),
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
                            success_status_row(ui, message);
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
    pub(super) fn draw_edit_project(&mut self, ctx: &egui::Context) {
        let Some(mut project) = self.editing_project.take() else {
            return;
        };
        let current_project = self
            .projects
            .iter()
            .find(|current| current.id == project.id)
            .cloned();
        if let Some(current_project) = &current_project {
            project.sync_with_project(current_project);
        }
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
                        let valuation_editable = project.valuation_is_editable();
                        let valuation_response = ui.add_enabled(
                            valuation_editable,
                            egui::TextEdit::singleline(&mut project.valuation)
                                .desired_width(140.0),
                        );
                        if !valuation_editable {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("Calculée à partir des missions")
                                    .size(11.0)
                                    .color(MUTED_COLOR),
                            );
                        }
                        if project.validated_values().is_some() {
                            save_requested = name_response.lost_focus()
                                || (valuation_editable && valuation_response.lost_focus());
                        } else {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(
                                    "Saisissez un nom et une valeur valide pour appliquer les changements.",
                                )
                                .color(EDIT_ERROR_COLOR),
                            );
                        }
                        save_requested |= draw_editor_error(ui, project.save_error.as_deref());
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Les modifications valides sont enregistrées lorsque vous quittez le champ.")
                                .size(11.0)
                                .color(MUTED_COLOR),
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
    pub(super) fn draw_edit_project_notes(&mut self, ctx: &egui::Context) {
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
                    save_requested = response.lost_focus();
                    save_requested |= draw_editor_error(ui, notes.save_error.as_deref());
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "Les commentaires sont enregistrés lorsque vous quittez le champ.",
                        )
                        .size(11.0)
                        .color(MUTED_COLOR),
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

impl TrackerApp {
    // Affiche les préférences et applique les changements demandés par l’utilisateur.
    pub(super) fn draw_options(&mut self, ctx: &egui::Context) {
        let mut open = self.options_open;
        let mut save_live_options = false;
        egui::Window::new("Options")
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .frame(popup_frame(ctx))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    popup_heading(
                        ui,
                        "Préférences",
                        "Personnalisez le comportement de l’application.",
                    );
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
                            ERROR_COLOR
                        } else {
                            SUCCESS_COLOR
                        }));
                    }
                });
            });
        if save_live_options {
            self.save_live_options();
        }
        self.options_open = open && self.options_open;
    }
}

// Affiche un dialogue de confirmation danger. Retourne Some(true) si confirmé,
// Some(false) si annulé/fermé, None si toujours en attente.
pub(super) fn danger_confirm_dialog(
    ctx: &egui::Context,
    window_title: &str,
    heading: &str,
    message: &str,
    confirm_label: &str,
) -> Option<bool> {
    let mut confirm = false;
    let mut open = true;
    egui::Window::new(window_title)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .frame(popup_frame(ctx))
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(heading)
                        .size(18.0)
                        .strong()
                        .color(DANGER_COLOR),
                );
                ui.add_space(8.0);
                ui.label(message);
                ui.label(
                    egui::RichText::new("Cette action est irréversible.")
                        .size(11.0)
                        .color(MUTED_COLOR),
                );
                ui.add_space(16.0);
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(confirm_label)
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(DANGER_COLOR)
                        .min_size(egui::vec2(210.0, 40.0)),
                    )
                    .clicked()
                {
                    confirm = true;
                }
            });
        });
    if confirm {
        Some(true)
    } else if !open {
        Some(false)
    } else {
        None
    }
}

// Affiche une ligne de statut de succès centrée avec une icône check.
fn success_status_row(ui: &mut egui::Ui, message: &str) {
    let font_id = ui.style().text_styles[&egui::TextStyle::Body].clone();
    let text_width = ui.fonts(|fonts| {
        fonts.layout_no_wrap(message.to_owned(), font_id, SUCCESS_CHECK_COLOR).size().x
    });
    let left_padding = ((ui.available_width() - 16.0 - ui.spacing().item_spacing.x - text_width) / 2.0).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(left_padding);
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        let stroke = egui::Stroke::new(2.0_f32, SUCCESS_CHECK_COLOR);
        let origin = icon_rect.left_top();
        ui.painter().line_segment([origin + egui::vec2(2.0, 8.0), origin + egui::vec2(6.0, 12.0)], stroke);
        ui.painter().line_segment([origin + egui::vec2(6.0, 12.0), origin + egui::vec2(14.0, 3.0)], stroke);
        ui.label(egui::RichText::new(message).color(SUCCESS_CHECK_COLOR));
    });
}
