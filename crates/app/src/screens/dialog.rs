//! O que os diálogos têm em comum: moldura, título, rótulos, recados e a linha de botões.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, Frame, Id, Key, Layout, Margin, Modal, RichText, ScrollArea, TextEdit, Ui, UiKind, Vec2, WidgetInfo,
};

use crate::components::{self, Weight, button};
use crate::icons;
use crate::theme::{self, Tokens};

/// Margens, título, respiro, recado e botões: o que sobra da janela é do corpo, que rola.
const OUTSIDE_BODY: f32 = 228.0;
/// Coluna da lista nos diálogos de filas e de categorias.
const LIST_WIDTH: f32 = 208.0;
const RING: i8 = 6;

/// Devolve o que o conteúdo devolveu e se a pessoa apertou Esc ou clicou fora.
pub fn open<T>(ui: &Ui, tokens: &Tokens, title: &str, width: f32, content: impl FnOnce(&mut Ui) -> T) -> (T, bool) {
    let frame_style =
        Frame::new().fill(tokens.background).stroke((2.0, tokens.text)).corner_radius(theme::RADIUS).inner_margin(24);
    let window =
        Modal::new(Id::unique("dialog")).backdrop_color(theme::BACKDROP).frame(frame_style).show(ui.ctx(), |ui| {
            ui.set_width(width.min(ui.ctx().content_rect().width() - 64.0));
            ui.spacing_mut().item_spacing = Vec2::new(12.0, 0.0);
            // O papel de diálogo é do egui, no nó de fora; faltam o nome e o aviso de que o resto espera.
            let outside = ui.stack().iter().find(|layer| layer.kind() == Some(UiKind::Modal));
            if let Some(outside) = outside.map(|layer| layer.unique_id) {
                ui.ctx().accesskit_node_builder(outside, |node| {
                    node.set_label(title);
                    node.set_modal();
                });
            }
            ui.label(RichText::new(title).font(theme::title()).color(tokens.text));
            ui.add_space(16.0);
            content(ui)
        });
    let close = window.should_close();
    (window.inner, close)
}

/// O miolo que rola quando a janela é baixa. O que vem depois dele fica sempre à vista.
pub fn body<T>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> T) -> T {
    let height = ui.ctx().content_rect().height() - OUTSIDE_BODY;
    // O mínimo também: sem ele o egui não passa do tamanho inicial de uma área, 400 px.
    let scrollable = ScrollArea::vertical().id_salt("body").max_height(height).min_scrolled_height(height);
    // O anel de foco sai 5 px para fora do botão, e a área que rola o cortaria: ela é mais larga que o
    // conteúdo.
    let scrollable = scrollable.auto_shrink([false, true]).content_margin(Margin::symmetric(RING, 0));
    let wider = Frame::new().outer_margin(Margin::symmetric(-RING, 0));
    let output = wider.show(ui, |ui| {
        scrollable.show(ui, |ui| {
            let finished = content(ui);
            show_the_focus(ui);
            finished
        })
    });
    let output = output.inner;
    components::name_scroll(ui, output.id, "Rolar o formulário");
    output.inner
}

/// O egui não rola sozinho até quem o Tab alcançou. Só com Tab: o foco posto na abertura fica no
/// rodapé, e rolar até ele esconderia o começo do formulário.
fn show_the_focus(ui: &Ui) {
    let key = Id::unique("focus-to-show");
    // O egui muda o foco no próprio quadro da tecla ou no seguinte: no seguinte já dá para ler.
    if ui.input(|input| input.key_pressed(Key::Tab)) {
        ui.data_mut(|data| data.insert_temp(key, true));
        ui.ctx().request_repaint();
        return;
    }
    if ui.data_mut(|data| data.remove_temp::<bool>(key)).is_none() {
        return;
    }
    let focus = ui.memory(|memory| memory.focused());
    let Some(response) = focus.and_then(|focus| ui.ctx().read_response(focus)) else { return };
    if response.layer_id == ui.layer_id() {
        ui.scroll_to_rect(response.rect, None);
    }
}

