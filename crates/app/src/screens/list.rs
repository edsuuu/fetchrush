//! A tabela de downloads: colunas, filtro, ordem, seleção e desenho da linha.

use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;
use std::time::Duration;

use eframe::egui::accesskit::{Role, SortDirection};
use eframe::egui::{Align2, Color32, Id, Rect, Response, Sense, Ui, Vec2, WidgetInfo, pos2};
use fetchrush_engine::Span;
use fetchrush_engine::domain::name::category;
use fetchrush_engine::domain::state::{Category, Download, Status};

use crate::bridge::Listing;
use crate::map::{self, Placement, Splits};
use crate::pace::Pace;
use crate::theme::{self, HEIGHT, Tokens};
use crate::{components, format, icons};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Running,
    Queued,
    Paused,
    Completed,
    Failed,
    Category(String),
    Queue(String),
}

impl Filter {
    pub fn accepts(&self, download: &Download, categories: &[Category]) -> bool {
        match self {
            Self::All => true,
            Self::Running => matches!(download.status, Status::Connecting | Status::Downloading),
            Self::Queued => download.status == Status::Queued,
            Self::Paused => download.status == Status::Paused,
            Self::Completed => matches!(download.status, Status::Completed { .. }),
            Self::Failed => matches!(download.status, Status::Error { .. }),
            Self::Category(name) => {
                category(&shown_name(download), categories).is_some_and(|found| &found.name == name)
            }
            Self::Queue(name) => download.queue.as_ref() == Some(name),
        }
    }
}

/// Antes de o servidor dizer o nome, o fim do endereço.
pub fn shown_name(download: &Download) -> String {
    if let Some(name) = &download.name {
        return name.clone();
    }
    let path = download.url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    path.rsplit('/').next().unwrap_or_default().to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Progress,
    State,
    Speed,
    Remaining,
    Queue,
}

const COLUMNS: [Column; 7] =
    [Column::Name, Column::Size, Column::Progress, Column::State, Column::Speed, Column::Remaining, Column::Queue];

impl Column {
    fn title(self) -> &'static str {
        match self {
            Self::Name => "Nome",
            Self::Size => "Tamanho",
            Self::Progress => "Progresso",
            Self::State => "Estado",
            Self::Speed => "Velocidade",
            Self::Remaining => "Resta",
            Self::Queue => "Fila",
        }
    }

    /// Número alinha à direita para as casas ficarem uma embaixo da outra.
    fn is_numeric(self) -> bool {
        matches!(self, Self::Size | Self::Speed | Self::Remaining)
    }
}

/// Coluna e se é decrescente. Sem ordem escolhida, vale a de chegada, que é a da fila.
pub type Sorting = Option<(Column, bool)>;

const PERCENT_WIDTH: f32 = 36.0;
/// Sem tamanho, os bytes baixados ficam no lugar da porcentagem.
const BYTES_WIDTH: f32 = 70.0;

/// Onde cada coluna começa e termina. O nome fica com o que sobra.
fn tracks(area: Rect) -> [Rect; 7] {
    let (gap, map, queue) = match area.width() {
        ..750.0 => (10.0, 72.0, 58.0),
        ..1050.0 => (16.0, 128.0, 76.0),
        _ => (22.0, 208.0, 96.0),
    };
    let fixed = [0.0, 68.0, map + PERCENT_WIDTH, 92.0, 82.0, 58.0, queue];
    let margin = 12.0;
    let spare = area.width() - fixed.iter().sum::<f32>() - gap * 6.0 - margin * 2.0;
    let mut x = area.left() + margin;
    fixed.map(|fixed| {
        let width = if fixed == 0.0 { spare.max(0.0) } else { fixed };
        let track = Rect::from_min_size(pos2(x, area.top()), Vec2::new(width, area.height()));
        x += width + gap;
        track
    })
}

