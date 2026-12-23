//! As regras contra arquivo corrompido (`docs/arquitetura.md`) com pausas, trocas, intrusos e
//! concorrência em pontos sorteados. Aqui entra o que um caso fixo não pega; `bin/regras.py` tira
//! cada regra do código e confere que algum teste reclama.

mod comum;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use comum::*;
use futures_util::future::join_all;
use puxa_falhas::{Modo, Rota, Sorteio, gerar};
use puxa_motor::diario::{Diario, Fase};
use puxa_motor::{Aviso, Controle, Erro, Faixa, Pedido, Servico, Tempos, Url, baixar};
use tokio::time::sleep;

fn trechos_no_diario(cena: &Cena) -> Vec<Faixa> {
    let diario = Diario::ler(&cena.diario()).unwrap().expect("há um diário");
    let Fase::BaixandoTrechos { trechos, .. } = diario.fase else { panic!("o download é em trechos") };
    trechos
}

async fn pausar_e_conferir(semente: u64) {
    let mut sorteio = Sorteio(semente);
    let cena = Cena::nova();
    let caminho = format!("/i1/{semente}.bin");
    let tamanho = 6 * MIB + sorteio.proximo() as usize % MIB;
    let (origem, rota) = publicar(&caminho, tamanho, |modo| modo.taxa = Some(MIB as u64 / 2));
    let parcial = cena.destino().join(format!("{semente}.bin.puxa"));
    let mut prometidos = 0;

    for _ in 0..3 {
        let passo = MIB / 8 + sorteio.proximo() as usize % MIB;
        cena.baixar_ate(&caminho, prometidos + passo).await;
        let disco = fs::read(&parcial).unwrap();
        let trechos = trechos_no_diario(&cena);
        for Faixa { inicio, posicao, .. } in &trechos {
            let faixa = *inicio as usize..*posicao as usize;
            assert!(disco[faixa.clone()] == origem[faixa], "semente {semente}: o diário promete demais");
        }
        let agora: u64 = trechos.iter().map(|trecho| trecho.posicao - trecho.inicio).sum();
        assert!(agora as usize >= prometidos, "semente {semente}: a pausa perdeu progresso");
        prometidos = agora as usize;
    }
    let guardados = trechos_no_diario(&cena);
    let antes = rota.intervalos().len();
    sha_igual(&cena.baixar(&caminho).await.unwrap().caminho, &origem);
    for (inicio, fim) in rota.intervalos().split_off(antes).into_iter().filter(|pedido| *pedido != (0, 0)) {
        let repetido = guardados.iter().any(|trecho| inicio < trecho.posicao && fim >= trecho.inicio);
        assert!(!repetido, "semente {semente}: pediu {inicio}-{fim} de novo");
    }
}

/// I1 com interrupção: depois de cada pausa, o diário só promete o que está no arquivo, nunca
/// promete menos que antes e a retomada não pede de novo o que ele prometeu.
#[tokio::test]
async fn regra_i1_pausas_em_pontos_sorteados() {
    join_all((0..4).map(pausar_e_conferir)).await;
}

/// I2: sem validador forte não há trecho; com ele, todo pedido de trecho leva `If-Range`.
#[tokio::test]
async fn regra_i2_trecho_so_com_validador_forte_e_todo_pedido_leva_if_range() {
    for semente in 0..6 {
        let cena = Cena::nova();
        let caminho = format!("/i2/{semente}.bin");
        let forte = semente % 2 == 0;
        let (origem, rota) = publicar(&caminho, 3 * MIB + semente, |modo| {
            modo.etag = Some(if forte { "\"v1\"" } else { "W/\"v1\"" }.to_owned());
            (modo.corta_em, modo.falhas) = (Some(300 * KIB as u64), Some(3));
        });

        sha_igual(&cena.baixar(&caminho).await.unwrap().caminho, &origem);

        let mut if_ranges = rota.if_ranges();
        assert_eq!(if_ranges.remove(0), None, "a sonda ainda não conhece o validador");
        if forte {
            assert!(if_ranges.len() >= 3, "{if_ranges:?}");
            assert!(if_ranges.iter().all(|enviado| enviado.as_deref() == Some("\"v1\"")), "{if_ranges:?}");
        } else {
            assert_eq!(rota.intervalos(), [(0, 0)], "semente {semente}: trecho sem validador forte");
        }
    }
}

