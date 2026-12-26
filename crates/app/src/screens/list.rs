//! A lista de downloads: filtro, ordem, seleção e desenho da faixa.

use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Color32, Galley, Id, Rect, Response, Sense, Ui, Vec2, WidgetInfo, pos2};
use fetchrush_engine::domain::name::category;
use fetchrush_engine::domain::state::{Category, Download, Status};
use fetchrush_engine::readable_reason;

use crate::bridge::Listing;
use crate::map::{self, Splits};
use crate::pace::Pace;
use crate::theme::{self, Tokens};
use crate::{components, format, icons};

/// Altura de uma faixa fechada.
pub const LANE: f32 = 56.0;
pub const MARGIN: f32 = 16.0;
/// O bloco que marca a faixa selecionada.
const MARK: f32 = 6.0;
const BAR_HEIGHT: f32 = 28.0;
const CLOCK_WIDTH: f32 = 112.0;

/// Os grupos de estado que dá para filtrar dentro de uma aba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Running,
    Queued,
    Paused,
    Completed,
    Failed,
}

impl Group {
    pub const ALL: [Self; 5] = [Self::Running, Self::Queued, Self::Paused, Self::Completed, Self::Failed];

    fn has(self, status: &Status) -> bool {
        match self {
            Self::Running => matches!(status, Status::Connecting | Status::Downloading),
            Self::Queued => *status == Status::Queued,
            Self::Paused => *status == Status::Paused,
            Self::Completed => matches!(status, Status::Completed { .. }),
            Self::Failed => matches!(status, Status::Error { .. }),
        }
    }
}

/// A aba, o estado dentro dela e a fila. Vazio, passa tudo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub category: Option<String>,
    pub group: Option<Group>,
    pub queue: Option<String>,
}

impl Filter {
    pub fn accepts(&self, download: &Download, categories: &[Category]) -> bool {
        let in_category =
            |name: &String| category(&shown_name(download), categories).is_some_and(|found| &found.name == name);
        self.group.is_none_or(|group| group.has(&download.status))
            && self.queue.as_ref().is_none_or(|queue| download.queue.as_ref() == Some(queue))
            && self.category.as_ref().is_none_or(in_category)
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

pub const COLUMNS: [Column; 7] =
    [Column::Name, Column::Size, Column::Progress, Column::State, Column::Speed, Column::Remaining, Column::Queue];

impl Column {
    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Nome",
            Self::Size => "Tamanho",
            Self::Progress => "Progresso",
            Self::State => "Estado",
            Self::Speed => "Velocidade",
            Self::Remaining => "Tempo restante",
            Self::Queue => "Fila",
        }
    }
}

/// Por quê e se é decrescente. Sem ordem escolhida, vale a de chegada, que é a da fila.
pub type Sorting = Option<(Column, bool)>;

