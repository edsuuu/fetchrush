//! O roteiro inteiro pela tela: adicionar, dividir, pausar, matar a conexão, retomar e concluir,
//! contra o `puxa-falhas`.
//!
//! Com `KITTEST_RECORD=1` e `--features video` (pede o `ffmpeg`), grava `docs/evidencias/roteiro.mp4`
//! com o relógio na legenda. Sem isso, é um teste como os outros.

#[path = "comum/real.rs"]
mod real;

use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Align2, Id, Key, LayerId, Order, Panel};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use puxa_app::janela::Janela;
use puxa_app::ponte::Lista;
use puxa_app::tema;
use puxa_falhas::{Modo, Servidor, gerar};
use puxa_motor::dominio::estado::{Situacao, Tema};
use puxa_motor::{Servico, Tempos};
use real::{Aberta, colar, downloads, quadro, tecla};

/// Quadros por segundo do vídeo: cada passo do teste dura um quadro, para o vídeo andar no tempo
/// real. Mais que isso não cabe: desenhar e copiar a imagem, sem otimizar, leva a maior parte do
/// quadro, e com o computador carregado o vídeo já sai mais rápido que o relógio da legenda.
const QUADROS_POR_SEGUNDO: u16 = 4;
const TAMANHO: usize = 56 << 20;
/// Bytes por segundo de cada conexão: devagar o bastante para se ver.
const TAXA: u64 = 420 << 10;

/// Anda até `pronto`, no tempo real.
fn ate(janela: &mut Aberta, o_que: &str, mut pronto: impl FnMut(&Aberta) -> bool) {
    let limite = Instant::now() + Duration::from_secs(60);
    while !pronto(janela) {
        assert!(Instant::now() < limite, "passou de 60 s esperando {o_que}");
        let inicio = Instant::now();
        janela.step();
        let quadro = Duration::from_secs(1) / u32::from(QUADROS_POR_SEGUNDO);
        thread::sleep(quadro.saturating_sub(inicio.elapsed()));
    }
}

fn assistir(janela: &mut Aberta, segundos: f32) {
    let fim = Instant::now() + Duration::from_secs_f32(segundos);
    ate(janela, "o tempo passar", |_| Instant::now() >= fim);
}

fn baixados(janela: &Aberta) -> u64 {
    downloads(janela)[0].baixados
}

