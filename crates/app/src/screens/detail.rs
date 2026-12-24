//! O painel de um download: o arquivo inteiro como barra, e cada conexão enchendo o seu trecho.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
};
use fetchrush_engine::Span;
use fetchrush_engine::domain::state::{Download, Status};

use super::list::{receiving, shown_name, status_marker};
use crate::bridge::{Listing, Request};
use crate::components::{self, Weight, button, message, one_line};
use crate::map::{self, Placement, Splits};
use crate::pace::Pace;
use crate::theme::{self, Tokens};
use crate::{format, icons};

const BAR_HEIGHT: f32 = 40.0;
const CONNECTION_HEIGHT: f32 = 20.0;

pub fn draw(
    ui: &mut Ui,
    tokens: &Tokens,
    splits: &mut Splits,
    listing: &Listing,
    download: &Download,
    requests: &mut Vec<Request>,
) {
    let pace = listing.paces.get(&download.id);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            actions(ui, tokens, download, requests);
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // Na grafia do disco: caixa alta faria dois arquivos diferentes parecerem o mesmo.
                one_line(ui, &shown_name(download), theme::title(), tokens.text);
            });
        });
    });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icon, color) = status_marker(download, tokens);
        let (area, _) = ui.allocate_exact_size(Vec2::new(16.0, 18.0), Sense::hover());
        components::draw_icon(ui, area.center(), icon, color);
        let (state, rest) = sentence(listing, download, pace);
        ui.label(RichText::new(state).font(theme::emphasis()).color(tokens.text));
        one_line(ui, &rest, theme::body(), tokens.text_2);
    });
    ui.add_space(8.0);
    let reduce_motion = listing.state.settings.reduce_motion;
    file_bar(ui, tokens, splits, download, pace, reduce_motion);
    ui.add_space(12.0);

    let spare = ui.available_rect_before_wrap();
    let data_width = (spare.width() * 0.4).clamp(270.0, 460.0);
    let divider = spare.right() - data_width;
    let left = Rect::from_min_max(spare.min, pos2(divider - 24.0, spare.bottom()));
    let right = Rect::from_min_max(pos2(divider, spare.top()), spare.max);
    // Filhos soltos: o que não couber é cortado, em vez de esticar o painel sobre a lista.
    let mut side = |area: Rect| {
        let mut side = ui.new_child(UiBuilder::new().max_rect(area));
        side.set_clip_rect(area.intersect(ui.clip_rect()));
        side
    };
    explanation_and_connections(&mut side(left), tokens, download, pace);
    facts(&mut side(right), tokens, listing, download);
}

/// O que a pessoa mais provavelmente quer fazer agora, e a pasta quando ela já existe.
fn actions(ui: &mut Ui, tokens: &Tokens, download: &Download, requests: &mut Vec<Request>) {
    let id = download.id;
    let completed = if let Status::Completed { path } = &download.status { Some(path) } else { None };
    let again = match &download.status {
        Status::Error { .. } => Some((icons::REPEAT, "Tentar de novo")),
        Status::Paused => Some((icons::RESUME, "Retomar")),
        _ if download.transient_failure().is_some() => Some((icons::REPEAT, "Tentar agora")),
        _ => None,
    };
    if again.is_some_and(|(icon, text)| button(ui, tokens, Weight::Primary, icon, text).clicked()) {
        requests.push(Request::Resume(vec![id]));
    }
    if let Some(folder) = completed.or(download.destination.as_ref()) {
        let weight = if completed.is_some() { Weight::Primary } else { Weight::Common };
        if button(ui, tokens, weight, icons::OPEN_FOLDER, "Abrir pasta").clicked() {
            requests.push(Request::RevealInFolder(folder.clone()));
        }
    }
}

