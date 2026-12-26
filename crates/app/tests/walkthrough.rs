//! O roteiro inteiro pela tela: adicionar, dividir, pausar, matar a conexão, retomar e concluir,
//! contra o `fetchrush-faults`.
//!
//! Com `KITTEST_RECORD=1` e `--features video` (pede o `ffmpeg`), grava `site/media/fetchrush.mp4`
//! com o relógio na legenda. Sem isso, é um teste como os outros.

#[path = "common/real.rs"]
mod real;

use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Align2, Id, Key, LayerId, Order, Panel};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fetchrush_app::bridge::List;
use fetchrush_app::theme;
use fetchrush_app::window::Window;
use fetchrush_engine::domain::state::{Status, Theme};
use fetchrush_engine::{Service, Timings};
use fetchrush_faults::{Mode, Server, generate};
use real::{OpenWindow, board, downloads, key, paste};

/// Quadros por segundo do vídeo: cada passo do teste dura um quadro, para o vídeo andar no tempo
/// real. Mais que isso não cabe: desenhar e copiar a imagem, sem otimizar, leva a maior parte do
/// quadro, e com o computador carregado o vídeo já sai mais rápido que o relógio da legenda.
const FRAMES_PER_SECOND: u16 = 4;
const SIZE: usize = 56 << 20;
/// Bytes por segundo de cada conexão: devagar o bastante para se ver.
const RATE: u64 = 420 << 10;

/// Anda até `ready`, no tempo real.
fn until(window: &mut OpenWindow, what: &str, mut ready: impl FnMut(&OpenWindow) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready(window) {
        assert!(Instant::now() < deadline, "passou de 60 s esperando {what}");
        let start = Instant::now();
        window.step();
        let frame = Duration::from_secs(1) / u32::from(FRAMES_PER_SECOND);
        thread::sleep(frame.saturating_sub(start.elapsed()));
    }
}

fn watch(window: &mut OpenWindow, seconds: f32) {
    let end = Instant::now() + Duration::from_secs_f32(seconds);
    until(window, "o tempo passar", |_| Instant::now() >= end);
}

fn downloaded(window: &OpenWindow) -> u64 {
    downloads(window)[0].downloaded
}

