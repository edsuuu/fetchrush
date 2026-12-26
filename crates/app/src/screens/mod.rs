//! A janela por dentro: função do `Board` que devolve `Request`s. Não toca disco nem rede.

mod add;
mod agenda;
mod categories;
mod detail;
mod dialog;
mod list;
mod queues;
mod remove;
mod settings;

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, CentralPanel, Context, Event, FocusDirection, Frame, Key, Layout, Margin, Modifiers, Panel, Popup, Rect,
    RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
};
use fetchrush_engine::Category;
use fetchrush_engine::domain::state::{Download, Queue, Settings, Status, Theme};

use crate::bridge::{ApiStatus, Board, List, Listing, Request};
use crate::components::{self, Tab, Weight, button, icon_button, option, tab};
use crate::map::{self, Splits};
use crate::theme::{self, HEIGHT, Tokens};
use crate::{format, icons};
use add::Add;
use categories::Categories;
use list::{COLUMNS, Filter, Group, LANE, MARGIN, Row, Selection, Sorting};
use queues::Queues;

/// Abaixo disto as ações de configurar mostram só o ícone e a agenda estreita, para o nome caber.
const WIDE_WINDOW: f32 = 1080.0;

enum Dialog {
    Add(Add),
    Remove { delete_partial: bool },
    Queues(Queues),
    Categories(Categories),
    Settings(settings::Form),
}

/// Só o que é da interface: seleção, ordem, filtro e diálogo aberto.
#[derive(Default)]
pub struct Screen {
    fonts_ready: bool,
    /// Tema e "reduzir movimento" já aplicados ao egui.
    dressed: Option<(Theme, bool)>,
    filter: Filter,
    sorting: Sorting,
    selection: Selection,
    view: View,
    splits: Splits,
    scrolling: Scrolling,
    dialog: Option<Dialog>,
    /// O diálogo fechou e o foco ainda não voltou para a lista.
    dialog_closed: bool,
    /// A lista já apareceu com algo e ganhou a primeira seleção.
    already_selected: bool,
    message: Option<String>,
}

/// Lista filtrada e ordenada. Só é refeita quando muda o que ela mostra.
#[derive(Default)]
struct View {
    key: Option<(u64, Filter, Sorting)>,
    positions: Vec<usize>,
    ids: Vec<u64>,
    counts: Counts,
}

/// Quantos downloads cada filtro mostra.
#[derive(Default)]
struct Counts {
    all: usize,
    /// Na ordem de `Group::ALL`, dentro da aba e da fila escolhidas.
    groups: Vec<usize>,
    categories: Vec<usize>,
    queues: Vec<usize>,
}

#[derive(Default)]
struct Scrolling {
    current: f32,
    height: f32,
    /// Linha que o teclado levou para fora da vista.
    show: Option<usize>,
}

fn can_pause(download: &Download) -> bool {
    matches!(download.status, Status::Queued | Status::Connecting | Status::Downloading)
}

fn can_resume(download: &Download) -> bool {
    // Quem espera uma falha passar pode tentar já.
    matches!(download.status, Status::Paused | Status::Error { .. }) || download.transient_failure().is_some()
}

/// Onde a faixa `index` começa. A aberta empurra as que vêm depois dela.
fn lane_top(index: usize, open: Option<usize>) -> f32 {
    let pushed = if open.is_some_and(|open| index > open) { detail::HEIGHT } else { 0.0 };
    index as f32 * LANE + pushed
}

/// A faixa que está na altura `y` da lista.
fn lane_at(y: f32, open: Option<usize>) -> usize {
    let y = match open.map(|open| lane_top(open, None)) {
        Some(top) if y > top => (y - detail::HEIGHT).max(top),
        _ => y,
    };
    (y.max(0.0) / LANE) as usize
}

