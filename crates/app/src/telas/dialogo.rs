//! O que os diálogos têm em comum: moldura, título e a linha de botões.

use eframe::egui::{Align, Frame, Id, Layout, Modal, RichText, Ui, UiKind, Vec2};

use crate::componentes::{Peso, botao};
use crate::icones;
use crate::tema::{self, Tokens};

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

/// Põe o teclado dentro do diálogo. Quem quer outro começo foca antes de `botoes`.
fn focar_ao_abrir(ui: &Ui, id: Id) {
    let foco = ui.memory(|memoria| memoria.focused());
    let dentro =
        foco.and_then(|foco| ui.ctx().read_response(foco)).is_some_and(|resposta| resposta.layer_id == ui.layer_id());
    if !dentro {
        ui.memory_mut(|memoria| memoria.request_focus(id));
    }
}
