//! A janela inteira com o motor de verdade, para os testes que baixam do `fetchrush-faults`.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fetchrush_app::bridge::{Board, List, Listing};
use fetchrush_app::window::Window;
use fetchrush_engine::Timings;
use fetchrush_engine::domain::state::Download;

pub type OpenWindow = Harness<'static, Option<Window>>;

pub fn open(data: &Path) -> OpenWindow {
    open_with(data, false)
}

pub fn open_with(data: &Path, with_api: bool) -> OpenWindow {
    let data = data.to_owned();
    let mut window = Harness::builder().with_size([1100.0, 720.0]).build_ui_state(
        move |ui, window: &mut Option<Window>| {
            let new = || Window::open(ui.ctx(), data.clone(), Timings::default(), with_api);
            window.get_or_insert_with(new).draw(ui);
        },
        None,
    );
    wait_for(&mut window, "a lista abrir", |window| !matches!(board(window).list, List::Opening));
    window
}

pub fn board(window: &OpenWindow) -> Board {
    window.state().as_ref().unwrap().bridge().board()
}

pub fn listing(window: &OpenWindow) -> std::sync::Arc<Listing> {
    match board(window).list {
        List::Open(listing) => listing,
        other => panic!("a lista não abriu: {other:?}"),
    }
}

pub fn downloads(window: &OpenWindow) -> Vec<Download> {
    listing(window).state.downloads.clone()
}

pub fn wait_for(window: &mut OpenWindow, what: &str, ready: impl Fn(&OpenWindow) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        window.step();
        if ready(window) {
            window.step();
            return;
        }
        assert!(Instant::now() < deadline, "passou de 30 s esperando {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn key(window: &mut OpenWindow, key: Key) {
    window.key_press(key);
    window.run_steps(3);
}

pub fn paste(window: &mut OpenWindow, text: String) {
    window.event(Event::Paste(text));
    window.run_steps(3);
}

/// O controle com esse nome, e não o rótulo escrito em cima dele.
fn control<'a>(window: &'a OpenWindow, name: &'a str) -> egui_kittest::Node<'a> {
    let mut all = window.get_all_by_label(name);
    all.find(|node| node.accesskit_node().role() != Role::Label).unwrap_or_else(|| panic!("sem controle {name}"))
}

/// Escreve por cima do que o campo tiver, como quem chegou nele pelo teclado.
pub fn write(window: &mut OpenWindow, field: &str, text: &str) {
    control(window, field).focus();
    window.run_steps(2);
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.run_steps(1);
    window.event(Event::Text(text.to_owned()));
    window.run_steps(2);
}

/// Aperta o controle com esse nome.
pub fn press(window: &mut OpenWindow, name: &str) {
    control(window, name).click();
    window.run_steps(3);
}

/// Cola o endereço, escreve a pasta e confirma: só teclado.
pub fn add(window: &mut OpenWindow, url: String, folder: &Path) {
    let count = downloads(window).len();
    paste(window, url);
    key(window, Key::Tab);
    window.event(Event::Text(folder.to_str().unwrap().to_owned()));
    window.run_steps(2);
    key(window, Key::Enter);
    wait_for(window, "o download entrar", |window| downloads(window).len() == count + 1);
    wait_for(window, "o formulário fechar", |window| window.query_by_label("Cancelar").is_none());
}

/// A pasta temporária, a de dados e a de destino dentro dela.
pub fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let (data, destination) = (root.path().join("data"), root.path().join("destination"));
    fs::create_dir(&destination).unwrap();
    (root, data, destination)
}
