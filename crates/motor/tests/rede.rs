//! Velocidade, conexões, nomes, HTTPS e respostas que não são o arquivo, por critério de
//! `docs/objetivo.md`.

mod comum;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use comum::*;
use puxa_falhas::{Corpo, Modo};
use puxa_motor::{Categoria, Concluido, Controle, Erro, Limite, Pedido, Tempos, baixar};
use tokio::time::sleep;

async fn baixar_pedido(pedido: &Pedido) -> Result<Concluido, Erro> {
    no_prazo(baixar(pedido, &tempos(), &Controle::default())).await
}

fn por_segundo(bytes: usize) -> Option<NonZeroU64> {
    NonZeroU64::new(bytes as u64)
}

async fn ate_baixar(controle: &Controle, bytes: usize) {
    while controle.foto().baixados < bytes as u64 {
        sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn criterio_11_oito_conexoes_sao_4_vezes_mais_rapidas_que_uma() {
    let medir = async |conexoes: usize| {
        let cena = Cena::nova();
        let caminho = format!("/c11/{conexoes}.bin");
        let (origem, _) = publicar(&caminho, 32 * MIB, |modo| modo.taxa = Some(MIB as u64));
        let pedido = Pedido { conexoes, ..cena.pedido(&SERVIDOR.url(&caminho)) };
        let comeco = Instant::now();
        let concluido = baixar_pedido(&pedido).await.unwrap();
        let tempo = comeco.elapsed();
        sha_igual(&concluido.caminho, &origem);
        tempo
    };

    let (uma, oito) = tokio::join!(medir(1), medir(8));

    println!("critério 11: 1 conexão {uma:?}, 8 conexões {oito:?}");
    assert!(oito <= uma / 4, "1 conexão: {uma:?}; 8 conexões: {oito:?}");
}

#[tokio::test]
async fn criterio_12_conexao_livre_assume_a_metade_final_do_trecho_atrasado() {
    let cena = Cena::nova();
    // Uma das duas conexões fica muda aos 64 KiB. A outra acaba o trecho dela e divide o parado.
    let (origem, rota) = publicar("/c12/arquivo.bin", 8 * MIB, |modo| {
        (modo.pendura_em, modo.falhas, modo.taxa) = (Some(64 * KIB as u64), Some(1), Some(8 * MIB as u64));
    });
    let pedido = Pedido { conexoes: 2, ..cena.pedido(&SERVIDOR.url("/c12/arquivo.bin")) };
    let tempos = Tempos { silencio: Duration::from_secs(3), ..tempos() };

    let concluido = no_prazo(baixar(&pedido, &tempos, &Controle::default())).await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    let pedidos = rota.intervalos();
    let mib = MIB as u64;
    assert_eq!(pedidos.len(), 5, "sonda, dois trechos, a metade assumida e o resto do parado: {pedidos:?}");
    let (inicio, fim) = pedidos[3];
    let dividido = if fim == 4 * mib - 1 { 0 } else { 4 * mib };
    let recebidos = 64 * KIB as u64;
    let meio = dividido + recebidos + (4 * mib - recebidos) / 2;
    assert_eq!((inicio, fim), (meio, dividido + 4 * mib - 1));
    assert_eq!(pedidos[4], (dividido + recebidos, meio - 1), "o dono volta e para no corte");
}

#[tokio::test]
async fn criterio_13_limite_global_vale_para_a_soma_e_muda_na_hora() {
    let cenas = [Cena::nova(), Cena::nova()];
    let limite = Arc::new(Limite::novo(por_segundo(MIB)));
    let controles = [(); 2].map(|()| Controle::com_limite_global(Arc::clone(&limite)));
    let tempos = tempos();
    let downloads = ["/c13/a.bin", "/c13/b.bin"].into_iter().zip(&cenas).zip(&controles);
    let downloads = downloads.map(|((caminho, cena), controle)| {
        publicar(caminho, 64 * MIB, |_| {});
        cena.baixar_com(caminho, &tempos, controle)
    });

    let medir = async |segundos: u64| {
        let baixados = || controles.iter().map(|controle| controle.foto().baixados).sum::<u64>();
        let (antes, comeco) = (baixados(), Instant::now());
        sleep(Duration::from_secs(segundos)).await;
        (baixados() - antes) as f64 / comeco.elapsed().as_secs_f64() / MIB as f64
    };
    let medidas = async {
        ate_baixar(&controles[0], 1).await;
        let com_1 = medir(10).await;
        limite.mudar(por_segundo(4 * MIB));
        sleep(Duration::from_secs(2)).await;
        let com_4 = medir(3).await;
        limite.mudar(por_segundo(MIB / 2));
        sleep(Duration::from_secs(2)).await;
        let com_meio = medir(4).await;
        controles.iter().for_each(Controle::pausar);
        [com_1, com_4, com_meio]
    };
    let (fins, medidas) = no_prazo(async { tokio::join!(futures_util::future::join_all(downloads), medidas) }).await;

    println!("critério 13: {medidas:?} MiB/s para limites de 1, 4 e 0,5");
    assert!(fins.iter().all(|fim| matches!(fim, Err(Erro::Pausado))), "{fins:?}");
    for (medida, limite) in medidas.iter().zip([1.0, 4.0, 0.5]) {
        assert!((0.85 * limite..=1.10 * limite).contains(medida), "limite {limite}: {medidas:?} MiB/s");
    }
}

#[tokio::test]
async fn criterio_13_pausar_um_download_nao_tira_velocidade_dos_outros() {
    let limite = Arc::new(Limite::novo(por_segundo(MIB)));
    let cenas = [Cena::nova(), Cena::nova()];
    let controles = [(); 2].map(|()| Controle::com_limite_global(Arc::clone(&limite)));
    let tempos = tempos();
    let downloads = ["/c13-pausa/a.bin", "/c13-pausa/b.bin"].into_iter().zip(&cenas).zip(&controles);
    let downloads = downloads.map(|((caminho, cena), controle)| {
        publicar(caminho, 64 * MIB, |_| {});
        cena.baixar_com(caminho, &tempos, controle)
    });
    let medida = async {
        // Tempo para as reservas chegarem ao maior tamanho. Com limite menor, um bloco só já mudaria a
        // média de 10 s em mais de 10%.
        sleep(Duration::from_secs(12)).await;
        controles[0].pausar();
        let (antes, comeco) = (controles[1].foto().baixados, Instant::now());
        sleep(Duration::from_secs(10)).await;
        let baixados = controles[1].foto().baixados - antes;
        controles[1].pausar();
        baixados as f64 / comeco.elapsed().as_secs_f64() / MIB as f64
    };

    let (_, medida) = no_prazo(async { tokio::join!(futures_util::future::join_all(downloads), medida) }).await;

    println!("critério 13, com o outro pausado: {medida:.3} do limite");
    assert!((0.85..=1.10).contains(&medida), "{medida} do limite");
}

#[tokio::test]
async fn criterio_37_esperar_pelo_limite_nao_conta_como_silencio() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c37/arquivo.bin", 128 * KIB, |_| {});
    let controle = Controle::default();
    controle.limite().mudar(por_segundo(16 * KIB));
    let tempos = Tempos { silencio: Duration::from_secs(1), ..tempos() };
    let comeco = Instant::now();

    let concluido = no_prazo(cena.baixar_com("/c37/arquivo.bin", &tempos, &controle)).await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(rota.pedidos(), 2, "a sonda e uma conexão que não cai");
    // 128 KiB a 16 KiB/s são 8 s: nem solto, nem segurando mais do que devia.
    let segundos = comeco.elapsed().as_secs_f32();
    assert!((5.0..12.0).contains(&segundos), "levou {segundos} s");
}

#[tokio::test]
async fn criterio_14_o_servidor_nunca_ve_conexoes_a_mais() {
    for (conexoes, esperado) in [(0, 1), (1, 1), (3, 3), (16, 16), (99, 16)] {
        let cena = Cena::nova();
        let caminho = format!("/c14/{conexoes}.bin");
        // Os cortes desencontram as conexões, e aí sobra trecho para dividir. O excedente faz cada uma
        // largar a resposta no meio e pedir o próximo trecho em seguida.
        let (origem, rota) = publicar(&caminho, 24 * MIB, |modo| {
            (modo.corta_em, modo.falhas, modo.taxa) = (Some(700 * KIB as u64), Some(9), Some(24 * MIB as u64));
            modo.entrega_a_mais = 4 * MIB as u64;
        });
        let pedido = Pedido { conexoes, ..cena.pedido(&SERVIDOR.url(&caminho)) };

        let concluido = baixar_pedido(&pedido).await.unwrap();

        sha_igual(&concluido.caminho, &origem);
        assert_eq!(rota.pico(), esperado, "configurado: {conexoes}");
    }
}

#[tokio::test]
async fn criterio_14_servidor_que_recusa_conexao_extra_segue_com_as_que_funcionam() {
    for status in [429, 503] {
        let cena = Cena::nova();
        let caminho = format!("/c14-teto/{status}.bin");
        let (origem, rota) = publicar(&caminho, 16 * MIB, |modo| {
            (modo.teto, modo.taxa) = (Some((3, status)), Some(4 * MIB as u64));
        });

        let concluido = cena.baixar(&caminho).await.unwrap();

        sha_igual(&concluido.caminho, &origem);
        assert_eq!(rota.pico(), 3);
        let recusas = rota.respostas(status);
        assert!((5..=20).contains(&recusas), "{recusas} recusas: as extras deviam sair, e não insistir");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn criterio_14_dividir_nao_perde_conexao_que_o_servidor_aceita() {
    let cena = Cena::nova();
    // O teto é o configurado: uma conexão a mais por um instante já seria recusada e dispensada. Uma
    // das oito fica muda, e as outras dividem o trecho dela até não valer mais a pena. A primeira falha
    // vai para a sonda, que com o excedente também passa de 64 KiB.
    let (origem, rota) = publicar("/c14-dividir/arquivo.bin", 64 * MIB, |modo| {
        (modo.pendura_em, modo.falhas) = (Some(64 * KIB as u64), Some(2));
        modo.teto = Some((8, 429));
        modo.entrega_a_mais = 4 * MIB as u64;
    });
    let pedido = cena.pedido(&SERVIDOR.url("/c14-dividir/arquivo.bin"));
    let tempos = Tempos { silencio: Duration::from_secs(2), ..tempos() };

    let concluido = no_prazo(baixar(&pedido, &tempos, &Controle::default())).await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert!(rota.pedidos() > 9, "nada foi dividido: {} pedidos", rota.pedidos());
    assert_eq!(rota.respostas(429), 0);
}

#[tokio::test]
async fn criterio_14_recusa_que_chega_antes_do_primeiro_206_nao_para_o_download() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c14-recusa-antes/arquivo.bin", 16 * MIB, |modo| {
        (modo.teto, modo.espere, modo.taxa) = (Some((3, 429)), Some(20), Some(4 * MIB as u64));
        modo.atraso = Duration::from_millis(50);
    });
    let comeco = Instant::now();

    let concluido = cena.baixar("/c14-recusa-antes/arquivo.bin").await.unwrap();

    let tempo = comeco.elapsed();
    println!("critério 14, recusa antes do 206: {tempo:?}");
    sha_igual(&concluido.caminho, &origem);
    assert!(tempo < Duration::from_secs(10), "esperou o Retry-After: {tempo:?}");
    assert_eq!(rota.pico(), 3);
    let recusas = rota.respostas(429);
    assert!((5..10).contains(&recusas), "{recusas} recusas: as 5 extras pediram antes da hora");
}

