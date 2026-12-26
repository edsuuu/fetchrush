//! Trinta sementes que misturam as falhas do servidor. Cada uma termina no arquivo inteiro, com o
//! SHA de uma das versões que o servidor teve, ou em erro limpo dentro do prazo.

mod common;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use fetchrush_engine::{Control, Error, Request, Timings, Warning};
use fetchrush_faults::{Body, Lottery, Mode, Route, Swap, generate, sha256};
use futures_util::stream::{self, StreamExt};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Size {
    Reported,
    Chunked,
    UntilClose,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    Cut,
    Hang,
    Mute,
}

type Content = Arc<[u8]>;

/// O que uma semente sorteou.
#[derive(Debug)]
struct Case {
    seed: u64,
    bytes: usize,
    connections: usize,
    size: Size,
    fault: Fault,
    /// A falha estraga todas as respostas, e não só as primeiras.
    permanent: bool,
    after: u64,
    times: u64,
    /// Bytes da versão nova e se o servidor honra `If-Range`.
    swap: Option<(usize, bool)>,
    mirrors: bool,
    rate: Option<u64>,
    cap: Option<(usize, u16)>,
}

impl Case {
    fn draw_random(seed: u64) -> Self {
        let mut lottery = Lottery(seed);
        let mut until = |cap: u64| lottery.next_u64() % cap;
        let bytes = 2 * MIB + until(2 * MIB as u64) as usize;
        // A cada cinco sementes, o caso mais perigoso sem depender do sorteio: o arquivo muda sem
        // mudar de tamanho, e o servidor ignora `If-Range`. Só o validador denuncia.
        let danger = seed.is_multiple_of(5);
        let size = match until(10) {
            _ if danger => Size::Reported,
            0..=2 | 5 => Size::Chunked,
            3 | 4 => Size::UntilClose,
            _ => Size::Reported,
        };
        let mut fault = [Fault::None, Fault::Cut, Fault::Hang, Fault::Mute][until(4) as usize];
        // Sem tamanho e sem chunked, a conexão fechada é o fim do arquivo: limite declarado em
        // `docs/goal.md`, e não falha que o Fetchrush possa notar.
        if size == Size::UntilClose && fault == Fault::Cut {
            fault = Fault::None;
        }
        let random_swap = (until(3) == 0).then(|| (bytes / 2 + until(bytes as u64) as usize, until(2) == 0));
        let swap = if danger { Some((bytes, false)) } else { random_swap };
        // Sem corte, tudo é pedido antes de o arquivo mudar, e a troca não testaria nada.
        if swap.is_some() && fault == Fault::None && size != Size::UntilClose {
            fault = Fault::Cut;
        }
        let mut permanent = fault != Fault::None && until(3) == 0 && !danger;
        let rate = (until(3) == 0).then(|| (4 + until(5)) * MIB as u64);
        let cap = (until(3) == 0).then(|| (1 + until(3) as usize, [429, 503][until(2) as usize]));
        // Com poucas conexões, cada pendura custa um silêncio em fila: a semente levaria minutos.
        permanent &= !(fault == Fault::Hang && cap.is_some());
        Self {
            seed,
            bytes,
            connections: 2 + until(7) as usize,
            size,
            fault,
            permanent,
            after: (bytes / 4) as u64 + until(bytes as u64 / 4),
            times: 1 + until(3),
            swap,
            mirrors: until(3) == 0,
            rate,
            cap,
        }
    }

    /// Nenhum servidor assim entrega o arquivo: o certo é desistir com o motivo.
    fn dead_end(&self) -> bool {
        let single_stream = self.size != Size::Reported;
        self.permanent && (self.fault == Fault::Mute || (single_stream && self.fault != Fault::None))
    }

    fn timings(&self) -> Timings {
        // Onde o erro é certo, um silêncio curto só o adianta. Nos outros, folga para a máquina cheia.
        let silence = if self.dead_end() { 200 } else { 1000 };
        Timings {
            silence: Duration::from_millis(silence),
            min_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(500),
            ..timings()
        }
    }

