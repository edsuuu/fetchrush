//! A janela inteira com o motor de verdade, baixando do `fetchrush-faults`.

#[path = "common/real.rs"]
mod real;

use std::fs;

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use fetchrush_app::bridge::Request;
use fetchrush_engine::domain::state::Status;
use fetchrush_faults::{Body, Mode, Server, generate};
use real::{OpenWindow, add, downloads, folders, key, open, wait_for};

fn status(window: &OpenWindow, position: usize) -> Status {
    downloads(window)[position].status.clone()
}

#[test]
fn downloads_pauses_closes_reopens_resumes_and_checks_the_bytes() {
    let server = Server::in_range();
    let content = generate(5, 6 << 20);
    let mode = Mode { content: content.clone(), rate: Some(400 << 10), ..Mode::default() };
    let route = server.publish("/Dados-v2.csv", mode);
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    add(&mut window, server.url("/Dados-v2.csv"), &destination);
    wait_for(&mut window, "a velocidade e os trechos", |window| {
        window.query_by_label_contains("Conexão 2:").is_some()
            && window.query_all_by_label_contains("Dados-v2.csv, baixando").any(|_| true)
            && window.query_all_by_label_contains("faltam").any(|_| true)
    });
    key(&mut window, Key::Space);
    wait_for(&mut window, "pausar", |window| status(window, 0) == Status::Paused);
    let downloaded = downloads(&window)[0].downloaded;
    assert!(downloaded > 0 && downloaded < 6 << 20);
    drop(window);

    route.change(|mode| mode.rate = None);
    let mut window = open(&data);
    assert_eq!(status(&window, 0), Status::Paused);
    assert!(downloads(&window)[0].downloaded >= downloaded);
    key(&mut window, Key::Space);
    wait_for(&mut window, "concluir", |window| matches!(status(window, 0), Status::Completed { .. }));
    assert!(fs::read(destination.join("Dados-v2.csv")).unwrap() == content[..], "os bytes não conferem");
    window.get_by_label("O arquivo está inteiro na pasta.");
}

#[test]
fn without_size_completes_with_a_warning_and_no_percent_on_the_way() {
    let server = Server::in_range();
    let content = generate(6, 1 << 20);
    let mode = Mode { content: content.clone(), body: Body::UntilClose, rate: Some(500 << 10), ..Mode::default() };
    server.publish("/mapas.zip", mode);
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    add(&mut window, server.url("/mapas.zip"), &destination);
    wait_for(&mut window, "andar sem tamanho", |window| {
        window.query_by_label_contains("O servidor não informou o tamanho").is_some()
    });
    assert!(window.query_all_by_label_contains("%").next().is_none());
    wait_for(&mut window, "concluir", |window| matches!(status(window, 0), Status::Completed { .. }));
    assert!(!downloads(&window)[0].warnings.is_empty());
    window.get_by_label_contains("Abra o arquivo para conferir");
}

#[test]
fn error_shows_the_reason_and_trying_again_works() {
    let server = Server::in_range();
    let mode = Mode { content: generate(7, 1 << 20), status: Some(404), ..Mode::default() };
    let route = server.publish("/a.iso", mode);
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    add(&mut window, server.url("/a.iso"), &destination);
    wait_for(&mut window, "o erro", |window| matches!(status(window, 0), Status::Error { .. }));
    assert!(window.query_all_by_label_contains("404").next().is_some());
    route.change(|mode| mode.status = None);
    window.get_by_label("Tentar de novo").click();
    wait_for(&mut window, "concluir", |window| matches!(status(window, 0), Status::Completed { .. }));
}

#[test]
fn removing_deletes_the_partial_only_when_asked() {
    let server = Server::in_range();
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    for (name, delete) in [("fica.iso", false), ("sai.iso", true)] {
        let mode = Mode { content: generate(8, 4 << 20), rate: Some(200 << 10), ..Mode::default() };
        server.publish(&format!("/{name}"), mode);
        add(&mut window, server.url(&format!("/{name}")), &destination);
        let partial = destination.join(format!("{name}.fetchrush"));
        wait_for(&mut window, "o parcial nascer", |window| partial.exists() && downloads(window)[0].downloaded > 0);
        key(&mut window, Key::Delete);
        if delete {
            window.get_by_label_contains("Apagar também o que já baixou").click();
            window.run_steps(2);
        }
        window.get_all_by_label("Remover").last().unwrap().click();
        wait_for(&mut window, "sair da lista", |window| downloads(window).is_empty());
        if delete {
            wait_for(&mut window, "o parcial sair", |_| !partial.exists());
        }
        assert_eq!(partial.exists(), !delete, "{name}");
    }
}

#[test]
fn second_window_on_the_same_folder_says_it_is_already_open() {
    let (_root, data, _) = folders();
    let first = open(&data);
    let second = open(&data);
    second.get_by_label("O Fetchrush já está aberto");
    assert!(second.query_by_label_contains("Nada foi alterado").is_some());
    drop(first);
}

#[test]
fn chosen_theme_survives_reopening() {
    let (_root, data, _) = folders();
    let mut window = open(&data);
    window.get_by_label("Usar tema claro").click();
    wait_for(&mut window, "o tema claro", |window| window.query_by_label("Usar tema escuro").is_some());
    drop(window);
    open(&data).get_by_label("Usar tema escuro");
}

#[test]
fn pause_all_stops_the_queue_and_the_running() {
    let server = Server::in_range();
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    for name in ["/a.iso", "/b.iso"] {
        let mode = Mode { content: generate(9, 4 << 20), rate: Some(200 << 10), ..Mode::default() };
        server.publish(name, mode);
        add(&mut window, server.url(name), &destination);
    }
    window.get_by_label("Pausar tudo").click();
    wait_for(&mut window, "parar tudo", |window| {
        downloads(window).iter().all(|download| download.status == Status::Paused)
    });
    // Pedido direto, para o teste também cobrir a retomada de vários de uma vez.
    let ids = downloads(&window).iter().map(|download| download.id).collect();
    window.state().as_ref().unwrap().bridge().ask(Request::Resume(ids));
    wait_for(&mut window, "voltar", |window| {
        downloads(window).iter().all(|download| download.status != Status::Paused)
    });
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.run_steps(2);
    window.get_by_label("2 downloads selecionados");
}
