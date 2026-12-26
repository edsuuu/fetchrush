//! Ajustes: conexões, limite, pasta padrão, aparência e a ligação com a extensão do navegador.

use std::num::NonZeroU64;

use eframe::egui::{Id, Key, Modifiers, RichText, Ui};
use fetchrush_engine::CONNECTIONS;
use fetchrush_engine::domain::state::{Settings, Theme};

use super::dialog::{self, label, note};
use crate::bridge::{ApiStatus, Request};
use crate::components::{self, Weight, button, checkbox, input_of_width, message, option};
use crate::theme::{self, Tokens};
use crate::{format, icons};

const KIB: u64 = 1024;

/// O rascunho dos ajustes. Nada vale antes de "Salvar".
#[derive(Default)]
pub struct Form {
    connections: String,
    /// Em KiB por segundo.
    limit: String,
    pub folder: String,
    theme: Theme,
    reduce_motion: bool,
    port: String,
    /// O pedido saiu e a resposta não chegou.
    waiting: bool,
    refusal: Option<Result<String, String>>,
    copied: bool,
}

impl Form {
    pub fn from(settings: &Settings) -> Self {
        Self {
            connections: settings.connections.to_string(),
            limit: settings.limit.map_or_else(String::new, |limit| (limit.get() / KIB).to_string()),
            folder: settings.default_folder.as_deref().map(format::short_path).unwrap_or_default(),
            theme: settings.theme,
            reduce_motion: settings.reduce_motion,
            port: settings.port.to_string(),
            ..Self::default()
        }
    }

    fn build(&self) -> Result<Settings, String> {
        let connections = self.connections.trim().parse().ok().filter(|count| CONNECTIONS.contains(count));
        let Some(connections) = connections else {
            return Err("Conexões: um número de 1 a 16.".to_owned());
        };
        let limit = match self.limit.trim() {
            "" => None,
            text => {
                let kib: u64 = text.parse().map_err(|_| "Limite: só o número, em KiB/s, ou vazio.")?;
                NonZeroU64::new(kib.saturating_mul(KIB))
            }
        };
        let port = self.port.trim().parse().ok().filter(|port| *port > 0);
        let Some(port) = port else {
            return Err("Porta: um número de 1 a 65535.".to_owned());
        };
        let folder = self.folder.trim();
        let default_folder = (!folder.is_empty()).then(|| format::full_path(folder));
        let (theme, reduce_motion) = (self.theme, self.reduce_motion);
        Ok(Settings { connections, limit, default_folder, theme, reduce_motion, port })
    }

