use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Frame, Id, Key, KeyboardShortcut, Modifiers, ScrollArea, Sense, Stroke, StrokeKind, TextBuffer, TextEdit,
    TextFormat, Ui, UiBuilder, Vec2,
};
use puxa_motor::dominio::estado::{Ajustes, Fila};

use super::dialogo::{self, nota, rotulo};
use crate::componentes::{self, Peso, botao, entrada_de, opcao, recado};
use crate::ponte::{Pedido, ler_endereco};
use crate::tema::{self, RAIO, Tokens};
use crate::{formato, icones};

/// Altura de uma linha do campo de endereços e quantas aparecem antes de rolar.
const LINHA: f32 = 18.0;
const LINHAS_A_VISTA: usize = 6;
/// Quantos problemas são escritos por extenso. Os outros continuam marcados no campo.
const PROBLEMAS_ESCRITOS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fim {
    Aberto,
    Cancelou,
    Entrou(u64),
}

/// O formulário de um ou vários endereços, um por linha.
#[derive(Default)]
pub struct Adicionar {
    enderecos: String,
    pub pasta: String,
    /// Sem escolha, um endereço começa na hora e vários vão para a primeira fila.
    fila: Option<Option<String>>,
    /// A pessoa já tentou confirmar: os erros de um endereço só passam a aparecer.
    tentou: bool,
    /// O pedido saiu e a resposta não chegou.
    esperando: bool,
    recusa: Option<String>,
    focou: bool,
}

/// Cada endereço, sem as linhas vazias, com o número da linha em que está.
fn linhas(texto: &str) -> impl Iterator<Item = (usize, &str)> {
    let numeradas = texto.lines().enumerate().map(|(numero, linha)| (numero + 1, linha.trim()));
    numeradas.filter(|(_, linha)| !linha.is_empty())
}

fn problemas(texto: &str) -> Vec<(usize, String)> {
    linhas(texto).filter_map(|(numero, linha)| ler_endereco(linha).err().map(|motivo| (numero, motivo))).collect()
}

impl Adicionar {
    pub fn novo(enderecos: String) -> Self {
        Self { enderecos, ..Self::default() }
    }

    pub fn desenhar(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        resposta: Option<&Result<u64, String>>,
        (ajustes, filas): (&Ajustes, &[Fila]),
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
        let (fim, _) = dialogo::abrir(ui, tokens, "Adicionar download", 560.0, |ui| {
            self.formulario(ui, tokens, (ajustes, filas), pedidos)
        });
        if esc { Fim::Cancelou } else { fim }
    }

    fn formulario(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        (ajustes, filas): (&Ajustes, &[Fila]),
        pedidos: &mut Vec<Pedido>,
    ) -> Fim {
        let quantos = linhas(&self.enderecos).count();
        let varios = quantos > 1;
        // Enquanto se digita o primeiro, o endereço pela metade não é acusado.
        let problemas = if varios || self.tentou { problemas(&self.enderecos) } else { Vec::new() };
        let (endereco, fila) = dialogo::corpo(ui, |ui| {
            rotulo(ui, tokens, "Endereço");
            let endereco = self.campo(ui, tokens, &problemas);
            if !self.focou {
                self.focou = true;
                endereco.request_focus();
            }
            if endereco.changed() {
                self.recusa = None;
            }
            ui.add_space(6.0);
            if let Some(motivo) = &self.recusa {
                let erro = ui.scope(|ui| recado(ui, icones::ERRO, tokens.erro, motivo)).response;
                componentes::anunciar(ui, &erro, motivo);
            } else if !problemas.is_empty() {
                self.apontar(ui, tokens, &problemas, varios);
            } else if varios {
                nota(ui, tokens, &format!("{quantos} endereços. Entram todos juntos."));
            } else {
                nota(ui, tokens, "Para vários, cole um por linha. Shift+Enter abre outra linha.");
            }
            ui.add_space(14.0);
            rotulo(ui, tokens, "Pasta");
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
            ui.add_space(14.0);
            (endereco, self.fila_escolhida(ui, tokens, filas, varios))
        });
        ui.add_space(20.0);
        let pronto = !self.esperando && quantos > 0 && problemas.is_empty();
        let texto = match quantos {
            _ if self.esperando => "Adicionando…".to_owned(),
            0 | 1 => "Adicionar".to_owned(),
            _ => format!("Adicionar {quantos} downloads"),
        };
        // Enter nos campos confirma, como em qualquer formulário.
        let enter = ui.input(|entrada| entrada.key_pressed(Key::Enter) && !entrada.modifiers.shift)
            && (endereco.has_focus() || endereco.lost_focus() || ui.memory(|memoria| memoria.focused().is_none()));
        let (confirmou, cancelou) = dialogo::botoes(ui, tokens, icones::ADICIONAR, &texto, pronto);
        if pronto && (confirmou || enter) {
            self.tentou = true;
            self.recusa = None;
            if self::problemas(&self.enderecos).is_empty() {
                let pasta = self.pasta.trim();
                self.esperando = true;
                self.focou = false;
                pedidos.push(Pedido::Adicionar {
                    urls: linhas(&self.enderecos).map(|(_, linha)| linha.to_owned()).collect(),
                    pasta: (!pasta.is_empty()).then(|| formato::caminho_inteiro(pasta)),
                    fila,
                });
            }
        }
        if cancelou { Fim::Cancelou } else { Fim::Aberto }
    }

