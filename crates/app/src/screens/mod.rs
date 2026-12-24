//! A janela por dentro: função do `Board` que devolve `Request`s. Não toca disco nem rede.

mod add;
mod categories;
mod detail;
mod dialog;
mod list;
mod queues;
mod remove;
mod settings;

use eframe::egui::accesskit::Role;
use eframe::egui::containers::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    Align, CentralPanel, Context, Event, FocusDirection, Frame, Key, Layout, Margin, Modifiers, Panel, RichText,
    ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2,
};
use fetchrush_engine::Category;
use fetchrush_engine::domain::state::{Download, Queue, Settings, Status, Theme};

use crate::bridge::{ApiStatus, Board, List, Listing, Request};
use crate::components::{self, Tab, Weight, button, icon_button, tab};
use crate::map::Splits;
use crate::theme::{self, HEIGHT, Tokens};
use crate::{format, icons};
use add::Add;
use categories::Categories;
use list::{Filter, Row, Selection, Sorting};
use queues::Queues;

/// Abaixo disto a lateral mostra só ícone e conta, para o nome do arquivo caber.
const WIDE_WINDOW: f32 = 1000.0;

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
    /// Um por item da lateral, na ordem de `filters`.
    counts: Vec<usize>,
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

/// Os itens da lateral, na ordem em que aparecem.
fn filters(listing: &Listing) -> Vec<Filter> {
    let statuses = [Filter::All, Filter::Running, Filter::Queued, Filter::Paused, Filter::Completed, Filter::Failed];
    let categories = listing.state.categories.iter().map(|category| Filter::Category(category.name.clone()));
    let queues = listing.state.queues.iter().map(|queue| Filter::Queue(queue.name.clone()));
    statuses.into_iter().chain(categories).chain(queues).collect()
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
                let response = ui.label(RichText::new("Abrindo a sua lista…").color(tokens.text_2));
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
        let area = ui.max_rect();
        let frame_style = |vertical| Frame::new().fill(tokens.background).inner_margin(Margin::symmetric(12, vertical));
        Panel::top("actions")
            .exact_size(48.0)
            .resizable(false)
            .frame(frame_style(10))
            .show(ui, |ui| self.actions(ui, tokens, listing, requests));
        Panel::bottom("footer")
            .exact_size(32.0)
            .resizable(false)
            .frame(frame_style(0))
            .show(ui, |ui| self.footer(ui, tokens, board, listing, requests));
        if !empty {
            let wide = area.width() >= WIDE_WINDOW;
            Panel::left("filters")
                .exact_size(if wide { 184.0 } else { 68.0 })
                .resizable(false)
                .frame(Frame::new().fill(tokens.background).inner_margin(8))
                .show(ui, |ui| self.sidebar(ui, tokens, listing, !wide));
            // Sempre presente, para a lista não pular de tamanho a cada seleção.
            Panel::bottom("detail")
                .exact_size((area.height() * 0.42).clamp(256.0, 320.0))
                .resizable(false)
                .frame(frame_style(12))
                .show(ui, |ui| self.panel(ui, tokens, listing, requests));
        }
        CentralPanel::default().frame(Frame::new().fill(tokens.surface)).show(ui, |ui| {
            if empty {
                self.empty(ui, tokens);
            } else {
                self.center(ui, tokens, listing);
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
        let counts = filters(listing).iter().map(count).collect();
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
        let in_filter = |queue: &&Queue| self.filter == Filter::Queue(queue.name.clone());
        let queue = queues.iter().find(in_filter).or_else(|| queues.first());
        let screen = queue.map(Queues::from).unwrap_or_default();
        self.open(context, Dialog::Queues(screen));
    }

    /// Na categoria que o filtro mostra, ou na primeira.
    fn open_categories(&mut self, context: &Context, listing: &Listing) {
        let categories = &listing.state.categories;
        let in_filter = |category: &Category| self.filter == Filter::Category(category.name.clone());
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
        let page = ((self.scrolling.height / HEIGHT) as usize).saturating_sub(1).max(1);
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
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.horizontal(|ui| {
            // A lista vazia já traz o botão no meio da tela.
            if !listing.state.downloads.is_empty() {
                if button(ui, tokens, Weight::Primary, icons::ADD, "Adicionar").clicked() {
                    self.open_add(ui.ctx(), String::new());
                }
                divider(ui, tokens);
                self.selection_actions(ui, tokens, listing, requests);
                divider(ui, tokens);
                let any_active = listing.state.downloads.iter().any(can_pause);
                let pause_all = ui
                    .add_enabled_ui(any_active, |ui| button(ui, tokens, Weight::Subtle, icons::PAUSED, "Pausar tudo"))
                    .inner;
                if pause_all.clicked() {
                    requests.push(Request::PauseAll);
                }
                divider(ui, tokens);
            }
            self.configure_actions(ui, tokens, listing);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let settings = &listing.state.settings;
                let (icon, text, theme) = match settings.theme {
                    Theme::Dark => (icons::LIGHT_THEME, "Usar tema claro", Theme::Light),
                    Theme::Light => (icons::DARK_THEME, "Usar tema escuro", Theme::Dark),
                };
                if icon_button(ui, tokens, icon, text).clicked() {
                    requests.push(Request::Configure(Box::new(Settings { theme, ..settings.clone() })));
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

    fn configure_actions(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        let wide = ui.ctx().content_rect().width() >= WIDE_WINDOW;
        let action = |ui: &mut Ui, icon, text| {
            let response =
                if wide { button(ui, tokens, Weight::Subtle, icon, text) } else { icon_button(ui, tokens, icon, text) };
            response.clicked()
        };
        if action(ui, icons::SCHEDULE, "Filas e agenda") {
            self.open_queues(ui.ctx(), listing);
        }
        if action(ui, icons::CATEGORIES, "Categorias") {
            self.open_categories(ui.ctx(), listing);
        }
        if action(ui, icons::SETTINGS, "Ajustes") {
            self.open_settings(ui.ctx(), listing);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, icon_only: bool) {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(Role::TabList);
            node.set_label("Filtros");
        });
        ui.spacing_mut().item_spacing.y = 2.0;
        // Com muitas categorias, a coluna rola por dentro sem mostrar a barra.
        let scrollable =
            ScrollArea::vertical().id_salt("filters").scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
        scrollable.show(ui, |ui| {
            let mut section = None;
            for (filter, count) in filters(listing).into_iter().zip(self.view.counts.clone()) {
                let for_section = match filter {
                    Filter::Category(_) => Some("Categorias"),
                    Filter::Queue(_) => Some("Filas"),
                    _ => None,
                };
                if for_section != section {
                    section = for_section;
                    section_title(ui, tokens, for_section.unwrap_or_default(), icon_only);
                }
                let stopped =
                    |name: &String| listing.state.queues.iter().any(|queue| &queue.name == name && !queue.enabled);
                let stopped_name;
                let (icon, color, text) = match &filter {
                    Filter::All => (icons::ALL, tokens.text, "Todos"),
                    Filter::Running => (icons::DOWNLOADING, tokens.orange_text, "Ativos"),
                    Filter::Queued => (icons::QUEUED, tokens.text, "Na fila"),
                    Filter::Paused => (icons::PAUSED, tokens.text, "Pausados"),
                    Filter::Completed => (icons::COMPLETED, tokens.ok, "Concluídos"),
                    Filter::Failed => (icons::ERROR, tokens.error, "Com erro"),
                    Filter::Category(name) => (components::category_icon(name), tokens.text_2, name.as_str()),
                    Filter::Queue(name) if stopped(name) => {
                        stopped_name = format!("{name} (parada)");
                        (icons::PAUSED, tokens.text_2, stopped_name.as_str())
                    }
                    Filter::Queue(name) => (icons::QUEUE, tokens.text_2, name.as_str()),
                };
                let chosen = self.filter == filter;
                if tab(ui, tokens, &Tab { icon, color, text, count, chosen, icon_only }).clicked() {
                    self.filter = filter;
                }
            }
        });
    }

    fn center(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        // A barra de rolagem ocupa lugar: cabeçalho e linhas usam a mesma largura.
        let width = ui.available_width() - ui.spacing().scroll.bar_width;
        if let Some(sorting) = list::header(ui, tokens, self.sorting, width) {
            self.sorting = sorting;
        }
        if self.view.positions.is_empty() {
            centered(ui, 90.0, |ui| {
                title(ui, tokens, "Nada neste filtro");
                ui.add_space(16.0);
                if button(ui, tokens, Weight::Common, icons::ALL, "Mostrar todos").clicked() {
                    self.filter = Filter::All;
                }
            });
            return;
        }
        self.rows(ui, tokens, listing);
    }

    fn rows(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        let total = self.view.positions.len();
        let mut scrollable = ScrollArea::vertical()
            .id_salt("list")
            .auto_shrink(false)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible);
        if let Some(index) = self.scrolling.show.take() {
            let top = index as f32 * HEIGHT;
            let current = self.scrolling.current;
            let new = current.clamp((top + HEIGHT - ui.available_height()).max(0.0), top);
            if new != current {
                scrollable = scrollable.vertical_scroll_offset(new);
            }
        }
        let reduce_motion = listing.state.settings.reduce_motion;
        let (ids, positions) = (&self.view.ids, &self.view.positions);
        let (selection, splits) = (&mut self.selection, &mut self.splits);
        let mut scroll_to_cursor = false;
        let output = ui
            .scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Grid);
                    node.set_label("Downloads");
                    node.set_row_count(total);
                    node.set_multiselectable();
                });
                scrollable.show_rows(ui, HEIGHT, total, |ui, visible| {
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
                        let response = list::row(ui, tokens, splits, &data, reduce_motion);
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
            ui.label(RichText::new(instruction).color(tokens.text_2));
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
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            // Largura fixa: o número muda o tempo todo e o resto não pode andar.
            let (area, response) = ui.allocate_exact_size(Vec2::new(104.0, HEIGHT), Sense::hover());
            let text = format::speed(speed);
            response.widget_info(|| WidgetInfo::labeled(Role::Status, true, format!("Velocidade total: {text}")));
            let center = pos2(area.left() + 8.0, area.center().y);
            components::draw_icon(ui, center, icons::DOWNLOADING, tokens.orange_text);
            let number = ui.painter().layout_no_wrap(text.clone(), theme::strong_number(), tokens.text);
            components::centered_text(ui, area.left() + 22.0, area, number, tokens.text);
            let caption = |text: String| RichText::new(text).font(theme::caption()).color(tokens.text_2);
            ui.label(caption(match active {
                0 => "nenhum ativo".to_owned(),
                1 => "1 ativo".to_owned(),
                _ => format!("{active} ativos"),
            }));
            let message = board.complaint.as_deref().map(format::sentence).or_else(|| self.message.clone());
            if message.is_none() {
                ui.label(caption(limit));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                self.api_status(ui, tokens, &board.api, listing);
                let Some(message) = message else { return };
                if icon_button(ui, tokens, icons::CLOSE, "Dispensar aviso").clicked() {
                    self.message = None;
                    requests.push(Request::DismissComplaint);
                }
                let color = tokens.error;
                // Sobra para o ícone e para uma folga até o texto da esquerda.
                let width = (ui.available_width() - 44.0).max(0.0);
                let from_the_right = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(Vec2::new(width, HEIGHT), from_the_right, |ui| {
                    let response = components::one_line(ui, &message, theme::body(), color);
                    components::announce(ui, &response, &message);
                });
                let (area, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                components::draw_icon(ui, area.center(), icons::WARNING, color);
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

    fn panel(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        let mut chosen = self.selected(listing);
        let (first, others) = (chosen.next(), chosen.count());
        match (first, others) {
            (None, _) => centered(ui, 20.0, |ui| {
                ui.label(RichText::new("Selecione um download para ver os trechos.").color(tokens.text_2));
            }),
            (Some(download), 0) => {
                let download = download.clone();
                detail::draw(ui, tokens, &mut self.splits, listing, &download, requests);
            }
            (Some(_), others) => {
                let downloaded = self.selected(listing).map(|download| download.downloaded).sum();
                title(ui, tokens, &format!("{} downloads selecionados", others + 1));
                ui.add_space(4.0);
                let sum = format!("{} baixados no total", format::bytes(downloaded));
                ui.label(RichText::new(sum).color(tokens.text_2));
            }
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
            self.filter = Filter::All;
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

fn divider(ui: &mut Ui, tokens: &Tokens) {
    let (area, _) = ui.allocate_exact_size(Vec2::new(1.0, HEIGHT), Sense::hover());
    ui.painter().vline(area.center().x, area.y_range().shrink(4.0), (1.0, tokens.border));
}

fn section_title(ui: &mut Ui, tokens: &Tokens, text: &str, icon_only: bool) {
    if icon_only {
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
        ui.painter().hline(area.x_range(), area.center().y, (1.0, tokens.border));
        return;
    }
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).font(theme::caption()).color(tokens.text_2));
    });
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

/// O arquivo antes do primeiro byte: a barra já cortada. Enfeite, fora da árvore de acessibilidade.
fn empty_bar(ui: &mut Ui, tokens: &Tokens) {
    const SEGMENTS: usize = 8;
    let width = (ui.available_width() - 64.0).min(560.0);
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());
    ui.painter().rect_filled(area, 2.0, tokens.track);
    for cut in 1..SEGMENTS {
        let x = area.left() + width * cut as f32 / SEGMENTS as f32;
        ui.painter().vline(x, area.y_range(), (3.0, tokens.surface));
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
        ui.label(RichText::new(way_out).color(tokens.text_2));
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
        let response = ui.label(RichText::new(reason).color(tokens.error));
        components::announce(ui, &response, reason);
        ui.add_space(6.0);
        let way_out = "Nada foi alterado. Feche esta janela, resolva o motivo e abra o Fetchrush de novo.";
        ui.label(RichText::new(way_out).color(tokens.text_2));
    });
}
