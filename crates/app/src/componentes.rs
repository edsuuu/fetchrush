//! Peças da janela. Todas têm nome acessível, anel de foco e estado desligado visível.

use std::sync::Arc;

use eframe::egui::accesskit::{Live, Role};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Galley, Id, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit,
    Ui, UiBuilder, Vec2, WidgetInfo, pos2,
};

use crate::icones;
use crate::tema::{self, ALTURA, RAIO, Tokens};

const ICONE: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Peso {
    /// A ação da vez. Uma por área.
    Principal,
    Comum,
    /// Sem contorno, para barras.
    Discreto,
}

/// Botão com ícone e texto.
pub fn botao(ui: &mut Ui, tokens: &Tokens, peso: Peso, icone: char, texto: &str) -> Response {
    desenhar_botao(ui, tokens, peso, icone, texto, false)
}

/// Só o ícone. O texto é o nome acessível e a dica.
pub fn botao_de_icone(ui: &mut Ui, tokens: &Tokens, icone: char, texto: &str) -> Response {
    desenhar_botao(ui, tokens, Peso::Discreto, icone, texto, true).on_hover_text(texto)
}

fn desenhar_botao(ui: &mut Ui, tokens: &Tokens, peso: Peso, icone: char, texto: &str, so_icone: bool) -> Response {
    let ativo = ui.is_enabled();
    let frente = match peso {
        Peso::Principal if ativo => tokens.sobre_laranja,
        _ if ativo => tokens.texto,
        _ => tokens.texto_2.gamma_multiply(0.6),
    };
    let rotulo = (!so_icone).then(|| ui.painter().layout_no_wrap(texto.to_owned(), tema::enfase(), frente));
    let largura = rotulo.as_ref().map_or(ALTURA, |rotulo| 8.0 + ICONE + 6.0 + rotulo.size().x + 12.0);
    let (area, resposta) = ui.allocate_exact_size(Vec2::new(largura, ALTURA), Sense::click());
    resposta.widget_info(|| WidgetInfo::labeled(Role::Button, ativo, texto));

    let tocado = resposta.hovered() || resposta.has_focus();
    let apertado = resposta.is_pointer_button_down_on();
    let (fundo, borda) = match peso {
        _ if !ativo && peso == Peso::Discreto => (Color32::TRANSPARENT, Color32::TRANSPARENT),
        _ if !ativo => (tokens.superficie, tokens.borda),
        Peso::Principal => {
            let mistura = if apertado {
                0.2
            } else if tocado {
                0.1
            } else {
                0.0
            };
            let fundo = tokens.laranja.lerp_to_gamma(Color32::WHITE, mistura);
            (fundo, fundo)
        }
        _ if apertado => (tokens.borda, tokens.borda_controle),
        Peso::Comum if tocado => (tokens.superficie_2, tokens.texto_2),
        Peso::Comum => (tokens.superficie, tokens.borda_controle),
        Peso::Discreto if tocado => (tokens.superficie_2, Color32::TRANSPARENT),
        Peso::Discreto => (Color32::TRANSPARENT, Color32::TRANSPARENT),
    };
    ui.painter().rect(area, RAIO, fundo, Stroke::new(1.0, borda), StrokeKind::Inside);
    let x_do_icone = if so_icone { area.center().x } else { area.left() + 8.0 + ICONE / 2.0 };
    desenhar_icone(ui, pos2(x_do_icone, area.center().y), icone, frente);
    if let Some(rotulo) = rotulo {
        texto_centrado(ui, area.left() + 8.0 + ICONE + 6.0, area, rotulo, frente);
    }
    foco_por_fora(ui, tokens, &resposta);
    resposta
}

/// Um filtro da lateral e quantos downloads ele mostra.
pub struct Aba<'a> {
    pub icone: char,
    pub cor: Color32,
    pub texto: &'a str,
    pub quantos: usize,
    pub escolhida: bool,
    pub so_icone: bool,
}

