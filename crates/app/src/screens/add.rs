use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Frame, Id, Key, KeyboardShortcut, Modifiers, ScrollArea, Sense, Stroke, StrokeKind, TextBuffer, TextEdit,
    TextFormat, Ui, UiBuilder, Vec2,
};
use fetchrush_engine::domain::state::{Queue, Settings};

use super::dialog::{self, label, note};
use crate::bridge::{Request, parse_address};
use crate::components::{self, Weight, button, input_of_width, message, option};
use crate::theme::{self, RADIUS, Tokens};
use crate::{format, icons};

/// Altura de uma linha do campo de endereços e quantas aparecem antes de rolar.
const LINE: f32 = 18.0;
const VISIBLE_ROWS: usize = 6;
/// Quantos problemas são escritos por extenso. Os outros continuam marcados no campo.
const WRITTEN_PROBLEMS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    StillOpen,
    Cancelled,
    Added(u64),
}

/// O formulário de um ou vários endereços, um por linha.
#[derive(Default)]
pub struct Add {
    addresses: String,
    pub folder: String,
    /// Sem escolha, um endereço começa na hora e vários vão para a primeira fila.
    queue: Option<Option<String>>,
    /// A pessoa já tentou confirmar: os erros de um endereço só passam a aparecer.
    tried: bool,
    /// O pedido saiu e a resposta não chegou.
    waiting: bool,
    refusal: Option<String>,
    got_focus: bool,
}

/// Cada endereço, sem as linhas vazias, com o número da linha em que está.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let numbered = text.lines().enumerate().map(|(number, line)| (number + 1, line.trim()));
    numbered.filter(|(_, line)| !line.is_empty())
}

fn problems(text: &str) -> Vec<(usize, String)> {
    lines(text).filter_map(|(number, line)| parse_address(line).err().map(|reason| (number, reason))).collect()
}

impl Add {
    pub fn new(addresses: String) -> Self {
        Self { addresses, ..Self::default() }
    }

    pub fn draw(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        reply: Option<&Result<u64, String>>,
        (settings, queues): (&Settings, &[Queue]),
        requests: &mut Vec<Request>,
    ) -> Outcome {
        if self.waiting {
            match reply {
                Some(Ok(id)) => return Outcome::Added(*id),
                Some(Err(reason)) => {
                    self.refusal = Some(format::sentence(reason));
                    self.waiting = false;
                    // De volta ao campo, para corrigir.
                    self.got_focus = false;
                }
                None => {}
            }
        }
        // Só fecha por botão ou Esc: um clique fora não pode jogar fora o que foi digitado.
        let esc = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (end, _) = dialog::open(ui, tokens, "Adicionar download", 560.0, |ui| {
            self.form(ui, tokens, (settings, queues), requests)
        });
        if esc { Outcome::Cancelled } else { end }
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        (settings, queues): (&Settings, &[Queue]),
        requests: &mut Vec<Request>,
    ) -> Outcome {
        let count = lines(&self.addresses).count();
        let several = count > 1;
        // Enquanto se digita o primeiro, o endereço pela metade não é acusado.
        let problems = if several || self.tried { problems(&self.addresses) } else { Vec::new() };
        let queue = dialog::body(ui, |ui| {
            label(ui, tokens, "Endereço");
            let address = self.field(ui, tokens, &problems);
            if !self.got_focus {
                self.got_focus = true;
                address.request_focus();
            }
            if address.changed() {
                self.refusal = None;
            }
            ui.add_space(6.0);
            if let Some(reason) = &self.refusal {
                let error = ui.scope(|ui| message(ui, icons::ERROR, tokens.error, reason)).response;
                components::announce(ui, &error, reason);
            } else if !problems.is_empty() {
                self.point_out(ui, tokens, &problems, several);
            } else if several {
                note(ui, tokens, &format!("{count} endereços. Entram todos juntos."));
            } else {
                note(ui, tokens, "Para vários, cole um por linha. Shift+Enter abre outra linha.");
            }
            ui.add_space(14.0);
            label(ui, tokens, "Pasta");
            ui.horizontal(|ui| {
                let width = ui.available_width() - 102.0;
                let id = Id::unique("folder");
                let default_folder = settings.default_folder.as_deref().map(format::short_path);
                let hint = format!("{}, separado por categoria", default_folder.as_deref().unwrap_or("Downloads"));
                let folder = input_of_width(ui, tokens, id, ("Pasta", &hint), &mut self.folder, width);
                if folder.changed() {
                    self.refusal = None;
                }
                if button(ui, tokens, Weight::Common, icons::FOLDER, "Escolher").clicked() {
                    requests.push(Request::ChooseFolder);
                }
            });
            ui.add_space(14.0);
            self.queue_choice(ui, tokens, queues, several)
        });
        ui.add_space(20.0);
        let ready = !self.waiting && count > 0 && problems.is_empty();
        let text = match count {
            _ if self.waiting => "Adicionando…".to_owned(),
            0 | 1 => "Adicionar".to_owned(),
            _ => format!("Adicionar {count} downloads"),
        };
        let enter = dialog::enter_on_the_form(ui);
        let (confirmed, cancelled) = dialog::buttons(ui, tokens, icons::ADD, &text, ready);
        if ready && (confirmed || enter) {
            self.tried = true;
            self.refusal = None;
            if self::problems(&self.addresses).is_empty() {
                let folder = self.folder.trim();
                self.waiting = true;
                self.got_focus = false;
                requests.push(Request::Add {
                    urls: lines(&self.addresses).map(|(_, line)| line.to_owned()).collect(),
                    folder: (!folder.is_empty()).then(|| format::full_path(folder)),
                    queue,
                });
            }
        }
        if cancelled { Outcome::Cancelled } else { Outcome::StillOpen }
    }

