use super::components::{
    ACCENT_COLOR, MUTED_COLOR, SUBTLE_COLOR, ThemePalette, WARNING_COLOR, draw_about_icon,
    draw_app_icon, draw_gear_icon, draw_theme_icon, format_number, format_rate,
    icon_action_button_with_fill, is_below_hourly_rate,
};
use super::{TrackerApp, UiActions};
use eframe::egui;

pub(super) fn draw_header(
    ui: &mut egui::Ui,
    app: &TrackerApp,
    theme: ThemePalette,
    mut actions: UiActions,
) -> UiActions {
    egui::Frame::group(ui.style())
        .fill(theme.surface_fill)
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                draw_app_icon(ui, &app.app_icon);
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
                        let update_available = app.available_update.is_some();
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
                            actions.open_about = true;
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
                            actions.toggle_dark_mode = true;
                        }
                        let options = icon_action_button_with_fill(ui, "Options", 38.0, control);
                        draw_gear_icon(ui.painter(), options.rect, icon_color, control);
                        if options.clicked() {
                            actions.open_options = true;
                        }
                    },
                );
            });
        });
    ui.add_space(14.0);
    let totals = &app.overview.totals;
    let average_rate = totals.hourly_rate();
    let rate = average_rate.map(format_rate).unwrap_or_else(|| "—".to_owned());
    let rate_is_low = average_rate.is_some_and(is_below_hourly_rate);
    ui.columns(3, |columns| {
        summary_card(&mut columns[0], "TAUX HORAIRE MOYEN", &rate, "Valeur travaillée ÷ heures", rate_is_low);
        summary_card(&mut columns[1], "HEURES TRAVAILLÉES", &format!("{} h", totals.hours), "Tous les projets", false);
        summary_card(&mut columns[2], "PROJETS", &app.projects.len().to_string(), &format!("Valeur : {} €", format_number(totals.valuation)), false);
    });
    ui.add_space(15.0);

    actions
}

// Construit une carte récapitulative avec le style commun du tableau de bord.
fn summary_card(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    detail: &str,
    rate_is_low: bool,
) {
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
                    .color(SUBTLE_COLOR),
            );
            ui.label(
                egui::RichText::new(value)
                    .size(20.0)
                    .strong()
                    .color(if rate_is_low {
                        WARNING_COLOR
                    } else {
                        palette.foreground
                    }),
            );
            if rate_is_low {
                ui.label(
                    egui::RichText::new("ALERTE : taux sous 80 €/h")
                        .size(10.0)
                        .strong()
                        .color(WARNING_COLOR),
                );
            }
            ui.label(
                egui::RichText::new(detail)
                    .size(10.0)
                    .color(MUTED_COLOR),
            );
        });
}
