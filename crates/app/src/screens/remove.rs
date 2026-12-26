use eframe::egui::{RichText, Ui};
use fetchrush_engine::domain::state::{Download, Status};

use super::{dialog, list};
use crate::bridge::Request;
use crate::components::{checkbox, one_line};
use crate::theme::{self, Tokens};
use crate::{format, icons};

/// Devolve se o diálogo terminou.
pub fn draw(
    ui: &Ui,
    tokens: &Tokens,
    chosen: &[&Download],
    delete_partial: &mut bool,
    requests: &mut Vec<Request>,
) -> bool {
    // Quem estava selecionado pode ter saído da lista com o diálogo aberto.
    let Some(first) = chosen.first() else { return true };
    let is_completed = |download: &&&Download| matches!(download.status, Status::Completed { .. });
    let completed_count = chosen.iter().filter(is_completed).count();
    let half_done = chosen.len() - completed_count;
    let title = match chosen.len() {
        1 => "Remover da lista?".to_owned(),
        count => format!("Remover {count} da lista?"),
    };
    let (finished, close) = dialog::open(ui, tokens, &title, 460.0, |ui| {
        if chosen.len() == 1 {
            one_line(ui, &list::shown_name(first), theme::emphasis(), tokens.text);
            ui.add_space(8.0);
        }
        let explanation = match (half_done, completed_count) {
            (0, 1) => "O arquivo baixado continua na pasta.",
            (0, _) => "Os arquivos baixados continuam na pasta.",
            (_, 0) => "O download para e não dá para retomar depois.",
            _ => "Os downloads pela metade param e não dá para retomar depois. Os concluídos continuam na pasta.",
        };
        ui.label(RichText::new(explanation).color(tokens.soft_text));
        if half_done > 0 {
            ui.add_space(12.0);
            let downloaded =
                chosen.iter().filter(|download| !is_completed(download)).map(|download| download.downloaded);
            let text = format!("Apagar também o que já baixou ({})", format::bytes(downloaded.sum()));
            checkbox(ui, tokens, delete_partial, &text);
        }
        ui.add_space(24.0);
        let (remove, cancel) = dialog::buttons(ui, tokens, icons::REMOVE, "Remover", true);
        if remove {
            let ids = chosen.iter().map(|download| download.id).collect();
            requests.push(Request::Remove { ids, delete_partial: *delete_partial });
        }
        remove || cancel
    });
    finished || close
}
