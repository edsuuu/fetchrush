//! Peças da janela. Todas têm nome acessível, anel de foco e estado desligado visível.

use std::sync::Arc;

use eframe::egui::accesskit::{Live, Role};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align2, Color32, FontId, Frame, Galley, Id, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind,
    TextEdit, TextFormat, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
};

use crate::icons;
use crate::theme::{self, HEIGHT, RADIUS, Tokens};

const ICON: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// A ação da vez: bloco cheio. Uma por área.
    Primary,
    Common,
    /// Sem contorno, para barras.
    Subtle,
}

/// Botão com ícone e texto.
pub fn button(ui: &mut Ui, tokens: &Tokens, weight: Weight, icon: char, text: &str) -> Response {
    draw_button(ui, tokens, weight, icon, text, false)
}

/// Só o ícone. O texto é o nome acessível e a dica.
pub fn icon_button(ui: &mut Ui, tokens: &Tokens, icon: char, text: &str) -> Response {
    draw_button(ui, tokens, Weight::Subtle, icon, text, true).on_hover_text(text)
}

/// Como na página: sob o ponteiro, o cheio esvazia e o vazio enche; apertado, o contorno é tracejado.
fn draw_button(ui: &mut Ui, tokens: &Tokens, weight: Weight, icon: char, text: &str, icon_only: bool) -> Response {
    let active = ui.is_enabled();
    let font = theme::emphasis();
    let label = (!icon_only).then(|| ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER));
    let width = label.as_ref().map_or(HEIGHT, |label| 8.0 + ICON + 6.0 + label.size().x + 12.0);
    let (area, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, active, text));

    let pressed = response.is_pointer_button_down_on();
    let full = active && !pressed && (weight == Weight::Primary) != response.hovered();
    let mut foreground = if full { tokens.on_highlight } else { tokens.text };
    if !active {
        foreground = tokens.soft_text.gamma_multiply(0.6);
    }
    if full {
        ui.painter().rect_filled(area, RADIUS, tokens.highlight);
    } else if pressed {
        let border = area.shrink(1.0);
        let corners = [border.left_top(), border.right_top(), border.right_bottom(), border.left_bottom()];
        let path = [corners.as_slice(), &corners[..1]].concat();
        ui.painter().extend(Shape::dashed_line(&path, (2.0, tokens.highlight), 6.0, 4.0));
    } else if weight != Weight::Subtle {
        let border = if active { tokens.highlight } else { foreground };
        ui.painter().rect_stroke(area, RADIUS, (2.0, border), StrokeKind::Inside);
    }
    let icon_x = if icon_only { area.center().x } else { area.left() + 8.0 + ICON / 2.0 };
    draw_icon(ui, pos2(icon_x, area.center().y), icon, foreground);
    if let Some(label) = label {
        centered_text(ui, area.left() + 8.0 + ICON + 6.0, area, label, foreground);
    }
    outer_focus(ui, tokens, &response);
    response
}

/// Um filtro e quantos downloads ele mostra.
pub struct Tab<'a> {
    /// Sem ícone é uma aba do topo, na letra dos títulos.
    pub icon: Option<char>,
    pub text: &'a str,
    pub count: usize,
    pub chosen: bool,
    /// Sem largura, a do conteúdo.
    pub width: Option<f32>,
}

/// A escolhida é um bloco cheio.
pub fn tab(ui: &mut Ui, tokens: &Tokens, data: &Tab) -> Response {
    /// Uma categoria de nome comprido não pode tomar a linha inteira.
    const LARGEST_TEXT: f32 = 200.0;
    let &Tab { icon, text, count, chosen, width } = data;
    // Na janela estreita as seis abas de fábrica ainda cabem em uma linha.
    let (side, side_with_icon) = if ui.ctx().content_rect().width() < 900.0 { (10.0, 5.0) } else { (14.0, 8.0) };
    let (height, margin, text_start) = if icon.is_some() { (HEIGHT, side_with_icon, 30.0) } else { (40.0, side, side) };
    let (font, number) = match icon {
        Some(_) if chosen => (theme::emphasis(), theme::number(14.0)),
        Some(_) => (theme::body(), theme::number(14.0)),
        None => (theme::number(18.0), theme::number(14.0)),
    };
    let number = ui.painter().layout_no_wrap(count.to_string(), number, Color32::PLACEHOLDER);
    let beside = 8.0 + number.size().x + margin;
    let largest = width.map_or(LARGEST_TEXT, |width| width - text_start - beside);
    let label = truncated_text(ui, text, font, Color32::PLACEHOLDER, largest);
    let width = width.unwrap_or(text_start + label.size().x + beside);
    let (area, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, ui.is_enabled(), format!("{text}, {count}")));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(chosen));

    if chosen {
        ui.painter().rect_filled(area, RADIUS, tokens.highlight);
    } else if response.hovered() {
        ui.painter().rect_stroke(area, RADIUS, (2.0, tokens.highlight), StrokeKind::Inside);
    }
    let foreground = match count {
        _ if chosen => tokens.on_highlight,
        0 => tokens.soft_text,
        _ => tokens.text,
    };
    if let Some(icon) = icon {
        draw_icon(ui, pos2(area.left() + 16.0, area.center().y), icon, foreground);
    }
    let truncated = label.job.text != text;
    centered_text(ui, area.right() - margin - number.size().x, area, number, foreground);
    centered_text(ui, area.left() + text_start, area, label, foreground);
    focus_ring(ui, &response, area, foreground);
    if truncated { response.on_hover_text(text) } else { response }
}

