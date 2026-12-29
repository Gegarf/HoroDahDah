#![windows_subsystem = "windows"]

mod data;
mod ui;
mod update;

fn main() -> eframe::Result<()> {
    ui::lancer()
}
