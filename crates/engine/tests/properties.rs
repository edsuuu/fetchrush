//! As regras contra arquivo corrompido (`docs/architecture.md`) com pausas, trocas, intrusos e
//! concorrência em pontos sorteados. Aqui entra o que um caso fixo não pega; `cargo xtask rules` tira
//! cada regra do código e confere que algum teste reclama.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use common::*;
use fetchrush_engine::journal::{Journal, Phase};
use fetchrush_engine::{Control, Error, Request, Service, Span, Timings, Url, Warning, download};
use fetchrush_faults::{Lottery, Mode, Route, generate};
use futures_util::future::join_all;
use tokio::time::sleep;

fn segments_in_journal(scene: &Scene) -> Vec<Span> {
    let journal = Journal::read(&scene.journal()).unwrap().expect("há um diário");
    let Phase::DownloadingSegments { segments, .. } = journal.phase else { panic!("o download é em trechos") };
    segments
}

async fn pause_and_check(seed: u64) {
    let mut lottery = Lottery(seed);
    let scene = Scene::new();
    let path = format!("/i1/{seed}.bin");
    let size = 6 * MIB + lottery.next_u64() as usize % MIB;
    let (source, route) = publish(&path, size, |mode| mode.rate = Some(MIB as u64 / 2));
    let partial = scene.destination().join(format!("{seed}.bin.fetchrush"));
    let mut promised = 0;

    for _ in 0..3 {
        let step = MIB / 8 + lottery.next_u64() as usize % MIB;
        // Com o disco lento, a pausa anterior pode ter guardado tudo o que o servidor entrega.
        scene.download_until(&route, &path, (promised + step).min(size - HELD)).await;
        let disk = fs::read(&partial).unwrap();
        let segments = segments_in_journal(&scene);
        for Span { start, position, .. } in &segments {
            let span = *start as usize..*position as usize;
            assert!(disk[span.clone()] == source[span], "semente {seed}: o diário promete demais");
        }
        let now: u64 = segments.iter().map(|segment| segment.position - segment.start).sum();
        assert!(now as usize >= promised, "semente {seed}: a pausa perdeu progresso");
        promised = now as usize;
    }
    let saved = segments_in_journal(&scene);
    let before = route.ranges().len();
    same_sha(&scene.download(&path).await.unwrap().path, &source);
    for (start, end) in route.ranges().split_off(before).into_iter().filter(|request| *request != (0, 0)) {
        let repeated = saved.iter().any(|segment| start < segment.position && end >= segment.start);
        assert!(!repeated, "semente {seed}: pediu {start}-{end} de novo");
    }
}

/// I1 com interrupção: depois de cada pausa, o diário só promete o que está no arquivo, nunca
/// promete menos que antes e a retomada não pede de novo o que ele prometeu.
#[tokio::test]
async fn rule_i1_pauses_at_random_points() {
    join_all((0..4).map(pause_and_check)).await;
}

/// I2: sem validador forte não há trecho; com ele, todo pedido de trecho leva `If-Range`.
#[tokio::test]
async fn rule_i2_segments_only_with_a_strong_validator_and_every_request_carries_if_range() {
    for seed in 0..6 {
        let scene = Scene::new();
        let path = format!("/i2/{seed}.bin");
        let is_strong = seed % 2 == 0;
        let (source, route) = publish(&path, 3 * MIB + seed, |mode| {
            mode.etag = Some(if is_strong { "\"v1\"" } else { "W/\"v1\"" }.to_owned());
            (mode.cut_at, mode.failures) = (Some(300 * KIB as u64), Some(3));
        });

        same_sha(&scene.download(&path).await.unwrap().path, &source);

        let mut if_ranges = route.if_ranges();
        assert_eq!(if_ranges.remove(0), None, "a sonda ainda não conhece o validador");
        if is_strong {
            assert!(if_ranges.len() >= 3, "{if_ranges:?}");
            assert!(if_ranges.iter().all(|sent| sent.as_deref() == Some("\"v1\"")), "{if_ranges:?}");
        } else {
            assert_eq!(route.ranges(), [(0, 0)], "semente {seed}: trecho sem validador forte");
        }
    }
}

