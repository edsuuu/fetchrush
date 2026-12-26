//! O arquivo como uma barra preta cortada em trechos que enchem ao mesmo tempo.

use std::collections::HashMap;

use eframe::egui::{Color32, Id, Painter, Rect, Ui, Vec2, lerp, pos2, remap_clamp};
use fetchrush_engine::Span;
use fetchrush_engine::domain::state::{Download, Status};

use crate::theme::Tokens;

/// Quanto dura o corte de um trecho dividido.
const CUT_SECONDS: f64 = 0.45;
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

/// Onde a barra é desenhada e com o que por trás.
pub struct Placement {
    pub area: Rect,
    /// A cor que aparece no corte.
    pub behind: Color32,
    pub cut_width: f32,
}

/// `receiving` é o que está chegando agora, por trecho. Vazio quando nada chega.
pub fn draw(
    ui: &Ui,
    tokens: &Tokens,
    splits: &mut Splits,
    placement: &Placement,
    download: &Download,
    receiving: impl Fn(&Span) -> bool,
    reduce_motion: bool,
) {
    let Placement { area, behind, cut_width } = *placement;
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.rect_filled(area, 2.0, tokens.track);
    let color = segment_color(&download.status, tokens);
    if matches!(download.status, Status::Completed { .. }) {
        // Inteiro de novo, sem corte.
        painter.rect_filled(area, 2.0, color);
        return;
    }
    let total = match download.total {
        Some(total) if total > 0 => total as f32,
        Some(_) => return,
        None => {
            let arriving = download.status == Status::Downloading && download.segments.iter().any(receiving);
            if download.downloaded > 0 || download.status == Status::Downloading {
                advance(ui, &painter, area, color, arriving && !reduce_motion);
            }
            return;
        }
    };
    let x = |byte: u64| area.left() + area.width() * byte as f32 / total;
    let now = ui.input(|input| input.time);
    let progresses = if reduce_motion { vec![1.0; download.segments.len()] } else { splits.progress(download, now) };
    for span in &download.segments {
        let filled = Rect::from_min_max(pos2(x(span.start), area.top()), pos2(x(span.position), area.bottom()));
        if filled.width() <= 0.0 {
            continue;
        }
        painter.rect_filled(filled, 0.0, color);
        if span.position < span.end && receiving(span) {
            let tip = Rect::from_min_max(pos2((filled.right() - 2.0).max(filled.left()), filled.top()), filled.max);
            painter.rect_filled(tip, 0.0, tokens.tip);
        }
    }
    let mut cutting = false;
    for (span, progress) in download.segments.iter().zip(progresses) {
        if span.start == 0 {
            continue;
        }
        let center = pos2(x(span.start), area.center().y);
        if progress < 1.0 {
            // A lâmina desce clara e larga, e fecha no vão que fica.
            cutting = true;
            let height = area.height() * remap_clamp(progress, 0.0..=0.5, 0.0..=1.0);
            let width = lerp(cut_width + 4.0..=cut_width, remap_clamp(progress, 0.5..=1.0, 0.0..=1.0));
            let blade = Rect::from_min_size(pos2(center.x - width / 2.0, area.top()), Vec2::new(width, height));
            painter.rect_filled(blade, 0.0, tokens.tip.lerp_to_gamma(behind, progress));
        } else {
            painter.rect_filled(Rect::from_center_size(center, Vec2::new(cut_width, area.height())), 0.0, behind);
        }
    }
    if cutting {
        ui.ctx().request_repaint();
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

pub fn segment_color(status: &Status, tokens: &Tokens) -> Color32 {
    match status {
        Status::Completed { .. } => tokens.ready_segment,
        Status::Downloading | Status::Connecting => tokens.orange,
        Status::Queued | Status::Paused | Status::Error { .. } => tokens.idle_segment,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::download;

    fn with_segments(limits: &[(u64, u64)]) -> Download {
        let segments = limits.iter().map(|&(start, end)| Span { start, position: start, end }).collect();
        Download { total: Some(100), segments, ..download(7, "a.iso", Status::Downloading) }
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
}