    /// Devolve se o diálogo fechou.
    pub fn draw(
        &mut self,
        ui: &Ui,
        tokens: &Tokens,
        reply: Option<&Result<u64, String>>,
        api: &ApiStatus,
        requests: &mut Vec<Request>,
    ) -> bool {
        if let Some(reply) = reply.filter(|_| self.waiting) {
            match reply {
                Ok(_) => return true,
                Err(reason) => {
                    self.waiting = false;
                    self.refusal = Some(Err(format::sentence(reason)));
                }
            }
        }
        let esc = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (closed, _) = dialog::open(ui, tokens, "Ajustes", 640.0, |ui| {
            dialog::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 32.0;
                    let column = (ui.available_width() - 32.0) / 2.0;
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.download_fields(ui, tokens, requests);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.extension_fields(ui, tokens, api);
                    });
                });
            });
            if let Some(refusal) = &self.refusal {
                dialog::result(ui, tokens, refusal);
            }
            ui.add_space(20.0);
            // Antes dos botões, que podem receber o foco neste mesmo quadro.
            let enter = dialog::enter_on_the_form(ui);
            let (save, cancel) = dialog::buttons(ui, tokens, icons::SAVE, "Salvar", !self.waiting);
            if save || (enter && !self.waiting) {
                match self.build() {
                    Ok(settings) => {
                        self.refusal = None;
                        self.waiting = true;
                        requests.push(Request::Configure(Box::new(settings)));
                    }
                    Err(reason) => self.refusal = Some(Err(reason)),
                }
            }
            cancel
        });
        esc || closed
    }

    fn download_fields(&mut self, ui: &mut Ui, tokens: &Tokens, requests: &mut Vec<Request>) {
        label(ui, tokens, "Conexões por download");
        let names = ("Conexões por download", "1 a 16");
        input_of_width(ui, tokens, Id::unique("connections"), names, &mut self.connections, 72.0);
        ui.add_space(14.0);
        label(ui, tokens, "Limite de velocidade (KiB/s)");
        let names = ("Limite de velocidade em KiB por segundo", "sem limite");
        input_of_width(ui, tokens, Id::unique("limit"), names, &mut self.limit, 128.0);
        ui.add_space(4.0);
        note(ui, tokens, "Vale para a soma de todos. 1024 é 1 MiB/s.");
        ui.add_space(14.0);
        label(ui, tokens, "Pasta padrão");
        ui.horizontal(|ui| {
            let width = ui.available_width() - 102.0;
            let names = ("Pasta padrão", "Downloads");
            input_of_width(ui, tokens, Id::unique("default-folder"), names, &mut self.folder, width);
            if button(ui, tokens, Weight::Common, icons::FOLDER, "Escolher").clicked() {
                requests.push(Request::ChooseFolder);
            }
        });
        ui.add_space(14.0);
        label(ui, tokens, "Tema");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (theme, text) in [(Theme::Dark, "Escuro"), (Theme::Light, "Claro")] {
                if option(ui, tokens, self.theme == theme, text) {
                    self.theme = theme;
                }
            }
        });
        ui.add_space(4.0);
        checkbox(ui, tokens, &mut self.reduce_motion, "Reduzir movimento");
    }

    fn extension_fields(&mut self, ui: &mut Ui, tokens: &Tokens, api: &ApiStatus) {
        label(ui, tokens, "Extensão do navegador");
        match api {
            ApiStatus::Listening { port, .. } => {
                let text = format!("Esta janela atende a extensão em 127.0.0.1:{port}.");
                message(ui, icons::COMPLETED, tokens.ok, &text);
            }
            ApiStatus::Failed { port, reason } => {
                let text = format!(
                    "A porta {port} não abriu: {reason}. Os downloads seguem, mas a extensão não conecta. \
                     Troque a porta, ou feche o outro programa, e salve."
                );
                message(ui, icons::WARNING, tokens.error, &text);
            }
            ApiStatus::Disabled => note(ui, tokens, "A extensão está desligada nesta janela."),
        }
        ui.add_space(14.0);
        label(ui, tokens, "Porta");
        input_of_width(ui, tokens, Id::unique("port"), ("Porta", "4260"), &mut self.port, 96.0);
        let ApiStatus::Listening { token, .. } = api else { return };
        ui.add_space(14.0);
        label(ui, tokens, "Token");
        // Só o fim: basta para conferir, e a tela pode ser mostrada a alguém.
        let end: String = token.chars().skip(token.chars().count().saturating_sub(4)).collect();
        ui.label(RichText::new(format!("••••••••••••{end}")).font(theme::number()).color(tokens.text));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if button(ui, tokens, Weight::Common, icons::COPY, "Copiar token").clicked() {
                ui.ctx().copy_text(token.clone());
                self.copied = true;
            }
        });
        if self.copied {
            ui.add_space(6.0);
            let text = "Copiado. Cole nas opções da extensão.";
            let response = ui.scope(|ui| message(ui, icons::COMPLETED, tokens.ok, text)).response;
            components::announce(ui, &response, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn opening_and_saving_changes_nothing_and_invalid_input_is_reported() {
        let settings = Settings {
            limit: NonZeroU64::new(512 * KIB),
            default_folder: Some(PathBuf::from("/dados/baixados")),
            reduce_motion: true,
            ..Settings::default()
        };
        assert_eq!(Form::from(&settings).build().unwrap(), settings);
        assert_eq!(Form { limit: "0".to_owned(), ..Form::from(&settings) }.build().unwrap().limit, None);

        let refusals = [
            (Form { connections: "17".to_owned(), ..Form::from(&settings) }, "1 a 16"),
            (Form { limit: "1m".to_owned(), ..Form::from(&settings) }, "Limite"),
            (Form { port: "0".to_owned(), ..Form::from(&settings) }, "Porta"),
            (Form { port: "70000".to_owned(), ..Form::from(&settings) }, "Porta"),
        ];
        for (form, fragment) in refusals {
            let reason = form.build().unwrap_err();
            assert!(reason.contains(fragment), "{reason}");
        }
    }
}