/// O estado e o que ele quer dizer, em uma linha.
fn sentence(listing: &Listing, download: &Download, pace: Option<&Pace>) -> (&'static str, String) {
    let downloaded = format::bytes(download.downloaded);
    let progress = match download.total {
        Some(total) => format!("{downloaded} de {}", format::bytes(total)),
        None if download.downloaded > 0 => format!("{downloaded} baixados"),
        None => String::new(),
    };
    match &download.status {
        Status::Queued => {
            let queue = download.queue.as_deref().unwrap_or_default();
            let stopped = listing.state.queues.iter().any(|one| one.name == queue && !one.enabled);
            let waiting = if stopped {
                format!("a fila {queue} está parada")
            } else if download.transient_failure().is_some() {
                "espera para tentar de novo".to_owned()
            } else {
                "espera a vez".to_owned()
            };
            let parts = [progress, waiting].into_iter().filter(|part| !part.is_empty());
            ("Na fila", parts.collect::<Vec<_>>().join(", "))
        }
        Status::Connecting if download.downloaded > 0 => {
            ("Conectando", format!("{progress}, esperando o servidor responder"))
        }
        Status::Connecting => ("Conectando", "perguntando ao servidor o nome e o tamanho".to_owned()),
        Status::Downloading => {
            let Some(pace) = pace else { return ("Baixando", progress) };
            let mut parts = vec![progress, format::speed(pace.speed)];
            parts.extend(pace.remaining.map(|remaining| format!("faltam {}", format::in_words(remaining))));
            ("Baixando", parts.join(", "))
        }
        Status::Paused => ("Pausado", progress),
        Status::Error { .. } if download.downloaded > 0 => ("Erro", format!("{progress} antes de parar")),
        Status::Error { .. } => ("Erro", "nada foi baixado".to_owned()),
        Status::Completed { .. } => ("Concluído", format::bytes(download.downloaded)),
    }
}

/// O arquivo inteiro, com o número de cada trecho em cima do ponto onde ele começa.
fn file_bar(
    ui: &mut Ui,
    tokens: &Tokens,
    splits: &mut Splits,
    download: &Download,
    pace: Option<&Pace>,
    reduce_motion: bool,
) {
    let numbered = download.segments.len() > 1 && !matches!(download.status, Status::Completed { .. });
    let (area, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0 + BAR_HEIGHT), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, bar_name(download)));
    if let Some(total) = download.total.filter(|total| *total > 0) {
        let fraction = download.downloaded as f64 / total as f64;
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_numeric_value((fraction * 100.0).floor()));
    }
    let bar = Rect::from_min_max(pos2(area.left(), area.top() + 16.0), area.max);
    let placement = Placement { area: bar, behind: tokens.background, cut_width: 3.0 };
    map::draw(ui, tokens, splits, &placement, download, receiving(pace), reduce_motion);
    let Some(total) = download.total.filter(|total| numbered && *total > 0) else { return };
    let mut by_start: Vec<(usize, &Span)> = download.segments.iter().enumerate().collect();
    by_start.sort_by_key(|(_, span)| span.start);
    let mut free = area.left();
    for (index, span) in by_start {
        let x = area.left() + area.width() * (span.start as f32 / total as f32);
        let color = if receiving(pace)(span) { tokens.text } else { tokens.text_2 };
        let number = ui.painter().layout_no_wrap((index + 1).to_string(), theme::number(), color);
        // Trecho estreito demais para o número fica sem ele: a lista embaixo tem todos.
        if x + 2.0 < free || x + number.size().x > area.right() {
            continue;
        }
        free = x + number.size().x + 6.0;
        ui.painter().galley(pos2(x + 1.0, area.top() - 1.0), number, color);
    }
}

fn bar_name(download: &Download) -> String {
    let segments = match download.segments.len() {
        0 | 1 => "1 trecho".to_owned(),
        count => format!("{count} trechos"),
    };
    match download.total {
        _ if matches!(download.status, Status::Completed { .. }) => "Arquivo inteiro".to_owned(),
        Some(total) => format!("{segments}, {} baixado", format::percent(download.downloaded, total)),
        None => format!("{} baixados, tamanho desconhecido", format::bytes(download.downloaded)),
    }
}

