#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

struct Janela;

impl eframe::App for Janela {
    fn ui(&mut self, _ui: &mut egui::Ui, _frame: &mut eframe::Frame) {}
}

fn main() -> eframe::Result {
    eframe::run_native(
        "Puxa",
        eframe::NativeOptions::default(),
        Box::new(|_| Ok(Box::new(Janela))),
    )
}
