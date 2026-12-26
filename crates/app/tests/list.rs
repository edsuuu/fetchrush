//! A tela pela árvore de acessibilidade: o que o leitor de tela e o teclado alcançam.

mod common;

use std::path::PathBuf;

use common::{Window, board, busy, change, lines, listening, many, open, requests, selected, session};
use eframe::egui::accesskit::{Action, Role};
use eframe::egui::{Event, Key, Modifiers, Pos2, Rect, ViewportId};
use egui_kittest::kittest::{By, NodeT, Queryable};
use fetchrush_app::bridge::{Board, List, Request};
use fetchrush_engine::Timelike;
use fetchrush_engine::domain::state::{Status, Theme};

const SIZE: [f32; 2] = [1100.0, 720.0];

fn open_session() -> Window {
    open(board(session(), Theme::Dark), SIZE, 1.0)
}

fn key(window: &mut Window, key: Key) {
    window.key_press(key);
    window.run();
}

fn with(window: &mut Window, modifier: Modifiers, key: Key) {
    window.key_press_modifiers(modifier, key);
    window.run();
}

fn focused(window: &Window) -> String {
    let node = window.query_all(By::new().predicate(|node| node.is_focused())).next().expect("ninguém com foco");
    node.accesskit_node().label().unwrap_or_default()
}

/// Tudo que se clica ou recebe foco e não diz o que é.
fn unnamed<State>(window: &egui_kittest::Harness<'_, State>) -> Vec<String> {
    let unnamed = |node: &egui_kittest::kittest::AccessKitNode<'_>| {
        let data = node.data();
        let acts = data.supports_action(Action::Click) || data.supports_action(Action::Focus);
        acts && node.label().is_none_or(|name| name.trim().is_empty())
    };
    let nodes = window.root().children_recursive().filter(|node| unnamed(&node.accesskit_node()));
    nodes.map(|node| format!("{:?} em {:?}", node.accesskit_node().role(), node.rect())).collect()
}

#[test]
fn already_open_warns_and_closes_by_keyboard() {
    let mut window = open(Board { list: List::AlreadyOpen, ..Board::default() }, SIZE, 1.0);
    window.get_by_label("O Fetchrush já está aberto");
    tab_until(&mut window, "Fechar");
    key(&mut window, Key::Space);
    assert_eq!(requests(&mut window), [Request::Close]);
}

/// Critério 21: o que abre pela barra também abre pelo teclado, com o foco à vista no formulário.
#[test]
fn queues_categories_and_settings_open_with_tab_only_and_keep_focus_inside() {
    let mut window = open_session();
    for (button, first) in [("Filas e agenda", "Fechar"), ("Categorias", "Fechar"), ("Ajustes", "Cancelar")] {
        tab_until(&mut window, button);
        key(&mut window, Key::Space);
        assert_eq!(focused(&window), first, "{button}");
        key(&mut window, Key::Escape);
    }
    assert!(requests(&mut window).is_empty(), "abrir e desistir não pede nada");
}

/// Na menor janela o formulário não cabe: o Tab rola até o campo, e os botões continuam à vista.
#[test]
fn in_the_smallest_window_tab_scrolls_the_form_to_the_field() {
    let mut window = open(board(session(), Theme::Dark), [760.0, 480.0], 1.0);
    window.get_by_label("Filas e agenda").click();
    window.run();
    window.get_by_label("Ligar e desligar por horário").click();
    window.run();
    let buttons = window.get_by_label("Salvar fila").rect();
    assert!(buttons.bottom() < 480.0, "os botões aparecem: {buttons:?}");
    tab_until(&mut window, "Só num dia");
    window.run();
    let field = window.get_by_label("Só num dia").rect();
    assert!(field.bottom() <= buttons.top(), "o campo com o foco ficou escondido: {field:?} {buttons:?}");
}

/// Tab até o controle com esse nome. Falha se der a volta sem achar.
fn tab_until(window: &mut Window, name: &str) {
    for _ in 0..60 {
        key(window, Key::Tab);
        if focused(window) == name {
            return;
        }
    }
    panic!("o Tab não chega em {name}");
}

