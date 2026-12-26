//! Imagens da tela em `docs/evidence/design`, comparadas a cada execução.
//! `UPDATE_SNAPSHOTS=1 cargo test -p fetchrush-app --test images` regrava depois de uma mudança.
//! Só no macOS: cada sistema desenha a letra um pouco diferente.
#![cfg(target_os = "macos")]

mod common;

use common::{
    Item, MIB, Window, board, busy, change, listening, many, open, samples::download, session, with_segments,
};
use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::{SnapshotOptions, SnapshotResults};
use fetchrush_app::bridge::{Board, List};
use fetchrush_engine::NaiveTime;
use fetchrush_engine::domain::schedule::Schedule;
use fetchrush_engine::domain::state::{Queue, Status, Theme};

const SIZES: [[f32; 2]; 3] = [[760.0, 560.0], [1100.0, 720.0], [1440.0, 900.0]];

fn capture(
    results: &mut SnapshotResults,
    scene: &str,
    items: &[Item],
    sizes: &[[f32; 2]],
    prepare: impl Fn(&mut Window),
) {
    for (theme, theme_name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        for size in sizes {
            let mut window = open(board(items.to_vec(), theme), *size, 2.0);
            prepare(&mut window);
            window.run();
            save(results, &mut window, &format!("app-{scene}-{theme_name}-{}", size[0]));
        }
    }
}

fn save(results: &mut SnapshotResults, window: &mut Window, name: &str) {
    // Sem o ponteiro do último clique na imagem.
    window.event(Event::PointerGone);
    window.run();
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/evidence/design");
    window.snapshot_options(name, &SnapshotOptions::new().output_path(folder));
    results.extend_harness(window);
}

fn select(window: &mut Window, name: &str) {
    // A faixa que abre sozinha empurra as outras para fora da janela baixa.
    window.key_press(Key::Escape);
    window.run();
    window.get_all_by_label_contains(name).next().unwrap().click();
    window.run();
}

/// Uma fila com horário e um download esperando por ela.
fn add_night_queue(window: &mut Window) {
    change(window, |listing| {
        let hour = |text| NaiveTime::parse_from_str(text, "%H:%M").unwrap();
        let schedule = Schedule { start: hour("03:00"), stop: Some(hour("06:00")), day: None };
        let name = "Madrugada".to_owned();
        listing.state.downloads[4].queue = Some(name.clone());
        listing.state.queues.push(Queue { name, simultaneous: 2, enabled: false, schedule: Some(schedule) });
    });
    window.run();
}

#[test]
fn list_with_every_status() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "list", &session(), &SIZES, |window| {
        window.state_mut().board.api = listening();
        add_night_queue(window);
    });
}

#[test]
fn empty() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "empty", &[], &SIZES, |_| {});
}

#[test]
fn detail_of_every_status() {
    let mut results = SnapshotResults::new();
    let cases = [
        ("unknown-size", "acervo-de-mapas"),
        ("connecting", "big-buck-bunny"),
        ("queued", "tears-of-steel"),
        ("paused", "debian-13"),
        ("error", "atlas-ilustrado"),
        ("completed-with-warning", "partituras"),
        ("completed", "inkscape"),
    ];
    for (scene, name) in cases {
        let items: Vec<Item> = session().into_iter().filter(|(one, _)| one.url.contains(name)).collect();
        capture(&mut results, &format!("detail-{scene}"), &items, &SIZES[1..2], |window| select(window, name));
    }
}

#[test]
fn waiting_for_the_network_tells_the_reason_and_allows_trying_now() {
    let mut results = SnapshotResults::new();
    let mut idle = with_segments(download(1, "debian-13.iso", Status::Queued), 900 * MIB, &[0.0, 0.5], &[0.4, 0.2]);
    idle.failure = Some("não foi possível falar com o servidor: Connection refused (os error 61)".to_owned());
    capture(&mut results, "detail-waiting-for-network", &[(idle, None)], &SIZES[1..2], |window| {
        select(window, "debian-13");
        window.get_by_label("Tentar agora");
        window.get_by_label("Não foi possível falar com o servidor: o servidor recusou a conexão.");
        assert!(window.query_by_label_contains("tenta de novo sozinho").is_some());
    });
}

#[test]
fn unknown_size_at_the_minimum_width() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "detail-unknown-size", &session(), &SIZES[..1], |window| select(window, "acervo-de-mapas"));
}

