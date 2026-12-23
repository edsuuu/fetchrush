//! Ajustes: conexões, limite, pasta padrão, aparência e a ligação com a extensão do navegador.

use std::num::NonZeroU64;

use eframe::egui::{Id, Key, Modifiers, RichText, Ui};
use puxa_motor::CONEXOES;
use puxa_motor::dominio::estado::{Ajustes, Tema};

use super::dialogo::{self, nota, rotulo};
use crate::componentes::{self, Peso, botao, caixa, entrada_de, opcao, recado};
use crate::ponte::{EstadoDaApi, Pedido};
use crate::tema::{self, Tokens};
use crate::{formato, icones};

const KIB: u64 = 1024;

/// O rascunho dos ajustes. Nada vale antes de "Salvar".
#[derive(Default)]
pub struct Formulario {
    conexoes: String,
    /// Em KiB por segundo.
    limite: String,
    pub pasta: String,
    tema: Tema,
    reduzir_movimento: bool,
    porta: String,
    /// O pedido saiu e a resposta não chegou.
    esperando: bool,
    recusa: Option<Result<String, String>>,
    copiado: bool,
}

impl Formulario {
    pub fn de(ajustes: &Ajustes) -> Self {
        Self {
            conexoes: ajustes.conexoes.to_string(),
            limite: ajustes.limite.map_or_else(String::new, |limite| (limite.get() / KIB).to_string()),
            pasta: ajustes.pasta_padrao.as_deref().map(formato::caminho_curto).unwrap_or_default(),
            tema: ajustes.tema,
            reduzir_movimento: ajustes.reduzir_movimento,
            porta: ajustes.porta.to_string(),
            ..Self::default()
        }
    }

    fn montar(&self) -> Result<Ajustes, String> {
        let conexoes = self.conexoes.trim().parse().ok().filter(|quantas| CONEXOES.contains(quantas));
        let Some(conexoes) = conexoes else {
            return Err("Conexões: um número de 1 a 16.".to_owned());
        };
        let limite = match self.limite.trim() {
            "" => None,
            texto => {
                let kib: u64 = texto.parse().map_err(|_| "Limite: só o número, em KiB/s, ou vazio.")?;
                NonZeroU64::new(kib.saturating_mul(KIB))
            }
        };
        let porta = self.porta.trim().parse().ok().filter(|porta| *porta > 0);
        let Some(porta) = porta else {
            return Err("Porta: um número de 1 a 65535.".to_owned());
        };
        let pasta = self.pasta.trim();
        let pasta_padrao = (!pasta.is_empty()).then(|| formato::caminho_inteiro(pasta));
        let (tema, reduzir_movimento) = (self.tema, self.reduzir_movimento);
        Ok(Ajustes { conexoes, limite, pasta_padrao, tema, reduzir_movimento, porta })
    }