/// A Kanit não tem algarismo tabular: no relógio cada um ocupa a largura do mais largo, para ele não
/// dançar a cada segundo.
pub fn clock(ui: &Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    ui.fonts_mut(|fonts| {
        let widest = ('0'..='9').map(|digit| fonts.glyph_width(&font, digit)).fold(0.0, f32::max);
        let format = TextFormat::simple(font.clone(), color);
        let mut job = LayoutJob::default();
        let mut left_over = 0.0;
        for letter in text.chars() {
            let side = if letter.is_ascii_digit() { (widest - fonts.glyph_width(&font, letter)) / 2.0 } else { 0.0 };
            job.append(&letter.to_string(), left_over + side, format.clone());
            left_over = side;
        }
        fonts.layout_job(job)
    })
}

/// Campo de formulário. `name` é o que o leitor de tela diz; `hint` aparece enquanto está vazio.
pub fn input(ui: &mut Ui, tokens: &Tokens, id: Id, (name, hint): (&str, &str), text: &mut String) -> Response {
    let width = ui.available_width();
    input_of_width(ui, tokens, id, (name, hint), text, width)
}

pub fn input_of_width(
    ui: &mut Ui,
    tokens: &Tokens,
    id: Id,
    (name, hint): (&str, &str),
    text: &mut String,
    width: f32,
) -> Response {
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let border = if ui.memory(|memory| memory.has_focus(id)) {
        Stroke::new(4.0, tokens.highlight)
    } else {
        Stroke::new(2.0, tokens.text)
    };
    ui.painter().rect_stroke(area, RADIUS, border, StrokeKind::Inside);
    let interior = area.shrink2(Vec2::new(8.0, 0.0));
    let field = TextEdit::singleline(text)
        .id(id)
        .frame(Frame::NONE)
        .margin(0)
        .font(theme::body())
        .text_color(tokens.text)
        .hint_text(RichText::new(hint).font(theme::body()).color(tokens.soft_text))
        .align(Align2::LEFT_CENTER)
        // Enter confirma o formulário: o campo não solta o foco, para o rodapé não o levar.
        .return_key(None)
        .min_size(interior.size())
        .desired_width(interior.width());
    // Num filho, para o cursor de quem chamou não parar na borda de dentro do campo.
    ui.new_child(UiBuilder::new().max_rect(interior)).put(interior, field).accessible_name(name)
}

pub fn checkbox(ui: &mut Ui, tokens: &Tokens, checked: &mut bool, text: &str) -> Response {
    let response = ui.checkbox(checked, text);
    outer_focus(ui, tokens, &response);
    response
}

pub fn option(ui: &mut Ui, tokens: &Tokens, checked: bool, text: &str) -> bool {
    let response = ui.radio(checked, text);
    outer_focus(ui, tokens, &response);
    response.clicked()
}

/// Mensagem que apareceu sozinha: o leitor de tela anuncia sem a pessoa ir até ela.
pub fn announce(ui: &Ui, response: &Response, text: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::Alert, true, text));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_live(Live::Assertive));
}

/// O egui não dá nome à barra de rolagem. `area` é o id da `ScrollArea`.
pub fn name_scroll(ui: &Ui, area: Id, name: &str) {
    const VERTICAL: usize = 1;
    let bar = area.with(VERTICAL);
    if ui.ctx().read_response(bar).is_some() {
        ui.ctx().accesskit_node_builder(bar, |node| node.set_label(name));
    }
}

