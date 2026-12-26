//! O arquivo como uma barra cortada em trechos que enchem ao mesmo tempo. O desenho é o da página:
//! contorno no que falta, bloco cheio no que chegou, hachura no que caiu.

use std::collections::HashMap;
use std::f32::consts::SQRT_2;

use eframe::egui::{Color32, Id, Painter, Rect, StrokeKind, Ui, Vec2, lerp, pos2};
use fetchrush_engine::Span;
use fetchrush_engine::domain::state::{Download, Status};

use crate::pace::Pace;
use crate::theme::Tokens;

/// Quanto dura o corte de um trecho dividido.
const CUT_SECONDS: f64 = 0.2;
const CUT_WIDTH: f32 = 2.0;
const OUTLINE: f32 = 2.0;
/// Trecho mais estreito que isto não ganha contorno dos lados.
const NARROW: f32 = 12.0;
/// Fração da barra que a faixa de tamanho desconhecido ocupa, e voltas por segundo.
const BAND_WIDTH: f32 = 0.22;
const LAPS_PER_SECOND: f64 = 0.3;

/// O que já foi visto de cada download, para saber que corte é novo.
#[derive(Debug, Default)]
pub struct Splits {
    /// Por download, o início de cada trecho e quando ele apareceu.
    seen: HashMap<u64, HashMap<u64, f64>>,
}

impl Splits {
    /// Quanto do corte já aconteceu, de 0 a 1. Na primeira vez que o download aparece, tudo.
    fn progress(&mut self, download: &Download, now: f64) -> Vec<f32> {
        let new = !self.seen.contains_key(&download.id);
        let seen = self.seen.entry(download.id).or_default();
        // Recomeçou ou foi trocado: os cortes de antes não valem mais.
        seen.retain(|start, _| download.segments.iter().any(|span| span.start == *start));
        let without_history = new || seen.is_empty();
        let when =
            |span: &Span| *seen.entry(span.start).or_insert(if without_history { f64::NEG_INFINITY } else { now });
        let progress = |since: f64| ((now - since) / CUT_SECONDS).clamp(0.0, 1.0) as f32;
        download.segments.iter().map(when).map(progress).collect()
    }
}

/// O que se passa com o pedaço que falta de um trecho.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Waiting,
    /// A conexão caiu ou parou de receber.
    Fallen,
    /// A conexão está sendo refeita.
    Resuming,
}

pub fn missing(status: &Status, span: &Span, pace: Option<&Pace>) -> Missing {
    match status {
        Status::Error { .. } => Missing::Fallen,
        Status::Connecting => Missing::Resuming,
        // Quem acabou de nascer de uma divisão ainda não teve tempo de receber nada.
        Status::Downloading if span.position > span.start && rate(pace, span) == Some(0) => Missing::Fallen,
        _ => Missing::Waiting,
    }
}

fn rate(pace: Option<&Pace>, span: &Span) -> Option<u64> {
    pace?.segments.get(&span.start).copied()
}