pub fn aba(ui: &mut Ui, tokens: &Tokens, dados: &Aba) -> Response {
    let &Aba { icone, cor, texto, quantos, escolhida, so_icone } = dados;
    let (area, resposta) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ALTURA), Sense::click());
    resposta.widget_info(|| WidgetInfo::labeled(Role::Tab, ui.is_enabled(), format!("{texto}, {quantos}")));
    ui.ctx().accesskit_node_builder(resposta.id, |no| no.set_selected(escolhida));

    if escolhida || resposta.hovered() {
        ui.painter().rect_filled(area, RAIO, tokens.superficie_2);
    }
    if escolhida {
        let marca = Rect::from_min_size(area.min, Vec2::new(3.0, ALTURA));
        ui.painter().rect_filled(marca, 0.0, tokens.laranja);
    }
    let vazia = quantos == 0 && !escolhida;
    let frente = if vazia { tokens.texto_2 } else { tokens.texto };
    let (x_do_icone, sobra) = if so_icone { (16.0, 6.0) } else { (20.0, 8.0) };
    let centro = pos2(area.left() + x_do_icone, area.center().y);
    desenhar_icone(ui, centro, icone, if vazia { tokens.texto_2 } else { cor });
    // A coluna estreita abrevia a conta, que continua inteira na dica.
    let conta = match quantos {
        1000.. if so_icone => format!("{}k", quantos / 1000),
        _ => quantos.to_string(),
    };
    let canto = pos2(area.right() - sobra, area.center().y);
    ui.painter().text(canto, Align2::RIGHT_CENTER, &conta, tema::numero(), frente);
    if so_icone {
        foco(ui, tokens, &resposta);
        return resposta.on_hover_text(format!("{texto}: {quantos}"));
    }
    let fonte = if escolhida { tema::enfase() } else { tema::corpo() };
    let largura = area.width() - 36.0 - sobra - 7.5 * conta.len() as f32 - 6.0;
    let rotulo = texto_cortado(ui, texto, fonte, frente, largura);
    texto_centrado(ui, area.left() + 36.0, area, rotulo, frente);
    foco(ui, tokens, &resposta);
    resposta
}

/// Campo de formulário. `nome` é o que o leitor de tela diz; `dica` aparece enquanto está vazio.
pub fn entrada(ui: &mut Ui, tokens: &Tokens, id: Id, (nome, dica): (&str, &str), texto: &mut String) -> Response {
    let largura = ui.available_width();
    entrada_de(ui, tokens, id, (nome, dica), texto, largura)
}

pub fn entrada_de(
    ui: &mut Ui,
    tokens: &Tokens,
    id: Id,
    (nome, dica): (&str, &str),
    texto: &mut String,
    largura: f32,
) -> Response {
    let (area, _) = ui.allocate_exact_size(Vec2::new(largura, ALTURA), Sense::hover());
    let borda = if ui.memory(|memoria| memoria.has_focus(id)) {
        Stroke::new(2.0, tokens.laranja_texto)
    } else {
        Stroke::new(1.0, tokens.borda_controle)
    };
    ui.painter().rect(area, RAIO, tokens.superficie, borda, StrokeKind::Inside);
    let miolo = area.shrink2(Vec2::new(8.0, 0.0));
    let campo = TextEdit::singleline(texto)
        .id(id)
        .frame(Frame::NONE)
        .margin(0)
        .font(tema::numero())
        .text_color(tokens.texto)
        .hint_text(RichText::new(dica).font(tema::corpo()).color(tokens.texto_2))
        .align(Align2::LEFT_CENTER)
        // Enter confirma o formulário: o campo não solta o foco, para o rodapé não o levar.
        .return_key(None)
        .min_size(miolo.size())
        .desired_width(miolo.width());
    // Num filho, para o cursor de quem chamou não parar na borda de dentro do campo.
    ui.new_child(UiBuilder::new().max_rect(miolo)).put(miolo, campo).accessible_name(nome)
}

pub fn caixa(ui: &mut Ui, tokens: &Tokens, marcada: &mut bool, texto: &str) -> Response {
    let resposta = ui.checkbox(marcada, texto);
    foco_por_fora(ui, tokens, &resposta);
    resposta
}

pub fn opcao(ui: &mut Ui, tokens: &Tokens, marcada: bool, texto: &str) -> bool {
    let resposta = ui.radio(marcada, texto);
    foco_por_fora(ui, tokens, &resposta);
    resposta.clicked()
}

/// Mensagem que apareceu sozinha: o leitor de tela anuncia sem a pessoa ir até ela.
pub fn anunciar(ui: &Ui, resposta: &Response, texto: &str) {
    resposta.widget_info(|| WidgetInfo::labeled(Role::Alert, true, texto));
    ui.ctx().accesskit_node_builder(resposta.id, |no| no.set_live(Live::Assertive));
}

/// O egui não dá nome à barra de rolagem. `area` é o id da `ScrollArea`.
pub fn nomear_rolagem(ui: &Ui, area: Id, nome: &str) {
    const VERTICAL: usize = 1;
    let barra = area.with(VERTICAL);
    if ui.ctx().read_response(barra).is_some() {
        ui.ctx().accesskit_node_builder(barra, |no| no.set_label(nome));
    }
}

/// Anel de foco por dentro, para o que encosta na borda da área e seria cortado.
pub fn foco(ui: &Ui, tokens: &Tokens, resposta: &Response) {
    anel(ui, tokens, resposta, resposta.rect);
}

/// Anel de foco solto do botão: por cima do laranja ele não apareceria.
pub fn foco_por_fora(ui: &Ui, tokens: &Tokens, resposta: &Response) {
    anel(ui, tokens, resposta, resposta.rect.expand(3.0));
}