impl Screen {
    pub fn draw(&mut self, ui: &mut Ui, board: &Board) -> Vec<Request> {
        let defaults = Settings::default();
        let settings = match &board.list {
            List::Open(listing) => &listing.state.settings,
            List::Opening | List::AlreadyOpen | List::Failed(_) => &defaults,
        };
        if !self.dress(ui, settings) {
            return Vec::new();
        }
        let tokens = theme::tokens(settings.theme);
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, tokens.background);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut requests = Vec::new();
        match &board.list {
            List::Opening => centered(ui, 40.0, |ui| {
                let response = ui.label(RichText::new("Abrindo a sua lista…").color(tokens.soft_text));
                components::announce(ui, &response, "Abrindo a sua lista");
            }),
            List::AlreadyOpen => already_open(ui, tokens, &mut requests),
            List::Failed(reason) => did_not_open(ui, tokens, &format::sentence(reason)),
            List::Open(listing) => self.draw_open(ui, tokens, board, listing, &mut requests),
        }
        requests
    }

    /// Falso quando este quadro ainda não tem as fontes para escrever.
    fn dress(&mut self, ui: &Ui, settings: &Settings) -> bool {
        let dressed = (settings.theme, settings.reduce_motion);
        if self.dressed != Some(dressed) {
            theme::apply(ui.ctx(), dressed.0, dressed.1);
            self.dressed = Some(dressed);
            ui.ctx().request_discard("tema novo");
        }
        if !self.fonts_ready {
            // As famílias só existem no próximo passo; texto com elas agora seria pânico.
            theme::install_fonts(ui.ctx());
            self.fonts_ready = true;
            ui.ctx().request_discard("fontes novas");
            return false;
        }
        true
    }

    fn draw_open(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        board: &Board,
        listing: &Listing,
        requests: &mut Vec<Request>,
    ) {
        self.refresh_view(board.revision, listing);
        // O egui só libera o foco atrás do diálogo um quadro depois de ele sumir.
        if self.dialog_closed && ui.ctx().memory(|memory| memory.top_modal_layer().is_none()) {
            self.dialog_closed = false;
            // Com a seleção vazia, focar selecionaria o vizinho de quem acabou de ser removido.
            if !self.selection.ids.is_empty() {
                self.scroll_to_cursor(ui.ctx());
            }
        }
        if self.dialog.is_none() {
            self.keyboard(ui, listing, requests);
        }
        let empty = listing.state.downloads.is_empty();
        let frame_style = |vertical| Frame::new().inner_margin(Margin::symmetric(MARGIN as i8, vertical));
        frame_style(8).show(ui, |ui| self.actions(ui, tokens, listing, requests));
        if !empty {
            frame_style(0).show(ui, |ui| self.categories(ui, tokens, listing));
        }
        let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, tokens.highlight);
        let footer = Panel::bottom("footer").exact_size(52.0).resizable(false).show_separator_line(false);
        footer.frame(frame_style(0)).show(ui, |ui| self.footer(ui, tokens, board, listing, requests));
        if !empty {
            let width = match ui.ctx().content_rect().width() {
                ..WIDE_WINDOW => 168.0,
                ..1400.0 => 216.0,
                _ => 272.0,
            };
            let agenda = Panel::right("agenda").exact_size(width).resizable(false).show_separator_line(false);
            agenda.frame(Frame::new().inner_margin(12)).show(ui, |ui| {
                let edge = ui.max_rect().expand(12.0);
                ui.painter().vline(edge.left() + 1.0, edge.y_range(), (2.0, tokens.line));
                agenda::draw(ui, tokens, listing, board.now, &self.view.counts.queues, &mut self.filter);
            });
        }
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            if empty {
                self.empty(ui, tokens);
            } else {
                self.center(ui, tokens, listing, requests);
            }
        });
        self.dialogs(ui, tokens, board, listing, requests);
    }

    fn refresh_view(&mut self, revision: u64, listing: &Listing) {
        let key = Some((revision, self.filter.clone(), self.sorting));
        if self.view.key == key {
            return;
        }
        let downloads = &listing.state.downloads;
        let positions = list::view(listing, &self.filter, self.sorting);
        let ids: Vec<u64> = positions.iter().map(|position| downloads[*position].id).collect();
        if ids != self.view.ids {
            self.selection.check(&self.view.ids, &ids);
        }
        let count = |filter: &Filter| {
            downloads.iter().filter(|download| filter.accepts(download, &listing.state.categories)).count()
        };
        let only_category = |name: &String| Filter { category: Some(name.clone()), ..Filter::default() };
        let only_queue = |name: &String| Filter { queue: Some(name.clone()), ..Filter::default() };
        let counts = Counts {
            all: downloads.len(),
            groups: Group::ALL.map(|group| count(&Filter { group: Some(group), ..self.filter.clone() })).to_vec(),
            categories: listing.state.categories.iter().map(|one| count(&only_category(&one.name))).collect(),
            queues: listing.state.queues.iter().map(|one| count(&only_queue(&one.name))).collect(),
        };
        self.view = View { key, positions, ids, counts };
        // Ao abrir, o detalhe já mostra alguém. Depois disso, quem escolhe é a pessoa.
        if !self.already_selected && !self.view.ids.is_empty() {
            self.already_selected = true;
            let running = downloads.iter().find(|download| can_pause(download)).map(|download| download.id);
            self.selection.only(running.unwrap_or(self.view.ids[0]));
        }
    }

    fn keyboard(&mut self, ui: &Ui, listing: &Listing, requests: &mut Vec<Request>) {
        let context = ui.ctx();
        let command = |key| context.input_mut(|input| input.consume_key(Modifiers::COMMAND, key));
        if command(Key::N) {
            self.open_add(context, String::new());
            return;
        }
        if command(Key::Comma) {
            self.open_settings(context, listing);
            return;
        }
        let pasted = context.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::Paste(text) => Some(text.trim().to_owned()),
                _ => None,
            })
        });
        if let Some(text) = pasted {
            self.paste(context, text);
            return;
        }
        if command(Key::A) {
            self.selection.all(&self.view.ids);
        }
        let delete = context.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Delete) || input.consume_key(Modifiers::NONE, Key::Backspace)
        });
        if delete && !self.selection.ids.is_empty() {
            self.dialog = Some(Dialog::Remove { delete_partial: false });
            return;
        }
        // Fecha a faixa aberta. Com um menu aberto, o Esc é dele.
        if !Popup::is_any_open(context) && context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.selection.ids.clear();
        }
        // Com o foco num botão, espaço e setas são dele.
        let focus = context.memory(|memory| memory.focused());
        let in_list = focus.is_none_or(|focus| {
            let on_row = |id: &u64| list::row_id(*id) == focus;
            self.selection.cursor.as_ref().is_some_and(on_row) || self.view.ids.iter().any(on_row)
        });
        if in_list {
            if context.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Space)) {
                self.pause_or_resume(listing, requests);
            }
            self.advance(context);
        }
    }

    /// O que foi colado na lista abre o diálogo já preenchido. Num lote, basta uma linha ser
    /// endereço: o diálogo aponta as outras.
    fn paste(&mut self, context: &Context, text: String) {
        let is_address = |line: &str| {
            let line = line.trim().to_lowercase();
            line.starts_with("http://") || line.starts_with("https://")
        };
        let single = text.lines().count() == 1;
        if text.lines().any(is_address) && !(single && text.contains(char::is_whitespace)) {
            self.open_add(context, text);
        } else {
            self.message = Some("O que está copiado não é um endereço de arquivo.".to_owned());
        }
    }

    fn open_add(&mut self, context: &Context, address: String) {
        self.open(context, Dialog::Add(Add::new(address)));
    }

    fn open_settings(&mut self, context: &Context, listing: &Listing) {
        self.open(context, Dialog::Settings(settings::Form::from(&listing.state.settings)));
    }

    /// Na fila que o filtro mostra, ou na primeira.
    fn open_queues(&mut self, context: &Context, listing: &Listing) {
        let queues = &listing.state.queues;
        let in_filter = |queue: &&Queue| self.filter.queue.as_ref() == Some(&queue.name);
        let queue = queues.iter().find(in_filter).or_else(|| queues.first());
        let screen = queue.map(Queues::from).unwrap_or_default();
        self.open(context, Dialog::Queues(screen));
    }

    /// Na categoria que o filtro mostra, ou na primeira.
    fn open_categories(&mut self, context: &Context, listing: &Listing) {
        let categories = &listing.state.categories;
        let in_filter = |category: &Category| self.filter.category.as_ref() == Some(&category.name);
        let position = categories.iter().position(in_filter).unwrap_or(0);
        self.open(context, Dialog::Categories(Categories::from(categories, position)));
    }

    fn open(&mut self, context: &Context, dialog: Dialog) {
        self.message = None;
        self.dialog = Some(dialog);
        context.request_repaint();
    }

    fn advance(&mut self, context: &Context) {
        let Some(last) = self.view.ids.len().checked_sub(1) else { return };
        let page = ((self.scrolling.height / LANE) as usize).saturating_sub(1).max(1);
        let cursor = self.selection.cursor;
        let current = cursor.and_then(|cursor| self.view.ids.iter().position(|id| *id == cursor)).unwrap_or(0);
        let mut target = None;
        let extend = context.input_mut(|input| {
            let mut times = |key| input.count_and_consume_key(Modifiers::NONE, key);
            // Sem nada selecionado, a primeira seta seleciona onde o cursor já está.
            let (below, above) = (times(Key::ArrowDown), times(Key::ArrowUp));
            if below + above > 0 {
                let empty = self.selection.ids.is_empty();
                target = Some(if empty { current } else { (current + below).saturating_sub(above) });
            }
            for (key, destination) in [
                (Key::PageDown, current + page),
                (Key::PageUp, current.saturating_sub(page)),
                (Key::Home, 0),
                (Key::End, last),
            ] {
                if times(key) > 0 {
                    target = Some(destination);
                }
            }
            input.modifiers.shift
        });
        let Some(target) = target.map(|target| target.min(last)) else { return };
        let id = self.view.ids[target];
        if extend {
            self.selection.extend(id, &self.view.ids);
        } else {
            self.selection.only(id);
        }
        self.scroll_to_cursor(context);
    }

    /// Linha fora da vista não é desenhada, e o egui tira o foco de quem não foi desenhado.
    fn scroll_to_cursor(&mut self, context: &Context) {
        let cursor = self.selection.cursor;
        self.scrolling.show = self.view.ids.iter().position(|id| Some(*id) == cursor);
        context.memory_mut(|memory| {
            // A seta já foi usada aqui: sem isto o egui também moveria o foco por ela.
            memory.move_focus(FocusDirection::None);
            if let Some(cursor) = cursor {
                memory.request_focus(list::row_id(cursor));
            }
        });
    }

    fn selected<'a>(&'a self, listing: &'a Listing) -> impl Iterator<Item = &'a Download> {
        // Pela vista, para os pedidos saírem na ordem que a pessoa vê.
        let in_view = self.view.positions.iter().filter_map(|position| listing.state.downloads.get(*position));
        in_view.filter(|download| self.selection.ids.contains(&download.id))
    }

    fn chosen(&self, listing: &Listing, accepts: fn(&Download) -> bool) -> Vec<u64> {
        self.selected(listing).filter(|download| accepts(download)).map(|download| download.id).collect()
    }

    /// Espaço: se algum anda, para todos; se nenhum anda, retoma todos.
    fn pause_or_resume(&mut self, listing: &Listing, requests: &mut Vec<Request>) {
        let running = self.chosen(listing, can_pause);
        let idle = self.chosen(listing, can_resume);
        if !running.is_empty() {
            requests.push(Request::Pause(running));
        } else if !idle.is_empty() {
            requests.push(Request::Resume(idle));
        }
    }

    fn actions(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        let wide = ui.ctx().content_rect().width() >= WIDE_WINDOW;
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.horizontal(|ui| {
            // A lista vazia já traz o botão no meio da tela.
            if !listing.state.downloads.is_empty() {
                if button(ui, tokens, Weight::Primary, icons::ADD, "Adicionar").clicked() {
                    self.open_add(ui.ctx(), String::new());
                }
                self.selection_actions(ui, tokens, listing, requests);
                let any_active = listing.state.downloads.iter().any(can_pause);
                let pause_all =
                    ui.add_enabled_ui(any_active, |ui| action(ui, tokens, wide, icons::PAUSED, "Pausar tudo"));
                if pause_all.inner {
                    requests.push(Request::PauseAll);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let settings = &listing.state.settings;
                let (icon, text, theme) = match settings.theme {
                    Theme::Dark => (icons::LIGHT_THEME, "Usar tema claro", Theme::Light),
                    Theme::Light => (icons::DARK_THEME, "Usar tema escuro", Theme::Dark),
                };
                if icon_button(ui, tokens, icon, text).clicked() {
                    requests.push(Request::Configure(Box::new(Settings { theme, ..settings.clone() })));
                }
                if action(ui, tokens, wide, icons::SETTINGS, "Ajustes") {
                    self.open_settings(ui.ctx(), listing);
                }
                if action(ui, tokens, wide, icons::CATEGORIES, "Categorias") {
                    self.open_categories(ui.ctx(), listing);
                }
                if action(ui, tokens, wide, icons::SCHEDULE, "Filas e agenda") {
                    self.open_queues(ui.ctx(), listing);
                }
            });
        });
    }

    fn selection_actions(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        let idle = self.chosen(listing, can_resume);
        let running = self.chosen(listing, can_pause);
        let subtle = |ui: &mut Ui, active, icon, text| {
            ui.add_enabled_ui(active, |ui| button(ui, tokens, Weight::Subtle, icon, text)).inner.clicked()
        };
        if subtle(ui, !idle.is_empty(), icons::RESUME, "Retomar") {
            requests.push(Request::Resume(idle));
        }
        if subtle(ui, !running.is_empty(), icons::PAUSE, "Pausar") {
            requests.push(Request::Pause(running));
        }
        if subtle(ui, !self.selection.ids.is_empty(), icons::REMOVE, "Remover") {
            self.dialog = Some(Dialog::Remove { delete_partial: false });
        }
    }

    /// As abas do topo. Trocar de aba solta os outros filtros: a lista nova aparece inteira.
    fn categories(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(Role::TabList);
            node.set_label("Categorias de arquivo");
        });
        ui.horizontal_wrapped(|ui| {
            let names = listing.state.categories.iter().map(|category| Some(&category.name));
            let counts = [self.view.counts.all].into_iter().chain(self.view.counts.categories.iter().copied());
            for (category, count) in [None].into_iter().chain(names).zip(counts) {
                let text = category.map_or("Todos", String::as_str);
                let chosen = self.filter.category.as_ref() == category;
                if tab(ui, tokens, &Tab { icon: None, text, count, chosen, width: None }).clicked() {
                    self.filter = Filter { category: category.cloned(), ..Filter::default() };
                }
            }
        });
    }

    /// O estado, dentro da aba, e a ordem da lista.
    fn refine(&mut self, ui: &mut Ui, tokens: &Tokens) {
        ui.horizontal(|ui| {
            // Sem espaço, os estados quebram em duas linhas e a ordem vira só o ícone.
            let room = Vec2::new(ui.available_width() - HEIGHT, HEIGHT);
            ui.allocate_ui_with_layout(room, Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
                ui.spacing_mut().item_spacing.x = if room.x < 640.0 { 0.0 } else { 8.0 };
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::TabList);
                    node.set_label("Estado");
                });
                for (group, count) in Group::ALL.into_iter().zip(self.view.counts.groups.iter().copied()) {
                    let (icon, text) = match group {
                        Group::Running => (icons::DOWNLOADING, "Ativos"),
                        Group::Queued => (icons::QUEUED, "Na fila"),
                        Group::Paused => (icons::PAUSED, "Pausados"),
                        Group::Completed => (icons::COMPLETED, "Concluídos"),
                        Group::Failed => (icons::ERROR, "Com erro"),
                    };
                    let chosen = self.filter.group == Some(group);
                    let data = Tab { icon: Some(icon), text, count, chosen, width: None };
                    if tab(ui, tokens, &data).clicked() {
                        self.filter.group = (!chosen).then_some(group);
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.order(ui, tokens));
        });
    }

    fn order(&mut self, ui: &mut Ui, tokens: &Tokens) {
        let (icon, current) = match self.sorting {
            None => (icons::ASCENDING, "Chegada"),
            Some((column, false)) => (icons::ASCENDING, column.title()),
            Some((column, true)) => (icons::DESCENDING, column.title()),
        };
        let wide = ui.available_width() >= 180.0;
        let text = format!("Ordem: {}", current.to_lowercase());
        let response =
            if wide { button(ui, tokens, Weight::Subtle, icon, &text) } else { icon_button(ui, tokens, icon, &text) };
        Popup::menu(&response).show(|ui| {
            ui.set_min_width(200.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            if option(ui, tokens, self.sorting.is_none(), "Chegada") {
                self.sorting = None;
            }
            for column in COLUMNS {
                let direction =
                    self.sorting.filter(|(current, _)| *current == column).map(|(_, descending)| descending);
                let text = match direction {
                    None => column.title().to_owned(),
                    Some(false) => format!("{}, crescente", column.title()),
                    Some(true) => format!("{}, decrescente", column.title()),
                };
                // Escolher de novo a mesma inverte.
                if option(ui, tokens, direction.is_some(), &text) {
                    self.sorting = Some((column, direction == Some(false)));
                }
            }
        });
    }

    fn center(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        Frame::new().inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| self.refine(ui, tokens));
        if self.view.positions.is_empty() {
            centered(ui, 90.0, |ui| {
                title(ui, tokens, "Nada neste filtro");
                ui.add_space(16.0);
                if button(ui, tokens, Weight::Common, icons::ALL, "Mostrar todos").clicked() {
                    self.filter = Filter::default();
                }
            });
            return;
        }
        self.rows(ui, tokens, listing, requests);
    }

    fn rows(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        let total = self.view.positions.len();
        // Uma só escolhida abre na própria faixa.
        let only = self.selection.ids.iter().next().filter(|_| self.selection.ids.len() == 1);
        let open = only.and_then(|only| self.view.ids.iter().position(|id| id == only));
        let mut scrollable = ScrollArea::vertical().id_salt("list").auto_shrink(false);
        // O lugar da barra de rolagem fica guardado: as faixas não mudam de largura quando ela aparece.
        let width = ui.available_width() - theme::SCROLL_BAR;
        if let Some(index) = self.scrolling.show.take() {
            let top = lane_top(index, open);
            let bottom = lane_top(index + 1, open);
            let current = self.scrolling.current;
            let new = current.clamp((bottom - ui.available_height()).clamp(0.0, top), top);
            if new != current {
                scrollable = scrollable.vertical_scroll_offset(new);
            }
        }
        let reduce_motion = listing.state.settings.reduce_motion;
        let (ids, positions) = (&self.view.ids, &self.view.positions);
        let (selection, splits) = (&mut self.selection, &mut self.splits);
        let mut scroll_to_cursor = false;
        let mut show_clicked = false;
        let output = ui
            .scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Grid);
                    node.set_label("Downloads");
                    node.set_row_count(total);
                    node.set_multiselectable();
                });
                scrollable.show_viewport(ui, |ui, viewport| {
                    let height = lane_top(total, open);
                    ui.set_height(height);
                    let area = ui.max_rect();
                    // Se a lista encurtou, a rolagem deste quadro ainda é a antiga e passa do fim.
                    let top = viewport.min.y.min(height - viewport.height());
                    let visible = lane_at(top, open)..(lane_at(viewport.max.y, open) + 1).min(total);
                    let end = area.top() + height;
                    ui.painter().hline(area.left()..=area.left() + width, end - 0.5, (1.0, tokens.line));
                    // O Tab entra pela linha do cursor ou, se ela não está à vista, pela primeira,
                    // que devolve o foco ao cursor: as teclas agem nele.
                    let cursor = selection.cursor.and_then(|cursor| {
                        ids[visible.clone()]
                            .iter()
                            .position(|id| *id == cursor)
                            .map(|position| visible.start + position)
                    });
                    let focusable = cursor.unwrap_or(visible.start);
                    for index in visible {
                        let Some(download) = listing.state.downloads.get(positions[index]) else { continue };
                        let id = download.id;
                        let data = Row {
                            download,
                            pace: listing.paces.get(&id),
                            position: index,
                            selected: selection.ids.contains(&id),
                            focusable: index == focusable,
                        };
                        let corner = pos2(area.left(), area.top() + lane_top(index, open));
                        let lane = Rect::from_min_size(corner, Vec2::new(width, LANE));
                        let response = list::row(ui, tokens, splits, lane, &data, reduce_motion);
                        if open == Some(index) {
                            open_lane(ui, tokens, lane, listing, download, requests);
                        }
                        if response.clicked() {
                            let keys = ui.input(|input| input.modifiers);
                            if keys.shift {
                                selection.extend(id, ids);
                            } else if keys.command {
                                selection.toggle(id);
                            } else {
                                selection.only(id);
                            }
                            response.request_focus();
                            show_clicked = true;
                        } else if response.gained_focus() {
                            // Sem direção, foi o leitor de tela que escolheu esta linha.
                            let by_tab = response.focused_via() != Some(FocusDirection::None);
                            let target = selection.cursor.filter(|_| by_tab).unwrap_or(id);
                            if selection.ids.is_empty() || selection.cursor != Some(target) {
                                selection.only(target);
                            }
                            scroll_to_cursor = target != id;
                        }
                    }
                })
            })
            .inner;
        components::name_scroll(ui, output.id, "Rolar os downloads");
        self.scrolling.current = output.state.clamped_offset().y;
        self.scrolling.height = output.inner_rect.height();
        if show_clicked {
            // Ela abre no quadro seguinte, e o detalhe pode cair abaixo da vista.
            self.scrolling.show = self.view.ids.iter().position(|id| Some(*id) == self.selection.cursor);
            ui.ctx().request_repaint();
        }
        if scroll_to_cursor {
            self.scroll_to_cursor(ui.ctx());
            // Sem mostrar nem anunciar o foco na linha de passagem.
            ui.ctx().request_discard("foco de volta ao cursor");
        }
    }

    fn empty(&mut self, ui: &mut Ui, tokens: &Tokens) {
        centered(ui, 190.0, |ui| {
            empty_bar(ui, tokens);
            ui.add_space(24.0);
            title(ui, tokens, "Nenhum download ainda");
            ui.add_space(6.0);
            let instruction = "Cole aqui o endereço de um arquivo. Ele baixa em vários trechos ao mesmo tempo.";
            ui.label(RichText::new(instruction).color(tokens.soft_text));
            ui.add_space(20.0);
            if button(ui, tokens, Weight::Primary, icons::ADD, "Adicionar download").clicked() {
                self.open_add(ui.ctx(), String::new());
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui, tokens: &Tokens, board: &Board, listing: &Listing, requests: &mut Vec<Request>) {
        let speed = listing.paces.values().map(|pace| pace.speed).sum();
        let running = |download: &&Download| matches!(download.status, Status::Connecting | Status::Downloading);
        let active = listing.state.downloads.iter().filter(running).count();
        let limit = listing.state.settings.limit.map_or_else(
            || "sem limite de velocidade".to_owned(),
            |limit| format!("limite de {}", format::speed(limit.get())),
        );
        let top = ui.max_rect().expand2(Vec2::new(MARGIN, 0.0));
        ui.painter().hline(top.x_range(), top.top() + 1.5, (3.0, tokens.highlight));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let text = format::speed(speed);
            let number = ui.painter().layout_no_wrap(text.clone(), theme::number(22.0), tokens.text);
            // Largura mínima: o número muda o tempo todo e o resto não pode andar.
            let size = Vec2::new(number.size().x.max(124.0), HEIGHT);
            let (area, response) = ui.allocate_exact_size(size, Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Status, true, format!("Velocidade total: {text}")));
            components::centered_text(ui, area.left(), area, number, tokens.text);
            let caption = |text: String| RichText::new(text).font(theme::caption()).color(tokens.soft_text);
            ui.label(caption(match active {
                0 => "nenhum ativo".to_owned(),
                1 => "1 ativo".to_owned(),
                _ => format!("{active} ativos"),
            }));
            let several = self.selection.ids.len();
            if several > 1 {
                let downloaded = self.selected(listing).map(|download| download.downloaded).sum();
                let selected = format!("{several} downloads selecionados");
                ui.label(RichText::new(selected).font(theme::emphasis()).color(tokens.text));
                ui.label(caption(format!("{} baixados no total", format::bytes(downloaded))));
            }
            let message = board.complaint.as_deref().map(format::sentence).or_else(|| self.message.clone());
            if message.is_none() && several < 2 {
                ui.label(caption(limit));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.api_status(ui, tokens, &board.api, listing);
                let Some(message) = message else { return };
                if icon_button(ui, tokens, icons::CLOSE, "Dispensar aviso").clicked() {
                    self.message = None;
                    requests.push(Request::DismissComplaint);
                }
                // Sobra para o ícone e para uma folga até o texto da esquerda.
                let width = (ui.available_width() - 44.0).max(0.0);
                let from_the_right = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(Vec2::new(width, HEIGHT), from_the_right, |ui| {
                    let response = components::one_line(ui, &message, theme::emphasis(), tokens.text);
                    components::announce(ui, &response, &message);
                });
                let (area, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                components::draw_icon(ui, area.center(), icons::WARNING, tokens.text);
            });
        });
    }

    /// Onde a extensão acha esta janela, ou por que não acha. Leva aos ajustes.
    fn api_status(&mut self, ui: &mut Ui, tokens: &Tokens, api: &ApiStatus, listing: &Listing) {
        let (icon, text) = match api {
            ApiStatus::Disabled => return,
            ApiStatus::Listening { port, .. } => (icons::EXTENSION, format!("Extensão em 127.0.0.1:{port}")),
            ApiStatus::Failed { port, .. } => (icons::WARNING, format!("Porta {port} não abriu")),
        };
        if button(ui, tokens, Weight::Subtle, icon, &text).clicked() {
            self.open_settings(ui.ctx(), listing);
        }
    }

    fn dialogs(&mut self, ui: &mut Ui, tokens: &Tokens, board: &Board, listing: &Listing, requests: &mut Vec<Request>) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let closed = match &mut dialog {
            Dialog::Add(add) => {
                let from_state = (&listing.state.settings, listing.state.queues.as_slice());
                let end = add.draw(ui, tokens, board.reply.as_ref(), from_state, requests);
                if let add::Outcome::Added(id) = end {
                    self.show(id, listing);
                }
                end != add::Outcome::StillOpen
            }
            Dialog::Remove { delete_partial } => {
                let chosen: Vec<&Download> = self.selected(listing).collect();
                remove::draw(ui, tokens, &chosen, delete_partial, requests)
            }
            Dialog::Queues(queues) => queues.draw(ui, tokens, board.reply.as_ref(), listing, requests),
            Dialog::Categories(categories) => categories.draw(ui, tokens, board.reply.as_ref(), listing, requests),
            Dialog::Settings(form) => form.draw(ui, tokens, board.reply.as_ref(), &board.api, requests),
        };
        if closed {
            self.dialog_closed = true;
            ui.ctx().request_repaint();
        } else {
            self.dialog = Some(dialog);
        }
    }

    /// Leva a lista até um download que acabou de entrar.
    fn show(&mut self, id: u64, listing: &Listing) {
        let added = listing.state.downloads.iter().find(|download| download.id == id);
        if added.is_some_and(|download| !self.filter.accepts(download, &listing.state.categories)) {
            self.filter = Filter::default();
        }
        self.already_selected = true;
        self.selection.only(id);
        self.scrolling.show = self.view.ids.iter().position(|shown_id| *shown_id == id);
    }

    /// A pasta que a pessoa escolheu no diálogo do sistema.
    pub fn choose_folder(&mut self, folder: &std::path::Path) {
        let field = match &mut self.dialog {
            Some(Dialog::Add(add)) => &mut add.folder,
            Some(Dialog::Categories(categories)) => &mut categories.folder,
            Some(Dialog::Settings(form)) => &mut form.folder,
            _ => return,
        };
        *field = format::short_path(folder);
    }
}