fn explanation_and_connections(ui: &mut Ui, tokens: &Tokens, download: &Download, pace: Option<&Pace>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    for warning in &download.warnings {
        message(ui, icons::WARNING, tokens.orange_text, &format::sentence(&warning.to_string()));
    }
    if let Some(failure) = download.transient_failure() {
        message(ui, icons::WARNING, tokens.orange_text, &format::sentence(failure));
    }
    let explain = |ui: &mut Ui, text: &str| {
        ui.add(eframe::egui::Label::new(RichText::new(text).color(tokens.text_2)).wrap());
    };
    match &download.status {
        Status::Error { reason } => {
            message(ui, icons::ERROR, tokens.error, &format::sentence(reason));
            let after = match (download.downloaded, download.resumes) {
                (0, _) => "Tentar de novo começa do zero.",
                (_, Some(true)) => "O que já baixou está guardado. Tentar de novo continua dali.",
                _ => "Este servidor não retoma. Tentar de novo começa do zero.",
            };
            explain(ui, after);
            return;
        }
        Status::Completed { .. } => {
            let all_good = download.warnings.is_empty();
            explain(ui, if all_good { "O arquivo está inteiro na pasta." } else { advice(download) });
            return;
        }
        Status::Connecting if download.segments.is_empty() => {
            explain(ui, "Os trechos aparecem aqui assim que o servidor responder.");
            return;
        }
        _ => {}
    }
    if download.total.is_none() {
        let without_size = download.status == Status::Downloading || download.downloaded > 0;
        if without_size {
            explain(ui, "O servidor não informou o tamanho. Não há como dizer quanto falta.");
        } else {
            explain(ui, "Os trechos aparecem aqui quando o download começar.");
        }
        return;
    }
    connections(ui, tokens, download, pace);
}

/// O que fazer com um arquivo que terminou com aviso.
fn advice(download: &Download) -> &'static str {
    if download.warnings.contains(&fetchrush_engine::Warning::SizeUnknown) {
        return "Não há como saber se ele veio inteiro. Abra o arquivo para conferir.";
    }
    "O arquivo está inteiro na pasta."
}

/// Uma linha por trecho que ainda não terminou: cada um tem a sua conexão.
fn connections(ui: &mut Ui, tokens: &Tokens, download: &Download, pace: Option<&Pace>) {
    let unfinished: Vec<(usize, &Span)> =
        download.segments.iter().enumerate().filter(|(_, span)| span.position < span.end).collect();
    let ready = download.segments.len() - unfinished.len();
    let mut summary = match unfinished.len() {
        1 => "1 trecho aberto".to_owned(),
        count => format!("{count} trechos abertos"),
    };
    if ready > 0 {
        summary.push_str(&format!(", {ready} {}", if ready == 1 { "pronto" } else { "prontos" }));
    }
    ui.label(RichText::new(summary).font(theme::caption()).color(tokens.text_2));
    ui.spacing_mut().item_spacing.y = 0.0;
    let scrollable = ScrollArea::vertical().id_salt(("connections", download.id)).auto_shrink([false, true]);
    let output = scrollable.show_rows(ui, CONNECTION_HEIGHT, unfinished.len(), |ui, visible| {
        for (index, span) in &unfinished[visible] {
            connection(ui, tokens, download, index + 1, span, pace);
        }
    });
    components::name_scroll(ui, output.id, "Rolar as conexões");
}

