//! Filas, agenda, categorias, ajustes, lote e a porta da extensão, pela tela e com o motor de verdade.

#[path = "common/real.rs"]
mod real;

use std::fs;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use fetchrush_app::bridge::{ApiStatus, Bridge, Request};
use fetchrush_engine::domain::state::{Download, Settings, Status, Theme};
use fetchrush_engine::{Service, Timings};
use fetchrush_faults::{Mode, Server, generate, listen_in_range};
use real::{OpenWindow, board, downloads, folders, key, listing, open, open_with, paste, press, wait_for, write};

fn is_running(download: &Download) -> bool {
    matches!(download.status, Status::Connecting | Status::Downloading)
}

/// Se a tela diz isto em algum lugar.
fn says(window: &OpenWindow, text: &str) -> bool {
    window.query_all_by_label_contains(text).next().is_some()
}

fn completed(download: &Download) -> bool {
    matches!(download.status, Status::Completed { .. })
}

/// `count` caminhos diferentes no servidor, em linhas, como quem copiou uma lista.
fn publish(server: &Server, count: usize, size: usize, rate: Option<u64>) -> Vec<String> {
    let publish = |number| {
        let path = format!("/parte-{number:02}.bin");
        let mode = Mode { content: generate(number as u64, size), rate, ..Mode::default() };
        server.publish(&path, mode);
        server.url(&path)
    };
    (0..count).map(publish).collect()
}

/// Define a pasta padrão pela tela de ajustes: nada de teste vai para a pasta Downloads de verdade.
fn default_folder(window: &mut OpenWindow, folder: &std::path::Path) {
    press(window, "Ajustes");
    write(window, "Pasta padrão", folder.to_str().unwrap());
    press(window, "Salvar");
    wait_for(window, "os ajustes fecharem", |window| !says(window, "Pasta padrão"));
    assert_eq!(listing(window).state.settings.default_folder.as_deref(), Some(folder));
}

/// Critério 19.
#[test]
fn twenty_pasted_lines_become_twenty_downloads_and_an_invalid_line_holds_the_batch() {
    let server = Server::in_range();
    let addresses = publish(&server, 20, 32 << 10, None);
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    default_folder(&mut window, &destination);

    let mut with_error = addresses.clone();
    with_error.insert(7, "isto não é um endereço".to_owned());
    paste(&mut window, with_error.join("\n"));
    assert!(says(&window, "Linha 8: endereço incompleto"));
    assert!(says(&window, "Nada é adicionado"));
    key(&mut window, Key::Enter);
    window.run_steps(20);
    assert!(downloads(&window).is_empty(), "com uma linha inválida, nada entra");

    write(&mut window, "Endereço", &addresses.join("\n"));
    window.get_by_label("Adicionar 20 downloads");
    assert!(window.query_by_label_contains("Linha ").is_none());
    key(&mut window, Key::Enter);
    wait_for(&mut window, "os vinte entrarem", |window| downloads(window).len() == 20);
    wait_for(&mut window, "o formulário fechar", |window| window.query_by_label("Cancelar").is_none());
    assert!(downloads(&window).iter().all(|download| download.queue.as_deref() == Some("Principal")));
    wait_for(&mut window, "os vinte concluírem", |window| downloads(window).iter().all(completed));
}

/// Critérios 15 e 21: os dois de cada vez, e parar e iniciar só com o teclado.
#[test]
fn queue_of_two_never_exceeds_two_and_stops_and_resumes_by_keyboard() {
    let server = Server::in_range();
    let addresses = publish(&server, 5, 1 << 20, Some(300 << 10));
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    default_folder(&mut window, &destination);
    press(&mut window, "Filas e agenda");
    write(&mut window, "Downloads ao mesmo tempo", "2");
    press(&mut window, "Salvar fila");
    wait_for(&mut window, "salvar", |window| says(window, "Fila salva."));
    key(&mut window, Key::Escape);

    paste(&mut window, addresses.join("\n"));
    key(&mut window, Key::Enter);
    wait_for(&mut window, "dois andando", |window| downloads(window).iter().filter(|d| is_running(d)).count() == 2);

    // Sem nada gravado ainda, não há progresso para a parada guardar.
    wait_for(&mut window, "algo no disco", |window| downloads(window).iter().any(|d| d.downloaded > 0));

    open_queues_by_keyboard(&mut window);
    tab_until(&mut window, "Parar fila");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "a fila parar", |window| !downloads(window).iter().any(is_running));
    let saved: u64 = downloads(&window).iter().map(|download| download.downloaded).sum();
    assert!(saved > 0, "parar a fila guarda o progresso");
    assert!(downloads(&window).iter().all(|download| download.status == Status::Queued));
    assert!(window.query_all_by_label_contains("Principal (parada)").next().is_some());

    tab_until(&mut window, "Iniciar fila");
    key(&mut window, Key::Enter);
    key(&mut window, Key::Escape);
    wait_for(&mut window, "todos concluírem", |window| {
        assert!(downloads(window).iter().filter(|d| is_running(d)).count() <= 2, "passou de 2 ao mesmo tempo");
        downloads(window).iter().all(completed)
    });
}