#[test]
fn no_unnamed_control_in_any_status() {
    let check = |window: &Window, scene: &str| {
        let unnamed = unnamed(window);
        assert!(unnamed.is_empty(), "{scene}: {unnamed:?}");
    };
    for theme in [Theme::Dark, Theme::Light] {
        for size in [[760.0, 560.0], SIZE] {
            check(&open(board(Vec::new(), theme), size, 1.0), "vazia");
            let mut window = open(board(session(), theme), size, 1.0);
            for step in 0..session().len() {
                check(&window, &format!("detalhe {step}"));
                key(&mut window, Key::ArrowDown);
            }
            window.state_mut().board.complaint = Some("disco cheio".to_owned());
            window.run();
            check(&window, "queixa");
            with(&mut window, Modifiers::COMMAND, Key::A);
            key(&mut window, Key::Delete);
            check(&window, "remover");
            key(&mut window, Key::Escape);
            with(&mut window, Modifiers::COMMAND, Key::N);
            check(&window, "adicionar");
            window.event(Event::Text("https://exemplo.org/a.iso".to_owned()));
            with(&mut window, Modifiers::SHIFT, Key::Enter);
            window.event(Event::Text("errado".to_owned()));
            window.run();
            check(&window, "lote com erro");
            key(&mut window, Key::Escape);
            window.get_by_label("Filas e agenda").click();
            window.run();
            window.get_by_label("Ligar e desligar por horário").click();
            window.run();
            check(&window, "filas");
            window.get_by_label("Nova fila").click();
            window.run();
            check(&window, "fila nova");
            key(&mut window, Key::Escape);
            window.get_by_role_and_label(Role::Button, "Categorias").click();
            window.run();
            check(&window, "categorias");
            key(&mut window, Key::Escape);
            for api in [listening(), busy()] {
                window.state_mut().board.api = api;
                window.run();
                check(&window, "barra com a extensão");
                with(&mut window, Modifiers::COMMAND, Key::Comma);
                check(&window, "ajustes");
                key(&mut window, Key::Escape);
                assert!(window.query_by_label("Porta").is_none(), "o Esc fecha os ajustes");
            }
        }
    }
    let failed = Board { list: List::Failed("sem permissão".to_owned()), ..Board::default() };
    let already_open = Board { list: List::AlreadyOpen, ..Board::default() };
    for board in [Board::default(), failed, already_open] {
        check(&open(board, SIZE, 1.0), "sem lista");
    }
}

#[test]
fn row_tells_status_progress_speed_time_and_reason() {
    let window = open(board(session(), Theme::Dark), [1440.0, 900.0], 1.0);
    let names: Vec<String> = lines(&window).into_iter().map(|(name, _)| name).collect();
    let expected = [
        "ubuntu-26.04-desktop-arm64.iso, baixando, 73% de 4,7 GiB, 48,0 MiB/s, faltam 26 s",
        "acervo-de-mapas-1970.zip, baixando, 187,0 MiB baixados, tamanho não informado, 2,3 MiB/s, não retoma",
        "big-buck-bunny-1080p.mp4, conectando",
        "tears-of-steel-4k.webm, na fila",
        "debian-13.2.0-amd64-netinst.iso, pausado, 50% de 784,0 MiB",
        "inkscape-1.5.dmg, concluído, 143,0 MiB",
    ];
    for line in expected {
        assert!(names.iter().any(|name| name == line), "falta {line:?} em {names:#?}");
    }
    let with_error = names.iter().find(|name| name.starts_with("atlas")).unwrap();
    assert!(with_error.contains("o servidor entregou menos do que anunciou"));
    let with_warning = names.iter().find(|name| name.starts_with("partituras")).unwrap();
    assert!(with_warning.len() > "partituras-dominio-publico.tar.gz, concluído, 38,0 MiB".len(), "{with_warning}");
}

/// A rede caiu no meio: sem nenhum trecho recebendo, o motor diz "conectando" e a tela acompanha.
#[test]
fn stalled_download_says_connecting_and_keeps_the_progress_in_sight() {
    let mut window = open_session();
    change(&mut window, |listing| {
        listing.state.downloads[0].status = Status::Connecting;
        listing.paces.remove(&1);
    });
    window.run();
    let (row, selected) = lines(&window).remove(0);
    assert!(selected && row.starts_with("ubuntu-26.04-desktop-arm64.iso, conectando") && row.contains("73%"), "{row}");
    assert!(!row.contains("baixando"), "{row}");
    window.get_by_label_contains("3,4 GiB de 4,7 GiB, esperando o servidor responder");
}