/// Posições dos downloads que passam no filtro, já na ordem pedida.
pub fn view(listing: &Listing, filter: &Filter, sorting: Sorting) -> Vec<usize> {
    let downloads = &listing.state.downloads;
    let accepted = (0..downloads.len()).filter(|&position| {
        // Sem filtro, não precisa olhar um a um.
        *filter == Filter::default() || filter.accepts(&downloads[position], &listing.state.categories)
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

/// Quem terminou com aviso não leva o mesmo visto de quem terminou sem.
pub fn status_icon(download: &Download) -> char {
    match download.status {
        Status::Queued => icons::QUEUED,
        Status::Connecting => icons::CONNECTING,
        Status::Downloading => icons::DOWNLOADING,
        Status::Paused => icons::PAUSED,
        Status::Completed { .. } if !download.warnings.is_empty() => icons::WARNING,
        Status::Completed { .. } => icons::COMPLETED,
        Status::Error { .. } => icons::ERROR,
    }
}

/// Por que parou, e se volta sem ninguém pedir.
fn shown_reason(download: &Download) -> Option<String> {
    if let Status::Error { reason } = &download.status {
        return Some(readable_reason(reason));
    }
    download.transient_failure().map(|failure| format!("{}; tenta de novo sozinho", readable_reason(failure)))
}

/// A linha embaixo do nome: o estado e o quanto já veio ou, no erro, o motivo.
fn summary(download: &Download) -> String {
    let mut status = shown_status(&download.status).to_owned();
    if let (Status::Queued, Some(queue)) = (&download.status, &download.queue) {
        status = format!("{status} {queue}");
    }
    if let Some(reason) = shown_reason(download) {
        return format!("{status}, {reason}");
    }
    match download.total {
        _ if matches!(download.status, Status::Completed { .. }) => match download.warnings.first() {
            Some(warning) => format!("{status}, {warning}"),
            None => status,
        },
        Some(total) if download.downloaded > 0 => {
            format!("{status}, {} de {}", format::percent(download.downloaded, total), format::bytes(total))
        }
        None if download.downloaded > 0 => format!("{status}, {} baixados", format::bytes(download.downloaded)),
        _ => status,
    }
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

/// Uma faixa: o nome à esquerda, a barra na metade da largura, o tempo e a velocidade à direita.
/// `area` é a faixa fechada; quem abre a faixa desenha o detalhe embaixo dela.
pub fn row(ui: &mut Ui, tokens: &Tokens, splits: &mut Splits, area: Rect, data: &Row, reduce_motion: bool) -> Response {
    let &Row { download, pace, position, selected, focusable } = data;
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

    let behind = if selected || response.hovered() { tokens.tint } else { tokens.background };
    ui.painter().rect_filled(area, 0.0, behind);
    if selected {
        ui.painter().rect_filled(area.with_max_x(area.left() + MARK), 0.0, tokens.highlight);
    }
    ui.painter().hline(area.x_range(), area.top() + 0.5, (1.0, tokens.line));

    let right = area.right() - MARGIN;
    let bar_end = right - CLOCK_WIDTH - MARGIN;
    // Na janela estreita a barra cede lugar ao nome.
    let bar_width = area.width() * if area.width() < 640.0 { 0.34 } else { 0.5 };
    let bar =
        Rect::from_center_size(pos2(bar_end - bar_width / 2.0, area.center().y), Vec2::new(bar_width, BAR_HEIGHT));
    let left = area.left() + MARGIN;
    let name_width = bar.left() - MARGIN - left;
    let full_name = shown_name(download);
    let write = |y: f32, text: Arc<Galley>, color: Color32| {
        ui.painter().galley(pos2(left, y - text.size().y / 2.0), text, color);
    };
    let name = components::truncated_text(ui, &full_name, theme::emphasis(), tokens.text, name_width);
    let summary = summary(download);
    let failed = matches!(download.status, Status::Error { .. });
    let color = if failed { tokens.text } else { tokens.soft_text };
    let below = components::truncated_text(ui, &summary, theme::caption(), color, name_width - 20.0);
    let truncated = name.job.text != full_name || below.job.text != summary;
    write(area.top() + 20.0, name, tokens.text);
    components::draw_icon(ui, pos2(left + 7.0, area.top() + 40.0), status_icon(download), color);
    ui.painter().galley(pos2(left + 20.0, area.top() + 40.0 - below.size().y / 2.0), below, color);

    map::draw(ui, tokens, splits, (bar, behind), download, pace, reduce_motion);

    let (large, small) = clock_and_speed(download, pace);
    let number = |y: f32, galley: Arc<Galley>, color: Color32| {
        let corner = pos2(right - galley.size().x, y - galley.size().y / 2.0);
        ui.painter().galley(corner, galley, color);
    };
    let large = if matches!(download.status, Status::Downloading) {
        components::clock(ui, &large, theme::number(26.0), tokens.text)
    } else {
        ui.painter().layout_no_wrap(large, theme::number(26.0), tokens.text)
    };
    number(area.top() + 21.0, large, tokens.text);
    let small = ui.painter().layout_no_wrap(small, theme::number(14.0), tokens.soft_text);
    number(area.top() + 43.0, small, tokens.soft_text);

    components::focus(ui, tokens, &response);
    if !truncated {
        return response;
    }
    response.on_hover_text(format!("{full_name}\n{summary}"))
}

/// Quem anda mostra quanto falta e a velocidade; quem não anda, quanto veio e o tamanho.
fn clock_and_speed(download: &Download, pace: Option<&Pace>) -> (String, String) {
    let dash = || "–".to_owned();
    if matches!(download.status, Status::Downloading | Status::Connecting) {
        let remaining = pace.and_then(|pace| pace.remaining).map_or_else(dash, format::clock);
        return (remaining, pace.map_or_else(String::new, |pace| format::speed(pace.speed)));
    }
    let Some(total) = download.total else { return (dash(), String::new()) };
    let completed = matches!(download.status, Status::Completed { .. });
    let percent = if completed { "100%".to_owned() } else { format::percent(download.downloaded, total) };
    (percent, format::bytes(total))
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
        let sorted = |column, descending| view(&listing, &Filter::default(), Some((column, descending)));
        assert_eq!(view(&listing, &Filter::default(), None), [0, 1, 2]);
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
        let group = |group| Filter { group: Some(group), ..Filter::default() };
        assert_eq!(filtered(group(Group::Running)), [0]);
        assert_eq!(filtered(group(Group::Completed)), [1]);
        assert_eq!(filtered(group(Group::Paused)), [2]);
        assert!(filtered(group(Group::Failed)).is_empty() && filtered(group(Group::Queued)).is_empty());
        let archives = Filter { category: Some("Compactados".into()), ..Filter::default() };
        assert_eq!(filtered(archives.clone()), [1]);
        let main = Filter { queue: Some("Principal".into()), ..Filter::default() };
        assert_eq!(filtered(main.clone()), [0, 1]);
        assert_eq!(filtered(Filter { group: Some(Group::Running), ..main }), [0], "o estado vale dentro da fila");
        assert!(filtered(Filter { group: Some(Group::Running), ..archives }).is_empty());
    }

    #[test]
    fn network_reason_is_in_portuguese_and_says_that_it_tries_again() {
        let failure = "não foi possível falar com o servidor: Connection refused (os error 61)".to_owned();
        let waiting = Download { failure: Some(failure.clone()), ..download(1, "a.iso", Status::Queued) };
        let expected = "não foi possível falar com o servidor: o servidor recusou a conexão";
        assert_eq!(summary(&waiting), format!("na fila Principal, {expected}; tenta de novo sozinho"));
        let stopped = download(1, "a.iso", Status::Error { reason: failure });
        assert_eq!(accessible_label(&stopped, None), format!("a.iso, erro, {expected}"));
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