#[tokio::test]
async fn servidor_que_recusa_todas_por_um_instante_nao_deixa_o_download_com_uma_conexao() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/instante/arquivo.bin", 16 * MIB, |modo| modo.taxa = Some(4 * MIB as u64));
    let controle = Controle::default();
    let tempos = Tempos { espera_minima: Duration::from_millis(200), ..tempos() };
    let instante = async {
        while rota.pedidos() < 1 {
            sleep(Duration::from_millis(1)).await;
        }
        rota.mudar(|modo| modo.status = Some(503));
        while rota.respostas(503) < 8 {
            sleep(Duration::from_millis(1)).await;
        }
        rota.mudar(|modo| modo.status = None);
    };

    let download = cena.baixar_com("/instante/arquivo.bin", &tempos, &controle);
    let (concluido, ()) = no_prazo(async { tokio::join!(download, instante) }).await;

    sha_igual(&concluido.unwrap().caminho, &origem);
    assert!(rota.pico() > 4, "ficou com {} conexões", rota.pico());
}

#[tokio::test]
async fn criterio_17_nome_do_servidor_fica_na_pasta_e_a_categoria_escolhe_a_subpasta() {
    let minha = Categoria { nome: "Legendas".into(), extensoes: vec!["srt".into()], pasta: "legendas".into() };
    for (indice, (sugerido, esperado)) in [
        ("../../x", "_._.._x"),
        ("/etc/x", "_etc_x"),
        (r"C:\\x", "C__x"),
        ("CON", "_CON"),
        ("pacote.ZIP", "Compactados/pacote.ZIP"),
        ("../filme.srt", "legendas/_._filme.srt"),
    ]
    .into_iter()
    .enumerate()
    {
        let cena = Cena::nova();
        let caminho = format!("/c17/{indice}");
        let (origem, _) = publicar(&caminho, 2 * MIB, |modo| {
            modo.extras = vec![format!("Content-Disposition: attachment; filename=\"{sugerido}\"")];
        });
        let categorias = Categoria::padrao().into_iter().chain([minha.clone()]).collect();

        let pedido = Pedido { categorias, ..cena.pedido(&SERVIDOR.url(&caminho)) };
        let concluido = baixar_pedido(&pedido).await.unwrap();

        assert_eq!(concluido.caminho, cena.destino().join(esperado));
        sha_igual(&concluido.caminho, &origem);
        assert_eq!(cena.arquivos().len(), 1);
    }
}

