//! O que os diálogos têm em comum: moldura, título, rótulos, recados e a linha de botões.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, Frame, Id, Key, Layout, Modal, RichText, ScrollArea, TextEdit, Ui, UiKind, Vec2, WidgetInfo,
};

use crate::componentes::{self, Peso, botao};
use crate::icones;
use crate::tema::{self, Tokens};

/// Margens, título, respiro, recado e botões: o que sobra da janela é do corpo, que rola.
const FORA_DO_CORPO: f32 = 216.0;
/// Coluna da lista nos diálogos de filas e de categorias.
const LARGURA_DA_LISTA: f32 = 208.0;

/// Devolve o que o conteúdo devolveu e se a pessoa apertou Esc ou clicou fora.
pub fn abrir<T>(
    ui: &Ui,
    tokens: &Tokens,
    titulo: &str,
    largura: f32,
    conteudo: impl FnOnce(&mut Ui) -> T,
) -> (T, bool) {
    let moldura = Frame::new()
        .fill(tokens.superficie)
        .stroke((1.0, tokens.borda_controle))
        .corner_radius(tema::RAIO)
        .inner_margin(24);
    let janela = Modal::new(Id::unique("dialogo")).backdrop_color(tema::CORTINA).frame(moldura).show(ui.ctx(), |ui| {
        ui.set_width(largura.min(ui.ctx().content_rect().width() - 64.0));
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
        // O papel de diálogo é do egui, no nó de fora; faltam o nome e o aviso de que o resto espera.
        let fora = ui.stack().iter().find(|camada| camada.kind() == Some(UiKind::Modal));
        if let Some(fora) = fora.map(|camada| camada.unique_id) {
            ui.ctx().accesskit_node_builder(fora, |no| {
                no.set_label(titulo);
                no.set_modal();
            });
        }
        ui.label(RichText::new(titulo.to_uppercase()).font(tema::titulo()).color(tokens.texto));
        ui.add_space(16.0);
        conteudo(ui)
    });
    let fechar = janela.should_close();
    (janela.inner, fechar)
}

/// O miolo que rola quando a janela é baixa. O que vem depois dele fica sempre à vista.
pub fn corpo<T>(ui: &mut Ui, conteudo: impl FnOnce(&mut Ui) -> T) -> T {
    let altura = ui.ctx().content_rect().height() - FORA_DO_CORPO;
    // O mínimo também: sem ele o egui não passa do tamanho inicial de uma área, 400 px.
    let rolavel = ScrollArea::vertical().id_salt("corpo").max_height(altura).min_scrolled_height(altura);
    let saida = rolavel.auto_shrink([false, true]).show(ui, |ui| {
        let feito = conteudo(ui);
        mostrar_o_foco(ui);
        feito
    });
    componentes::nomear_rolagem(ui, saida.id, "Rolar o formulário");
    saida.inner
}

/// O egui não rola sozinho até quem o Tab alcançou. Só com Tab: o foco posto na abertura fica no
/// rodapé, e rolar até ele esconderia o começo do formulário.
fn mostrar_o_foco(ui: &Ui) {
    let chave = Id::unique("foco-a-mostrar");
    // O egui muda o foco no próprio quadro da tecla ou no seguinte: no seguinte já dá para ler.
    if ui.input(|entrada| entrada.key_pressed(Key::Tab)) {
        ui.data_mut(|dados| dados.insert_temp(chave, true));
        ui.ctx().request_repaint();
        return;
    }
    if ui.data_mut(|dados| dados.remove_temp::<bool>(chave)).is_none() {
        return;
    }
    let foco = ui.memory(|memoria| memoria.focused());
    let Some(resposta) = foco.and_then(|foco| ui.ctx().read_response(foco)) else { return };
    if resposta.layer_id == ui.layer_id() {
        ui.scroll_to_rect(resposta.rect, None);
    }
}

/// Lista à esquerda e formulário do escolhido à direita. `estado` é de quem chama e vai aos dois.
pub fn em_duas_colunas<E>(
    ui: &mut Ui,
    tokens: &Tokens,
    nome_da_lista: &str,
    estado: &mut E,
    lista: impl FnOnce(&mut Ui, &mut E),
    formulario: impl FnOnce(&mut Ui, &mut E),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let esquerda =
            ui.allocate_ui_with_layout(Vec2::new(LARGURA_DA_LISTA, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(LARGURA_DA_LISTA);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.ctx().accesskit_node_builder(ui.unique_id(), |no| {
                    no.set_role(Role::TabList);
                    no.set_label(nome_da_lista);
                });
                lista(ui, estado);
            });
        ui.add_space(33.0);
        let largura = ui.available_width();
        let direita = ui.allocate_ui_with_layout(Vec2::new(largura, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(largura);
            ui.spacing_mut().item_spacing.x = 8.0;
            formulario(ui, estado);
        });
        let x = esquerda.response.rect.right() + 16.0;
        let ate = esquerda.response.rect.bottom().max(direita.response.rect.bottom());
        ui.painter().vline(x, esquerda.response.rect.top()..=ate, (1.0, tokens.borda));
    });
}