    /// Cresce com o texto até algumas linhas e marca as que não servem.
    fn field(&mut self, ui: &mut Ui, tokens: &Tokens, problems: &[(usize, String)]) -> eframe::egui::Response {
        let id = Id::unique("address");
        let rows = self.addresses.split('\n').count().clamp(1, VISIBLE_ROWS);
        let height = rows as f32 * LINE + 10.0;
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let border = if ui.memory(|memory| memory.has_focus(id)) {
            Stroke::new(2.0, tokens.orange_text)
        } else {
            Stroke::new(1.0, tokens.control_border)
        };
        ui.painter().rect(area, RADIUS, tokens.surface, border, StrokeKind::Inside);
        let interior = area.shrink2(Vec2::new(8.0, 5.0));
        let mut mark = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
            let mut job = LayoutJob::default();
            job.wrap.max_width = width;
            job.wrap.break_anywhere = true;
            for (index, line) in text.as_str().split_inclusive('\n').enumerate() {
                let bad = problems.iter().any(|(number, _)| *number == index + 1);
                let color = if bad { tokens.error } else { tokens.text };
                let mut format = TextFormat::simple(theme::number(), color);
                format.line_height = Some(LINE);
                if bad {
                    format.underline = Stroke::new(1.0, tokens.error);
                }
                job.append(line, 0.0, format);
            }
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let mut child = ui.new_child(UiBuilder::new().max_rect(interior));
        child.set_clip_rect(interior.intersect(ui.clip_rect()));
        let scrollable = ScrollArea::vertical().id_salt("addresses").auto_shrink(false);
        let output = scrollable.show(&mut child, |ui| {
            let field = TextEdit::multiline(&mut self.addresses)
                .id(id)
                .frame(Frame::NONE)
                .margin(0)
                .font(theme::number())
                .hint_text("https://exemplo.org/arquivo.iso")
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                // Enter confirma o formulário; a linha nova é com Shift.
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .layouter(&mut mark);
            ui.add(field)
        });
        components::name_scroll(&child, output.id, "Rolar os endereços");
        output.inner.accessible_name("Endereço")
    }

    fn point_out(&self, ui: &mut Ui, tokens: &Tokens, problems: &[(usize, String)], several: bool) {
        let mut text: Vec<String> = problems
            .iter()
            .take(WRITTEN_PROBLEMS)
            .map(
                |(number, reason)| {
                    if several { format!("Linha {number}: {reason}.") } else { format::sentence(reason) }
                },
            )
            .collect();
        let rest = problems.len().saturating_sub(WRITTEN_PROBLEMS);
        if rest > 0 {
            text.push(format!("E mais {rest} linhas com erro, marcadas no campo."));
        }
        if several {
            text.push("Nada é adicionado até corrigir ou apagar.".to_owned());
        }
        let text = text.join("\n");
        let error = ui.scope(|ui| message(ui, icons::ERROR, tokens.error, &text)).response;
        components::announce(ui, &error, &text);
    }

    /// Onde os downloads entram. Vários de uma vez sempre vão para uma fila, para não começarem
    /// centenas de conexões juntas.
    fn queue_choice(&mut self, ui: &mut Ui, tokens: &Tokens, queues: &[Queue], several: bool) -> Option<String> {
        let default_queue = if several { queues.first().map(|queue| queue.name.clone()) } else { None };
        let chosen = match &self.queue {
            Some(choice) if !several || choice.is_some() => choice.clone(),
            _ => default_queue,
        };
        if !several && option(ui, tokens, chosen.is_none(), "Começar agora") {
            self.queue = Some(None);
        }
        for queue in queues {
            let stopped = if queue.enabled { "" } else { " (parada)" };
            let text = format!("Esperar a vez na fila {}{stopped}", queue.name);
            if option(ui, tokens, chosen.as_ref() == Some(&queue.name), &text) {
                self.queue = Some(Some(queue.name.clone()));
            }
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_points_out_the_line_number_and_ignores_empty_ones() {
        let text = "https://exemplo.org/a.iso\n\n  ftp://exemplo.org/b\r\nisto nao\nhttp://u:s@exemplo.org/c\n";
        let bad_lines: Vec<usize> = problems(text).into_iter().map(|(number, _)| number).collect();
        assert_eq!(bad_lines, [3, 4, 5]);
        assert_eq!(lines(text).count(), 4);
        assert!(problems("https://exemplo.org/a.iso\n").is_empty());
    }
}