/// Anel de foco por dentro, para o que encosta na borda da área e seria cortado.
pub fn focus(ui: &Ui, tokens: &Tokens, response: &Response) {
    focus_ring(ui, response, response.rect, tokens.highlight);
}

/// Anel de foco solto do controle: encostado num bloco cheio ele não apareceria.
pub fn outer_focus(ui: &Ui, tokens: &Tokens, response: &Response) {
    focus_ring(ui, response, response.rect.expand(5.0), tokens.highlight);
}

fn focus_ring(ui: &Ui, response: &Response, area: Rect, color: Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(area, RADIUS, Stroke::new(3.0, color), StrokeKind::Inside);
    }
}

pub fn draw_icon(ui: &Ui, center: Pos2, icon: char, color: Color32) {
    let galley = ui.painter().layout_no_wrap(icon.to_string(), theme::icon(ICON), color);
    // Centra pelo desenho do ícone, não pela linha da fonte.
    let corner = center - galley.mesh_bounds.center().to_vec2();
    ui.painter().galley(corner, galley, color);
}

pub fn centered_text(ui: &Ui, x: f32, area: Rect, galley: Arc<Galley>, color: Color32) {
    let y = area.center().y - galley.size().y / 2.0;
    ui.painter().galley(pos2(x, y), galley, color);
}

/// Uma linha que corta no meio quando não cabe e mostra o texto inteiro na dica.
pub fn one_line(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let galley = truncated_text(ui, text, font, color, ui.available_width());
    let (area, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    // Para quem ouve, o texto não é cortado.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let truncated = galley.job.text != text;
    ui.painter().galley(area.min, galley, color);
    if truncated { response.on_hover_text(text) } else { response }
}

/// Corta no meio: o começo diz o que é e o fim guarda a extensão e o número da parte.
pub fn truncated_text(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let painter = ui.painter();
    let whole = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if whole.size().x <= width {
        return whole;
    }
    let glyphs = whole.rows.iter().flat_map(|line| &line.glyphs);
    let widths: Vec<f32> = glyphs.map(|glyph| glyph.advance_width).collect();
    let letters: Vec<char> = text.chars().collect();
    let ellipsis = painter.layout_no_wrap("…".to_owned(), font.clone(), color).size().x;
    let (start, end) = cut_points(&widths, width - ellipsis);
    let start: String = letters.iter().take(start).collect();
    let end: String = letters.iter().skip(letters.len().saturating_sub(end)).collect();
    painter.layout_no_wrap(format!("{}…{}", start.trim_end(), end.trim_start()), font, color)
}

/// Quantas letras ficam de cada lado das reticências.
fn cut_points(widths: &[f32], available: f32) -> (usize, usize) {
    let (mut start, mut end) = (0, 0);
    let (mut used_at_start, mut used_at_end) = (0.0, 0.0);
    while start + end < widths.len() {
        // Três quintos no começo, que é onde os nomes diferem.
        let from_start = used_at_start * 2.0 <= used_at_end * 3.0;
        let next = if from_start { widths[start] } else { widths[widths.len() - 1 - end] };
        if used_at_start + used_at_end + next > available {
            break;
        }
        if from_start {
            start += 1;
            used_at_start += next;
        } else {
            end += 1;
            used_at_end += next;
        }
    }
    (start, end)
}

/// Aviso com ícone, em letra forte e com quebra de linha.
pub fn message(ui: &mut Ui, tokens: &Tokens, icon: char, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ICON, 20.0), Sense::hover());
        draw_icon(ui, area.center(), icon, tokens.text);
        ui.add(eframe::egui::Label::new(RichText::new(text).font(theme::emphasis()).color(tokens.text)).wrap());
    });
}

/// O ícone de uma categoria. As que a pessoa cria usam a pasta.
pub fn category_icon(name: &str) -> char {
    match name {
        "Compactados" => icons::ARCHIVES,
        "Documentos" => icons::DOCUMENTS,
        "Música" => icons::MUSIC,
        "Programas" => icons::PROGRAMS,
        "Vídeos" => icons::VIDEOS,
        _ => icons::FOLDER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_never_exceeds_the_width_and_keeps_both_sides() {
        let widths = vec![6.0; 100];
        assert_eq!(cut_points(&widths, 120.0), (12, 8));
        assert_eq!(cut_points(&widths, 0.0), (0, 0));
        assert_eq!(cut_points(&widths, -5.0), (0, 0));
        assert_eq!(cut_points(&[], 50.0), (0, 0));
    }
}