pub fn rotulo(ui: &mut Ui, tokens: &Tokens, texto: &str) {
    ui.label(RichText::new(texto).font(tema::enfase()).color(tokens.texto));
    ui.add_space(6.0);
}

/// Texto de apoio, com quebra de linha.
pub fn nota(ui: &mut Ui, tokens: &Tokens, texto: &str) {
    ui.add(eframe::egui::Label::new(RichText::new(texto).font(tema::legenda()).color(tokens.texto_2)).wrap());
}

/// O que deu certo ou errado no último pedido, anunciado para quem não está olhando.
pub fn resultado(ui: &mut Ui, tokens: &Tokens, resultado: &Result<String, String>) {
    let (icone, cor, texto) = match resultado {
        Ok(texto) => (icones::CONCLUIDO, tokens.ok, texto),
        Err(texto) => (icones::ERRO, tokens.erro, texto),
    };
    ui.add_space(12.0);
    let resposta = ui.scope(|ui| componentes::recado(ui, icone, cor, texto)).response;
    if resultado.is_ok() {
        resposta.widget_info(|| WidgetInfo::labeled(Role::Status, true, texto));
    } else {
        componentes::anunciar(ui, &resposta, texto);
    }
}

/// Enter num campo, ou sem foco em nada, confirma o formulário. Num botão, aperta o botão.
pub fn enter_no_formulario(ui: &Ui) -> bool {
    let foco = ui.memory(|memoria| memoria.focused());
    ui.input(|entrada| entrada.key_pressed(Key::Enter) && !entrada.modifiers.shift)
        && foco.is_none_or(|foco| TextEdit::load_state(ui.ctx(), foco).is_some())
}

/// Devolve se a pessoa confirmou e se cancelou.
pub fn botoes(ui: &mut Ui, tokens: &Tokens, icone: char, confirmar: &str, pronto: bool) -> (bool, bool) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let sim = ui.add_enabled_ui(pronto, |ui| botao(ui, tokens, Peso::Principal, icone, confirmar)).inner;
        let nao = botao(ui, tokens, Peso::Comum, icones::FECHAR, "Cancelar");
        focar_ao_abrir(ui, nao.id);
        (sim.clicked(), nao.clicked())
    })
    .inner
}

/// O que um formulário que fica aberto pede.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acao {
    Nada,
    Salvar,
    Remover,
    Fechar,
}

/// Salvar e fechar à direita; remover, quando dá, à esquerda.
pub fn rodape(ui: &mut Ui, tokens: &Tokens, salvar: &str, pronto: bool, remover: Option<&str>) -> Acao {
    ui.add_space(20.0);
    let enter = enter_no_formulario(ui);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let mut acao = Acao::Nada;
        let sim = ui.add_enabled_ui(pronto, |ui| botao(ui, tokens, Peso::Principal, icones::SALVAR, salvar)).inner;
        if sim.clicked() || (pronto && enter) {
            acao = Acao::Salvar;
        }
        let fechar = botao(ui, tokens, Peso::Comum, icones::FECHAR, "Fechar");
        if fechar.clicked() {
            acao = Acao::Fechar;
        }
        focar_ao_abrir(ui, fechar.id);
        if let Some(texto) = remover {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                if botao(ui, tokens, Peso::Discreto, icones::REMOVER, texto).clicked() {
                    acao = Acao::Remover;
                }
            });
        }
        acao
    })
    .inner
}

/// Põe o teclado dentro do diálogo, só na abertura. Quem quer outro começo foca antes dos botões.
/// Depois, um clique pode deixar o foco vazio, e o Tab volta para dentro sozinho. Trazer o foco de
/// volta para cá faria o Enter seguinte descartar o formulário.
fn focar_ao_abrir(ui: &Ui, id: Id) {
    // O egui guarda aqui o diálogo do quadro anterior: sem nenhum, este é o primeiro quadro.
    if ui.memory(|memoria| memoria.top_modal_layer()).is_some() {
        return;
    }
    let foco = ui.memory(|memoria| memoria.focused());
    let dentro =
        foco.and_then(|foco| ui.ctx().read_response(foco)).is_some_and(|resposta| resposta.layer_id == ui.layer_id());
    if !dentro {
        ui.memory_mut(|memoria| memoria.request_focus(id));
    }
}