#[test]
fn name_of_200_characters_with_real_spelling() {
    let mut results = SnapshotResults::new();
    let mut items: Vec<Item> = session().split_off(10);
    let end = "-parte-07-de-12.tar.zst";
    let began: String = "gravacoes-de-campo-mata-atlantica-".repeat(6).chars().take(200 - end.len()).collect();
    let long = format!("{began}{end}");
    let reason = "não foi possível falar com o servidor: connection closed before message completed".to_owned();
    let with_error = download(13, &long, Status::Error { reason });
    items.push((with_segments(with_error, 900 * MIB, &[0.0, 0.25, 0.5, 0.75], &[0.4, 0.2, 0.0, 0.1]), None));
    items.push((download(14, "записи-птиц-весна.flac", Status::Paused), None));
    capture(&mut results, "long-name", &items, &SIZES[..2], |window| {
        select(window, "parte-07");
        window.state_mut().board.complaint =
            Some("não deu para guardar a lista: disco: não há espaço livre no volume, libere espaço".to_owned());
    });
}

#[test]
fn five_thousand_items() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "five-thousand", &many(5_000), &SIZES[1..2], |window| {
        window.key_press(Key::End);
        window.key_press(Key::PageUp);
        window.run();
        for _ in 0..3 {
            window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
        }
    });
}

#[test]
fn empty_add_is_refused() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "add", &session(), &SIZES[..2], |window| {
        window.key_press_modifiers(Modifiers::COMMAND, Key::N);
    });
    capture(&mut results, "add-refused", &session(), &SIZES[1..2], |window| {
        window.event(Event::Paste("https://ana:senha@exemplo.org/a.iso".to_owned()));
        window.run();
        window.key_press(Key::Enter);
        window.run();
        let reason = "endereço inválido: usuário e senha no endereço não são aceitos";
        window.state_mut().board.reply = Some(Err(reason.to_owned()));
    });
}

#[test]
fn remove_half_done() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "remove", &session(), &SIZES[1..2], |window| {
        select(window, "debian-13");
        window.key_press(Key::Delete);
    });
}

#[test]
fn queues_and_schedule() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "queues", &session(), &SIZES[..2], |window| {
        add_night_queue(window);
        window.get_by_label("Filas e agenda").click();
        window.run();
        // A lateral tem a mesma aba; a do diálogo vem depois.
        window.get_all_by_label("Madrugada (parada), 1").last().unwrap().click();
    });
}

/// A menor janela que o produto aceita.
#[test]
fn queues_in_the_smallest_window() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "queues-short", &session(), &[[760.0, 480.0]], |window| {
        window.get_by_label("Filas e agenda").click();
        window.run();
        window.get_by_label("Ligar e desligar por horário").click();
        window.run();
        // O anel de foco sai do botão, e a área que rola não pode cortá-lo.
        window.get_by_label("Nova fila").focus();
    });
}

#[test]
fn order_menu_in_the_smallest_window() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "order-short", &session(), &[[760.0, 480.0]], |window| {
        window.get_by_label("Ordem: chegada").click();
    });
}

#[test]
fn categories_and_settings() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "categories", &session(), &SIZES[..2], |window| {
        window.get_by_role_and_label(Role::Button, "Categorias").click();
    });
    capture(&mut results, "settings", &session(), &SIZES[..2], |window| {
        window.state_mut().board.api = listening();
        window.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    });
    capture(&mut results, "busy-port", &session(), &SIZES[..2], |window| {
        window.state_mut().board.api = busy();
        window.run();
        window.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    });
    capture(&mut results, "busy-port-bar", &session(), &SIZES[..1], |window| {
        window.state_mut().board.api = busy();
    });
}

#[test]
fn batch_with_one_invalid_line() {
    let mut results = SnapshotResults::new();
    capture(&mut results, "batch", &session(), &SIZES[..2], |window| {
        let mut lines: Vec<String> = (1..=20).map(|n| format!("https://exemplo.org/fita-{n:02}.flac")).collect();
        lines[3] = "exemplo.org/sem-protocolo.flac".to_owned();
        window.event(Event::Paste(lines.join("\n")));
    });
}

/// Sem a lista não há tema guardado: vale o padrão, escuro.
#[test]
fn without_the_list() {
    let failed = List::Failed("não deu para ler a lista: permissão negada".to_owned());
    let mut results = SnapshotResults::new();
    for (scene, list) in [("did-not-open", failed), ("already-open", List::AlreadyOpen)] {
        for size in &SIZES[..2] {
            let board = Board { list: list.clone(), revision: 1, ..Board::default() };
            let mut window = open(board, *size, 2.0);
            save(&mut results, &mut window, &format!("app-{scene}-dark-{}", size[0]));
        }
    }
}
