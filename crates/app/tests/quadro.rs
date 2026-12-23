//! Tempo de um quadro com 5.000 downloads, montagem da tela e malha incluídas. A placa de vídeo fica de fora.
//! `cargo test -p puxa-app --release --test quadro -- --ignored`

mod comum;

use std::time::{Duration, Instant};
use std::{fs, thread};

use comum::{abrir, mudar, muitos, quadro};
use eframe::egui::{Event, Key, MouseWheelSource, MouseWheelUnit, TouchPhase, Vec2, pos2};
use puxa_motor::dominio::estado::Tema;

const QUADROS: usize = 240;
/// 60 quadros por segundo.
const TETO_MS: f64 = 16.0;

#[test]
#[ignore = "mede tempo: só vale em --release e com o Mac folgado"]
fn mediana_de_um_quadro_com_cinco_mil_itens() {
    if cfg!(debug_assertions) {
        panic!("compile com --release: sem otimização o número não diz nada");
    }
    let mut janela = abrir(quadro(muitos(5_000), Tema::Escuro), [1440.0, 900.0], 2.0);
    janela.event(Event::PointerMoved(pos2(700.0, 300.0)));
    let mut tempos = Vec::with_capacity(QUADROS);
    for indice in 0..QUADROS {
        // O pior caso do uso: a lista nova chega, ordenada, enquanto a pessoa rola.
        if indice % 6 == 0 {
            mudar(&mut janela, |retrato| retrato.estado.downloads[1].baixados += 1);
        }
        if indice % 40 == 39 {
            janela.key_press(Key::PageDown);
        }
        let delta = Vec2::new(0.0, -90.0);
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Default::default());
        janela.event(Event::MouseWheel { unit, delta, phase, modifiers, source: MouseWheelSource::Trackpad });
        let inicio = Instant::now();
        janela.step();
        let formas = janela.output().shapes.clone();
        let malha = janela.ctx.tessellate(formas, 2.0);
        tempos.push(inicio.elapsed());
        assert!(!malha.is_empty());
        thread::sleep(Duration::from_millis(1));
    }
    tempos.sort();
    let ms = |tempo: Duration| (tempo.as_secs_f64() * 100_000.0).round() / 100.0;
    let (mediana, p95) = (ms(tempos[QUADROS / 2]), ms(tempos[QUADROS * 95 / 100]));
    let resultado = serde_json::json!({
        "itens": 5_000,
        "quadros": QUADROS,
        "janela": [1440, 900],
        "mediana_ms": mediana,
        "p95_ms": p95,
        "maximo_ms": ms(tempos[QUADROS - 1]),
        "teto_ms": TETO_MS,
        "medido": "eventos, tela e malha na CPU; o desenho na placa de vídeo não entra",
    });
    let arquivo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/evidencias/quadro.json");
    fs::write(arquivo, format!("{resultado:#}\n")).unwrap();
    assert!(mediana <= TETO_MS, "mediana de {mediana} ms");
}