/// I4 e I10 com concorrência: vários downloads do mesmo nome na mesma pasta, e outro programa
/// criando esses nomes em momentos sorteados. Ninguém sobrescreve ninguém.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rule_i4_same_name_at_the_same_time_with_an_intruder() {
    for seed in 0..3 {
        let scene = Scene::new();
        let downloads: Vec<_> = (0..5)
            .map(|number| {
                let path = format!("/i4/{seed}/{number}/disk.img");
                let (source, _) = publish(&path, MIB + number * 70_001, |mode| mode.rate = Some(4 * MIB as u64));
                let url = Url::parse(&SERVER.url(&path)).unwrap();
                let journal = scene.root.path().join(format!("data/journals/{number}.json"));
                (Request::new(url, scene.destination(), journal), source)
            })
            .collect();
        let is_over = Arc::new(AtomicBool::new(false));
        let intruder = thread::spawn({
            let (destination, is_over) = (scene.destination(), Arc::clone(&is_over));
            move || {
                let mut lottery = Lottery(seed);
                let mut created_names = Vec::new();
                while !is_over.load(Ordering::SeqCst) {
                    let name = match lottery.next_u64() % 10 {
                        0 => "disk.img".to_owned(),
                        number => format!("disk ({number}).img"),
                    };
                    let created = fs::File::create_new(destination.join(&name));
                    if let Ok(mut file) = created {
                        file.write_all(b"de outro programa").unwrap();
                        created_names.push(name);
                    }
                    thread::sleep(Duration::from_millis(20 + lottery.next_u64() % 80));
                }
                created_names
            }
        });

        let timings = timings();
        let ends = join_all(downloads.iter().map(|(request, _)| async {
            within_deadline(download(request, &timings, &Control::default())).await.unwrap()
        }))
        .await;
        is_over.store(true, Ordering::SeqCst);
        let created_names = intruder.join().unwrap();

        assert!(!created_names.is_empty(), "o intruso precisa ter criado alguma coisa");
        for (end, (_, source)) in ends.iter().zip(&downloads) {
            same_sha(&end.path, source);
        }
        let paths: BTreeSet<_> = ends.iter().map(|end| &end.path).collect();
        assert_eq!(paths.len(), downloads.len(), "semente {seed}: dois downloads no mesmo nome");
        for name in &created_names {
            let content = fs::read(scene.destination().join(name)).unwrap();
            assert_eq!(content, b"de outro programa", "semente {seed}: {name} foi sobrescrito");
        }
        assert_eq!(scene.files().len(), downloads.len() + created_names.len(), "semente {seed}: sobrou `.fetchrush`");
    }
}

async fn change_while_paused(seed: u64) {
    let mut lottery = Lottery(seed);
    let scene = Scene::new();
    let path = format!("/i5/{seed}.bin");
    let (_, route) = publish(&path, 4 * MIB, |mode| mode.rate = Some(MIB as u64 / 2));
    let size = [4, 5, 3][seed as usize % 3] * MIB;
    let new = generate(100 + seed, size);

    scene.download_until(&route, &path, MIB / 4 + lottery.next_u64() as usize % (2 * MIB)).await;
    route.change(|mode| {
        (mode.content, mode.etag) = (Arc::clone(&new), Some("\"v2\"".into()));
        mode.honor_if_range = seed < 3;
        mode.rate = None;
    });
    let completed = scene.download(&path).await.unwrap();

    same_sha(&completed.path, &new);
    assert_eq!(completed.warnings, [Warning::FileChanged], "semente {seed}");
    assert_eq!(scene.files(), [format!("{seed}.bin")]);
}

/// I5: o arquivo muda com o download parado. Com ou sem `If-Range` honrado, maior, menor ou do
/// mesmo tamanho (o total não denuncia), o que chega é a versão nova inteira.
#[tokio::test]
async fn rule_i5_file_that_changes_while_paused_is_never_patched() {
    join_all((0..6).map(change_while_paused)).await;
}

/// I6 com concorrência: oito tentam tomar a mesma pasta de dados ao mesmo tempo, e só um consegue.
#[test]
fn rule_i6_one_instance_per_data_folder() {
    for _ in 0..10 {
        let data = tempfile::Builder::new().prefix("fetchrush-").tempdir().unwrap();

        let attempts: Vec<_> = thread::scope(|scope| {
            let open = || Service::open(data.path(), Timings::default());
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(open)).collect();
            threads.into_iter().map(|one| one.join().unwrap()).collect()
        });

        // Os que abriram continuam vivos em `attempts` enquanto se conta.
        let unfinished = attempts.iter().filter(|one| one.is_ok()).count();
        let taken = attempts.iter().filter(|one| matches!(one, Err(Error::Busy))).count();
        assert_eq!((unfinished, taken), (1, 7));
    }
}

