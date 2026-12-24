//! Tempo de um quadro com 5.000 downloads, montagem da tela e malha incluídas. A placa de vídeo fica de fora.
//! `cargo test -p fetchrush-app --release --test frame -- --ignored`

mod common;

use std::time::{Duration, Instant};
use std::{fs, thread};

use common::{board, change, many, open};
use eframe::egui::{Event, Key, MouseWheelSource, MouseWheelUnit, TouchPhase, Vec2, pos2};
use fetchrush_engine::domain::state::Theme;

const FRAMES: usize = 240;
/// 60 quadros por segundo.
const MAX_MS: f64 = 16.0;

#[test]
#[ignore = "mede tempo: só vale em --release e com o Mac folgado"]
fn median_frame_with_five_thousand_items() {
    if cfg!(debug_assertions) {
        panic!("compile com --release: sem otimização o número não diz nada");
    }
    let mut window = open(board(many(5_000), Theme::Dark), [1440.0, 900.0], 2.0);
    window.event(Event::PointerMoved(pos2(700.0, 300.0)));
    let mut times = Vec::with_capacity(FRAMES);
    for index in 0..FRAMES {
        // O pior caso do uso: a lista nova chega, ordenada, enquanto a pessoa rola.
        if index % 6 == 0 {
            change(&mut window, |listing| listing.state.downloads[1].downloaded += 1);
        }
        if index % 40 == 39 {
            window.key_press(Key::PageDown);
        }
        let delta = Vec2::new(0.0, -90.0);
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Default::default());
        window.event(Event::MouseWheel { unit, delta, phase, modifiers, source: MouseWheelSource::Trackpad });
        let start = Instant::now();
        window.step();
        let shapes = window.output().shapes.clone();
        let mesh = window.ctx.tessellate(shapes, 2.0);
        times.push(start.elapsed());
        assert!(!mesh.is_empty());
        thread::sleep(Duration::from_millis(1));
    }
    times.sort();
    let ms = |time: Duration| (time.as_secs_f64() * 100_000.0).round() / 100.0;
    let (median, p95) = (ms(times[FRAMES / 2]), ms(times[FRAMES * 95 / 100]));
    let result = serde_json::json!({
        "items": 5_000,
        "frames": FRAMES,
        "window": [1440, 900],
        "median_ms": median,
        "p95_ms": p95,
        "max_ms": ms(times[FRAMES - 1]),
        "cap_ms": MAX_MS,
        "measured": "eventos, tela e malha na CPU; o desenho na placa de vídeo não entra",
    });
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/evidence/frame.json");
    fs::write(file, format!("{result:#}\n")).unwrap();
    assert!(median <= MAX_MS, "mediana de {median} ms");
}