#[cfg(feature = "tls")]
mod https {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::LazyLock;

    use puxa_falhas::{Servidor, gerar};

    use super::*;

    static HTTPS: LazyLock<(Servidor, String)> = LazyLock::new(Servidor::https_na_faixa);

    fn autoridade(cena: &Cena) -> Option<PathBuf> {
        let caminho = cena.raiz.path().join("ca.pem");
        fs::write(&caminho, &HTTPS.1).unwrap();
        Some(caminho)
    }

    #[tokio::test]
    async fn criterio_27_https_com_autoridade_de_teste() {
        let cena = Cena::nova();
        let conteudo = gerar(27, 4 * MIB);
        let rota = HTTPS.0.publicar("/c27/arquivo.bin", Modo { conteudo: Arc::clone(&conteudo), ..Modo::default() });
        let pedido = Pedido { ca: autoridade(&cena), ..cena.pedido(&HTTPS.0.url("/c27/arquivo.bin")) };

        let concluido = baixar_pedido(&pedido).await.unwrap();

        sha_igual(&concluido.caminho, &conteudo);
        assert!(rota.pico() > 1, "em trechos também com HTTPS");
    }

    #[tokio::test]
    async fn criterio_27_certificado_desconhecido_e_recusado_sem_insistir() {
        let cena = Cena::nova();
        let rota = HTTPS.0.publicar("/c27/recusado.bin", Modo::default());
        let pedido = cena.pedido(&HTTPS.0.url("/c27/recusado.bin"));

        // Com os prazos do produto, insistir levaria mais de um minuto.
        let comeco = Instant::now();
        let resultado = no_prazo(baixar(&pedido, &Tempos::default(), &Controle::default())).await;

        assert!(matches!(resultado, Err(Erro::Seguranca(_))), "{resultado:?}");
        assert!(comeco.elapsed() < Duration::from_secs(20));
        assert_eq!((rota.pedidos(), cena.arquivos()), (0, vec![]));
    }