/// Desenha o cabeçalho e devolve a ordem depois do clique, se houve.
pub fn header(ui: &mut Ui, tokens: &Tokens, sorting: Sorting, width: f32) -> Option<Sorting> {
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    ui.painter().rect_filled(area, 0.0, tokens.surface_2);
    let header_area = Rect::from_min_size(area.min, Vec2::new(width, HEIGHT));
    let mut new = None;
    for (column, track) in COLUMNS.into_iter().zip(tracks(header_area)) {
        let title = column.title();
        let hit_area = track.expand2(Vec2::new(5.0, 0.0));
        let response = ui.interact(hit_area, Id::unique(("column", title)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, title));
        let direction = sorting.filter(|(current, _)| *current == column).map(|(_, descending)| descending);
        if let Some(descending) = direction {
            let sort_direction = if descending { SortDirection::Descending } else { SortDirection::Ascending };
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_sort_direction(sort_direction));
        }
        let highlighted = direction.is_some() || response.hovered();
        let color = if highlighted { tokens.text } else { tokens.text_2 };
        let label = ui.painter().layout_no_wrap(title.to_owned(), theme::caption(), color);
        let label_width = label.size().x;
        let x = if column.is_numeric() { track.right() - label_width } else { track.left() };
        components::centered_text(ui, x, area, label, color);
        if let Some(descending) = direction {
            let arrow = if descending { icons::DESCENDING } else { icons::ASCENDING };
            let arrow_x = if column.is_numeric() { x - 8.0 } else { x + label_width + 8.0 };
            let center = pos2(arrow_x, area.center().y);
            ui.painter().text(center, Align2::CENTER_CENTER, arrow, theme::icon(10.0), tokens.orange_text);
        }
        components::focus(ui, tokens, &response);
        if response.clicked() {
            // Terceiro clique volta para a ordem de chegada.
            new = Some(match direction {
                None => Some((column, false)),
                Some(false) => Some((column, true)),
                Some(true) => None,
            });
        }
        response.on_hover_text(match direction {
            None => "Ordenar crescente",
            Some(false) => "Ordenar decrescente",
            Some(true) => "Voltar à ordem de chegada",
        });
    }
    ui.painter().hline(area.x_range(), area.bottom() - 0.5, (1.0, tokens.border));
    new
}

/// Posições dos downloads que passam no filtro, já na ordem pedida.
pub fn view(listing: &Listing, filter: &Filter, sorting: Sorting) -> Vec<usize> {
    let downloads = &listing.state.downloads;
    let accepted = (0..downloads.len()).filter(|&position| {
        // `All` não precisa olhar um a um.
        *filter == Filter::All || filter.accepts(&downloads[position], &listing.state.categories)
    });
    let mut view: Vec<usize> = accepted.collect();
    let Some((column, descending)) = sorting else { return view };
    if column == Column::Name {
        let name = |position: &usize| shown_name(&downloads[*position]).to_lowercase();
        if descending {
            view.sort_by_cached_key(|position| Reverse(name(position)));
        } else {
            view.sort_by_cached_key(name);
        }
        return view;
    }
    view.sort_by(|one, other| {
        let compared = compare(listing, &downloads[*one], &downloads[*other], column);
        if descending { compared.reverse() } else { compared }
    });
    view
}

fn compare(listing: &Listing, one: &Download, other: &Download, column: Column) -> Ordering {
    let pace = |download: &Download| listing.paces.get(&download.id);
    let speed = |download: &Download| pace(download).map_or(0, |pace| pace.speed);
    let remaining = |download: &Download| pace(download).and_then(|pace| pace.remaining).unwrap_or(Duration::MAX);
    let fraction = |download: &Download| match download.total {
        _ if matches!(download.status, Status::Completed { .. }) => 1.0,
        Some(total) if total > 0 => download.downloaded as f64 / total as f64,
        // Sem tamanho, antes de todos: não há porcentagem para comparar.
        _ => -1.0,
    };
    match column {
        Column::Name => one.name.cmp(&other.name),
        Column::Size => one.total.cmp(&other.total),
        Column::Progress => fraction(one).total_cmp(&fraction(other)),
        Column::State => status_rank(&one.status).cmp(&status_rank(&other.status)),
        Column::Speed => speed(one).cmp(&speed(other)),
        Column::Remaining => remaining(one).cmp(&remaining(other)),
        Column::Queue => one.queue.cmp(&other.queue),
    }
}