/// `behind` é a cor que aparece no corte.
pub fn draw(
    ui: &Ui,
    tokens: &Tokens,
    splits: &mut Splits,
    (area, behind): (Rect, Color32),
    download: &Download,
    pace: Option<&Pace>,
    reduce_motion: bool,
) {
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let color = segment_color(&download.status, tokens);
    if matches!(download.status, Status::Completed { .. }) {
        // Inteiro de novo, sem corte, e fino: quem ainda anda chama mais que quem já acabou.
        painter.rect_filled(Rect::from_center_size(area.center(), Vec2::new(area.width(), 6.0)), 0.0, color);
        return;
    }
    outline(&painter, area, color);
    let total = match download.total {
        Some(total) if total > 0 => total as f32,
        Some(_) => return,
        None => {
            let receives = |span: &Span| rate(pace, span).is_some_and(|rate| rate > 0);
            let arriving = download.status == Status::Downloading && download.segments.iter().any(receives);
            if download.downloaded > 0 || download.status == Status::Downloading {
                advance(ui, &painter, area, color, arriving && !reduce_motion);
            }
            return;
        }
    };
    // Em pixel inteiro, para o corte ter a mesma largura em todos os trechos.
    let x = |byte: u64| (area.left() + area.width() * byte as f32 / total).round();
    let part = |from: u64, to: u64| Rect::from_min_max(pos2(x(from), area.top()), pos2(x(to), area.bottom()));
    for span in &download.segments {
        painter.rect_filled(part(span.start, span.position), 0.0, color);
        pattern(&painter, part(span.position, span.end), color, missing(&download.status, span, pace));
    }
    let now = ui.input(|input| input.time);
    let progresses = if reduce_motion { vec![1.0; download.segments.len()] } else { splits.progress(download, now) };
    for (span, progress) in download.segments.iter().zip(progresses) {
        if span.start == 0 {
            continue;
        }
        let cut = Rect::from_min_size(
            pos2(x(span.start) - CUT_WIDTH / 2.0, area.top()),
            Vec2::new(CUT_WIDTH, area.height() * progress),
        );
        // O contorno de cada lado do corte. Num trecho estreito ele encheria o trecho inteiro.
        let border = |span: &Span| if part(span.start, span.end).width() < NARROW { 0.0 } else { OUTLINE };
        let previous = download.segments.iter().find(|previous| previous.end == span.start);
        let (left, right) = (cut.left() - previous.map_or(OUTLINE, border), cut.right() + border(span));
        painter.rect_filled(cut.with_min_x(left).with_max_x(right), 0.0, color);
        painter.rect_filled(cut, 0.0, behind);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    // Num trecho mais fino que isto, os dois cortes cobririam tudo: fica um traço no lugar dele.
    for span in &download.segments {
        let part = part(span.start, span.end);
        if part.width() < CUT_WIDTH * 2.0 {
            painter.rect_filled(Rect::from_center_size(part.center(), Vec2::new(CUT_WIDTH, area.height())), 0.0, color);
        }
    }
}

/// Um trecho sozinho, na lista de conexões.
pub fn draw_segment(ui: &Ui, area: Rect, color: Color32, fraction: f32, missing: Missing) {
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let border = area.left() + area.width() * fraction;
    outline(&painter, area, color);
    painter.rect_filled(area.with_max_x(border), 0.0, color);
    pattern(&painter, area.with_min_x(border), color, missing);
}

/// O que falta é só contorno: o olho vai para o que já chegou.
pub fn outline(painter: &Painter, area: Rect, color: Color32) {
    painter.rect_stroke(area, 0.0, (OUTLINE, color), StrokeKind::Inside);
}

fn pattern(painter: &Painter, area: Rect, color: Color32, missing: Missing) {
    let (step, lean, width) = match missing {
        Missing::Waiting => return,
        // 8 px medidos na perpendicular da linha a 135 graus.
        Missing::Fallen => (8.0 * SQRT_2, area.height(), 3.0),
        Missing::Resuming => (8.0, 0.0, 2.0),
    };
    let painter = painter.with_clip_rect(area.intersect(painter.clip_rect()));
    let mut x = area.left() - lean;
    while x < area.right() {
        painter.line_segment([pos2(x, area.bottom()), pos2(x + lean, area.top())], (width, color));
        x += step;
    }
}

/// Sem tamanho não há porcentagem: uma faixa anda enquanto chegam bytes e para quando eles param.
fn advance(ui: &Ui, painter: &Painter, area: Rect, color: Color32, moving: bool) {
    let id = Id::unique("bar-without-size");
    let mut phase: f64 = ui.data(|data| data.get_temp(id)).unwrap_or(0.35);
    if moving {
        // Guardada para a faixa parar onde está, em vez de voltar ao começo.
        phase = (ui.input(|input| input.time) * LAPS_PER_SECOND).fract();
        ui.data_mut(|data| data.insert_temp(id, phase));
        ui.ctx().request_repaint();
    }
    let width = area.width() * BAND_WIDTH;
    let x = lerp(area.left() - width..=area.right(), phase as f32);
    painter.rect_filled(Rect::from_min_size(pos2(x, area.top()), Vec2::new(width, area.height())), 0.0, color);
}

/// Só quem está andando leva a cor de destaque.
pub fn segment_color(status: &Status, tokens: &Tokens) -> Color32 {
    match status {
        Status::Downloading | Status::Connecting => tokens.highlight,
        _ => tokens.soft_text,
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Context, RawInput, Shape};
    use fetchrush_engine::domain::state::Theme;

    use super::*;
    use crate::samples::download;
    use crate::theme::tokens;

    fn with_segments(limits: &[(u64, u64)]) -> Download {
        let segments = limits.iter().map(|&(start, end)| Span { start, position: start, end }).collect();
        Download { total: Some(100), segments, ..download(7, "a.iso", Status::Downloading) }
    }

    #[test]
    fn only_a_segment_that_stopped_receiving_looks_fallen() {
        let pace = Pace { segments: HashMap::from([(0, 0), (50, 9)]), ..Pace::default() };
        let span = |start, position| Span { start, position, end: start + 50 };
        let look = |status: &Status, span: &Span| missing(status, span, Some(&pace));
        assert!(look(&Status::Downloading, &span(0, 10)) == Missing::Fallen);
        assert!(look(&Status::Downloading, &span(0, 0)) == Missing::Waiting, "acabou de nascer");
        assert!(look(&Status::Downloading, &span(50, 60)) == Missing::Waiting);
        assert!(look(&Status::Paused, &span(0, 10)) == Missing::Waiting);
        assert!(look(&Status::Connecting, &span(0, 10)) == Missing::Resuming);
        assert!(look(&Status::Error { reason: String::new() }, &span(50, 60)) == Missing::Fallen);
    }

    #[test]
    fn only_the_segment_born_while_the_download_is_visible_is_split() {
        let mut splits = Splits::default();
        assert_eq!(splits.progress(&with_segments(&[(0, 50), (50, 100)]), 10.0), [1.0, 1.0]);

        let split_segment = with_segments(&[(0, 50), (50, 75), (75, 100)]);
        assert_eq!(splits.progress(&split_segment, 11.0), [1.0, 1.0, 0.0]);
        assert_eq!(splits.progress(&split_segment, 11.0 + CUT_SECONDS), [1.0, 1.0, 1.0]);

        assert_eq!(splits.progress(&with_segments(&[(0, 100)]), 12.0), [1.0], "recomeçou com um trecho só");
    }

    #[test]
    fn narrow_segment_stays_in_sight_and_the_neighbors_keep_their_border() {
        let tokens = tokens(Theme::Dark);
        let area = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(200.0, 20.0));
        let download = with_segments(&[(0, 50), (51, 100), (50, 51)]);
        let output = Context::default().run_ui(RawInput::default(), |ui| {
            draw(ui, tokens, &mut Splits::default(), (area, tokens.background), &download, None, true);
        });
        let on_top = |x: f32| {
            let mut fills = output.shapes.iter().rev().filter_map(|clipped| match &clipped.shape {
                Shape::Rect(shape) if shape.fill != Color32::TRANSPARENT => Some(shape),
                _ => None,
            });
            fills.find(|shape| shape.rect.contains(pos2(x, 10.0))).map(|shape| shape.fill)
        };

        let (cut, border) = (Some(tokens.background), Some(tokens.highlight));
        assert_eq!([98.0, 99.5, 101.0, 102.5, 104.0].map(on_top), [border, cut, border, cut, border]);
    }
}
