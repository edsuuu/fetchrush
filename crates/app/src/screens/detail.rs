//! A faixa aberta: os dados do download e cada conexão enchendo o seu trecho.

use eframe::egui::accesskit::Role;
use eframe::egui::{Align, Color32, Layout, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo};
use fetchrush_engine::domain::state::{Download, Status};
use fetchrush_engine::{Span, readable_reason};

use super::list::shown_name;
use crate::bridge::{Listing, Request};
use crate::components::{self, Weight, button, message, one_line};
use crate::map;
use crate::pace::Pace;
use crate::theme::{self, Tokens};
use crate::{format, icons};

/// Quanto a faixa cresce quando abre.
pub const HEIGHT: f32 = 232.0;
const LINE: f32 = 24.0;
/// Com esta altura, as oito conexões de fábrica aparecem sem rolar.
const CONNECTION: f32 = 20.0;
/// Daqui para cima cabem duas colunas de trechos.
const TWO_COLUMNS: f32 = 520.0;

/// Desenha em `ui`, que já tem a altura da parte aberta.
pub fn draw(ui: &mut Ui, tokens: &Tokens, listing: &Listing, download: &Download, requests: &mut Vec<Request>) {
    let pace = listing.paces.get(&download.id);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            actions(ui, tokens, download, requests);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (state, rest) = sentence(listing, download, pace);
                ui.label(RichText::new(state).font(theme::emphasis()).color(tokens.text));
                one_line(ui, &rest, theme::body(), tokens.soft_text);
            });
        });
    });
    ui.add_space(10.0);

    let spare = ui.available_rect_before_wrap();
    let border = spare.left() + (spare.width() * 0.42).clamp(230.0, 480.0);
    // Filhos soltos: o que não couber é cortado, em vez de esticar a faixa sobre as outras.
    let mut side = |area: Rect| {
        let mut side = ui.new_child(UiBuilder::new().max_rect(area));
        side.set_clip_rect(area.intersect(ui.clip_rect()));
        side
    };
    facts(&mut side(spare.with_max_x(border)), tokens, listing, download);
    explanation_and_connections(&mut side(spare.with_min_x(border + 32.0)), tokens, download, pace);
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

fn explanation_and_connections(ui: &mut Ui, tokens: &Tokens, download: &Download, pace: Option<&Pace>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    for warning in &download.warnings {
        message(ui, tokens, icons::WARNING, &format::sentence(&warning.to_string()));
    }
    if let Some(failure) = download.transient_failure() {
        message(ui, tokens, icons::WARNING, &format::sentence(&readable_reason(failure)));
    }
    let explain = |ui: &mut Ui, text: &str| {
        ui.add(eframe::egui::Label::new(RichText::new(text).color(tokens.soft_text)).wrap());
    };
    match &download.status {
        Status::Error { reason } => {
            message(ui, tokens, icons::ERROR, &format::sentence(&readable_reason(reason)));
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
    ui.label(RichText::new(summary).font(theme::caption()).color(tokens.soft_text));
    ui.spacing_mut().item_spacing.y = 0.0;
    // Sem isto cada linha teria a altura de um botão.
    ui.spacing_mut().interact_size.y = CONNECTION;
    let columns = if ui.available_width() >= TWO_COLUMNS { 2 } else { 1 };
    let scrollable = ScrollArea::vertical().id_salt(("connections", download.id)).auto_shrink([false, true]);
    // Em ordem de leitura: o 2 fica ao lado do 1.
    let output = scrollable.show_rows(ui, CONNECTION, unfinished.len().div_ceil(columns), |ui, visible| {
        ui.spacing_mut().item_spacing.x = 24.0;
        let width = (ui.available_width() - 8.0 - 24.0 * (columns - 1) as f32) / columns as f32;
        for line in visible {
            ui.horizontal(|ui| {
                for (index, span) in unfinished.iter().skip(line * columns).take(columns) {
                    connection(ui, tokens, download, width, (index + 1, span), pace);
                }
            });
        }
    });
    components::name_scroll(ui, output.id, "Rolar as conexões");
}

fn connection(
    ui: &mut Ui,
    tokens: &Tokens,
    download: &Download,
    width: f32,
    (number, span): (usize, &Span),
    pace: Option<&Pace>,
) {
    let (area, response) = ui.allocate_exact_size(Vec2::new(width, CONNECTION), Sense::hover());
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
    let write = |right: f32, text: &str, color: Color32| {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::number(14.0), color);
        components::centered_text(ui, right - galley.size().x, area, galley, color);
    };
    write(area.left() + 18.0, &number.to_string(), tokens.text);
    write(area.right(), &status, if rate > 0 { tokens.text } else { tokens.soft_text });
    let bar_end = area.right() - 136.0;
    write(bar_end + 44.0, &format::percent(finished, size), tokens.text);
    let bar = Rect::from_x_y_ranges(area.left() + 28.0..=bar_end, area.center().y - 6.0..=area.center().y + 6.0);
    let color = map::segment_color(&download.status, tokens);
    let fraction = (finished as f64 / size.max(1) as f64) as f32;
    map::draw_segment(ui, bar, color, fraction, map::missing(&download.status, span, pace));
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
        // Na grafia do disco: caixa alta faria dois arquivos diferentes parecerem o mesmo.
        ("Nome", shown_name(download)),
        ("Endereço", download.url.clone()),
        ("Pasta", folder.unwrap_or_else(|| "definida ao começar".to_owned())),
        ("Fila", download.queue.clone().unwrap_or_else(|| "nenhuma, começa na hora".to_owned())),
        ("Servidor", resumed.to_owned()),
        ("Conexões", format!("até {connections}")),
    ];
    for (name, value) in rows {
        ui.allocate_ui(Vec2::new(ui.available_width(), LINE), |ui| {
            ui.set_height(LINE);
            ui.horizontal_centered(|ui| {
                ui.allocate_ui(Vec2::new(84.0, LINE), |ui| {
                    ui.set_width(84.0);
                    ui.label(RichText::new(name).color(tokens.soft_text));
                });
                one_line(ui, &value, theme::body(), tokens.text);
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