/// Critério 16: uma janela que contém o agora liga a fila que a pessoa parou.
#[test]
fn time_saved_on_the_screen_starts_the_stopped_queue() {
    let (_root, data, _) = folders();
    let mut window = open(&data);
    press(&mut window, "Filas e agenda");
    press(&mut window, "Parar fila");
    wait_for(&mut window, "parar", |window| !listing(window).state.queues[0].enabled);
    press(&mut window, "Ligar e desligar por horário");
    write(&mut window, "Início", "00:00");
    write(&mut window, "Parada", "00:00");
    press(&mut window, "Salvar fila");
    assert!(says(&window, "iguais"));
    write(&mut window, "Parada", "23:59");
    press(&mut window, "Salvar fila");
    // Às 23:59 em ponto a janela está fechada: é o único minuto em que este teste não vale.
    wait_for(&mut window, "a agenda ligar", |window| listing(window).state.queues[0].enabled);
    let schedule = listing(&window).state.queues[0].schedule.unwrap();
    assert_eq!(schedule.stop.unwrap().to_string(), "23:59:00");
}

/// Com o motor real, "Só num dia" no passado desligava a fila e sumia, com "Fila salva." na tela.
#[test]
fn time_of_a_past_day_is_refused_and_the_queue_goes_on() {
    let (_root, data, _) = folders();
    let mut window = open(&data);
    press(&mut window, "Filas e agenda");
    press(&mut window, "Ligar e desligar por horário");
    write(&mut window, "Início", "03:00");
    write(&mut window, "Parada", "06:00");
    press(&mut window, "Só num dia");
    write(&mut window, "Dia", "01/01/2020");
    press(&mut window, "Salvar fila");
    wait_for(&mut window, "a recusa", |window| says(window, "Esse horário já passou"));
    let queue = &listing(&window).state.queues[0];
    assert!(queue.enabled && queue.schedule.is_none(), "{queue:?}");
}

#[test]
fn enter_in_a_field_saves_and_never_discards() {
    let (_root, data, _) = folders();
    let mut window = open(&data);

    press(&mut window, "Ajustes");
    write(&mut window, "Conexões por download", "99");
    key(&mut window, Key::Enter);
    key(&mut window, Key::Enter);
    assert!(says(&window, "1 a 16"), "o segundo Enter não pode fechar o que não foi salvo");
    write(&mut window, "Conexões por download", "4");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar e fechar", |window| !says(window, "Pasta padrão"));
    assert_eq!(listing(&window).state.settings.connections, 4);

    press(&mut window, "Filas e agenda");
    write(&mut window, "Downloads ao mesmo tempo", "5");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar a fila", |window| says(window, "Fila salva."));
    assert_eq!(listing(&window).state.queues[0].simultaneous, 5);
    key(&mut window, Key::Escape);

    press(&mut window, "Categorias");
    press(&mut window, "Nova categoria");
    write(&mut window, "Nome", "Mapas");
    write(&mut window, "Extensões", "gpx");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar a categoria", |window| says(window, "Categoria salva."));
    assert!(listing(&window).state.categories.iter().any(|category| category.name == "Mapas"));
}