#[test]
fn adicionar_dividir_pausar_cair_retomar_e_concluir() {
    let servidor = Servidor::na_faixa();
    let conteudo = gerar(26, TAMANHO);
    let modo = Modo { conteudo: conteudo.clone(), taxa: Some(TAXA), ..Modo::default() };
    let rota = servidor.publicar("/imagem-do-sistema.iso", modo);

    // Em `/private/tmp`, o caminho que aparece no vídeo não diz nada sobre quem gravou.
    let mut pasta = tempfile::Builder::new();
    pasta.prefix("puxa-");
    let raiz = if cfg!(target_os = "macos") { pasta.tempdir_in("/private/tmp") } else { pasta.tempdir() };
    let raiz = raiz.unwrap();
    let (dados, destino) = (raiz.path().join("dados"), raiz.path().join("baixados"));
    // Menor que os 30 s do produto, para o vídeo não ficar parado; maior que o tempo de as outras
    // conexões terminarem, para a divisão do trecho mudo acontecer antes.
    let tempos = Tempos { silencio: Duration::from_secs(12), ..Tempos::default() };
    {
        let servico = Servico::abrir(&dados, tempos.clone()).unwrap();
        let mut ajustes = servico.foto().ajustes;
        ajustes.pasta_padrao = Some(destino.clone());
        ajustes.tema = Tema::Escuro;
        servico.mudar_ajustes(ajustes).unwrap();
    }

    let passo = Rc::new(Cell::new("Um endereço colado na lista abre o formulário"));
    let legenda = Rc::clone(&passo);
    let comeco = Instant::now();
    let dados_da_janela = dados.clone();
    let mut janela = Harness::builder().with_size([1100.0, 752.0]).with_pixels_per_point(1.25).build_ui_state(
        move |ui, janela: &mut Option<Janela>| {
            let faixa = Panel::bottom("legenda").exact_size(32.0).show(ui, |_| {}).response.rect;
            let nova = || Janela::abrir(ui.ctx(), dados_da_janela.clone(), tempos.clone(), false);
            janela.get_or_insert_with(nova).desenhar(ui);
            // Por cima de tudo, inclusive do escurecido dos diálogos.
            let tokens = tema::tokens(Tema::Escuro);
            let pintor = ui.ctx().layer_painter(LayerId::new(Order::Debug, Id::unique("legenda-do-video")));
            pintor.rect_filled(faixa, 0.0, tokens.superficie);
            let texto = format!("{}  ·  {:.1} s", legenda.get(), comeco.elapsed().as_secs_f32());
            let esquerda = faixa.left_center() + eframe::egui::vec2(16.0, 0.0);
            pintor.text(esquerda, Align2::LEFT_CENTER, texto, tema::enfase(), tokens.texto);
            let nota = "Interface real do Puxa, renderizada fora da tela";
            let direita = faixa.right_center() - eframe::egui::vec2(16.0, 0.0);
            pintor.text(direita, Align2::RIGHT_CENTER, nota, tema::legenda(), tokens.texto_2);
        },
        None,
    );
    #[cfg(feature = "video")]
    let gravando = std::env::var_os("KITTEST_RECORD").is_some();
    #[cfg(feature = "video")]
    if gravando {
        let arquivo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/evidencias/roteiro.mp4");
        janela.start_recording(egui_kittest::RecordingOptions::new(arquivo, f32::from(QUADROS_POR_SEGUNDO)));
    }
    ate(&mut janela, "a lista abrir", |janela| matches!(quadro(janela).lista, Lista::Aberta(_)));
    assistir(&mut janela, 1.5);

    colar(&mut janela, servidor.url("/imagem-do-sistema.iso"));
    assistir(&mut janela, 2.0);
    tecla(&mut janela, Key::Enter);
    passo.set("Dividido em 8 trechos, cada um na sua conexão");
    ate(&mut janela, "o download entrar", |janela| !downloads(janela).is_empty());
    ate(&mut janela, "um quarto", |janela| baixados(janela) > TAMANHO as u64 / 5);
    assert_eq!(downloads(&janela)[0].trechos.len(), 8);

    passo.set("Barra de espaço: pausa, com o progresso guardado");
    tecla(&mut janela, Key::Space);
    ate(&mut janela, "pausar", |janela| downloads(janela)[0].situacao == Situacao::Pausado);
    let guardado = baixados(&janela);
    assistir(&mut janela, 2.5);

    passo.set("Retomar com a rede ruim: o servidor derruba 6 conexões no meio");
    rota.mudar(|modo| {
        modo.corta_em = Some(384 << 10);
        modo.falhas = Some(6);
    });
    let antes = rota.pedidos();
    tecla(&mut janela, Key::Space);
    ate(&mut janela, "as quedas e as novas tentativas", |_| rota.pedidos() >= antes + 14);
    assert!(baixados(&janela) >= guardado, "o que estava guardado não se perde");
    assistir(&mut janela, 1.5);

    passo.set("Mais uma pausa: agora uma das conexões vai ficar muda");
    tecla(&mut janela, Key::Space);
    ate(&mut janela, "pausar de novo", |janela| downloads(janela)[0].situacao == Situacao::Pausado);
    rota.mudar(|modo| {
        modo.corta_em = None;
        modo.pendura_em = Some(128 << 10);
        modo.falhas = Some(7);
    });
    assistir(&mut janela, 1.5);
    tecla(&mut janela, Key::Space);
    passo.set("Quem termina divide o trecho parado e assume o que falta");
    let mut trechos = 0;
    ate(&mut janela, "concluir", |janela| {
        trechos = trechos.max(downloads(janela)[0].trechos.len());
        matches!(downloads(janela)[0].situacao, Situacao::Concluido { .. })
    });
    assert!(trechos > 8, "nenhum trecho foi dividido de novo: {trechos}");

    passo.set("Concluído: o arquivo na pasta é igual ao do servidor, byte a byte");
    assistir(&mut janela, 3.0);
    janela.get_by_label("O arquivo está inteiro na pasta.");
    let arquivo = fs::read(destino.join("Programas/imagem-do-sistema.iso")).unwrap();
    assert!(arquivo == conteudo[..], "os bytes não conferem");

    #[cfg(feature = "video")]
    if gravando {
        janela.finish_recording().unwrap();
    }
}
