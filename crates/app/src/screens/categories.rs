//! Categorias: que extensões vão para qual pasta.

use std::path::Path;

use eframe::egui::{Id, Key, Modifiers, Ui};
use fetchrush_engine::Category;
use fetchrush_engine::domain::name::category;
use fetchrush_engine::domain::state::Settings;

use super::dialog::{self, Action, label, note};
use super::list::shown_name;
use crate::bridge::{Listing, Request};
use crate::components::{Tab, Weight, button, category_icon, input, input_of_width, tab};
use crate::theme::Tokens;
use crate::{format, icons};

/// O rascunho da categoria aberta no formulário.
#[derive(Default)]
pub struct Categories {
    /// Posição na lista. `None` é uma categoria nova.
    current: Option<usize>,
    name: String,
    extensions: String,
    pub folder: String,
    /// O pedido saiu e a resposta não chegou.
    waiting: Option<Action>,
    result: Option<Result<String, String>>,
    /// Remover pede um segundo clique.
    confirming: bool,
}

impl Categories {
    pub fn from(categories: &[Category], position: usize) -> Self {
        let Some(category) = categories.get(position) else { return Self::default() };
        Self {
            current: Some(position),
            name: category.name.clone(),
            extensions: category.extensions.join(" "),
            folder: format::short_path(&category.folder),
            ..Self::default()
        }
    }

    /// A lista inteira com o rascunho no lugar, ou o que falta corrigir.
    fn build(&self, categories: &[Category]) -> Result<Vec<Category>, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Dê um nome à categoria.".to_owned());
        }
        let repeated =
            categories.iter().enumerate().any(|(position, c)| c.name == name && Some(position) != self.current);
        if repeated {
            return Err(format!("Já existe uma categoria chamada {name}."));
        }
        let extensions: Vec<String> = self
            .extensions
            .split([' ', ',', ';'])
            .map(|extension| extension.trim_start_matches(['*', '.']).to_lowercase())
            .filter(|extension| !extension.is_empty())
            .collect();
        if extensions.is_empty() {
            return Err("Escreva pelo menos uma extensão, como gpx.".to_owned());
        }
        let folder = match self.folder.trim() {
            "" => Path::new(name).to_owned(),
            text => format::full_path(text),
        };
        let new = Category { name: name.to_owned(), extensions, folder };
        let mut list = categories.to_vec();
        match self.current.and_then(|position| list.get_mut(position)) {
            Some(current) => *current = new,
            None => list.push(new),
        }
        Ok(list)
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
        self.receive(reply, &listing.state.categories);
        let esc = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let (closed, _) = dialog::open(ui, tokens, "Categorias", 640.0, |ui| {
            dialog::body(ui, |ui| {
                dialog::in_two_columns(
                    ui,
                    tokens,
                    "Categorias",
                    self,
                    |ui, screen| screen.list(ui, tokens, listing),
                    |ui, screen| screen.form(ui, tokens, listing, requests),
                );
            });
            self.footer(ui, tokens, listing, requests)
        });
        esc || closed
    }

    fn receive(&mut self, reply: Option<&Result<u64, String>>, categories: &[Category]) {
        let (Some(action), Some(reply)) = (self.waiting, reply) else { return };
        self.waiting = None;
        if let Err(reason) = reply {
            self.result = Some(Err(format::sentence(reason)));
            return;
        }
        if action == Action::Remove {
            *self = Self::from(categories, 0);
            self.result = Some(Ok("Categoria removida. Os arquivos continuam onde estão.".to_owned()));
            return;
        }
        let saved = categories.iter().position(|category| category.name == self.name.trim());
        self.current = saved.or(self.current);
        self.result = Some(Ok("Categoria salva.".to_owned()));
    }

    fn list(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing) {
        let categories = &listing.state.categories;
        if categories.is_empty() {
            note(ui, tokens, "Nenhuma categoria. Tudo vai para a pasta padrão.");
        }
        for (position, item) in categories.iter().enumerate() {
            let belongs = |name: String| category(&name, categories).is_some_and(|c| c.name == item.name);
            let downloads = listing.state.downloads.iter();
            let data = Tab {
                icon: category_icon(&item.name),
                color: tokens.text_2,
                text: &item.name,
                count: downloads.filter(|download| belongs(shown_name(download))).count(),
                chosen: self.current == Some(position),
                icon_only: false,
            };
            if tab(ui, tokens, &data).clicked() {
                *self = Self::from(categories, position);
            }
        }
        ui.add_space(8.0);
        if button(ui, tokens, Weight::Common, icons::ADD, "Nova categoria").clicked() {
            *self = Self::default();
        }
    }

    fn form(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) {
        label(ui, tokens, "Nome");
        input(ui, tokens, Id::unique("category-name"), ("Nome", "Mapas"), &mut self.name);
        ui.add_space(14.0);
        label(ui, tokens, "Extensões");
        input(ui, tokens, Id::unique("extensions"), ("Extensões", "gpx kml"), &mut self.extensions);
        ui.add_space(14.0);
        label(ui, tokens, "Pasta");
        ui.horizontal(|ui| {
            let width = ui.available_width() - 102.0;
            let names = ("Pasta", "Vazio usa o nome da categoria");
            input_of_width(ui, tokens, Id::unique("category-folder"), names, &mut self.folder, width);
            if button(ui, tokens, Weight::Common, icons::FOLDER, "Escolher").clicked() {
                requests.push(Request::ChooseFolder);
            }
        });
        ui.add_space(6.0);
        note(ui, tokens, &explanation(&listing.state.settings));
    }

    /// Devolve se a pessoa fechou.
    fn footer(&mut self, ui: &mut Ui, tokens: &Tokens, listing: &Listing, requests: &mut Vec<Request>) -> bool {
        if let Some(result) = &self.result {
            dialog::result(ui, tokens, result);
        }
        let remove = self.current.map(|_| if self.confirming { "Confirmar remoção" } else { "Remover categoria" });
        let ready = self.waiting.is_none();
        match dialog::footer(ui, tokens, "Salvar categoria", ready, remove) {
            Action::Save => {
                self.confirming = false;
                match self.build(&listing.state.categories) {
                    Ok(list) => {
                        self.result = None;
                        self.waiting = Some(Action::Save);
                        requests.push(Request::SetCategories(list));
                    }
                    Err(reason) => self.result = Some(Err(reason)),
                }
            }
            Action::Remove if !self.confirming => self.confirming = true,
            Action::Remove => {
                let mut list = listing.state.categories.clone();
                if let Some(position) = self.current.filter(|position| *position < list.len()) {
                    list.remove(position);
                    self.waiting = Some(Action::Remove);
                    requests.push(Request::SetCategories(list));
                }
            }
            Action::Close => return true,
            Action::Nothing => {}
        }
        false
    }
}

