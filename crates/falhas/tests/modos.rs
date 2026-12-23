//! Confere pelo socket, sem cliente HTTP no meio, que cada modo falha do jeito prometido.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use puxa_falhas::{ContentRange, Corpo, Modo, Servidor, Troca, gerar};

static SERVIDOR: LazyLock<Servidor> = LazyLock::new(Servidor::na_faixa);

struct Resposta {
    status: u16,
    cabecalhos: String,
    corpo: Vec<u8>,
    fechou: bool,
}

impl Resposta {
    fn tem(&self, linha: &str) -> bool {
        self.cabecalhos.lines().any(|cabecalho| cabecalho == linha)
    }
}

fn pedir(caminho: &str, cabecalhos: &[&str]) -> Resposta {
    let mut conexao = TcpStream::connect(("127.0.0.1", SERVIDOR.porta())).unwrap();
    conexao.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let extras: String = cabecalhos.iter().map(|linha| format!("{linha}\r\n")).collect();
    write!(conexao, "GET {caminho} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extras}\r\n").unwrap();

    let mut tudo = Vec::new();
    let fechou = match conexao.read_to_end(&mut tudo) {
        Ok(_) => true,
        Err(erro) if matches!(erro.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => false,
        Err(erro) => panic!("{erro}"),
    };
    let fim = tudo.windows(4).position(|janela| janela == b"\r\n\r\n").unwrap_or(tudo.len());
    let cabecalhos = String::from_utf8(tudo[..fim].to_vec()).unwrap();
    let status = cabecalhos.split(' ').nth(1).map_or(0, |status| status.parse().unwrap());
    Resposta { status, cabecalhos, corpo: tudo.get(fim + 4..).unwrap_or_default().to_vec(), fechou }
}

fn arquivo(tamanho: usize) -> Modo {
    Modo { conteudo: gerar(7, tamanho), ..Modo::default() }
}

#[test]
fn entrega_o_intervalo_pedido() {
    let modo = arquivo(1000);
    let rota = SERVIDOR.publicar("/intervalo", modo.clone());

    let trecho = pedir("/intervalo", &["Range: bytes=100-199"]);
    let inteiro = pedir("/intervalo", &[]);

    assert_eq!(trecho.status, 206);
    assert!(trecho.tem("Content-Range: bytes 100-199/1000") && trecho.tem("Content-Length: 100"));
    assert_eq!(trecho.corpo, &modo.conteudo[100..200]);
    assert_eq!((inteiro.status, inteiro.corpo.len()), (200, 1000));
    assert_eq!(rota.intervalos(), [(100, 199)]);
    assert_eq!((rota.pedidos(), rota.reinicios()), (2, 0));
}

#[test]
fn arquivo_de_zero_byte_recusa_intervalo_com_416() {
    SERVIDOR.publicar("/zero", arquivo(0));

    assert_eq!(pedir("/zero", &["Range: bytes=0-0"]).status, 416);
    let inteiro = pedir("/zero", &[]);
    assert!(inteiro.status == 200 && inteiro.tem("Content-Length: 0"));
}

#[test]
fn corta_e_pendura_param_no_mesmo_byte_mas_so_o_corte_fecha() {
    let cortado = SERVIDOR.publicar("/corta", Modo { corta_em: Some(300), falhas: Some(1), ..arquivo(1000) });
    SERVIDOR.publicar("/pendura", Modo { pendura_em: Some(300), ..arquivo(1000) });
    SERVIDOR.publicar("/cala", Modo { cala: true, ..arquivo(1000) });

    let corte = pedir("/corta", &[]);
    let depois = pedir("/corta", &[]);
    let mudo = pedir("/pendura", &[]);
    let calado = pedir("/cala", &[]);

    assert!(corte.corpo.len() == 300 && corte.fechou && corte.tem("Content-Length: 1000"));
    assert_eq!(depois.corpo.len(), 1000, "só a primeira resposta devia falhar");
    assert_eq!(cortado.reinicios(), 1);
    assert!(mudo.corpo.len() == 300 && !mudo.fechou);
    assert!(calado.status == 0 && !calado.fechou);
}

#[test]
fn combina_ignorar_range_com_anunciar_a_mais() {
    SERVIDOR.publicar("/mente", Modo { ignora_range: true, anuncia_a_mais: 50, ..arquivo(1000) });
    SERVIDOR.publicar("/mente-trecho", Modo { anuncia_a_mais: 50, ..arquivo(1000) });

    let inteiro = pedir("/mente", &["Range: bytes=0-0"]);
    let trecho = pedir("/mente-trecho", &["Range: bytes=900-1049"]);

    assert!(inteiro.status == 200 && inteiro.tem("Content-Length: 1050") && inteiro.corpo.len() == 1000);
    assert!(trecho.tem("Content-Range: bytes 900-1049/1050") && trecho.corpo.len() == 100);
}

#[test]
fn troca_de_versao_depois_dos_bytes_combinados() {
    let troca = |conteudo| Some(Troca { depois_de: 100, conteudo, etag: Some("\"v2\"".into()) });
    let nova = gerar(8, 1200);
    let honra = SERVIDOR.publicar("/troca", Modo { troca: troca(nova.clone()), ..arquivo(1000) });
    let ignora = Modo { honra_if_range: false, troca: troca(nova.clone()), ..arquivo(1000) };
    SERVIDOR.publicar("/troca-ignora", ignora);
    let pedido = ["Range: bytes=0-99", "If-Range: \"v1\""];

    let antes = pedir("/troca", &pedido);
    let depois = pedir("/troca", &pedido);
    pedir("/troca-ignora", &pedido);
    let ignorado = pedir("/troca-ignora", &pedido);

    assert!(antes.status == 206 && antes.tem("ETag: \"v1\""));
    assert!(depois.status == 200 && depois.tem("ETag: \"v2\"") && depois.corpo == nova[..]);
    assert_eq!(honra.pedidos_depois_da_troca(), 1);
    assert_eq!(honra.if_ranges(), vec![Some("\"v1\"".to_owned()); 2]);
    assert!(ignorado.status == 206 && ignorado.tem("ETag: \"v2\"") && ignorado.corpo == nova[..100]);
}

#[test]
fn content_range_errado_poupa_a_sonda() {
    let com = |content_range| Modo { content_range, ..arquivo(1000) };
    SERVIDOR.publicar("/inicio", com(ContentRange::InicioErrado));
    SERVIDOR.publicar("/total", com(ContentRange::TotalErrado));
    SERVIDOR.publicar("/asterisco", com(ContentRange::SemTotal));

    assert!(pedir("/inicio", &["Range: bytes=0-0"]).tem("Content-Range: bytes 0-0/1000"));
    assert!(pedir("/inicio", &["Range: bytes=10-19"]).tem("Content-Range: bytes 11-20/1000"));
    assert!(pedir("/inicio", &["Range: bytes=990-999"]).tem("Content-Range: bytes 991-999/1000"));
    assert!(pedir("/total", &["Range: bytes=10-19"]).tem("Content-Range: bytes 10-19/1001"));
    assert!(pedir("/asterisco", &["Range: bytes=0-0"]).tem("Content-Range: bytes 0-0/*"));
}

#[test]
fn entrega_lixo_alem_do_trecho() {
    let modo = arquivo(1000);
    SERVIDOR.publicar("/a-mais", Modo { entrega_a_mais: 30, ..modo.clone() });

    let resposta = pedir("/a-mais", &["Range: bytes=0-99"]);

    assert!(resposta.tem("Content-Range: bytes 0-99/1000") && resposta.tem("Content-Length: 130"));
    assert_eq!(resposta.corpo[..100], modo.conteudo[..100]);
    assert_eq!(resposta.corpo[100..], [0xEE; 30]);
}

#[test]
fn corpo_sem_tamanho_termina_pelo_bloco_final_ou_pelo_fechamento() {
    SERVIDOR.publicar("/chunked", Modo { corpo: Corpo::Chunked, ..arquivo(1000) });
    SERVIDOR.publicar("/chunked-corte", Modo { corpo: Corpo::Chunked, corta_em: Some(300), ..arquivo(1000) });
    SERVIDOR.publicar("/fecha", Modo { corpo: Corpo::AteFechar, ..arquivo(1000) });

    let inteiro = pedir("/chunked", &[]);
    let cortado = pedir("/chunked-corte", &[]);
    let fechado = pedir("/fecha", &[]);

    assert!(inteiro.tem("Transfer-Encoding: chunked") && inteiro.corpo.ends_with(b"0\r\n\r\n"));
    assert!(cortado.fechou && !cortado.corpo.ends_with(b"0\r\n\r\n"));
    assert!(!fechado.cabecalhos.contains("Content-Length") && fechado.corpo.len() == 1000);
}

#[test]
fn redirecionador_alterna_os_destinos() {
    let destinos = vec!["/espelho-a".to_owned(), "/espelho-b".to_owned()];
    SERVIDOR.publicar("/espelhos", Modo { redireciona: destinos, ..Modo::default() });

    let vistos: Vec<bool> = (0..3).map(|_| pedir("/espelhos", &[]).tem("Location: /espelho-a")).collect();

    assert_eq!(vistos, [true, false, true]);
}

#[test]
fn teto_recusa_a_conexao_extra_e_a_taxa_segura_o_envio() {
    let modo = Modo { teto: Some((1, 429)), espere: Some(20), taxa: Some(200 * 1024), ..arquivo(100 * 1024) };
    let rota = SERVIDOR.publicar("/teto", modo);
    let inicio = Instant::now();

    let lenta = std::thread::spawn(|| pedir("/teto", &[]));
    while rota.pedidos() == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let recusada = pedir("/teto", &[]);

    assert_eq!(lenta.join().unwrap().corpo.len(), 100 * 1024);
    assert!(inicio.elapsed() >= Duration::from_millis(400));
    assert_eq!(recusada.status, 429);
    assert!(recusada.tem("Retry-After: 20"));
    assert_eq!(rota.pico(), 1, "a conexão recusada não conta como atendida");
}

#[test]
fn atraso_segura_o_206_e_nao_a_recusa() {
    let atraso = Duration::from_millis(300);
    let rota = SERVIDOR.publicar("/atraso", Modo { atraso, ..arquivo(10) });
    let medir = || {
        let inicio = Instant::now();
        (pedir("/atraso", &["Range: bytes=0-4"]).status, inicio.elapsed() >= atraso)
    };

    assert_eq!(medir(), (206, true));
    rota.mudar(|modo| modo.status = Some(429));
    assert_eq!(medir(), (429, false));
}

#[test]
fn modo_muda_com_o_servidor_no_ar() {
    let rota = SERVIDOR.publicar("/muda", arquivo(10));

    rota.mudar(|modo| modo.status = Some(404));

    assert_eq!(pedir("/muda", &[]).status, 404);
}

#[test]
fn gerar_repete_o_conteudo_da_mesma_semente() {
    assert_eq!(gerar(1, 1003), gerar(1, 1003));
    assert_ne!(gerar(1, 1003), gerar(2, 1003));
    assert_eq!(puxa_falhas::sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let _: Arc<[u8]> = gerar(1, 0);
}

/// A sonda larga a conexão ao ler o cabeçalho e abre a próxima. Não são duas ao mesmo tempo, mas o
/// servidor contava assim quando dormia depois do último byte para manter a taxa.
#[test]
fn pedidos_em_sequencia_nao_contam_como_simultaneos() {
    let em_sequencia = |rota: usize| {
        let caminho = format!("/sequencia-{rota}");
        let rota = SERVIDOR.publicar(&caminho, Modo { taxa: Some(1024 * 1024), ..arquivo(1) });
        for _ in 0..200 {
            let mut conexao = TcpStream::connect(("127.0.0.1", SERVIDOR.porta())).unwrap();
            write!(conexao, "GET {caminho} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut resposta = BufReader::new(conexao);
            let mut linha = String::new();
            while linha != "\r\n" {
                linha.clear();
                resposta.read_line(&mut linha).unwrap();
            }
        }
        rota.pico()
    };

    let picos: Vec<_> = std::thread::scope(|escopo| {
        let sequencias: Vec<_> = (0..16).map(|rota| escopo.spawn(move || em_sequencia(rota))).collect();
        sequencias.into_iter().map(|sequencia| sequencia.join().unwrap()).collect()
    });

    assert_eq!(picos, [1; 16]);
}

#[test]
fn pagina_no_lugar_do_arquivo_ignora_o_intervalo() {
    SERVIDOR.publicar("/pagina.iso", Modo::pagina());

    let resposta = pedir("/pagina.iso", &["Range: bytes=0-0"]);

    assert!(resposta.status == 200 && resposta.tem("Content-Type: text/html; charset=utf-8"));
    assert!(resposta.corpo.starts_with(b"<!doctype html>"));
}

#[test]
fn exige_cookie_e_manda_codificacao_que_ninguem_pediu() {
    let extras = vec!["Content-Encoding: gzip".to_owned()];
    let rota = SERVIDOR.publicar("/sessao", Modo { exige_cookie: true, extras, ..arquivo(1000) });

    let sem = pedir("/sessao", &["Accept-Encoding: identity"]);
    let com = pedir("/sessao", &["Accept-Encoding: identity", "Cookie: sessao=1", "Range: bytes=0-9"]);

    assert!(sem.status == 403 && sem.corpo.is_empty());
    assert!(com.status == 206 && com.tem("Content-Encoding: gzip") && com.corpo.len() == 10);
    assert_eq!((rota.respostas(403), rota.respostas(206)), (1, 1));
}