/// I4 e I10 com concorrência: vários downloads do mesmo nome na mesma pasta, e outro programa
/// criando esses nomes em momentos sorteados. Ninguém sobrescreve ninguém.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn regra_i4_mesmo_nome_ao_mesmo_tempo_com_intruso() {
    for semente in 0..3 {
        let cena = Cena::nova();
        let downloads: Vec<_> = (0..5)
            .map(|numero| {
                let caminho = format!("/i4/{semente}/{numero}/disco.img");
                let (origem, _) = publicar(&caminho, MIB + numero * 70_001, |modo| modo.taxa = Some(4 * MIB as u64));
                let url = Url::parse(&SERVIDOR.url(&caminho)).unwrap();
                let diario = cena.raiz.path().join(format!("dados/diarios/{numero}.json"));
                (Pedido::novo(url, cena.destino(), diario), origem)
            })
            .collect();
        let acabou = Arc::new(AtomicBool::new(false));
        let intruso = thread::spawn({
            let (destino, acabou) = (cena.destino(), Arc::clone(&acabou));
            move || {
                let mut sorteio = Sorteio(semente);
                let mut criados = Vec::new();
                while !acabou.load(Ordering::SeqCst) {
                    let nome = match sorteio.proximo() % 10 {
                        0 => "disco.img".to_owned(),
                        numero => format!("disco ({numero}).img"),
                    };
                    let criado = fs::File::create_new(destino.join(&nome));
                    if let Ok(mut arquivo) = criado {
                        arquivo.write_all(b"de outro programa").unwrap();
                        criados.push(nome);
                    }
                    thread::sleep(Duration::from_millis(20 + sorteio.proximo() % 80));
                }
                criados
            }
        });

        let tempos = tempos();
        let fins = join_all(
            downloads
                .iter()
                .map(|(pedido, _)| async { no_prazo(baixar(pedido, &tempos, &Controle::default())).await.unwrap() }),
        )
        .await;
        acabou.store(true, Ordering::SeqCst);
        let criados = intruso.join().unwrap();

        assert!(!criados.is_empty(), "o intruso precisa ter criado alguma coisa");
        for (fim, (_, origem)) in fins.iter().zip(&downloads) {
            sha_igual(&fim.caminho, origem);
        }
        let caminhos: BTreeSet<_> = fins.iter().map(|fim| &fim.caminho).collect();
        assert_eq!(caminhos.len(), downloads.len(), "semente {semente}: dois downloads no mesmo nome");
        for nome in &criados {
            let conteudo = fs::read(cena.destino().join(nome)).unwrap();
            assert_eq!(conteudo, b"de outro programa", "semente {semente}: {nome} foi sobrescrito");
        }
        assert_eq!(cena.arquivos().len(), downloads.len() + criados.len(), "semente {semente}: sobrou `.puxa`");
    }
}

async fn mudar_na_pausa(semente: u64) {
    let mut sorteio = Sorteio(semente);
    let cena = Cena::nova();
    let caminho = format!("/i5/{semente}.bin");
    let (_, rota) = publicar(&caminho, 4 * MIB, |modo| modo.taxa = Some(MIB as u64 / 2));
    let tamanho = [4, 5, 3][semente as usize % 3] * MIB;
    let nova = gerar(100 + semente, tamanho);

    cena.baixar_ate(&caminho, MIB / 4 + sorteio.proximo() as usize % (2 * MIB)).await;
    rota.mudar(|modo| {
        (modo.conteudo, modo.etag) = (Arc::clone(&nova), Some("\"v2\"".into()));
        modo.honra_if_range = semente < 3;
        modo.taxa = None;
    });
    let concluido = cena.baixar(&caminho).await.unwrap();

    sha_igual(&concluido.caminho, &nova);
    assert_eq!(concluido.avisos, [Aviso::ArquivoMudou], "semente {semente}");
    assert_eq!(cena.arquivos(), [format!("{semente}.bin")]);
}

/// I5: o arquivo muda com o download parado. Com ou sem `If-Range` honrado, maior, menor ou do
/// mesmo tamanho (o total não denuncia), o que chega é a versão nova inteira.
#[tokio::test]
async fn regra_i5_arquivo_que_muda_na_pausa_nunca_e_remendado() {
    join_all((0..6).map(mudar_na_pausa)).await;
}

/// I6 com concorrência: oito tentam tomar a mesma pasta de dados ao mesmo tempo, e só um consegue.
#[test]
fn regra_i6_uma_instancia_por_pasta_de_dados() {
    for _ in 0..10 {
        let dados = tempfile::Builder::new().prefix("puxa-").tempdir().unwrap();

        let tentativas: Vec<_> = thread::scope(|escopo| {
            let abrir = || Servico::abrir(dados.path(), Tempos::default());
            let threads: Vec<_> = (0..8).map(|_| escopo.spawn(abrir)).collect();
            threads.into_iter().map(|uma| uma.join().unwrap()).collect()
        });

        // Os que abriram continuam vivos em `tentativas` enquanto se conta.
        let abertos = tentativas.iter().filter(|uma| uma.is_ok()).count();
        let ocupados = tentativas.iter().filter(|uma| matches!(uma, Err(Erro::Ocupado))).count();
        assert_eq!((abertos, ocupados), (1, 7));
    }
}