/// I8 (e I2): com espelhos, cortes e uma pausa, tudo depois da sonda vai ao mesmo espelho.
#[tokio::test]
async fn rule_i8_every_request_goes_to_the_same_final_url() {
    for seed in 0..4 {
        let mut lottery = Lottery(seed);
        let scene = Scene::new();
        let path = format!("/i8/{seed}/file.bin");
        let destinations = ["a", "b"].map(|mirror| format!("/i8/{seed}/{mirror}/file.bin"));
        let source = generate(seed, 4 * MIB);
        let [a, b]: [Arc<Route>; 2] = [0, 1].map(|number| {
            let mode = Mode {
                content: Arc::clone(&source),
                etag: Some(format!("\"mirror-{number}\"")),
                cut_at: Some(200 * KIB as u64 + lottery.next_u64() % (300 * KIB as u64)),
                rate: Some(2 * MIB as u64),
                ..Mode::default()
            };
            SERVER.publish(&destinations[number], mode)
        });
        let redirector = Mode { redirects: destinations.to_vec(), ..Mode::default() };
        let redirector = SERVER.publish(&path, redirector);

        scene.download_until(&a, &path, MIB + lottery.next_u64() as usize % MIB).await;
        let completed = scene.download(&path).await.unwrap();

        same_sha(&completed.path, &source);
        assert_eq!((redirector.requests(), b.requests(), completed.warnings), (1, 0, vec![]), "semente {seed}");
        let if_ranges = a.if_ranges();
        assert!(if_ranges[1..].iter().flatten().all(|sent| sent == "\"mirror-0\""), "{if_ranges:?}");
    }
}

/// I9: servidor que nunca ajuda. Cada caso termina em erro, sem nome final e sem insistir para sempre.
#[tokio::test]
async fn rule_i9_dead_end_server_ends_in_error() {
    type Case = (&'static str, fn(&mut Mode), fn(&Error) -> bool);
    let cases: [Case; 5] = [
        ("mute", |mode| mode.mute = true, |error| matches!(error, Error::Silence(_))),
        ("changes-without-bytes", |mode| mode.hang_at = Some(0), |error| matches!(error, Error::Silence(_))),
        ("cuts-without-bytes", |mode| mode.cut_at = Some(0), |error| matches!(error, Error::ShortDelivery { .. })),
        ("always-503", |mode| mode.status = Some(503), |error| matches!(error, Error::Http(503))),
        ("zero-cap", |mode| mode.cap = Some((0, 429)), |error| matches!(error, Error::Http(429))),
    ];
    for (name, corrupt, expected) in cases {
        let scene = Scene::new();
        let path = format!("/i9/{name}.bin");
        let (_, route) = publish(&path, 4 * MIB, corrupt);
        let timings = Timings { silence: Duration::from_millis(100), ..timings() };

        let result = within_deadline(scene.download_with(&path, &timings, &Control::default())).await;

        let error = result.expect_err(name);
        assert!(expected(&error), "{name}: {error:?}");
        assert!(scene.files().iter().all(|file| file.ends_with(".fetchrush")), "{name}");
        // 4 conexões, cada uma com no máximo 8 falhas seguidas, mais a sonda.
        assert!(route.requests() <= 4 * 8 + 8, "{name}: {} pedidos", route.requests());
    }
}

/// I9: o servidor avança um pouco a cada vez e não aceita retomada. Há progresso sempre, e só o
/// teto de reinícios encerra.
#[tokio::test]
async fn rule_i9_single_stream_that_always_advances_a_little_has_a_cap() {
    let scene = Scene::new();
    let cut_points = |request: usize| Some((request * 100 * KIB) as u64);
    let (_, route) = publish("/i9/advances.bin", 2 * MIB, |mode| {
        (mode.ignore_range, mode.cut_at) = (true, cut_points(1));
    });
    let timings =
        Timings { min_backoff: Duration::from_millis(100), max_backoff: Duration::from_millis(100), ..timings() };
    let control = Control::default();
    let improve = async {
        let mut seen = 0;
        loop {
            sleep(Duration::from_millis(5)).await;
            if route.requests() > seen {
                seen = route.requests();
                route.change(|mode| mode.cut_at = cut_points(seen + 1));
            }
        }
    };

    let download = scene.download_with("/i9/advances.bin", &timings, &control);
    let result = within_deadline(async {
        tokio::select! {
            result = download => result,
            () = improve => unreachable!(),
        }
    })
    .await;

    assert!(matches!(result, Err(Error::Interrupted)), "{result:?}");
    assert_eq!(route.full_restarts(), 5);
}
