use eframe::egui;
use std::{fs, path::PathBuf, time::Duration};

pub(super) const ACCENT_COLOR: egui::Color32 = egui::Color32::from_rgb(183, 146, 0);

#[derive(Clone, Copy)]
pub(super) struct ThemePalette {
    pub(super) dark_mode: bool,
    pub(super) panel_fill: egui::Color32,
    pub(super) surface_fill: egui::Color32,
    pub(super) foreground: egui::Color32,
    pub(super) summary_stroke: egui::Color32,
    pub(super) worked_hours_fill: egui::Color32,
    pub(super) worked_hours_foreground: egui::Color32,
    pub(super) low_rate: (egui::Color32, egui::Color32),
    pub(super) valid_rate: (egui::Color32, egui::Color32),
    pub(super) missing_rate: (egui::Color32, egui::Color32),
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
pub(super) const WINDOW_RESTORE_TIMEOUT: Duration = Duration::from_secs(2);
// Étapes disponibles lors de l'ajout d'une mission à un projet.
pub(super) const SUB_MISSION_STAGES: [&str; 5] = [
    "Esquisse",
    "Avant-Projet",
    "Projet",
    "Chantier",
    "Administratif",
];

pub(super) fn draw_editor_error(ui: &mut egui::Ui, error: Option<&str>) -> bool {
    let Some(error) = error else {
        return false;
    };
    ui.label(egui::RichText::new(error).color(ui.visuals().error_fg_color));
    ui.button("Réessayer l’enregistrement").clicked()
}

// Formate le compteur d’heures avec le singulier ou le pluriel approprié.
pub(super) fn worked_hours_label(hours: u64) -> String {
    if hours == 1 {
        "1 heure travaillée".to_owned()
    } else {
        format!("{hours} heures travaillées")
    }
}

impl ThemePalette {
    pub(super) fn for_mode(dark_mode: bool) -> Self {
        if dark_mode { DARK_THEME } else { LIGHT_THEME }
    }

    pub(super) fn rate_colors(
        self,
        is_low: bool,
        has_rate: bool,
    ) -> (egui::Color32, egui::Color32) {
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
pub(super) fn draw_hourly_rate_value(
    ui: &mut egui::Ui,
    hourly_rate: Option<f64>,
    palette: ThemePalette,
) {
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
pub(super) fn draw_project_hourly_rate(
    ui: &mut egui::Ui,
    hourly_rate: Option<f64>,
    palette: ThemePalette,
) {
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
pub(super) fn apply_visuals(ctx: &egui::Context, palette: ThemePalette) {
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
pub(super) fn popup_frame(ctx: &egui::Context) -> egui::Frame {
    let visuals = ctx.style().visuals.clone();
    egui::Frame::none()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .rounding(visuals.window_rounding)
        .inner_margin(egui::Margin::same(16.0))
        .shadow(visuals.window_shadow)
}

// Affiche le titre, le sous-titre et le séparateur des fenêtres modales.
pub(super) fn popup_heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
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
pub(super) fn popup_section(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(11.0)
            .strong()
            .color(ACCENT_COLOR),
    );
    ui.add_space(8.0);
}

// Charge Calibri sur Windows; en cas d'échec, egui conserve sa police intégrée.
pub(super) fn install_calibri_font(ctx: &egui::Context) {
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
pub(super) fn draw_app_icon(ui: &mut egui::Ui, icon: &egui::TextureHandle) {
    ui.image((icon.id(), egui::vec2(38.0, 38.0)));
}

// Dessine le symbole d’information du bouton « À propos ».
pub(super) fn draw_about_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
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
pub(super) fn draw_gear_icon(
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
pub(super) fn draw_theme_icon(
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
pub(super) fn draw_plus_minus_icon(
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
pub(super) fn icon_action_button(ui: &mut egui::Ui, tooltip: &str, size: f32) -> egui::Response {
    let fill = ui.visuals().widgets.inactive.bg_fill;
    ui.add(
        egui::Button::new("")
            .fill(fill)
            .min_size(egui::vec2(size, size)),
    )
    .on_hover_text(tooltip)
}

// Dessine un crayon en contour en utilisant le fond du bouton pour son détail.
pub(super) fn draw_edit_icon(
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
pub(super) fn draw_trash_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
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
pub(super) fn draw_comment_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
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
pub(super) fn make_window_icon() -> egui::IconData {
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
pub(super) fn point_segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    let t = (((px - ax) * dx + (py - ay) * dy) / length_squared).clamp(0.0, 1.0);
    ((px - (ax + t * dx)).powi(2) + (py - (ay + t * dy)).powi(2)).sqrt()
}

// Indique si le taux est inférieur au seuil d’alerte défini par l’application.
pub(super) fn is_below_hourly_rate(rate: f64) -> bool {
    rate < LOW_HOURLY_RATE_EUR
}

// Formate un montant avec deux décimales et une virgule comme séparateur.
pub(super) fn format_number(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}

// Ajoute l’unité €/h à une valeur formatée.
pub(super) fn format_rate(value: f64) -> String {
    format!("{} €/h", format_number(value))
}

// Construit une carte récapitulative avec le style commun du tableau de bord.
pub(super) fn summary_card(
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
}