    /// Devolve se o diálogo fechou.
    pub fn desenhar(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        resposta: Option<&Result<u64, String>>,
        api: &EstadoDaApi,
        pedidos: &mut Vec<Pedido>,
    ) -> bool {
        if let Some(resposta) = resposta.filter(|_| self.esperando) {
            match resposta {
                Ok(_) => return true,
                Err(motivo) => {
                    self.esperando = false;
                    self.recusa = Some(Err(formato::frase(motivo)));
                }
            }
        }
        let esc = ui.input_mut(|entrada| entrada.consume_key(Modifiers::NONE, Key::Escape));
        let (fechou, _) = dialogo::abrir(ui, tokens, "Ajustes", 640.0, |ui| {
            dialogo::corpo(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 32.0;
                    let coluna = (ui.available_width() - 32.0) / 2.0;
                    ui.vertical(|ui| {
                        ui.set_width(coluna);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.dos_downloads(ui, tokens, pedidos);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(coluna);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.da_extensao(ui, tokens, api);
                    });
                });
            });
            if let Some(recusa) = &self.recusa {
                dialogo::resultado(ui, tokens, recusa);
            }
            ui.add_space(20.0);
            // Antes dos botões, que podem receber o foco neste mesmo quadro.
            let enter = dialogo::enter_no_formulario(ui);
            let (salvar, cancelar) = dialogo::botoes(ui, tokens, icones::SALVAR, "Salvar", !self.esperando);
            if salvar || (enter && !self.esperando) {
                match self.montar() {
                    Ok(ajustes) => {
                        self.recusa = None;
                        self.esperando = true;
                        pedidos.push(Pedido::Ajustar(Box::new(ajustes)));
                    }
                    Err(motivo) => self.recusa = Some(Err(motivo)),
                }
            }
            cancelar
        });
        esc || fechou
    }

    fn dos_downloads(&mut self, ui: &mut Ui, tokens: &Tokens, pedidos: &mut Vec<Pedido>) {
        rotulo(ui, tokens, "Conexões por download");
        let nomes = ("Conexões por download", "1 a 16");
        entrada_de(ui, tokens, Id::unique("conexoes"), nomes, &mut self.conexoes, 72.0);
        ui.add_space(14.0);
        rotulo(ui, tokens, "Limite de velocidade (KiB/s)");
        let nomes = ("Limite de velocidade em KiB por segundo", "sem limite");
        entrada_de(ui, tokens, Id::unique("limite"), nomes, &mut self.limite, 128.0);
        ui.add_space(4.0);
        nota(ui, tokens, "Vale para a soma de todos. 1024 é 1 MiB/s.");
        ui.add_space(14.0);
        rotulo(ui, tokens, "Pasta padrão");
        ui.horizontal(|ui| {
            let largura = ui.available_width() - 102.0;
            let nomes = ("Pasta padrão", "Downloads");
            entrada_de(ui, tokens, Id::unique("pasta-padrao"), nomes, &mut self.pasta, largura);
            if botao(ui, tokens, Peso::Comum, icones::PASTA, "Escolher").clicked() {
                pedidos.push(Pedido::EscolherPasta);
            }
        });
        ui.add_space(14.0);
        rotulo(ui, tokens, "Tema");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (tema, texto) in [(Tema::Escuro, "Escuro"), (Tema::Claro, "Claro")] {
                if opcao(ui, tokens, self.tema == tema, texto) {
                    self.tema = tema;
                }
            }
        });
        ui.add_space(4.0);
        caixa(ui, tokens, &mut self.reduzir_movimento, "Reduzir movimento");
    }

    fn da_extensao(&mut self, ui: &mut Ui, tokens: &Tokens, api: &EstadoDaApi) {
        rotulo(ui, tokens, "Extensão do navegador");
        match api {
            EstadoDaApi::NoAr { porta, .. } => {
                let texto = format!("Esta janela atende a extensão em 127.0.0.1:{porta}.");
                recado(ui, icones::CONCLUIDO, tokens.ok, &texto);
            }
            EstadoDaApi::Falhou { porta, motivo } => {
                let texto = format!(
                    "A porta {porta} não abriu: {motivo}. Os downloads seguem, mas a extensão não conecta. \
                     Troque a porta, ou feche o outro programa, e salve."
                );
                recado(ui, icones::ALERTA, tokens.erro, &texto);
            }
            EstadoDaApi::Desligada => nota(ui, tokens, "A extensão está desligada nesta janela."),
        }
        ui.add_space(14.0);
        rotulo(ui, tokens, "Porta");
        entrada_de(ui, tokens, Id::unique("porta"), ("Porta", "4260"), &mut self.porta, 96.0);
        let EstadoDaApi::NoAr { token, .. } = api else { return };
        ui.add_space(14.0);
        rotulo(ui, tokens, "Token");
        // Só o fim: basta para conferir, e a tela pode ser mostrada a alguém.
        let fim: String = token.chars().skip(token.chars().count().saturating_sub(4)).collect();
        ui.label(RichText::new(format!("••••••••••••{fim}")).font(tema::numero()).color(tokens.texto));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if botao(ui, tokens, Peso::Comum, icones::COPIAR, "Copiar token").clicked() {
                ui.ctx().copy_text(token.clone());
                self.copiado = true;
            }
        });
        if self.copiado {
            ui.add_space(6.0);
            let texto = "Copiado. Cole nas opções da extensão.";
            let resposta = ui.scope(|ui| recado(ui, icones::CONCLUIDO, tokens.ok, texto)).response;
            componentes::anunciar(ui, &resposta, texto);
        }
    }
}

#[cfg(test)]
mod testes {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn abrir_e_salvar_nao_muda_nada_e_o_que_nao_serve_e_dito() {
        let ajustes = Ajustes {
            limite: NonZeroU64::new(512 * KIB),
            pasta_padrao: Some(PathBuf::from("/dados/baixados")),
            reduzir_movimento: true,
            ..Ajustes::default()
        };
        assert_eq!(Formulario::de(&ajustes).montar().unwrap(), ajustes);
        assert_eq!(Formulario { limite: "0".to_owned(), ..Formulario::de(&ajustes) }.montar().unwrap().limite, None);

        let recusas = [
            (Formulario { conexoes: "17".to_owned(), ..Formulario::de(&ajustes) }, "1 a 16"),
            (Formulario { limite: "1m".to_owned(), ..Formulario::de(&ajustes) }, "Limite"),
            (Formulario { porta: "0".to_owned(), ..Formulario::de(&ajustes) }, "Porta"),
            (Formulario { porta: "70000".to_owned(), ..Formulario::de(&ajustes) }, "Porta"),
        ];
        for (formulario, trecho) in recusas {
            let motivo = formulario.montar().unwrap_err();
            assert!(motivo.contains(trecho), "{motivo}");
        }
    }
}