/// O clique tira o foco do campo. O Enter seguinte confirma, e nunca aperta o botão que descarta.
#[test]
fn enter_after_a_click_confirms_and_never_discards() {
    let server = Server::in_range();
    let address = publish(&server, 1, 64 << 10, None).remove(0);
    let (_root, data, destination) = folders();
    let mut window = open(&data);
    default_folder(&mut window, &destination);

    paste(&mut window, address);
    press(&mut window, "Esperar a vez na fila Principal");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "o download entrar", |window| downloads(window).len() == 1);
    wait_for(&mut window, "o formulário fechar", |window| window.query_by_label("Cancelar").is_none());

    press(&mut window, "Ajustes");
    write(&mut window, "Conexões por download", "4");
    press(&mut window, "Claro");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar e fechar", |window| !says(window, "Pasta padrão"));
    let settings = listing(&window).state.settings.clone();
    assert_eq!((settings.connections, settings.theme), (4, Theme::Light));

    // Num texto, onde não há o que apertar.
    press(&mut window, "Ajustes");
    write(&mut window, "Conexões por download", "6");
    window.get_by_label_contains("Vale para a soma de todos").click();
    window.run_steps(3);
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar e fechar", |window| !says(window, "Pasta padrão"));
    assert_eq!(listing(&window).state.settings.connections, 6);

    press(&mut window, "Filas e agenda");
    write(&mut window, "Downloads ao mesmo tempo", "5");
    press(&mut window, "Ligar e desligar por horário");
    key(&mut window, Key::Enter);
    assert!(says(&window, "Início: escreva a hora"), "falta a hora, e o formulário continua aberto");
    write(&mut window, "Início", "03:00");
    press(&mut window, "Todo dia");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar a fila", |window| says(window, "Fila salva."));
    let queue = listing(&window).state.queues[0].clone();
    assert!(queue.simultaneous == 5 && queue.schedule.is_some(), "{queue:?}");

    // O botão se desliga enquanto salva e perde o foco: o segundo Enter também não fecha.
    write(&mut window, "Início", "04:00");
    tab_until(&mut window, "Salvar fila");
    key(&mut window, Key::Enter);
    wait_for(&mut window, "salvar a fila", |window| says(window, "Fila salva."));
    key(&mut window, Key::Enter);
    assert!(says(&window, "Downloads ao mesmo tempo"), "o diálogo continua aberto");
}

/// Sem foco depois do clique, o Tab entra no diálogo e não sai dele, nos dois sentidos.
#[test]
fn after_a_click_tab_stays_trapped_in_the_dialog() {
    let (_root, data, _) = folders();
    let mut window = open(&data);
    for (dialog, control) in [("Ajustes", "Claro"), ("Filas e agenda", "Ligar e desligar por horário")] {
        for direction in [Modifiers::NONE, Modifiers::SHIFT] {
            press(&mut window, dialog);
            press(&mut window, control);
            let mut visited = Vec::new();
            for _ in 0..30 {
                window.key_press_modifiers(direction, Key::Tab);
                window.run_steps(3);
                visited.push(focused(&window));
            }
            let outside = ["Adicionar", "Filas e agenda", "Categorias", "Ajustes", ""];
            assert!(!visited.iter().any(|name| outside.contains(&name.as_str())), "{dialog}: {visited:?}");
            assert!(visited.iter().any(|name| name == control), "{dialog}: {visited:?}");
            key(&mut window, Key::Escape);
        }
    }
}

/// Critério 17.
#[test]
fn zip_goes_to_archives_new_category_works_and_malicious_name_stays_inside() {
    let server = Server::in_range();
    let content = generate(3, 64 << 10);
    let mode = |extra_headers: Vec<String>| Mode { content: content.clone(), extra_headers, ..Mode::default() };
    server.publish("/fotos.zip", mode(Vec::new()));
    server.publish("/trilha.gpx", mode(Vec::new()));
    let header = r#"Content-Disposition: attachment; filename="../../fora.zip""#;
    server.publish("/x", mode(vec![header.to_owned()]));
    let (root, data, destination) = folders();
    let mut window = open(&data);
    default_folder(&mut window, &destination);

    press(&mut window, "Categorias");
    press(&mut window, "Nova categoria");
    write(&mut window, "Nome", "Mapas");
    write(&mut window, "Extensões", "gpx kml");
    press(&mut window, "Salvar categoria");
    wait_for(&mut window, "salvar", |window| says(window, "Categoria salva."));
    key(&mut window, Key::Escape);

    for (count, path) in ["/fotos.zip", "/trilha.gpx", "/x"].into_iter().enumerate() {
        paste(&mut window, server.url(path));
        key(&mut window, Key::Enter);
        wait_for(&mut window, "concluir", |window| {
            downloads(window).len() == count + 1 && downloads(window).iter().all(completed)
        });
        wait_for(&mut window, "o formulário fechar", |window| window.query_by_label("Cancelar").is_none());
    }
    assert!(destination.join("Compactados/fotos.zip").is_file());
    assert!(destination.join("Mapas/trilha.gpx").is_file());
    let malicious = &downloads(&window)[2];
    let Status::Completed { path } = &malicious.status else { panic!("{malicious:?}") };
    assert!(path.starts_with(destination.join("Compactados")), "{}", path.display());
    assert!(!root.path().join("fora.zip").exists() && !destination.join("fora.zip").exists());
    assert!(fs::read(path).unwrap() == content[..]);
}