/// Ação de barra: com espaço, ícone e texto; sem, só o ícone.
fn action(ui: &mut Ui, tokens: &Tokens, wide: bool, icon: char, text: &str) -> bool {
    let response = match wide {
        true => button(ui, tokens, Weight::Subtle, icon, text),
        false => icon_button(ui, tokens, icon, text),
    };
    response.clicked()
}

/// O detalhe, embaixo da faixa escolhida e com o mesmo fundo dela.
fn open_lane(
    ui: &mut Ui,
    tokens: &Tokens,
    lane: Rect,
    listing: &Listing,
    download: &Download,
    requests: &mut Vec<Request>,
) {
    let area = Rect::from_min_size(lane.left_bottom(), Vec2::new(lane.width(), detail::HEIGHT));
    ui.painter().rect_filled(area, 0.0, tokens.tint);
    ui.painter().rect_filled(area.with_max_x(area.left() + 6.0), 0.0, tokens.highlight);
    let inside = Rect::from_min_max(area.min + Vec2::new(MARGIN, 4.0), area.max - Vec2::new(MARGIN, 8.0));
    let mut child = ui.new_child(UiBuilder::new().id_salt(("detail", download.id)).max_rect(inside));
    detail::draw(&mut child, tokens, listing, download, requests);
}

