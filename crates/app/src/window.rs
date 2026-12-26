//! Junta a tela e a ponte, e resolve o que é do sistema: escolher e mostrar pasta.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use eframe::egui::{Context, Ui, ViewportCommand};
use fetchrush_engine::Timings;

use crate::bridge::{Bridge, Request};
use crate::screens::Screen;

pub struct Window {
    screen: Screen,
    bridge: Bridge,
}

impl Window {
    /// Sem `with_api`, a porta da extensão não é aberta: é como os testes não disputam a 4260.
    pub fn open(context: &Context, data: PathBuf, timings: Timings, with_api: bool) -> Self {
        let context = context.clone();
        let bridge = Bridge::open(data, timings, with_api, move || context.request_repaint());
        Self { screen: Screen::default(), bridge }
    }

    pub fn bridge(&self) -> &Bridge {
        &self.bridge
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let requests = self.screen.draw(ui, &self.bridge.board());
        for request in requests {
            match request {
                Request::ChooseFolder => {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.screen.choose_folder(&folder);
                    }
                }
                Request::RevealInFolder(path) => {
                    if let Err(reason) = reveal_in_folder(&path) {
                        self.bridge.complain(reason);
                    }
                }
                Request::Close => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                request => self.bridge.ask(request),
            }
            ui.ctx().request_repaint();
        }
    }

    /// Espera o progresso ir para o disco.
    pub fn close(&mut self) {
        self.bridge.close();
    }
}

/// Abre a pasta no gerenciador de arquivos, com o arquivo selecionado quando o sistema deixa.
fn reveal_in_folder(path: &Path) -> Result<(), String> {
    let is_file = path.is_file();
    let folder = if is_file { path.parent().unwrap_or(path) } else { path };
    if !folder.is_dir() {
        return Err(format!("a pasta {} não existe", crate::format::short_path(folder)));
    }
    let mut command;
    if cfg!(target_os = "macos") {
        command = Command::new("open");
        // `-R` só mostra: `open` sem ele executaria o arquivo que veio da rede.
        command.arg("-R").arg(path);
        if !is_file {
            command = Command::new("open");
            command.args(["-a", "Finder"]).arg(folder);
        }
    } else if cfg!(windows) {
        command = Command::new("explorer");
        command.arg(folder);
    } else {
        command = Command::new("xdg-open");
        command.arg(folder);
    }
    let mut child = command.spawn().map_err(|error| format!("não deu para abrir a pasta: {error}"))?;
    // Sem esperar aqui, para não travar a janela, e sem deixar o processo zumbi.
    thread::spawn(move || child.wait());
    Ok(())
}