fn anel(ui: &Ui, tokens: &Tokens, resposta: &Response, area: Rect) {
    if resposta.has_focus() {
        ui.painter().rect_stroke(area, RAIO, Stroke::new(2.0, tokens.laranja_texto), StrokeKind::Inside);
    }
}

pub fn desenhar_icone(ui: &Ui, centro: Pos2, icone: char, cor: Color32) {
    let galley = ui.painter().layout_no_wrap(icone.to_string(), tema::icone(ICONE), cor);
    // Centra pelo desenho do ícone, não pela linha da fonte.
    let canto = centro - galley.mesh_bounds.center().to_vec2();
    ui.painter().galley(canto, galley, cor);
}

pub fn texto_centrado(ui: &Ui, x: f32, area: Rect, galley: Arc<Galley>, cor: Color32) {
    let y = area.center().y - galley.size().y / 2.0;
    ui.painter().galley(pos2(x, y), galley, cor);
}

/// Uma linha que corta no meio quando não cabe e mostra o texto inteiro na dica.
pub fn linha_de_texto(ui: &mut Ui, texto: &str, fonte: FontId, cor: Color32) -> Response {
    let galley = texto_cortado(ui, texto, fonte, cor, ui.available_width());
    let (area, resposta) = ui.allocate_exact_size(galley.size(), Sense::hover());
    // Para quem ouve, o texto não é cortado.
    resposta.widget_info(|| WidgetInfo::labeled(Role::Label, true, texto));
    let cortado = galley.job.text != texto;
    ui.painter().galley(area.min, galley, cor);
    if cortado { resposta.on_hover_text(texto) } else { resposta }
}

/// Corta no meio: o começo diz o que é e o fim guarda a extensão e o número da parte.
pub fn texto_cortado(ui: &Ui, texto: &str, fonte: FontId, cor: Color32, largura: f32) -> Arc<Galley> {
    let pintor = ui.painter();
    let inteiro = pintor.layout_no_wrap(texto.to_owned(), fonte.clone(), cor);
    if inteiro.size().x <= largura {
        return inteiro;
    }
    let glifos = inteiro.rows.iter().flat_map(|linha| &linha.glyphs);
    let larguras: Vec<f32> = glifos.map(|glifo| glifo.advance_width).collect();
    let letras: Vec<char> = texto.chars().collect();
    let reticencias = pintor.layout_no_wrap("…".to_owned(), fonte.clone(), cor).size().x;
    let (inicio, fim) = corte(&larguras, largura - reticencias);
    let inicio: String = letras.iter().take(inicio).collect();
    let fim: String = letras.iter().skip(letras.len().saturating_sub(fim)).collect();
    pintor.layout_no_wrap(format!("{}…{}", inicio.trim_end(), fim.trim_start()), fonte, cor)
}

/// Quantas letras ficam de cada lado das reticências.
fn corte(larguras: &[f32], disponivel: f32) -> (usize, usize) {
    let (mut inicio, mut fim) = (0, 0);
    let (mut usado_no_inicio, mut usado_no_fim) = (0.0, 0.0);
    while inicio + fim < larguras.len() {
        // Três quintos no começo, que é onde os nomes diferem.
        let pelo_inicio = usado_no_inicio * 2.0 <= usado_no_fim * 3.0;
        let proxima = if pelo_inicio { larguras[inicio] } else { larguras[larguras.len() - 1 - fim] };
        if usado_no_inicio + usado_no_fim + proxima > disponivel {
            break;
        }
        if pelo_inicio {
            inicio += 1;
            usado_no_inicio += proxima;
        } else {
            fim += 1;
            usado_no_fim += proxima;
        }
    }
    (inicio, fim)
}

/// Aviso com ícone, com quebra de linha.
pub fn recado(ui: &mut Ui, icone: char, cor: Color32, texto: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ICONE, 18.0), Sense::hover());
        desenhar_icone(ui, area.center(), icone, cor);
        ui.add(eframe::egui::Label::new(RichText::new(texto).color(cor)).wrap());
    });
}

/// O ícone de uma categoria. As que a pessoa cria usam a pasta.
pub fn icone_da_categoria(nome: &str) -> char {
    match nome {
        "Compactados" => icones::COMPACTADOS,
        "Documentos" => icones::DOCUMENTOS,
        "Música" => icones::MUSICA,
        "Programas" => icones::PROGRAMAS,
        "Vídeos" => icones::VIDEOS,
        _ => icones::PASTA,
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn corte_nunca_passa_da_largura_e_deixa_os_dois_lados() {
        let larguras = vec![6.0; 100];
        assert_eq!(corte(&larguras, 120.0), (12, 8));
        assert_eq!(corte(&larguras, 0.0), (0, 0));
        assert_eq!(corte(&larguras, -5.0), (0, 0));
        assert_eq!(corte(&[], 50.0), (0, 0));
    }
}
