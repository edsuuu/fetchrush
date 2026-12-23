use eframe::egui::{Id, Key, Modifiers, RichText, Ui};
use puxa_motor::dominio::estado::{Ajustes, FILA_PRINCIPAL};

use super::dialogo;
use crate::componentes::{self, Peso, botao, entrada, entrada_de, opcao, recado};
use crate::ponte::Pedido;
use crate::tema::{self, Tokens};
use crate::{formato, icones};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fim {
    Aberto,
    Cancelou,
    Entrou(u64),
}

/// O formulário de um endereço.
#[derive(Default)]
pub struct Adicionar {
    endereco: String,
    pub pasta: String,
    na_fila: bool,
    /// O pedido saiu e a resposta não chegou.
    esperando: bool,
    recusa: Option<String>,
    focou: bool,
}

impl Adicionar {
    pub fn novo(endereco: String) -> Self {
        Self { endereco, ..Self::default() }
    }

    pub fn desenhar(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        resposta: Option<&Result<u64, String>>,
        ajustes: &Ajustes,
        pedidos: &mut Vec<Pedido>,
    ) -> Fim {
        if self.esperando {
            match resposta {
                Some(Ok(id)) => return Fim::Entrou(*id),
                Some(Err(motivo)) => {
                    self.recusa = Some(formato::frase(motivo));
                    self.esperando = false;
                    // De volta ao campo, para corrigir.
                    self.focou = false;
                }
                None => {}
            }
        }
        // Só fecha por botão ou Esc: um clique fora não pode jogar fora o que foi digitado.
        let esc = ui.input_mut(|entrada| entrada.consume_key(Modifiers::NONE, Key::Escape));
        let (fim, _) =
            dialogo::abrir(ui, tokens, "Adicionar download", 560.0, |ui| self.formulario(ui, tokens, ajustes, pedidos));
        if esc { Fim::Cancelou } else { fim }
    }

    fn formulario(&mut self, ui: &mut Ui, tokens: &Tokens, ajustes: &Ajustes, pedidos: &mut Vec<Pedido>) -> Fim {
        let rotulo = |ui: &mut Ui, texto: &str| {
            ui.label(RichText::new(texto).font(tema::enfase()).color(tokens.texto));
            ui.add_space(6.0);
        };
        rotulo(ui, "Endereço");
        let id = Id::unique("endereco");
        let nomes = ("Endereço", "https://exemplo.org/arquivo.iso");
        let endereco = entrada(ui, tokens, id, nomes, &mut self.endereco);
        if !self.focou {
            self.focou = true;
            endereco.request_focus();
        }
        if endereco.changed() {
            self.recusa = None;
        }
        if let Some(motivo) = &self.recusa {
            ui.add_space(6.0);
            let erro = ui.scope(|ui| recado(ui, icones::ERRO, tokens.erro, motivo)).response;
            componentes::anunciar(ui, &erro, motivo);
        }
        ui.add_space(16.0);
        rotulo(ui, "Pasta");
        ui.horizontal(|ui| {
            let largura = ui.available_width() - 102.0;
            let id = Id::unique("pasta");
            let padrao = ajustes.pasta_padrao.as_deref().map(formato::caminho_curto);
            let dica = format!("{}, separado por categoria", padrao.as_deref().unwrap_or("Downloads"));
            let pasta = entrada_de(ui, tokens, id, ("Pasta", &dica), &mut self.pasta, largura);
            if pasta.changed() {
                self.recusa = None;
            }
            if botao(ui, tokens, Peso::Comum, icones::PASTA, "Escolher").clicked() {
                pedidos.push(Pedido::EscolherPasta);
            }
        });
        ui.add_space(16.0);
        if opcao(ui, tokens, !self.na_fila, "Começar agora") {
            self.na_fila = false;
        }
        if opcao(ui, tokens, self.na_fila, &format!("Esperar a vez na fila {FILA_PRINCIPAL}")) {
            self.na_fila = true;
        }
        ui.add_space(24.0);
        let pronto = !self.esperando && !self.endereco.trim().is_empty();
        let texto = if self.esperando { "Adicionando…" } else { "Adicionar" };
        // Enter nos campos confirma, como em qualquer formulário.
        let enter = ui.input(|entrada| entrada.key_pressed(Key::Enter))
            && (endereco.lost_focus() || ui.memory(|memoria| memoria.focused().is_none()));
        let (confirmou, cancelou) = dialogo::botoes(ui, tokens, icones::ADICIONAR, texto, pronto);
        if pronto && (confirmou || enter) {
            let pasta = self.pasta.trim();
            self.recusa = None;
            self.esperando = true;
            self.focou = false;
            pedidos.push(Pedido::Adicionar {
                url: self.endereco.trim().to_owned(),
                pasta: (!pasta.is_empty()).then(|| formato::caminho_inteiro(pasta)),
                agora: !self.na_fila,
            });
        }
        if cancelou { Fim::Cancelou } else { Fim::Aberto }
    }
}