fn explanation(settings: &Settings) -> String {
    let default_folder = settings.default_folder.as_deref().map(format::short_path);
    let default_folder = default_folder.as_deref().unwrap_or("Downloads");
    format!("Vale para quem entra sem pasta escolhida. Um nome sem caminho fica dentro de {default_folder}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_category_goes_last_and_the_edited_one_stays_in_place() {
        let ready = Category::defaults();
        let [name, extensions] = ["Mapas", ".GPX, *.kml"].map(str::to_owned);
        let new = Categories { name, extensions, ..Categories::default() };
        let list = new.build(&ready).unwrap();
        assert_eq!(list.len(), ready.len() + 1);
        let maps = &list[ready.len()];
        assert_eq!((maps.extensions.join(" "), maps.folder.as_path()), ("gpx kml".to_owned(), Path::new("Mapas")));

        let edited = Categories { folder: "Arquivados".to_owned(), ..Categories::from(&ready, 1) };
        let list = edited.build(&ready).unwrap();
        assert_eq!((list.len(), list[1].folder.as_path()), (ready.len(), Path::new("Arquivados")));

        let repeated = Categories { name: "Música".to_owned(), ..Categories::from(&ready, 0) };
        assert!(repeated.build(&ready).unwrap_err().contains("Já existe"));
        let without_extension = Categories { extensions: " . ".to_owned(), ..Categories::from(&ready, 0) };
        assert!(without_extension.build(&ready).unwrap_err().contains("extensão"));
    }
}