fn status_rank(status: &Status) -> u8 {
    match status {
        Status::Downloading => 0,
        Status::Connecting => 1,
        Status::Queued => 2,
        Status::Paused => 3,
        Status::Error { .. } => 4,
        Status::Completed { .. } => 5,
    }
}

/// Downloads selecionados, onde o teclado está e de onde o Shift estende.
#[derive(Debug, Default)]
pub struct Selection {
    pub ids: HashSet<u64>,
    pub cursor: Option<u64>,
    anchor: Option<u64>,
}

impl Selection {
    pub fn only(&mut self, id: u64) {
        self.ids = HashSet::from([id]);
        (self.cursor, self.anchor) = (Some(id), Some(id));
    }

    pub fn toggle(&mut self, id: u64) {
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
        (self.cursor, self.anchor) = (Some(id), Some(id));
    }

    /// Da âncora até `id`, na ordem mostrada.
    pub fn extend(&mut self, id: u64, shown: &[u64]) {
        let position_of = |target: u64| shown.iter().position(|shown_id| *shown_id == target);
        let Some((start, end)) = self.anchor.and_then(position_of).zip(position_of(id)) else {
            self.only(id);
            return;
        };
        self.ids = shown[start.min(end)..=start.max(end)].iter().copied().collect();
        self.cursor = Some(id);
    }

    pub fn all(&mut self, shown: &[u64]) {
        self.ids = shown.iter().copied().collect();
        self.cursor = self.cursor.or(shown.first().copied());
        self.anchor = self.anchor.or(self.cursor);
    }

    /// Solta quem saiu da vista: remover nunca atinge o que o filtro esconde. O cursor passa para
    /// quem ficou no lugar dele, sem selecionar: a pessoa não pediu.
    pub fn check(&mut self, before: &[u64], shown: &[u64]) {
        let present: HashSet<u64> = shown.iter().copied().collect();
        self.ids.retain(|id| present.contains(id));
        self.anchor = self.anchor.filter(|id| present.contains(id));
        let Some(cursor) = self.cursor.filter(|id| !present.contains(id)) else { return };
        let placement = before.iter().position(|id| *id == cursor).unwrap_or(0);
        self.cursor = shown.get(placement.min(shown.len().saturating_sub(1))).copied();
    }
}

pub fn shown_status(status: &Status) -> &'static str {
    match status {
        Status::Queued => "na fila",
        Status::Connecting => "conectando",
        Status::Downloading => "baixando",
        Status::Paused => "pausado",
        Status::Completed { .. } => "concluído",
        Status::Error { .. } => "erro",
    }
}

/// Ícone e cor do estado. Quem terminou com aviso não leva o mesmo visto de quem terminou sem.
pub fn status_marker(download: &Download, tokens: &Tokens) -> (char, Color32) {
    match download.status {
        Status::Queued => (icons::QUEUED, tokens.text_2),
        Status::Connecting => (icons::CONNECTING, tokens.orange_text),
        Status::Downloading => (icons::DOWNLOADING, tokens.orange_text),
        Status::Paused => (icons::PAUSED, tokens.text_2),
        Status::Completed { .. } if !download.warnings.is_empty() => (icons::WARNING, tokens.orange_text),
        Status::Completed { .. } => (icons::COMPLETED, tokens.ok),
        Status::Error { .. } => (icons::ERROR, tokens.error),
    }
}

/// Por que parou, e se volta sem ninguém pedir.
fn shown_reason(download: &Download) -> Option<String> {
    if let Status::Error { reason } = &download.status {
        return Some(reason.clone());
    }
    download.transient_failure().map(|failure| format!("{failure}; tenta de novo sozinho"))
}

/// O que o leitor de tela diz da linha: só o que faz sentido naquele estado.
fn accessible_label(download: &Download, pace: Option<&Pace>) -> String {
    let mut parts = vec![shown_name(download), shown_status(&download.status).to_owned()];
    let completed = matches!(download.status, Status::Completed { .. });
    match download.total {
        Some(total) if completed => parts.push(format::bytes(total)),
        Some(total) => {
            parts.push(format!("{} de {}", format::percent(download.downloaded, total), format::bytes(total)));
        }
        None if download.downloaded > 0 => {
            parts.push(format!("{} baixados, tamanho não informado", format::bytes(download.downloaded)));
        }
        None => {}
    }
    if let Some(pace) = pace {
        parts.push(format::speed(pace.speed));
        parts.extend(pace.remaining.map(|remaining| format!("faltam {}", format::in_words(remaining))));
    }
    if download.resumes == Some(false) && !completed {
        parts.push("não retoma".to_owned());
    }
    parts.extend(shown_reason(download));
    parts.extend(download.warnings.iter().map(ToString::to_string));
    parts.join(", ")
}

