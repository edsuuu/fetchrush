//! Filas e agenda: quantos por vez, iniciar, parar e o horário.

use eframe::egui::{Id, Key, Modifiers, Ui};
use fetchrush_engine::domain::schedule::Schedule;
use fetchrush_engine::domain::state::{Download, MAIN_QUEUE, Queue};
use fetchrush_engine::{NaiveDate, NaiveTime};

use super::dialog::{self, Action, label, note};
use crate::bridge::{Listing, Request};
use crate::components::{Tab, Weight, button, checkbox, input, input_of_width, option, tab};
use crate::theme::{self, Tokens};
use crate::{format, icons};

const SIMULTANEOUS: std::ops::RangeInclusive<usize> = 1..=8;

/// O rascunho da fila aberta no formulário.
#[derive(Default)]
pub struct Queues {
    /// `None` é uma fila nova.
    current: Option<String>,
    name: String,
    simultaneous: String,
    scheduled: bool,
    start: String,
    stop: String,
    once: bool,
    day: String,
    /// O pedido de salvar ou remover saiu e a resposta não chegou.
    waiting: Option<Action>,
    result: Option<Result<String, String>>,
    /// Remover pede um segundo clique.
    confirming: bool,
}

fn time_of_day(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

impl Queues {
    pub fn from(queue: &Queue) -> Self {
        let schedule = queue.schedule;
        let hour = |time: NaiveTime| time.format("%H:%M").to_string();
        Self {
            current: Some(queue.name.clone()),
            name: queue.name.clone(),
            simultaneous: queue.simultaneous.to_string(),
            scheduled: schedule.is_some(),
            start: schedule.map_or_else(String::new, |schedule| hour(schedule.start)),
            stop: schedule.and_then(|schedule| schedule.stop).map_or_else(String::new, hour),
            once: schedule.is_some_and(|schedule| schedule.day.is_some()),
            day: schedule
                .and_then(|schedule| schedule.day)
                .map_or_else(String::new, |day| day.format("%d/%m/%Y").to_string()),
            ..Self::default()
        }
    }

    fn new() -> Self {
        Self { simultaneous: "3".to_owned(), ..Self::default() }
    }

    /// A fila como vai para o serviço, ou o que falta corrigir.
    fn build(&self, queues: &[Queue]) -> Result<Queue, String> {
        let name = self.current.clone().unwrap_or_else(|| self.name.trim().to_owned());
        if name.is_empty() {
            return Err("Dê um nome à fila.".to_owned());
        }
        if self.current.is_none() && queues.iter().any(|queue| queue.name == name) {
            return Err(format!("Já existe uma fila chamada {name}."));
        }
        let simultaneous = self.simultaneous.trim().parse().ok().filter(|count| SIMULTANEOUS.contains(count));
        let Some(simultaneous) = simultaneous else {
            return Err("Ao mesmo tempo: um número de 1 a 8.".to_owned());
        };
        let enabled = queues.iter().find(|queue| queue.name == name).is_none_or(|queue| queue.enabled);
        let schedule = if self.scheduled { Some(self.schedule()?) } else { None };
        Ok(Queue { name, simultaneous, enabled, schedule })
    }

    fn schedule(&self) -> Result<Schedule, String> {
        let Some(start) = time_of_day(&self.start) else {
            return Err("Início: escreva a hora como 03:00.".to_owned());
        };
        let stop = match self.stop.trim() {
            "" => None,
            text => Some(time_of_day(text).ok_or("Parada: escreva a hora como 06:00, ou deixe vazio.")?),
        };
        if stop == Some(start) {
            return Err("O início e a parada são iguais.".to_owned());
        }
        let day = if self.once {
            let day = NaiveDate::parse_from_str(self.day.trim(), "%d/%m/%Y");
            Some(day.map_err(|_| "Dia: escreva a data como 31/12/2026.")?)
        } else {
            None
        };
        Ok(Schedule { start, stop, day })
    }

    /// Devolve se o diálogo fechou.
    pub fn draw(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        reply: Option<&Result<u64, String>>,
        listing: &Listing,
        requests: &mut Vec<Request>,
    ) -> bool {
        self.receive(reply, &listing.state.queues);
        let esc = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (closed, _) = dialog::open(ui, tokens, "Filas e agenda", 640.0, |ui| {
            dialog::body(ui, |ui| {
                dialog::in_two_columns(
                    ui,
                    tokens,
                    "Filas",
                    self,
                    |ui, screen| screen.list(ui, tokens, listing),
                    |ui, screen| screen.form(ui, tokens, listing, requests),
                );
            });
            self.footer(ui, tokens, listing, requests)
        });
        esc || closed
    }

    fn receive(&mut self, reply: Option<&Result<u64, String>>, queues: &[Queue]) {
        let (Some(action), Some(reply)) = (self.waiting, reply) else { return };
        self.waiting = None;
        if let Err(reason) = reply {
            self.result = Some(Err(format::sentence(reason)));
            return;
        }
        if action == Action::Remove {
            if let Some(main) = queues.iter().find(|queue| queue.name == MAIN_QUEUE) {
                *self = Self::from(main);
            }
            self.result = Some(Ok("Fila removida. Os downloads dela foram para a Principal.".to_owned()));
            return;
        }
        self.current = Some(self.current.take().unwrap_or_else(|| self.name.trim().to_owned()));
        self.result = Some(Ok("Fila salva.".to_owned()));
    }

    fn list(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        for queue in &listing.state.queues {
            let in_queue = |download: &&Download| download.queue.as_ref() == Some(&queue.name);
            let count = listing.state.downloads.iter().filter(in_queue).count();
            let (icon, text) = match queue.enabled {
                true => (icons::QUEUE, queue.name.clone()),
                false => (icons::PAUSED, format!("{} (parada)", queue.name)),
            };
            let chosen = self.current.as_ref() == Some(&queue.name);
            let width = Some(ui.available_width());
            let data = Tab { icon: Some(icon), text: &text, count, chosen, width };
            if tab(ui, tokens, &data).clicked() {
                *self = Self::from(queue);
            }
        }
        ui.add_space(8.0);
        if button(ui, tokens, Weight::Common, icons::ADD, "Nova fila").clicked() {
            *self = Self::new();
        }
    }

    fn form(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        match self.current.clone() {
            Some(name) => self.start_or_stop(ui, tokens, listing, &name, requests),
            None => {
                label(ui, tokens, "Nome da fila");
                let names = ("Nome da fila", "Madrugada");
                input(ui, tokens, Id::unique("queue-name"), names, &mut self.name);
            }
        }
        ui.add_space(14.0);
        label(ui, tokens, "Downloads ao mesmo tempo");
        let names = ("Downloads ao mesmo tempo", "1 a 8");
        input_of_width(ui, tokens, Id::unique("simultaneous"), names, &mut self.simultaneous, 72.0);
        ui.add_space(14.0);
        checkbox(ui, tokens, &mut self.scheduled, "Ligar e desligar por horário");
        if self.scheduled {
            self.schedule_fields(ui, tokens);
        }
    }

    /// Devolve se a pessoa fechou.
    fn footer(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) -> bool {
        if let Some(result) = &self.result {
            dialog::result(ui, tokens, result);
        }
        let remove = self
            .current
            .as_ref()
            .filter(|name| name.as_str() != MAIN_QUEUE)
            .map(|_| if self.confirming { "Confirmar remoção" } else { "Remover fila" });
        let ready = self.waiting.is_none();
        match dialog::footer(ui, tokens, "Salvar fila", ready, remove) {
            Action::Save => {
                self.confirming = false;
                match self.build(&listing.state.queues) {
                    Ok(queue) => {
                        self.result = None;
                        self.waiting = Some(Action::Save);
                        requests.push(Request::SaveQueue(queue));
                    }
                    Err(reason) => self.result = Some(Err(reason)),
                }
            }
            Action::Remove if !self.confirming => self.confirming = true,
            Action::Remove => {
                if let Some(name) = &self.current {
                    self.waiting = Some(Action::Remove);
                    requests.push(Request::RemoveQueue(name.clone()));
                }
            }
            Action::Close => return true,
            Action::Nothing => {}
        }
        false
    }

    /// Iniciar e parar valem na hora, sem salvar.
    fn start_or_stop(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        listing: &Listing,
        name: &str,
        requests: &mut Vec<Request>,
    ) {
        let Some(queue) = listing.state.queues.iter().find(|queue| queue.name == name) else { return };
        ui.label(eframe::egui::RichText::new(name).font(theme::emphasis()).color(tokens.text));
        ui.add_space(4.0);
        let status = if queue.enabled {
            "Ligada: os downloads dela andam."
        } else {
            "Parada: os downloads dela esperam, com o progresso guardado."
        };
        note(ui, tokens, status);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if queue.enabled {
                if button(ui, tokens, Weight::Common, icons::PAUSE, "Parar fila").clicked() {
                    requests.push(Request::StopQueue(name.to_owned()));
                }
            } else if button(ui, tokens, Weight::Common, icons::RESUME, "Iniciar fila").clicked() {
                requests.push(Request::StartQueue(name.to_owned()));
            }
        });
    }

    fn schedule_fields(&mut self, ui: &mut Ui, tokens: &Tokens) {
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let fields = [("Início", "03:00", &mut self.start), ("Parada", "06:00", &mut self.stop)];
            for (name, hint, text) in fields {
                ui.vertical(|ui| {
                    label(ui, tokens, name);
                    input_of_width(ui, tokens, Id::unique(name), (name, hint), text, 88.0);
                });
            }
        });
        ui.add_space(8.0);
        if option(ui, tokens, !self.once, "Todo dia") {
            self.once = false;
        }
        if option(ui, tokens, self.once, "Só num dia") {
            self.once = true;
        }
        if self.once {
            ui.add_space(4.0);
            input_of_width(ui, tokens, Id::unique("day"), ("Dia", "31/12/2026"), &mut self.day, 120.0);
        }
        ui.add_space(4.0);
        note(ui, tokens, "Sem parada, a agenda só liga. O relógio é o do computador.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(start: &str, stop: &str) -> Queues {
        let (start, stop) = (start.to_owned(), stop.to_owned());
        Queues { name: "Noite".to_owned(), scheduled: true, start, stop, ..Queues::new() }
    }

    #[test]
    fn form_becomes_a_queue_or_says_what_to_fix() {
        let queues = fetchrush_engine::domain::state::State::default().queues;
        let queue = draft("03:00", "06:00").build(&queues).unwrap();
        assert_eq!((queue.name.as_str(), queue.simultaneous, queue.enabled), ("Noite", 3, true));
        assert_eq!(Queues::from(&queue).build(&queues).unwrap(), queue, "abrir e salvar não muda nada");

        let refusals = [
            (draft("3h", ""), "Início"),
            (draft("03:00", "25:00"), "Parada"),
            (draft("03:00", "03:00"), "iguais"),
            (Queues { name: " ".to_owned(), ..Queues::new() }, "nome"),
            (Queues { name: MAIN_QUEUE.to_owned(), ..Queues::new() }, "Já existe"),
            (Queues { simultaneous: "9".to_owned(), ..draft("03:00", "") }, "1 a 8"),
            (Queues { once: true, day: "31/02/2026".to_owned(), ..draft("03:00", "") }, "Dia"),
        ];
        for (draft, fragment) in refusals {
            let reason = draft.build(&queues).unwrap_err();
            assert!(reason.contains(fragment), "{reason}");
        }
    }
}