/// Lista à esquerda e formulário do escolhido à direita. `state` é de quem chama e vai aos dois.
pub fn in_two_columns<T>(
    ui: &mut Ui,
    tokens: &Tokens,
    list_name: &str,
    state: &mut T,
    list: impl FnOnce(&mut Ui, &mut T),
    form: impl FnOnce(&mut Ui, &mut T),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let left = ui.allocate_ui_with_layout(Vec2::new(LIST_WIDTH, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(LIST_WIDTH);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(Role::TabList);
                node.set_label(list_name);
            });
            list(ui, state);
        });
        ui.add_space(33.0);
        let width = ui.available_width();
        let right = ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.x = 12.0;
            form(ui, state);
        });
        let x = left.response.rect.right() + 16.0;
        let until = left.response.rect.bottom().max(right.response.rect.bottom());
        ui.painter().vline(x, left.response.rect.top()..=until, (2.0, tokens.line));
    });
}

pub fn label(ui: &mut Ui, tokens: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(theme::emphasis()).color(tokens.text));
    ui.add_space(6.0);
}

/// Texto de apoio, com quebra de linha.
pub fn note(ui: &mut Ui, tokens: &Tokens, text: &str) {
    ui.add(eframe::egui::Label::new(RichText::new(text).font(theme::caption()).color(tokens.soft_text)).wrap());
}

/// O que deu certo ou errado no último pedido, anunciado para quem não está olhando.
pub fn result(ui: &mut Ui, tokens: &Tokens, result: &Result<String, String>) {
    let (icon, text) = match result {
        Ok(text) => (icons::COMPLETED, text),
        Err(text) => (icons::ERROR, text),
    };
    ui.add_space(12.0);
    let response = ui.scope(|ui| components::message(ui, tokens, icon, text)).response;
    if result.is_ok() {
        response.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
    } else {
        components::announce(ui, &response, text);
    }
}

/// Enter num campo, ou sem foco em nada, confirma o formulário. Num botão, aperta o botão.
pub fn enter_on_the_form(ui: &Ui) -> bool {
    let focus = ui.memory(|memory| memory.focused());
    ui.input(|input| input.key_pressed(Key::Enter) && !input.modifiers.shift)
        && focus.is_none_or(|focus| TextEdit::load_state(ui.ctx(), focus).is_some())
}

/// Devolve se a pessoa confirmou e se cancelou.
pub fn buttons(ui: &mut Ui, tokens: &Tokens, icon: char, confirm: &str, ready: bool) -> (bool, bool) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let yes = ui.add_enabled_ui(ready, |ui| button(ui, tokens, Weight::Primary, icon, confirm)).inner;
        let no = button(ui, tokens, Weight::Common, icons::CLOSE, "Cancelar");
        focus_on_open(ui, no.id);
        (yes.clicked(), no.clicked())
    })
    .inner
}

/// O que um formulário que fica aberto pede.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Save,
    Remove,
    Close,
}

/// Salvar e fechar à direita; remover, quando dá, à esquerda.
pub fn footer(ui: &mut Ui, tokens: &Tokens, save: &str, ready: bool, remove: Option<&str>) -> Action {
    ui.add_space(20.0);
    let enter = enter_on_the_form(ui);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let mut action = Action::Nothing;
        let yes = ui.add_enabled_ui(ready, |ui| button(ui, tokens, Weight::Primary, icons::SAVE, save)).inner;
        if yes.clicked() || (ready && enter) {
            action = Action::Save;
        }
        let close = button(ui, tokens, Weight::Common, icons::CLOSE, "Fechar");
        if close.clicked() {
            action = Action::Close;
        }
        focus_on_open(ui, close.id);
        if let Some(text) = remove {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                if button(ui, tokens, Weight::Subtle, icons::REMOVE, text).clicked() {
                    action = Action::Remove;
                }
            });
        }
        action
    })
    .inner
}

/// Põe o teclado dentro do diálogo, só na abertura. Quem quer outro começo foca antes dos botões.
/// Depois, um clique pode deixar o foco vazio, e o Tab volta para dentro sozinho. Trazer o foco de
/// volta para cá faria o Enter seguinte descartar o formulário.
fn focus_on_open(ui: &Ui, id: Id) {
    // O egui guarda aqui o diálogo do quadro anterior: sem nenhum, este é o primeiro quadro.
    if ui.memory(|memory| memory.top_modal_layer()).is_some() {
        return;
    }
    let focus = ui.memory(|memory| memory.focused());
    let inside = focus
        .and_then(|focus| ui.ctx().read_response(focus))
        .is_some_and(|response| response.layer_id == ui.layer_id());
    if !inside {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
}