#[test]
fn busy_port_becomes_a_warning_and_changing_the_port_fixes_it() {
    let (_root, data, _) = folders();
    let busy = listen_in_range();
    let port = busy.local_addr().unwrap().port();
    {
        let service = Service::open(&data, Timings::default()).unwrap();
        let mut settings = service.snapshot().settings;
        settings.port = port;
        service.set_settings(settings).unwrap();
    }
    let mut window = open_with(&data, true);
    let warning = format!("Porta {port} não abriu");
    wait_for(&mut window, "o aviso", |window| window.query_by_label(&warning).is_some());
    press(&mut window, &warning);
    assert!(says(&window, "outro programa já usa essa porta"));

    // Fora da faixa do `listen_in_range`: solta, uma porta de lá vai para o servidor de outro teste antes
    // de a janela a abrir.
    let free = 4750;
    write(&mut window, "Porta", &free.to_string());
    press(&mut window, "Salvar");
    let running = format!("Extensão em 127.0.0.1:{free}");
    wait_for(&mut window, "a API subir", |window| window.query_by_label(&running).is_some());
    let ApiStatus::Listening { token, .. } = board(&window).api else { panic!("a API não subiu") };

    press(&mut window, "Ajustes");
    assert!(window.query_all_by_label_contains(&token).next().is_none(), "o token não aparece inteiro");
    window.get_by_label("Copiar token").click();
    window.step();
    let copied = window
        .output()
        .platform_output
        .commands
        .iter()
        .any(|command| matches!(command, eframe::egui::OutputCommand::CopyText(text) if *text == token));
    assert!(copied);
}

/// O serviço para a cada aviso até o teste olhar o quadro: a porta nova já vem com a resposta que fecha o
/// formulário, e quem a vê na barra pode clicar.
#[test]
fn new_port_is_announced_together_with_the_reply() {
    let (_root, data, _) = folders();
    let busy = [(); 2].map(|()| listen_in_range());
    let [first, second] = busy.each_ref().map(|listener| listener.local_addr().unwrap().port());
    let mut settings = {
        let service = Service::open(&data, Timings::default()).unwrap();
        let settings = Settings { port: first, ..service.snapshot().settings };
        service.set_settings(settings.clone()).unwrap();
        settings
    };
    // Antes dos canais, para cair depois deles: fechar espera o serviço, e ele esperaria o teste.
    let bridge;
    let (announce, announced) = sync_channel(0);
    let (seen, resume) = sync_channel(0);
    bridge = Bridge::open(data, Timings::default(), true, move || {
        if announce.send(()).is_ok() {
            resume.recv().ok();
        }
    });
    let until = |wanted: u16| {
        loop {
            announced.recv_timeout(Duration::from_secs(30)).unwrap();
            let board = bridge.board();
            seen.send(()).unwrap();
            if matches!(board.api, ApiStatus::Failed { port, .. } if port == wanted) {
                return board;
            }
        }
    };
    until(first);

    settings.port = second;
    bridge.ask(Request::Configure(Box::new(settings)));

    assert_eq!(until(second).reply, Some(Ok(0)));
}

fn focused(window: &OpenWindow) -> String {
    use egui_kittest::kittest::{By, NodeT};
    let focus = window.query_all(By::new().predicate(|node| node.is_focused())).next();
    focus.and_then(|node| node.accesskit_node().label()).unwrap_or_default()
}

/// Tab até o controle com esse nome. Falha se der a volta sem achar.
fn tab_until(window: &mut OpenWindow, name: &str) {
    for _ in 0..60 {
        if focused(window) == name {
            return;
        }
        key(window, Key::Tab);
    }
    panic!("o Tab não chega em {name}");
}

fn open_queues_by_keyboard(window: &mut OpenWindow) {
    // Sem foco em lugar nenhum, o Tab começa da barra.
    window.key_press_modifiers(Modifiers::NONE, Key::Escape);
    window.run_steps(2);
    tab_until(window, "Filas e agenda");
    key(window, Key::Enter);
}