fn title(ui: &mut Ui, tokens: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(theme::title()).color(tokens.text));
}

/// Coluna centrada na área que sobra. `height` é a do conteúdo.
fn centered(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui)) {
    // Um pouco acima do centro exato, que aos olhos parece baixo.
    ui.add_space((ui.available_height() - height).max(0.0) * 0.45);
    ui.vertical_centered(content);
}

/// O arquivo antes do primeiro byte: só o contorno, já cortado em oito. Enfeite, fora da árvore de
/// acessibilidade.
fn empty_bar(ui: &mut Ui, tokens: &Tokens) {
    const SEGMENTS: usize = 8;
    let width = (ui.available_width() - 64.0).min(640.0);
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, 56.0), Sense::hover());
    let step = width / SEGMENTS as f32;
    for segment in 0..SEGMENTS {
        let left = area.left() + step * segment as f32;
        map::outline(ui.painter(), area.with_min_x(left).with_max_x(left + step - 2.0), tokens.highlight);
    }
}

/// Duas janelas na mesma lista escreveriam uma por cima da outra: esta só avisa e sai.
fn already_open(ui: &mut Ui, tokens: &Tokens, requests: &mut Vec<Request>) {
    centered(ui, 140.0, |ui| {
        title(ui, tokens, "O Fetchrush já está aberto");
        ui.add_space(6.0);
        let reason = "Outra janela, ou um comando fetchrush, está usando a sua lista.";
        let response = ui.label(RichText::new(reason).color(tokens.text));
        components::announce(ui, &response, reason);
        ui.add_space(6.0);
        let way_out = "Use aquela, ou feche-a e abra o Fetchrush de novo. Nada foi alterado.";
        ui.label(RichText::new(way_out).color(tokens.soft_text));
        ui.add_space(20.0);
        if button(ui, tokens, Weight::Primary, icons::CLOSE, "Fechar").clicked() {
            requests.push(Request::Close);
        }
    });
}

fn did_not_open(ui: &mut Ui, tokens: &Tokens, reason: &str) {
    centered(ui, 120.0, |ui| {
        title(ui, tokens, "A lista não abriu");
        ui.add_space(6.0);
        let response = ui.label(RichText::new(reason).font(theme::emphasis()).color(tokens.text));
        components::announce(ui, &response, reason);
        ui.add_space(6.0);
        let way_out = "Nada foi alterado. Feche esta janela, resolva o motivo e abra o Fetchrush de novo.";
        ui.label(RichText::new(way_out).color(tokens.soft_text));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_lane_pushes_the_next_ones_and_every_height_finds_its_lane() {
        assert_eq!((lane_top(2, None), lane_top(2, Some(2))), (2.0 * LANE, 2.0 * LANE));
        assert_eq!(lane_top(3, Some(2)), 3.0 * LANE + detail::HEIGHT);
        for open in [None, Some(0), Some(2)] {
            for index in 0..6 {
                let (top, bottom) = (lane_top(index, open), lane_top(index + 1, open));
                assert_eq!((lane_at(top + 0.5, open), lane_at(bottom - 0.5, open)), (index, index), "{open:?}");
            }
        }
        assert_eq!(lane_at(-3.0, None), 0);
    }
}