    #[tokio::test]
    async fn autoridade_que_nao_serve_e_avisada_antes_de_usar_a_rede() {
        let cena = Cena::nova();
        let torto = cena.raiz.path().join("torto.pem");
        fs::write(&torto, "isto não é um certificado").unwrap();
        for ca in [torto, cena.raiz.path().join("nao-existe.pem")] {
            let pedido = Pedido { ca: Some(ca), ..cena.pedido(&HTTPS.0.url("/c27/arquivo.bin")) };

            let resultado = baixar_pedido(&pedido).await;

            assert!(matches!(resultado, Err(Erro::Autoridade(_))), "{resultado:?}");
        }
    }

    #[tokio::test]
    async fn criterio_28_redirecionamento_de_https_para_http_e_recusado() {
        let cena = Cena::nova();
        let (_, aberta) = publicar("/c28/aberto.bin", MIB, |_| {});
        let redireciona = vec![SERVIDOR.url("/c28/aberto.bin")];
        HTTPS.0.publicar("/c28/seguro.bin", Modo { redireciona, ..Modo::default() });
        let pedido = Pedido { ca: autoridade(&cena), ..cena.pedido(&HTTPS.0.url("/c28/seguro.bin")) };

        let resultado = baixar_pedido(&pedido).await;

        assert!(matches!(resultado, Err(Erro::Redirecionamento("de https para http"))), "{resultado:?}");
        assert_eq!((aberta.pedidos(), cena.arquivos()), (0, vec![]));
    }
}