pub struct Row<'a> {
    pub download: &'a Download,
    pub pace: Option<&'a Pace>,
    pub position: usize,
    pub selected: bool,
    /// Uma linha só recebe Tab; as setas andam nas outras.
    pub focusable: bool,
}

pub fn row_id(id: u64) -> Id {
    Id::unique(("row", id))
}

pub fn receiving(pace: Option<&Pace>) -> impl Fn(&Span) -> bool {
    move |span| pace.is_some_and(|pace| pace.segments.get(&span.start).is_some_and(|rate| *rate > 0))
}

pub fn row(ui: &mut Ui, tokens: &Tokens, splits: &mut Splits, data: &Row, reduce_motion: bool) -> Response {
    let &Row { download, pace, position, selected, focusable } = data;
    let (_, area) = ui.allocate_space(Vec2::new(ui.available_width(), HEIGHT));
    let sense = if focusable { Sense::click() } else { Sense::CLICK };
    let response = ui.interact(area, row_id(download.id), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Row, true, accessible_label(download, pace)));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_selected(selected);
        node.set_row_index(position);
        if let Some(queue) = &download.queue {
            node.set_description(format!("fila {queue}"));
        }
    });

    let mut behind = tokens.surface;
    if selected {
        behind = tokens.surface_2;
    } else if response.hovered() {
        behind = tokens.surface.lerp_to_gamma(tokens.surface_2, 0.6);
    }
    ui.painter().rect_filled(area, 0.0, behind);
    if selected {
        ui.painter().rect_filled(Rect::from_min_size(area.min, Vec2::new(3.0, HEIGHT)), 0.0, tokens.orange);
    }
    let [name, size, progress, state, speed, remaining, queue] = tracks(area);

    let full_name = shown_name(download);
    let text = components::truncated_text(ui, &full_name, theme::body(), tokens.text, name.width());
    let truncated = text.job.text != full_name;
    components::centered_text(ui, name.left(), name, text, tokens.text);

    let number = |track: Rect, text: Option<String>| {
        let color = if text.is_some() { tokens.text } else { tokens.text_2 };
        let text = text.unwrap_or_else(|| "–".to_owned());
        ui.painter().text(track.right_center(), Align2::RIGHT_CENTER, text, theme::number(), color);
    };
    number(size, download.total.map(format::bytes));
    let (beside, beside_width) = match download.total {
        Some(_) if matches!(download.status, Status::Completed { .. }) => (Some("100%".to_owned()), PERCENT_WIDTH),
        Some(total) => (Some(format::percent(download.downloaded, total)), PERCENT_WIDTH),
        None if download.downloaded > 0 => (Some(format::bytes(download.downloaded)), BYTES_WIDTH),
        None => (None, PERCENT_WIDTH),
    };
    let bar = Rect::from_min_max(
        pos2(progress.left(), progress.center().y - 6.0),
        pos2(progress.right() - beside_width, progress.center().y + 6.0),
    );
    let placement = Placement { area: bar, behind, cut_width: 1.5 };
    map::draw(ui, tokens, splits, &placement, download, receiving(pace), reduce_motion);
    number(progress, beside);

    let (icon, color) = status_marker(download, tokens);
    components::draw_icon(ui, pos2(state.left() + 8.0, state.center().y), icon, color);
    let status_color = match download.status {
        Status::Error { .. } => tokens.error,
        Status::Downloading | Status::Connecting => tokens.text,
        _ => tokens.text_2,
    };
    let text = shown_status(&download.status).to_owned();
    let text = ui.painter().layout_no_wrap(text, theme::body(), status_color);
    components::centered_text(ui, state.left() + 22.0, state, text, status_color);

    number(speed, pace.map(|pace| format::speed(pace.speed)));
    number(remaining, pace.and_then(|pace| pace.remaining).map(format::clock));
    let queue_name = download.queue.as_deref().unwrap_or("–");
    let text = components::truncated_text(ui, queue_name, theme::body(), tokens.text_2, queue.width());
    components::centered_text(ui, queue.left(), queue, text, tokens.text_2);

    components::focus(ui, tokens, &response);
    let mut hint = if truncated { full_name } else { String::new() };
    for part in shown_reason(download).into_iter().chain(download.warnings.iter().map(ToString::to_string)) {
        if !hint.is_empty() {
            hint.push('\n');
        }
        hint.push_str(&part);
    }
    if hint.is_empty() { response } else { response.on_hover_text(hint) }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use fetchrush_engine::domain::state::State;

    use super::*;
    use crate::samples::download;

    fn listing() -> Listing {
        let completed = Status::Completed { path: PathBuf::from("Downloads/b.zip") };
        let downloads = vec![
            Download { total: Some(300), downloaded: 30, ..download(1, "Mapa.pdf", Status::Downloading) },
            Download { total: Some(100), downloaded: 100, ..download(2, "acervo.zip", completed) },
            Download { total: None, downloaded: 9, queue: None, ..download(3, "Zebra.iso", Status::Paused) },
        ];
        let pace = Pace { speed: 10, remaining: Some(Duration::from_secs(27)), segments: HashMap::new() };
        Listing { state: State { downloads, ..State::default() }, paces: HashMap::from([(1, pace)]) }
    }

    #[test]
    fn sorts_by_any_column_both_ways_and_without_sorting_keeps_arrival_order() {
        let listing = listing();
        let sorted = |column, descending| view(&listing, &Filter::All, Some((column, descending)));
        assert_eq!(view(&listing, &Filter::All, None), [0, 1, 2]);
        let cases = [
            (Column::Name, [1, 0, 2]),
            (Column::Size, [2, 1, 0]),
            (Column::Progress, [2, 0, 1]),
            (Column::State, [0, 2, 1]),
            (Column::Speed, [1, 2, 0]),
            (Column::Remaining, [0, 1, 2]),
            (Column::Queue, [2, 0, 1]),
        ];
        for (column, expected) in cases {
            assert_eq!(sorted(column, false), expected, "{column:?}");
        }
        assert_eq!(sorted(Column::Name, true), [2, 0, 1]);
        assert_eq!(sorted(Column::Size, true), [0, 1, 2]);
    }

    #[test]
    fn filters_by_status_category_and_queue() {
        let listing = listing();
        let filtered = |filter| view(&listing, &filter, None);
        assert_eq!(filtered(Filter::Running), [0]);
        assert_eq!(filtered(Filter::Completed), [1]);
        assert_eq!(filtered(Filter::Paused), [2]);
        assert!(filtered(Filter::Failed).is_empty() && filtered(Filter::Queued).is_empty());
        assert_eq!(filtered(Filter::Category("Compactados".into())), [1]);
        assert_eq!(filtered(Filter::Queue("Principal".into())), [0, 1]);
    }

    #[test]
    fn selection_extends_from_the_anchor_and_drops_what_the_filter_hid() {
        let mut selection = Selection::default();
        selection.only(2);
        selection.extend(4, &[0, 1, 2, 3, 4]);
        assert_eq!(selection.ids, HashSet::from([2, 3, 4]));
        selection.extend(1, &[0, 1, 2, 3, 4]);
        assert_eq!(selection.ids, HashSet::from([1, 2]));

        selection.check(&[0, 1, 2, 3, 4], &[0, 2, 3]);
        assert_eq!(
            (&selection.ids, selection.cursor),
            (&HashSet::from([2]), Some(2)),
            "o vizinho não entra na seleção"
        );
    }

    #[test]
    fn without_a_name_yet_shows_the_end_of_the_address() {
        let url = "https://exemplo.org/pasta/arquivo.iso?chave=1/2".to_owned();
        let unnamed = Download { name: None, url, ..download(1, "", Status::Connecting) };
        assert_eq!(shown_name(&unnamed), "arquivo.iso");
    }
}