fn connection(ui: &mut Ui, tokens: &Tokens, download: &Download, number: usize, span: &Span, pace: Option<&Pace>) {
    let (area, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), CONNECTION_HEIGHT), Sense::hover());
    let rate = pace.and_then(|pace| pace.segments.get(&span.start)).copied().unwrap_or(0);
    let (finished, size) = (span.position - span.start, span.end - span.start);
    let status = match download.status {
        Status::Downloading if rate > 0 => format::speed(rate),
        // Antes da primeira medida não dá para dizer que ela está muda.
        Status::Downloading if pace.is_none() => "–".to_owned(),
        Status::Downloading => "esperando".to_owned(),
        _ => "parada".to_owned(),
    };
    response.widget_info(|| {
        let name =
            format!("Conexão {number}: {} de {}, {status}", format::percent(finished, size), format::bytes(size));
        WidgetInfo::labeled(Role::ListItem, true, name)
    });
    let write = |x: f32, side: Align2, text: String, color: Color32| {
        ui.painter().text(pos2(x, area.center().y), side, text, theme::number(), color);
    };
    write(area.left() + 16.0, Align2::RIGHT_CENTER, number.to_string(), tokens.text);
    let status_width = 84.0;
    let size_width = if area.width() > 420.0 { 150.0 } else { 0.0 };
    let percent_width = 40.0;
    let bar_end = area.right() - status_width - size_width - percent_width - 8.0;
    let bar = Rect::from_min_max(pos2(area.left() + 26.0, area.center().y - 4.0), pos2(bar_end, area.center().y + 4.0));
    ui.painter().rect_filled(bar, 1.0, tokens.track);
    let filled = bar.width() * (finished as f64 / size.max(1) as f64) as f32;
    let color = map::segment_color(&download.status, tokens);
    ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(filled, bar.height())), 1.0, color);
    let percent_end = bar_end + percent_width;
    write(percent_end, Align2::RIGHT_CENTER, format::percent(finished, size), tokens.text);
    if size_width > 0.0 {
        let text = format!("de {}", format::bytes(size));
        write(percent_end + 8.0, Align2::LEFT_CENTER, text, tokens.text_2);
    }
    let color = if rate > 0 { tokens.text } else { tokens.text_2 };
    write(area.right() - 4.0, Align2::RIGHT_CENTER, status, color);
}

fn facts(ui: &mut Ui, tokens: &Tokens, listing: &Listing, download: &Download) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let folder = download.destination.as_ref().or(download.folder.as_ref()).map(|folder| format::short_path(folder));
    let resumed = match download.resumes {
        Some(true) => "retoma de onde parou",
        Some(false) => "não retoma: se cair, recomeça",
        None => "ainda não se sabe",
    };
    let connections = download.connections.unwrap_or(listing.state.settings.connections);
    let rows = [
        ("Endereço", download.url.clone(), theme::number()),
        ("Pasta", folder.unwrap_or_else(|| "definida ao começar".to_owned()), theme::number()),
        ("Servidor", resumed.to_owned(), theme::body()),
        ("Conexões", format!("até {connections}"), theme::body()),
    ];
    for (name, value, font) in rows {
        ui.allocate_ui(Vec2::new(ui.available_width(), 22.0), |ui| {
            ui.set_height(22.0);
            ui.horizontal_centered(|ui| {
                ui.allocate_ui(Vec2::new(76.0, 22.0), |ui| {
                    ui.set_width(76.0);
                    ui.label(RichText::new(name).color(tokens.text_2));
                });
                one_line(ui, &value, font, tokens.text);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::download;

    #[test]
    fn detail_sentence_uses_the_same_status_as_the_list() {
        let statuses = [
            Status::Queued,
            Status::Connecting,
            Status::Downloading,
            Status::Paused,
            Status::Error { reason: "disco".to_owned() },
            Status::Completed { path: "a.iso".into() },
        ];
        for status in statuses {
            let in_list = super::super::list::shown_status(&status);
            let (in_detail, _) = sentence(&Listing::default(), &download(1, "a.iso", status.clone()), None);
            assert_eq!(in_detail.to_lowercase(), in_list);
        }
    }
}