/// Sem download andando, ninguém mais pede quadro: a régua pede o da virada do minuto, e só ele.
#[test]
fn idle_window_asks_for_one_frame_at_the_turn_of_the_minute() {
    let completed = session().swap_remove(8);
    let mut board = board(vec![completed], Theme::Dark);
    board.now = board.now.with_second(50).unwrap();
    let window = open(board, SIZE, 1.0);
    window.get_by_label("Agora, 21:40");

    let delay = window.output().viewport_output[&ViewportId::ROOT].repaint_delay;

    assert_eq!(delay.as_secs_f32().round(), 10.0, "{delay:?}");
}

#[test]
fn unknown_size_never_becomes_a_percent() {
    let only = session().into_iter().filter(|(download, _)| download.id == 3).collect();
    let window = open(board(only, Theme::Dark), SIZE, 1.0);
    assert!(window.query_all_by_label_contains("%").next().is_none());
    window.get_by_label_contains("O servidor não informou o tamanho");
}

#[test]
fn names_differing_only_in_case_stay_distinct_in_the_list_and_detail() {
    let mut window = open(board(session().split_off(10), Theme::Dark), SIZE, 1.0);
    for name in ["Dados-v2.csv", "dados-V2.csv"] {
        let line = window
            .get_all_by_role(Role::Row)
            .find(|line| line.accesskit_node().label().is_some_and(|label| label.starts_with(name)));
        line.expect(name).click();
        window.run();
        assert_eq!(selected(&window), [name]);
        // O título do detalhe é o único texto com o nome e mais nada.
        window.get_by_label(name);
    }
    assert!(window.query_all_by_label_contains("DADOS").next().is_none());
}

#[test]
fn five_thousand_items_draw_only_the_visible_rows() {
    let mut window = open(board(many(5_000), Theme::Dark), SIZE, 1.0);
    let drawn = lines(&window).len();
    assert!((5..=20).contains(&drawn), "{drawn} linhas");
    key(&mut window, Key::End);
    let names = lines(&window);
    assert!(names.len() <= 20);
    assert!(names.last().unwrap().0.starts_with("gravacao-de-campo-04999"), "{names:?}");
    assert_eq!(selected(&window), ["gravacao-de-campo-04999.flac"]);
    assert!(focused(&window).starts_with("gravacao-de-campo-04999"));
}

/// A lista encurta com a rolagem no fim: no quadro seguinte o egui ainda entrega a rolagem antiga.
#[test]
fn list_that_shrinks_while_scrolled_to_the_end_keeps_rows_in_sight() {
    let at_the_end = |items, size| {
        let mut window = open(board(items, Theme::Dark), size, 1.0);
        key(&mut window, Key::End);
        window
    };
    let rows_in_sight = |window: &Window, size: [f32; 2]| {
        let screen = Rect::from_min_size(Pos2::ZERO, size.into());
        window.get_all_by_role(Role::Row).filter(|row| screen.contains(row.rect().center())).count()
    };
    for (items, size, filter, expected) in [
        (session(), SIZE, "Com erro, 1", 1..=1),
        (session(), [760.0, 560.0], "Música, 1", 1..=1),
        (many(5_000), SIZE, "Pausados, 417", 5..=20),
    ] {
        let mut window = at_the_end(items, size);
        window.get_by_label(filter).click();
        window.run();
        let rows = rows_in_sight(&window, size);
        assert!(expected.contains(&rows), "{filter}: {rows} linhas à vista");
    }

    // Remover quase tudo encurta do mesmo jeito.
    let mut window = at_the_end(many(5_000), SIZE);
    change(&mut window, |listing| listing.state.downloads.truncate(2));
    window.run();
    assert_eq!(rows_in_sight(&window, SIZE), 2);
}