#[tokio::test]
async fn criterio_28_dez_redirecionamentos_passam_e_onze_nao() {
    let (origem, _) = publicar("/c28/0.bin", MIB, |_| {});
    for passo in 1..=11 {
        let redireciona = vec![format!("/c28/{}.bin", passo - 1)];
        SERVIDOR.publicar(&format!("/c28/{passo}.bin"), Modo { redireciona, ..Modo::default() });
    }
    let (dez, onze) = (Cena::nova(), Cena::nova());

    sha_igual(&dez.baixar("/c28/10.bin").await.unwrap().caminho, &origem);
    let resultado = onze.baixar("/c28/11.bin").await;

    assert!(matches!(resultado, Err(Erro::Redirecionamento("mais de 10 seguidos"))), "{resultado:?}");
    assert!(onze.arquivos().is_empty());
}

#[tokio::test]
async fn criterio_28_redirecionamento_para_senha_ou_outro_esquema_nao_chega_ao_diario() {
    let (_, alvo) = publicar("/c28/alvo.bin", MIB, |_| {});
    let com_senha = SERVIDOR.url("/c28/alvo.bin").replace("http://", "http://ana:segredo@");
    for (caso, destino) in [("senha", com_senha), ("ftp", "ftp://127.0.0.1/x".to_owned())] {
        let cena = Cena::nova();
        let caminho = format!("/c28/para-{caso}.bin");
        SERVIDOR.publicar(&caminho, Modo { redireciona: vec![destino], ..Modo::default() });

        let resultado = cena.baixar(&caminho).await;

        assert!(matches!(resultado, Err(Erro::Redirecionamento(_))), "{caso}: {resultado:?}");
        assert!(!cena.diario().exists() && cena.arquivos().is_empty());
    }
    assert_eq!(alvo.pedidos(), 0);
}

#[tokio::test]
async fn criterio_29a_tamanho_diferente_do_que_o_navegador_viu() {
    let tamanho = 2 * MIB as u64;
    type Mudanca = fn(&mut Modo);
    let casos: [(&str, Mudanca, u64); 4] = [
        ("trechos", |_| {}, tamanho + 1),
        ("unico", |modo| modo.ignora_range = true, tamanho - 1),
        ("sem-tamanho", |modo| modo.corpo = Corpo::Chunked, tamanho),
        ("pagina", |modo| *modo = Modo { extras: vec![], ..Modo::pagina() }, tamanho),
    ];
    for (caso, mudanca, esperado) in casos {
        let cena = Cena::nova();
        let caminho = format!("/c29a/{caso}.bin");
        publicar(&caminho, tamanho as usize, mudanca);
        let pedido = Pedido { tamanho_esperado: Some(esperado), ..cena.pedido(&SERVIDOR.url(&caminho)) };

        let resultado = baixar_pedido(&pedido).await;

        assert!(matches!(resultado, Err(Erro::TamanhoDiferente { .. })), "{caso}: {resultado:?}");
        assert!(cena.arquivos().is_empty());
    }
    let cena = Cena::nova();
    let (origem, _) = publicar("/c29a/igual.bin", tamanho as usize, |_| {});
    let pedido = Pedido { tamanho_esperado: Some(tamanho), ..cena.pedido(&SERVIDOR.url("/c29a/igual.bin")) };
    sha_igual(&baixar_pedido(&pedido).await.unwrap().caminho, &origem);
}