/// I8 (e I2): com espelhos, cortes e uma pausa, tudo depois da sonda vai ao mesmo espelho.
#[tokio::test]
async fn regra_i8_todos_os_pedidos_vao_a_mesma_url_final() {
    for semente in 0..4 {
        let mut sorteio = Sorteio(semente);
        let cena = Cena::nova();
        let caminho = format!("/i8/{semente}/arquivo.bin");
        let destinos = ["a", "b"].map(|espelho| format!("/i8/{semente}/{espelho}/arquivo.bin"));
        let origem = gerar(semente, 4 * MIB);
        let [a, b]: [Arc<Rota>; 2] = [0, 1].map(|numero| {
            let modo = Modo {
                conteudo: Arc::clone(&origem),
                etag: Some(format!("\"espelho-{numero}\"")),
                corta_em: Some(200 * KIB as u64 + sorteio.proximo() % (300 * KIB as u64)),
                taxa: Some(2 * MIB as u64),
                ..Modo::default()
            };
            SERVIDOR.publicar(&destinos[numero], modo)
        });
        let redirecionador = Modo { redireciona: destinos.to_vec(), ..Modo::default() };
        let redirecionador = SERVIDOR.publicar(&caminho, redirecionador);

        cena.baixar_ate(&caminho, MIB + sorteio.proximo() as usize % MIB).await;
        let concluido = cena.baixar(&caminho).await.unwrap();

        sha_igual(&concluido.caminho, &origem);
        assert_eq!((redirecionador.pedidos(), b.pedidos(), concluido.avisos), (1, 0, vec![]), "semente {semente}");
        let if_ranges = a.if_ranges();
        assert!(if_ranges[1..].iter().flatten().all(|enviado| enviado == "\"espelho-0\""), "{if_ranges:?}");
    }
}

/// I9: servidor que nunca ajuda. Cada caso termina em erro, sem nome final e sem insistir para sempre.
#[tokio::test]
async fn regra_i9_servidor_sem_saida_termina_em_erro() {
    type Caso = (&'static str, fn(&mut Modo), fn(&Erro) -> bool);
    let casos: [Caso; 5] = [
        ("cala", |modo| modo.cala = true, |erro| matches!(erro, Erro::Silencio(_))),
        ("muda-sem-byte", |modo| modo.pendura_em = Some(0), |erro| matches!(erro, Erro::Silencio(_))),
        ("corta-sem-byte", |modo| modo.corta_em = Some(0), |erro| matches!(erro, Erro::EntregouMenos { .. })),
        ("sempre-503", |modo| modo.status = Some(503), |erro| matches!(erro, Erro::Http(503))),
        ("teto-zero", |modo| modo.teto = Some((0, 429)), |erro| matches!(erro, Erro::Http(429))),
    ];
    for (nome, estragar, esperado) in casos {
        let cena = Cena::nova();
        let caminho = format!("/i9/{nome}.bin");
        let (_, rota) = publicar(&caminho, 4 * MIB, estragar);
        let tempos = Tempos { silencio: Duration::from_millis(100), ..tempos() };

        let resultado = no_prazo(cena.baixar_com(&caminho, &tempos, &Controle::default())).await;

        let erro = resultado.expect_err(nome);
        assert!(esperado(&erro), "{nome}: {erro:?}");
        assert!(cena.arquivos().iter().all(|arquivo| arquivo.ends_with(".puxa")), "{nome}");
        // 4 conexões, cada uma com no máximo 8 falhas seguidas, mais a sonda.
        assert!(rota.pedidos() <= 4 * 8 + 8, "{nome}: {} pedidos", rota.pedidos());
    }
}

/// I9: o servidor avança um pouco a cada vez e não aceita retomada. Há progresso sempre, e só o
/// teto de reinícios encerra.
#[tokio::test]
async fn regra_i9_fluxo_unico_que_sempre_avanca_um_pouco_tem_teto() {
    let cena = Cena::nova();
    let corte = |pedido: usize| Some((pedido * 100 * KIB) as u64);
    let (_, rota) = publicar("/i9/avanca.bin", 2 * MIB, |modo| {
        (modo.ignora_range, modo.corta_em) = (true, corte(1));
    });
    let tempos =
        Tempos { espera_minima: Duration::from_millis(100), espera_maxima: Duration::from_millis(100), ..tempos() };
    let controle = Controle::default();
    let melhorar = async {
        let mut vistos = 0;
        loop {
            sleep(Duration::from_millis(5)).await;
            if rota.pedidos() > vistos {
                vistos = rota.pedidos();
                rota.mudar(|modo| modo.corta_em = corte(vistos + 1));
            }
        }
    };

    let download = cena.baixar_com("/i9/avanca.bin", &tempos, &controle);
    let resultado = no_prazo(async {
        tokio::select! {
            resultado = download => resultado,
            () = melhorar => unreachable!(),
        }
    })
    .await;

    assert!(matches!(resultado, Err(Erro::Interrompido)), "{resultado:?}");
    assert_eq!(rota.reinicios(), 5);
}
