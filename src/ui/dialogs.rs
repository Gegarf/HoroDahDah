use super::components::{
    ACCENT_COLOR, DANGER_COLOR, ERROR_COLOR, MUTED_COLOR, SUCCESS_COLOR,
    draw_about_icon, popup_frame, popup_heading, popup_section, success_status_row,
};
use super::TrackerApp;
use eframe::egui;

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
                    ui.add_space(12.0);
                    popup_section(ui, "ACTUALISATION");
                    ui.horizontal(|ui| {
                        ui.label("Fréquence (secondes) :");
                        let response = ui.add(
                            egui::Slider::new(
                                &mut self.options_refresh_seconds,
                                1..=crate::data::MAX_REFRESH_SECONDS,
                            )
                            .show_value(true),
                        );
                        if response.changed() {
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