#[tokio::test]
async fn criterio_29b_pagina_no_lugar_do_arquivo() {
    for nome in ["disco.iso", "baixar"] {
        let cena = Cena::nova();
        let caminho = format!("/c29b/{nome}");
        SERVIDOR.publicar(&caminho, Modo::pagina());

        let resultado = cena.baixar(&caminho).await;

        assert!(matches!(resultado, Err(Erro::Pagina)), "{resultado:?}");
        assert!(cena.arquivos().is_empty() && !cena.diario().exists());
    }
    let cena = Cena::nova();
    SERVIDOR.publicar("/c29b/index.html", Modo::pagina());
    assert_eq!(cena.baixar("/c29b/index.html").await.unwrap().caminho, cena.destino().join("index.html"));
}

/// A sessão venceu entre uma vez e outra. A página não prova que o arquivo mudou.
#[tokio::test]
async fn pagina_na_retomada_ou_no_meio_nao_joga_fora_o_progresso() {
    let cena = Cena::nova();
    let com_taxa = |modo: &mut Modo| modo.taxa = Some(MIB as u64);
    let (origem, rota) = publicar("/venceu/disco.iso", 4 * MIB, com_taxa);
    let arquivo = Modo { conteudo: Arc::clone(&origem), taxa: Some(MIB as u64), ..Modo::default() };

    cena.baixar_ate("/venceu/disco.iso", MIB).await;
    rota.mudar(|modo| *modo = Modo::pagina());
    let na_retomada = cena.baixar("/venceu/disco.iso").await;

    // Aqui a sonda e os trechos passam, caem, e só os pedidos seguintes recebem a página.
    rota.mudar(|modo| *modo = Modo { corta_em: Some(64 * KIB as u64), ..arquivo.clone() });
    let controle = Controle::default();
    let tempos = tempos();
    let trocar = async {
        ate_baixar(&controle, 3 * MIB / 2).await;
        rota.mudar(|modo| *modo = Modo::pagina());
    };
    let download = cena.baixar_com("/venceu/disco.iso", &tempos, &controle);
    let (no_meio, ()) = no_prazo(async { tokio::join!(download, trocar) }).await;

    rota.mudar(|modo| *modo = arquivo);
    let antes = rota.bytes();
    let concluido = cena.baixar("/venceu/disco.iso").await.unwrap();

    assert!(matches!((&na_retomada, &no_meio), (Err(Erro::Pagina), Err(Erro::Pagina))), "{na_retomada:?} {no_meio:?}");
    sha_igual(&concluido.caminho, &origem);
    assert_eq!(concluido.avisos, []);
    let baixados = rota.bytes() - antes;
    assert!(baixados < 3 * MIB as u64, "baixou de novo o que já tinha: {baixados} bytes");
}

#[tokio::test]
async fn pagina_no_reinicio_do_fluxo_unico_nao_vira_o_arquivo() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/venceu/unico.iso", 2 * MIB, |modo| {
        (modo.ignora_range, modo.corta_em, modo.taxa) = (true, Some(300 * KIB as u64), Some(MIB as u64));
    });
    let trocar = async {
        while rota.pedidos() < 1 {
            sleep(Duration::from_millis(1)).await;
        }
        rota.mudar(|modo| *modo = Modo::pagina());
    };

    let (resultado, ()) = tokio::join!(cena.baixar("/venceu/unico.iso"), trocar);

    assert!(matches!(resultado, Err(Erro::Pagina)), "{resultado:?}");
    assert_eq!(cena.arquivos(), ["unico.iso.puxa"]);
}

#[tokio::test]
async fn criterio_40_compressao_que_ninguem_pediu() {
    let gzip = |modo: &mut Modo| modo.extras = vec!["Content-Encoding: gzip".to_owned()];
    for nome in ["dados.tar.gz", "dados.tgz"] {
        let cena = Cena::nova();
        let caminho = format!("/c40/{nome}");
        let (origem, _) = publicar(&caminho, 2 * MIB, gzip);
        sha_igual(&cena.baixar(&caminho).await.unwrap().caminho, &origem);
    }
    for ignora_range in [false, true] {
        let cena = Cena::nova();
        publicar("/c40/disco.iso", 2 * MIB, |modo| {
            gzip(modo);
            modo.ignora_range = ignora_range;
        });

        let resultado = cena.baixar("/c40/disco.iso").await;

        assert!(matches!(&resultado, Err(Erro::Comprimido(como)) if como == "gzip"), "{resultado:?}");
        assert!(cena.arquivos().is_empty());
    }
}