#[test]
fn add_split_pause_drop_resume_and_complete() {
    let server = Server::in_range();
    let content = generate(26, SIZE);
    let mode = Mode { content: content.clone(), rate: Some(RATE), ..Mode::default() };
    let route = server.publish("/imagem-do-sistema.iso", mode);

    // Em `/private/tmp`, o caminho que aparece no vídeo não diz nada sobre quem gravou.
    let mut folder = tempfile::Builder::new();
    folder.prefix("fetchrush-");
    let root = if cfg!(target_os = "macos") { folder.tempdir_in("/private/tmp") } else { folder.tempdir() };
    let root = root.unwrap();
    let (data, destination) = (root.path().join("data"), root.path().join("downloads"));
    // Menor que os 30 s do produto, para o vídeo não ficar parado; maior que o tempo de as outras
    // conexões terminarem, para a divisão do trecho mudo acontecer antes.
    let timings = Timings { silence: Duration::from_secs(12), ..Timings::default() };
    {
        let service = Service::open(&data, timings.clone()).unwrap();
        let mut settings = service.snapshot().settings;
        settings.default_folder = Some(destination.clone());
        settings.theme = Theme::Dark;
        service.set_settings(settings).unwrap();
    }

    let step = Rc::new(Cell::new("Um endereço colado na lista abre o formulário"));
    let caption = Rc::clone(&step);
    let began = Instant::now();
    let window_data = data.clone();
    let mut window = Harness::builder().with_size([1100.0, 752.0]).with_pixels_per_point(1.25).build_ui_state(
        move |ui, window: &mut Option<Window>| {
            let span = Panel::bottom("caption").exact_size(32.0).show(ui, |_| {}).response.rect;
            let new = || Window::open(ui.ctx(), window_data.clone(), timings.clone(), false);
            window.get_or_insert_with(new).draw(ui);
            // Por cima de tudo, inclusive do escurecido dos diálogos.
            let tokens = theme::tokens(Theme::Dark);
            let painter = ui.ctx().layer_painter(LayerId::new(Order::Debug, Id::unique("video-caption")));
            painter.rect_filled(span, 0.0, tokens.background);
            let text = format!("{}  ·  {:.1} s", caption.get(), began.elapsed().as_secs_f32());
            let left = span.left_center() + eframe::egui::vec2(16.0, 0.0);
            painter.text(left, Align2::LEFT_CENTER, text, theme::emphasis(), tokens.text);
            let note = "Interface real do Fetchrush, renderizada fora da tela";
            let right = span.right_center() - eframe::egui::vec2(16.0, 0.0);
            painter.text(right, Align2::RIGHT_CENTER, note, theme::caption(), tokens.soft_text);
        },
        None,
    );
    #[cfg(feature = "video")]
    let saving = std::env::var_os("KITTEST_RECORD").is_some();
    #[cfg(feature = "video")]
    if saving {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../site/media/fetchrush.mp4");
        window.start_recording(egui_kittest::RecordingOptions::new(file, f32::from(FRAMES_PER_SECOND)));
    }
    until(&mut window, "a lista abrir", |window| matches!(board(window).list, List::Open(_)));
    watch(&mut window, 1.5);

    paste(&mut window, server.url("/imagem-do-sistema.iso"));
    watch(&mut window, 2.0);
    key(&mut window, Key::Enter);
    step.set("Dividido em 8 trechos, cada um na sua conexão");
    until(&mut window, "o download entrar", |window| !downloads(window).is_empty());
    until(&mut window, "um quarto", |window| downloaded(window) > SIZE as u64 / 5);
    assert_eq!(downloads(&window)[0].segments.len(), 8);

    step.set("Barra de espaço: pausa, com o progresso guardado");
    key(&mut window, Key::Space);
    until(&mut window, "pausar", |window| downloads(window)[0].status == Status::Paused);
    let saved = downloaded(&window);
    watch(&mut window, 2.5);

    step.set("Retomar com a rede ruim: o servidor derruba 6 conexões no meio");
    route.change(|mode| {
        mode.cut_at = Some(384 << 10);
        mode.failures = Some(6);
    });
    let before = route.requests();
    key(&mut window, Key::Space);
    until(&mut window, "as quedas e as novas tentativas", |_| route.requests() >= before + 14);
    assert!(downloaded(&window) >= saved, "o que estava guardado não se perde");
    watch(&mut window, 1.5);

    step.set("Mais uma pausa: agora uma das conexões vai ficar muda");
    key(&mut window, Key::Space);
    until(&mut window, "pausar de novo", |window| downloads(window)[0].status == Status::Paused);
    route.change(|mode| {
        mode.cut_at = None;
        mode.hang_at = Some(128 << 10);
        mode.failures = Some(7);
    });
    watch(&mut window, 1.5);
    key(&mut window, Key::Space);
    step.set("Quem termina divide o trecho parado e assume o que falta");
    let mut segments = 0;
    until(&mut window, "concluir", |window| {
        segments = segments.max(downloads(window)[0].segments.len());
        matches!(downloads(window)[0].status, Status::Completed { .. })
    });
    assert!(segments > 8, "nenhum trecho foi dividido de novo: {segments}");

    step.set("Concluído: o arquivo na pasta é igual ao do servidor, byte a byte");
    watch(&mut window, 3.0);
    window.get_by_label("O arquivo está inteiro na pasta.");
    let file = fs::read(destination.join("Programas/imagem-do-sistema.iso")).unwrap();
    assert!(file == content[..], "os bytes não conferem");

    #[cfg(feature = "video")]
    if saving {
        window.finish_recording().unwrap();
    }
}