    /// Publica as rotas e devolve o endereço a pedir e o conteúdo de cada versão.
    fn publish(&self) -> (String, Content, Option<Content>) {
        let source = generate(self.seed, self.bytes);
        let new = self.swap.map(|(bytes, _)| generate(1000 + self.seed, bytes));
        let cut_at = (128 * KIB + (self.after as usize % (384 * KIB))) as u64;
        let publish = |path: String, etag: &str| -> Arc<Route> {
            let mode = Mode {
                content: Arc::clone(&source),
                etag: Some(format!("\"{etag}\"")),
                body: match self.size {
                    Size::Reported => Body::WithSize,
                    Size::Chunked => Body::Chunked,
                    Size::UntilClose => Body::UntilClose,
                },
                cut_at: (self.fault == Fault::Cut).then_some(cut_at),
                hang_at: (self.fault == Fault::Hang).then_some(cut_at),
                mute: self.fault == Fault::Mute,
                failures: (!self.permanent).then_some(self.times),
                honor_if_range: self.swap.is_none_or(|(_, honors)| honors),
                swap: new.as_ref().map(|content| Swap {
                    after: self.after,
                    content: Arc::clone(content),
                    etag: Some(format!("\"{etag}-new\"")),
                }),
                rate: self.rate,
                cap: self.cap,
                ..Mode::default()
            };
            SERVER.publish(&path, mode)
        };
        let root = format!("/chaos/{}", self.seed);
        let path = format!("{root}/file.bin");
        if self.mirrors {
            let destinations = ["a", "b"].map(|mirror| format!("{root}/{mirror}/file.bin"));
            publish(destinations[0].clone(), "a");
            publish(destinations[1].clone(), "b");
            SERVER.publish(&path, Mode { redirects: destinations.into(), ..Mode::default() });
        } else {
            publish(path.clone(), "v1");
        }
        (path, source, new)
    }

    /// Roda a semente e diz se o que chegou foi a versão nova.
    async fn run(&self) -> bool {
        let scene = Scene::new();
        let (path, source, new) = self.publish();
        let request = Request { connections: self.connections, ..scene.request(&SERVER.url(&path)) };

        let result = within_deadline(fetchrush_engine::download(&request, &self.timings(), &Control::default())).await;

        if self.dead_end() {
            let error = result.expect_err(&format!("devia desistir: {self:?}"));
            assert!(matches!(error, Error::Silence(_) | Error::Interrupted), "{error:?} em {self:?}");
            assert!(scene.files().iter().all(|name| name.ends_with(".fetchrush")), "{self:?}");
            return false;
        }
        let completed = result.unwrap_or_else(|error| panic!("{error} em {self:?}"));
        assert_eq!(scene.files(), ["file.bin"], "{self:?}");
        let arrived = fs::read(&completed.path).unwrap();
        let is_new_version = new.as_ref().is_some_and(|new| sha256(&arrived) == sha256(new));
        assert!(is_new_version || sha256(&arrived) == sha256(&source), "arquivo misturado ou incompleto: {self:?}");
        assert_eq!(completed.size, arrived.len() as u64, "{self:?}");

        let warned = completed.warnings.contains(&Warning::FileChanged);
        if self.swap.is_none() {
            assert!(!warned, "juntou respostas de versões diferentes: {self:?}");
        } else if self.size == Size::Reported && !self.mirrors {
            assert_eq!(is_new_version, warned, "a versão entregue não bate com o aviso: {self:?}");
        }
        is_new_version
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "lento, cerca de 13 s: a suíte rápida do projeto fica perto de 1 min sem ele"]
async fn thirty_seeds_end_in_a_whole_file_or_a_clean_error() {
    let cases: Vec<_> = (0..30).map(Case::draw_random).collect();
    // Sem isto, uma mudança no sorteio tiraria uma falha do teste sem ninguém notar.
    let with = |matches: fn(&Case) -> bool| cases.iter().filter(|case| matches(case)).count();
    let coverage = [
        ("cut", with(|case| case.fault == Fault::Cut)),
        ("conexão muda", with(|case| matches!(case.fault, Fault::Hang | Fault::Mute))),
        ("troca de versão", with(|case| case.swap.is_some())),
        ("mirrors", with(|case| case.mirrors)),
        ("sem tamanho, chunked", with(|case| case.size == Size::Chunked)),
        ("sem tamanho, até fechar", with(|case| case.size == Size::UntilClose)),
        ("rate", with(|case| case.rate.is_some())),
        ("teto de conexões", with(|case| case.cap.is_some() && case.size == Size::Reported)),
        ("sem saída", with(Case::dead_end)),
    ];
    assert!(coverage.iter().all(|(_, times)| *times >= 4), "{coverage:?}");

    let on_the_new_version: Vec<bool> = stream::iter(&cases).map(Case::run).buffer_unordered(12).collect().await;

    let on_the_new_version = on_the_new_version.into_iter().filter(|new| *new).count();
    assert!(
        on_the_new_version >= 3,
        "só {on_the_new_version} sementes chegaram à versão nova: a troca quase não foi exercida"
    );
}