    /// Cresce com o texto até algumas linhas e marca as que não servem.
    fn campo(&mut self, ui: &mut Ui, tokens: &Tokens, problemas: &[(usize, String)]) -> eframe::egui::Response {
        let id = Id::unique("endereco");
        let quantas = self.enderecos.split('\n').count().clamp(1, LINHAS_A_VISTA);
        let altura = quantas as f32 * LINHA + 10.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), altura), Sense::hover());
        let borda = if ui.memory(|memoria| memoria.has_focus(id)) {
            Stroke::new(2.0, tokens.laranja_texto)
        } else {
            Stroke::new(1.0, tokens.borda_controle)
        };
        ui.painter().rect(area, RAIO, tokens.superficie, borda, StrokeKind::Inside);
        let miolo = area.shrink2(Vec2::new(8.0, 5.0));
        let mut marcar = |ui: &Ui, texto: &dyn TextBuffer, largura: f32| {
            let mut trabalho = LayoutJob::default();
            trabalho.wrap.max_width = largura;
            trabalho.wrap.break_anywhere = true;
            for (indice, linha) in texto.as_str().split_inclusive('\n').enumerate() {
                let ruim = problemas.iter().any(|(numero, _)| *numero == indice + 1);
                let cor = if ruim { tokens.erro } else { tokens.texto };
                let mut formato = TextFormat::simple(tema::numero(), cor);
                formato.line_height = Some(LINHA);
                if ruim {
                    formato.underline = Stroke::new(1.0, tokens.erro);
                }
                trabalho.append(linha, 0.0, formato);
            }
            ui.fonts_mut(|fontes| fontes.layout_job(trabalho))
        };
        let mut filho = ui.new_child(UiBuilder::new().max_rect(miolo));
        filho.set_clip_rect(miolo.intersect(ui.clip_rect()));
        let rolavel = ScrollArea::vertical().id_salt("enderecos").auto_shrink(false);
        let saida = rolavel.show(&mut filho, |ui| {
            let campo = TextEdit::multiline(&mut self.enderecos)
                .id(id)
                .frame(Frame::NONE)
                .margin(0)
                .font(tema::numero())
                .hint_text("https://exemplo.org/arquivo.iso")
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                // Enter confirma o formulário; a linha nova é com Shift.
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .layouter(&mut marcar);
            ui.add(campo)
        });
        componentes::nomear_rolagem(&filho, saida.id, "Rolar os endereços");
        saida.inner.accessible_name("Endereço")
    }

    fn apontar(&self, ui: &mut Ui, tokens: &Tokens, problemas: &[(usize, String)], varios: bool) {
        let mut texto: Vec<String> = problemas
            .iter()
            .take(PROBLEMAS_ESCRITOS)
            .map(|(numero, motivo)| if varios { format!("Linha {numero}: {motivo}.") } else { formato::frase(motivo) })
            .collect();
        let resto = problemas.len().saturating_sub(PROBLEMAS_ESCRITOS);
        if resto > 0 {
            texto.push(format!("E mais {resto} linhas com erro, marcadas no campo."));
        }
        if varios {
            texto.push("Nada é adicionado até corrigir ou apagar.".to_owned());
        }
        let texto = texto.join("\n");
        let erro = ui.scope(|ui| recado(ui, icones::ERRO, tokens.erro, &texto)).response;
        componentes::anunciar(ui, &erro, &texto);
    }

    /// Onde os downloads entram. Vários de uma vez sempre vão para uma fila, para não começarem
    /// centenas de conexões juntas.
    fn fila_escolhida(&mut self, ui: &mut Ui, tokens: &Tokens, filas: &[Fila], varios: bool) -> Option<String> {
        let padrao = if varios { filas.first().map(|fila| fila.nome.clone()) } else { None };
        let escolhida = match &self.fila {
            Some(escolha) if !varios || escolha.is_some() => escolha.clone(),
            _ => padrao,
        };
        if !varios && opcao(ui, tokens, escolhida.is_none(), "Começar agora") {
            self.fila = Some(None);
        }
        for fila in filas {
            let parada = if fila.ligada { "" } else { " (parada)" };
            let texto = format!("Esperar a vez na fila {}{parada}", fila.nome);
            if opcao(ui, tokens, escolhida.as_ref() == Some(&fila.nome), &texto) {
                self.fila = Some(Some(fila.nome.clone()));
            }
        }
        escolhida
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn lote_aponta_o_numero_da_linha_e_ignora_as_vazias() {
        let texto = "https://exemplo.org/a.iso\n\n  ftp://exemplo.org/b\r\nisto nao\nhttp://u:s@exemplo.org/c\n";
        let linhas_ruins: Vec<usize> = problemas(texto).into_iter().map(|(numero, _)| numero).collect();
        assert_eq!(linhas_ruins, [3, 4, 5]);
        assert_eq!(linhas(texto).count(), 4);
        assert!(problemas("https://exemplo.org/a.iso\n").is_empty());
    }
}