#[test]
fn arrows_shift_and_command_a_select() {
    let mut window = open_session();
    assert_eq!(selected(&window), ["ubuntu-26.04-desktop-arm64.iso"]);
    key(&mut window, Key::ArrowDown);
    assert_eq!(selected(&window), ["blender-5.0-linux-x64.tar.xz"]);
    with(&mut window, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(selected(&window), ["blender-5.0-linux-x64.tar.xz", "acervo-de-mapas-1970.zip"]);
    key(&mut window, Key::Home);
    assert_eq!(selected(&window), ["ubuntu-26.04-desktop-arm64.iso"]);
    with(&mut window, Modifiers::COMMAND, Key::A);
    window.get_by_label("12 downloads selecionados");
}

#[test]
fn space_pauses_the_running_and_resumes_the_stopped() {
    let mut window = open_session();
    key(&mut window, Key::Space);
    assert_eq!(requests(&mut window), [Request::Pause(vec![1])]);
    change(&mut window, |listing| {
        listing.state.downloads[0].status = Status::Paused;
        listing.paces.remove(&1);
    });
    window.run();
    key(&mut window, Key::Space);
    assert_eq!(requests(&mut window), [Request::Resume(vec![1])]);
}

#[test]
fn every_action_works_with_tab_and_space_only() {
    let mut window = open_session();
    tab_until(&mut window, "Pausar");
    key(&mut window, Key::Space);
    tab_until(&mut window, "Pausar tudo");
    key(&mut window, Key::Enter);
    tab_until(&mut window, "Usar tema claro");
    key(&mut window, Key::Space);
    tab_until(&mut window, "Abrir pasta");
    key(&mut window, Key::Space);
    let finished = requests(&mut window);
    assert_eq!(finished.len(), 4, "{finished:?}");
    assert_eq!(finished[..2], [Request::Pause(vec![1]), Request::PauseAll]);
    assert!(matches!(&finished[2], Request::Configure(settings) if settings.theme == Theme::Light));
    assert_eq!(finished[3], Request::RevealInFolder(PathBuf::from("Downloads/Programas")));

    tab_until(&mut window, "Remover");
    key(&mut window, Key::Space);
    assert_eq!(focused(&window), "Cancelar", "remover começa no lado seguro");
    tab_until(&mut window, "Apagar também o que já baixou (3,4 GiB)");
    key(&mut window, Key::Space);
    tab_until(&mut window, "Remover");
    key(&mut window, Key::Space);
    assert_eq!(requests(&mut window), [Request::Remove { ids: vec![1], delete_partial: true }]);
}

/// Nos formulários o Enter sem foco confirma. Aqui não: remover só pelo botão.
#[test]
fn enter_after_a_click_does_not_remove() {
    let mut window = open_session();
    key(&mut window, Key::Delete);
    window.get_by_label_contains("Apagar também").click();
    window.run();
    key(&mut window, Key::Enter);
    assert!(requests(&mut window).is_empty());
    window.get_by_label("Cancelar");
}

#[test]
fn delete_key_keeps_the_partial_unless_asked_and_esc_gives_up() {
    let mut window = open_session();
    key(&mut window, Key::Delete);
    key(&mut window, Key::Escape);
    assert!(requests(&mut window).is_empty());
    assert!(focused(&window).starts_with("ubuntu"), "o foco volta para a linha");
    key(&mut window, Key::Delete);
    tab_until(&mut window, "Remover");
    key(&mut window, Key::Space);
    assert_eq!(requests(&mut window), [Request::Remove { ids: vec![1], delete_partial: false }]);
}

#[test]
fn adding_by_keyboard_waits_for_the_reply_shows_the_refusal_and_leads_to_the_item() {
    let mut window = open_session();
    with(&mut window, Modifiers::COMMAND, Key::N);
    assert_eq!(focused(&window), "Endereço");
    window.event(Event::Text("https://exemplo.org/a.iso".to_owned()));
    window.run();
    key(&mut window, Key::Enter);
    let urls = vec!["https://exemplo.org/a.iso".to_owned()];
    let request = Request::Add { urls, folder: None, queue: None };
    assert_eq!(requests(&mut window), [request]);
    // Enquanto espera, Enter de novo não repete o pedido nem cancela.
    key(&mut window, Key::Enter);
    assert!(requests(&mut window).is_empty());
    window.get_by_label("Adicionando…");

    window.state_mut().board.reply = Some(Err("endereço inválido".to_owned()));
    window.run();
    assert!(window.query_all_by_label("Endereço inválido.").next().is_some());
    assert_eq!(focused(&window), "Endereço");
    window.state_mut().board.reply = None;
    key(&mut window, Key::Enter);
    assert_eq!(requests(&mut window).len(), 1);
    change(&mut window, |listing| {
        listing.state.downloads.push(common::samples::download(77, "a.iso", Status::Connecting));
    });
    window.state_mut().board.reply = Some(Ok(77));
    window.run();
    assert_eq!(selected(&window), ["a.iso"]);
    assert!(focused(&window).starts_with("a.iso"));
}

#[test]
fn pasting_an_address_opens_the_form_and_other_text_explains() {
    let mut window = open_session();
    window.event(Event::Paste("uma frase qualquer".to_owned()));
    window.run();
    assert!(window.query_all_by_label_contains("não é um endereço").next().is_some());
    window.event(Event::Paste(" https://exemplo.org/a.iso\n".to_owned()));
    window.run();
    key(&mut window, Key::Enter);
    assert!(
        matches!(&requests(&mut window)[..], [Request::Add { urls, .. }] if urls[..] == ["https://exemplo.org/a.iso"])
    );
}

#[test]
fn choosing_an_order_sorts_and_the_filter_leaves_no_hidden_selection() {
    let mut window = open_session();
    let first = |window: &Window| lines(window)[0].0.split(',').next().unwrap().to_owned();
    let order = |window: &mut Window, choice: &str| {
        window.get_by_label_contains("Ordem: ").click();
        window.run();
        window.get_by_role_and_label(Role::RadioButton, choice).click();
        window.run();
        first(window)
    };
    assert_eq!(order(&mut window, "Nome"), "acervo-de-mapas-1970.zip");
    window.get_by_label("Ordem: nome");
    assert_eq!(order(&mut window, "Nome, crescente"), "ubuntu-26.04-desktop-arm64.iso");
    for (choice, on_top) in [
        ("Tamanho", "acervo-de-mapas-1970.zip"),
        ("Progresso", "acervo-de-mapas-1970.zip"),
        ("Estado", "ubuntu-26.04-desktop-arm64.iso"),
        ("Velocidade", "big-buck-bunny-1080p.mp4"),
        ("Tempo restante", "ubuntu-26.04-desktop-arm64.iso"),
        ("Fila", "ubuntu-26.04-desktop-arm64.iso"),
        ("Chegada", "ubuntu-26.04-desktop-arm64.iso"),
    ] {
        assert_eq!(order(&mut window, choice), on_top, "{choice}");
        window.get_by_label(&format!("Ordem: {}", choice.to_lowercase()));
    }

    window.get_by_label_contains("Pausados").click();
    window.run();
    assert_eq!(lines(&window).len(), 1);
    assert!(selected(&window).is_empty());
    key(&mut window, Key::Delete);
    assert!(window.query_by_label("Cancelar").is_none(), "nada selecionado, nada a remover");
}

/// A aba, o estado e a fila se somam. Trocar de aba solta os outros dois.
#[test]
fn tab_status_and_queue_filter_together() {
    let mut window = open_session();
    let click = |window: &mut Window, name: &str| {
        window.get_by_label(name).click();
        window.run();
        lines(window).len()
    };
    assert_eq!(click(&mut window, "Compactados, 3"), 3);
    assert_eq!(click(&mut window, "Ativos, 2"), 2);
    assert_eq!(click(&mut window, "Principal, 12"), 2);
    assert_eq!(click(&mut window, "Ativos, 2"), 3, "o segundo clique solta o estado");
    assert_eq!(click(&mut window, "Vídeos, 2"), 2);
    assert_eq!(click(&mut window, "Pausados, 0"), 0);
    window.get_by_label("Mostrar todos").click();
    window.run();
    assert!(lines(&window).len() > 5);
}

/// Critério 21: o detalhe abre e fecha dentro da faixa sem o mouse, e continua inteiro na vista.
#[test]
fn lane_opens_in_place_and_esc_closes_it() {
    let mut window = open(board(session(), Theme::Light), [760.0, 480.0], 1.0);
    for _ in 0..5 {
        key(&mut window, Key::ArrowDown);
    }
    assert_eq!(selected(&window), ["debian-13.2.0-amd64-netinst.iso"]);
    let (retry, footer) = (window.get_by_label("Conexões").rect(), 480.0 - 52.0);
    assert!(retry.bottom() <= footer, "o detalhe ficou fora da vista: {retry:?}");
    key(&mut window, Key::Escape);
    assert!(selected(&window).is_empty());
    assert!(window.query_by_label("Conexões").is_none());
}

/// O `egui_kittest` não acusa uma área clicável desenhada à mão que esqueceu o nome.
#[test]
fn unnamed_clickable_area_would_be_reported() {
    let window = egui_kittest::Harness::builder().with_accessibility_check(false).build_ui(|ui| {
        ui.allocate_response([40.0, 20.0].into(), eframe::egui::Sense::click());
    });
    assert_eq!(unnamed(&window).len(), 1);
}
