//! A coluna "Fila e agenda": as filas, que filtram a lista, e a régua das 24 horas com quem tem horário.

use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Align2, Color32, Id, Rangef, Rect, RichText, Sense, StrokeKind, Ui, Vec2, WidgetInfo, pos2};
use fetchrush_engine::domain::state::{Queue, Status};
use fetchrush_engine::{NaiveDateTime, NaiveTime, Timelike};

use super::dialog::note;
use super::list::{Filter, shown_name};
use crate::bridge::Listing;
use crate::components::{self, Tab, tab};
use crate::icons;
use crate::theme::{self, Tokens};

/// Da borda até o traço da régua: cabe o número da hora.
const RULER: f32 = 38.0;
const LINE: f32 = 18.0;
/// Uma janela de poucos minutos ainda precisa mostrar o nome.
const SMALLEST_BLOCK: f32 = LINE + 8.0;
/// Mais baixa que isto, a régua não se lê.
const SMALLEST_RULER: f32 = 120.0;

pub fn draw(
    ui: &mut Ui,
    tokens: &Tokens,
    listing: &Listing,
    now: NaiveDateTime,
    counts: &[usize],
    filter: &mut Filter,
) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.label(RichText::new("Fila e agenda").font(theme::number(18.0)).color(tokens.text));
    ui.add_space(6.0);
    let queues = &listing.state.queues;
    ui.scope(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(Role::TabList);
            node.set_label("Filas");
        });
        for (queue, count) in queues.iter().zip(counts) {
            let chosen = filter.queue.as_ref() == Some(&queue.name);
            let (icon, text) = match queue.enabled {
                true => (icons::QUEUE, queue.name.clone()),
                false => (icons::PAUSED, format!("{} (parada)", queue.name)),
            };
            let width = Some(ui.available_width());
            let data = Tab { icon: Some(icon), text: &text, count: *count, chosen, width };
            if tab(ui, tokens, &data).clicked() {
                filter.queue = (!chosen).then(|| queue.name.clone());
            }
        }
    });
    ui.add_space(12.0);
    let scheduled: Vec<&Queue> =
        queues.iter().filter(|queue| queue.schedule.is_some_and(|schedule| !schedule.is_over(now))).collect();
    if scheduled.is_empty() {
        note(ui, tokens, "Nenhuma fila com horário.");
        ui.add_space(8.0);
    }
    // Metade de um número de cada lado, para o 0 e o 24 não serem cortados.
    let area = ui.available_rect_before_wrap().shrink2(Vec2::new(0.0, 8.0));
    if area.height() < SMALLEST_RULER {
        return;
    }
    let now_y = area.top() + area.height() * fraction_of_day(now.time());
    ruler(ui, tokens, area, now_y);
    // ponytail: as filas dividem a largura em partes iguais; com quatro ou mais, só cabe o começo do
    // nome. Aí o caminho é uma lista por horário no lugar da régua.
    let width = (area.width() - RULER - 8.0) / scheduled.len().max(1) as f32;
    for (index, queue) in scheduled.into_iter().enumerate() {
        let left = area.left() + RULER + 8.0 + width * index as f32;
        blocks(ui, tokens, listing, queue, area.with_min_x(left).with_max_x(left + width - 2.0));
    }
    mark_now(ui, tokens, area.x_range(), now_y, now);
}

fn fraction_of_day(time: NaiveTime) -> f32 {
    time.num_seconds_from_midnight() as f32 / 86_400.0
}

fn ruler(ui: &Ui, tokens: &Tokens, area: Rect, now_y: f32) {
    let line = area.left() + RULER;
    ui.painter().vline(line, area.y_range(), (2.0, tokens.text));
    let hour_height = area.height() / 24.0;
    // De três em três horas os números ainda não se encostam nesta altura.
    let numbered = if hour_height * 3.0 >= LINE * 1.5 { 3 } else { 6 };
    for hour in 0..=24 {
        let y = area.top() + hour_height * hour as f32;
        let large = hour % numbered == 0;
        let tick = if large { 10.0 } else { 5.0 };
        ui.painter().hline(line - tick..=line, y, (2.0, tokens.text));
        // O horário de agora fica no lugar do número que ele cobriria.
        if large && (y - now_y).abs() > LINE {
            let number = ui.painter().layout_no_wrap(hour.to_string(), theme::number(14.0), tokens.soft_text);
            let corner = pos2(line - tick - 5.0 - number.size().x, y - number.size().y / 2.0);
            ui.painter().galley(corner, number, tokens.soft_text);
        }
    }
}

