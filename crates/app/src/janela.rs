//! Junta a tela e a ponte, e resolve o que é do sistema: escolher e mostrar pasta.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use eframe::egui::{Context, Ui, ViewportCommand};
use puxa_motor::Tempos;

use crate::ponte::{Pedido, Ponte};
use crate::telas::Tela;

pub struct Janela {
    tela: Tela,
    ponte: Ponte,
}

impl Janela {
    /// Sem `com_api`, a porta da extensão não é aberta: é como os testes não disputam a 4260.
    pub fn abrir(contexto: &Context, dados: PathBuf, tempos: Tempos, com_api: bool) -> Self {
        let contexto = contexto.clone();
        let ponte = Ponte::abrir(dados, tempos, com_api, move || contexto.request_repaint());
        Self { tela: Tela::default(), ponte }
    }

    pub fn ponte(&self) -> &Ponte {
        &self.ponte
    }

    pub fn desenhar(&mut self, ui: &mut Ui) {
        let pedidos = self.tela.desenhar(ui, &self.ponte.quadro());
        for pedido in pedidos {
            match pedido {
                Pedido::EscolherPasta => {
                    if let Some(pasta) = rfd::FileDialog::new().pick_folder() {
                        self.tela.escolher_pasta(&pasta);
                    }
                }
                Pedido::MostrarNaPasta(caminho) => {
                    if let Err(motivo) = mostrar_na_pasta(&caminho) {
                        self.ponte.queixar(motivo);
                    }
                }
                Pedido::Fechar => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                pedido => self.ponte.pedir(pedido),
            }
            ui.ctx().request_repaint();
        }
    }

    /// Espera o progresso ir para o disco.
    pub fn fechar(&mut self) {
        self.ponte.fechar();
    }
}

/// Abre a pasta no gerenciador de arquivos, com o arquivo selecionado quando o sistema deixa.
fn mostrar_na_pasta(caminho: &Path) -> Result<(), String> {
    let e_arquivo = caminho.is_file();
    let pasta = if e_arquivo { caminho.parent().unwrap_or(caminho) } else { caminho };
    if !pasta.is_dir() {
        return Err(format!("a pasta {} não existe", crate::formato::caminho_curto(pasta)));
    }
    let mut comando;
    if cfg!(target_os = "macos") {
        comando = Command::new("open");
        // `-R` só mostra: `open` sem ele executaria o arquivo que veio da rede.
        comando.arg("-R").arg(caminho);
        if !e_arquivo {
            comando = Command::new("open");
            comando.args(["-a", "Finder"]).arg(pasta);
        }
    } else if cfg!(windows) {
        comando = Command::new("explorer");
        comando.arg(pasta);
    } else {
        comando = Command::new("xdg-open");
        comando.arg(pasta);
    }
    let mut filho = comando.spawn().map_err(|erro| format!("não deu para abrir a pasta: {erro}"))?;
    // Sem esperar aqui, para não travar a janela, e sem deixar o processo zumbi.
    thread::spawn(move || filho.wait());
    Ok(())
}