/// Uma fila com horário. Ligada é um bloco cheio; parada, só o contorno, com quem espera por ela.
fn blocks(ui: &mut Ui, tokens: &Tokens, listing: &Listing, queue: &Queue, area: Rect) {
    let Some(schedule) = queue.schedule else { return };
    let in_queue = listing.state.downloads.iter().filter(|download| download.queue.as_ref() == Some(&queue.name));
    let waiting: Vec<String> = in_queue.filter(|download| download.status == Status::Queued).map(shown_name).collect();
    let hour = |time: NaiveTime| time.format("%H:%M").to_string();
    let mut when = match schedule.stop {
        Some(stop) => format!("{} às {}", hour(schedule.start), hour(stop)),
        None => format!("desde {}", hour(schedule.start)),
    };
    if let Some(day) = schedule.day {
        when = format!("{}, {when}", day.format("%d/%m"));
    }
    let status = if queue.enabled { "ligada" } else { "parada" };
    let name = match waiting.len() {
        0 => format!("Fila {}, {when}, {status}", queue.name),
        1 => format!("Fila {}, {when}, {status}, 1 esperando", queue.name),
        count => format!("Fila {}, {when}, {status}, {count} esperando", queue.name),
    };
    let start = fraction_of_day(schedule.start);
    let stop = schedule.stop.map_or(1.0, fraction_of_day);
    // Quem atravessa a meia-noite aparece nas duas pontas do dia.
    let parts = if stop > start { vec![(start, stop)] } else { vec![(start, 1.0), (0.0, stop)] };
    let lines = [queue.name.clone(), when].into_iter().chain(waiting);
    let lines: Vec<String> = lines.collect();
    for (part, (from, until)) in parts.into_iter().filter(|(from, until)| until > from).enumerate() {
        let height = (area.height() * (until - from)).max(SMALLEST_BLOCK);
        let top = (area.top() + area.height() * from).min(area.bottom() - height);
        let block = Rect::from_min_size(pos2(area.left(), top), Vec2::new(area.width(), height));
        let response = ui.interact(block, Id::unique(("schedule", &queue.name, part)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
        let color = if queue.enabled { tokens.on_highlight } else { tokens.text };
        if queue.enabled {
            ui.painter().rect_filled(block, 0.0, tokens.highlight);
        } else {
            ui.painter().rect(block, 0.0, tokens.background, (2.0, tokens.text), StrokeKind::Inside);
        }
        write_lines(ui, block.shrink2(Vec2::new(8.0, 4.0)), &lines, color);
        response.on_hover_text(lines.join("\n"));
    }
}

/// Tantas linhas quantas couberem. A última que cabe conta as que ficaram de fora.
fn write_lines(ui: &Ui, area: Rect, lines: &[String], color: Color32) {
    let fits = ((area.height() / LINE) as usize).max(1);
    for (index, line) in lines.iter().take(fits).enumerate() {
        let hidden = lines.len() - index;
        let more = format!("e mais {hidden}");
        // Só os nomes dos downloads viram conta: a fila e o horário são as duas primeiras linhas.
        let line = if index + 1 == fits && hidden > 1 && index >= 2 { &more } else { line };
        let font = if index == 0 { theme::emphasis() } else { theme::caption() };
        let text = components::truncated_text(ui, line, font, color, area.width());
        let row = Rect::from_min_size(area.min + Vec2::new(0.0, LINE * index as f32), Vec2::new(area.width(), LINE));
        components::centered_text(ui, area.left(), row, text, color);
    }
}

/// Onde o dia está. O número fica no lugar do da hora, na coluna da régua.
fn mark_now(ui: &mut Ui, tokens: &Tokens, across: Rangef, y: f32, now: NaiveDateTime) {
    let text = now.format("%H:%M").to_string();
    let label = ui.painter().layout_no_wrap(text.clone(), theme::number(14.0), tokens.on_highlight);
    let block = Rect::from_center_size(pos2(0.0, y), Vec2::new(label.size().x + 10.0, LINE + 2.0));
    let block = block.translate(Vec2::new(across.min - block.left(), 0.0));
    let response = ui.interact(block, Id::unique("now"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("Agora, {text}")));
    ui.painter().hline(across, y, (3.0, tokens.highlight));
    ui.painter().rect_filled(block, 0.0, tokens.highlight);
    let corner = Align2::CENTER_CENTER.align_size_within_rect(label.size(), block).min;
    ui.painter().galley(corner, label, tokens.on_highlight);
    // Com a janela parada ninguém mais pede quadro, e o horário congelaria.
    ui.ctx().request_repaint_after(Duration::from_secs(u64::from(60 - now.second())));
}
