//! Velocidade, conexões, nomes, HTTPS e respostas que não são o arquivo, por critério de
//! `docs/goal.md`.

mod common;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use fetchrush_engine::{Category, Completed, Control, Error, Limit, Request, Timings, download};
use fetchrush_faults::{Body, Mode};
use tokio::sync::watch;
use tokio::time::sleep;

async fn download_request(request: &Request) -> Result<Completed, Error> {
    within_deadline(download(request, &timings(), &Control::default())).await
}

fn per_second(bytes: usize) -> Option<NonZeroU64> {
    NonZeroU64::new(bytes as u64)
}

async fn until_downloading(control: &Control, bytes: usize) {
    while control.snapshot().downloaded < bytes as u64 {
        sleep(Duration::from_millis(2)).await;
    }
}

/// Para quem mede a rede. O andamento só conta o que foi escrito, e cada gravação do diário para o
/// escritor até o disco responder: num computador ocupado, segundos.
fn without_disk_pauses() -> Timings {
    Timings { save_journal: DEADLINE, silence: DEADLINE, ..timings() }
}

/// O relógio é o do servidor: a cada segundo dele, cada conexão entrega mais 1 MiB. O segundo seguinte só
/// começa quando o disco tem o que todas as conexões pedidas trazem num segundo; com uma a menos, nunca.
/// O tempo do processo inteiro quem mede é o `cargo xtask measure`.
#[tokio::test]
async fn criterion_11_eight_connections_are_4_times_faster_than_one() {
    let seconds = async |connections: usize| {
        let scene = Scene::new();
        let path = format!("/c11/{connections}.bin");
        let (clock, allowance) = watch::channel(0);
        let (source, _) = publish(&path, 32 * MIB, |mode| mode.allowance = Some(allowance));
        let request = Request { connections, ..scene.request(&SERVER.url(&path)) };
        let (timings, control) = (without_disk_pauses(), Control::default());
        let clock = async {
            let mut passed = 0;
            while control.snapshot().downloaded < 32 * MIB as u64 {
                passed += 1;
                clock.send_replace((passed * MIB) as u64);
                until_downloading(&control, (passed * connections * MIB).min(32 * MIB)).await;
            }
            passed
        };
        let (completed, passed) =
            within_deadline(async { tokio::join!(download(&request, &timings, &control), clock) }).await;
        same_sha(&completed.unwrap().path, &source);
        passed
    };

    let (one, eight) = tokio::join!(seconds(1), seconds(8));

    println!("critério 11: 1 conexão {one} s, 8 conexões {eight} s");
    assert!(one == 32 && eight <= one / 4, "1 conexão: {one} s; 8 conexões: {eight} s");
}

#[tokio::test]
async fn criterion_12_free_connection_takes_the_last_half_of_the_late_segment() {
    let scene = Scene::new();
    // Uma das duas conexões fica muda aos 64 KiB. A outra acaba o trecho dela e divide o parado.
    let (source, route) = publish("/c12/file.bin", 8 * MIB, |mode| {
        (mode.hang_at, mode.failures, mode.rate) = (Some(64 * KIB as u64), Some(1), Some(8 * MIB as u64));
    });
    let request = Request { connections: 2, ..scene.request(&SERVER.url("/c12/file.bin")) };
    let timings = Timings { silence: Duration::from_secs(3), ..timings() };

    let completed = within_deadline(download(&request, &timings, &Control::default())).await.unwrap();

    same_sha(&completed.path, &source);
    let requests = route.ranges();
    let mib = MIB as u64;
    assert_eq!(requests.len(), 5, "sonda, dois trechos, a metade assumida e o resto do parado: {requests:?}");
    let (start, end) = requests[3];
    let split_segment = if end == 4 * mib - 1 { 0 } else { 4 * mib };
    let received = 64 * KIB as u64;
    let centered = split_segment + received + (4 * mib - received) / 2;
    assert_eq!((start, end), (centered, split_segment + 4 * mib - 1));
    assert_eq!(requests[4], (split_segment + received, centered - 1), "o dono volta e para no corte");
}

#[tokio::test]
async fn criterion_13_global_limit_applies_to_the_sum_and_changes_at_once() {
    let scenes = [Scene::new(), Scene::new()];
    let limit = Arc::new(Limit::new(per_second(MIB)));
    let controls = [(); 2].map(|()| Control::with_global_limit(Arc::clone(&limit)));
    let timings = without_disk_pauses();
    let downloads = ["/c13/a.bin", "/c13/b.bin"].into_iter().zip(&scenes).zip(&controls);
    let downloads = downloads.map(|((path, scene), control)| {
        publish(path, 64 * MIB, |_| {});
        scene.download_with(path, &timings, control)
    });

    let measure = async |seconds: u64| {
        let downloaded = || controls.iter().map(|control| control.snapshot().downloaded).sum::<u64>();
        let (before, began) = (downloaded(), Instant::now());
        sleep(Duration::from_secs(seconds)).await;
        (downloaded() - before) as f64 / began.elapsed().as_secs_f64() / MIB as f64
    };
    let measurements = async {
        until_downloading(&controls[0], 1).await;
        let with_1 = measure(10).await;
        limit.change(per_second(4 * MIB));
        sleep(Duration::from_secs(2)).await;
        let with_4 = measure(3).await;
        limit.change(per_second(MIB / 2));
        sleep(Duration::from_secs(2)).await;
        // Um bloco chega a 408 KiB, e em 12 s desta taxa só cabem 15: dois ou três a menos já saem da
        // tolerância. A média é a de 24 s; os 12 primeiros provam que a taxa velha acabou.
        let after_the_change = measure(12).await;
        let with_half = f64::midpoint(after_the_change, measure(12).await);
        controls.iter().for_each(Control::pause);
        assert!(after_the_change <= 0.55, "a taxa velha continuou: {after_the_change} MiB/s");
        [with_1, with_4, with_half]
    };
    let (ends, measurements) =
        within_deadline(async { tokio::join!(futures_util::future::join_all(downloads), measurements) }).await;

    println!("critério 13: {measurements:?} MiB/s para limites de 1, 4 e 0,5");
    assert!(ends.iter().all(|end| matches!(end, Err(Error::Paused))), "{ends:?}");
    for (measured, limit) in measurements.iter().zip([1.0, 4.0, 0.5]) {
        assert!((0.85 * limit..=1.10 * limit).contains(measured), "limit {limit}: {measurements:?} MiB/s");
    }
}

#[tokio::test]
async fn criterion_13_pausing_one_download_does_not_slow_the_others() {
    let limit = Arc::new(Limit::new(per_second(MIB)));
    let scenes = [Scene::new(), Scene::new()];
    let controls = [(); 2].map(|()| Control::with_global_limit(Arc::clone(&limit)));
    let timings = without_disk_pauses();
    let downloads = ["/c13-pause/a.bin", "/c13-pause/b.bin"].into_iter().zip(&scenes).zip(&controls);
    let downloads = downloads.map(|((path, scene), control)| {
        publish(path, 64 * MIB, |_| {});
        scene.download_with(path, &timings, control)
    });
    let measured = async {
        // Tempo para as reservas chegarem ao maior tamanho. Com limite menor, um bloco só já mudaria a
        // média de 10 s em mais de 10%.
        sleep(Duration::from_secs(12)).await;
        controls[0].pause();
        let (before, began) = (controls[1].snapshot().downloaded, Instant::now());
        sleep(Duration::from_secs(10)).await;
        let downloaded = controls[1].snapshot().downloaded - before;
        controls[1].pause();
        downloaded as f64 / began.elapsed().as_secs_f64() / MIB as f64
    };

    let (_, measured) =
        within_deadline(async { tokio::join!(futures_util::future::join_all(downloads), measured) }).await;

    println!("critério 13, com o outro pausado: {measured:.3} do limite");
    assert!((0.85..=1.10).contains(&measured), "{measured} do limite");
}

#[tokio::test]
async fn criterion_37_waiting_for_the_limit_does_not_count_as_silence() {
    let scene = Scene::new();
    let (source, route) = publish("/c37/file.bin", 128 * KIB, |_| {});
    let control = Control::default();
    control.limit().change(per_second(16 * KIB));
    let timings = Timings { silence: Duration::from_secs(1), ..timings() };
    let began = Instant::now();

    let completed = within_deadline(scene.download_with("/c37/file.bin", &timings, &control)).await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(route.requests(), 2, "a sonda e uma conexão que não cai");
    // 128 KiB a 16 KiB/s são 8 s: nem solto, nem segurando mais do que devia.
    let seconds = began.elapsed().as_secs_f32();
    assert!((5.0..12.0).contains(&seconds), "levou {seconds} s");
}

#[tokio::test]
async fn criterion_14_the_server_never_sees_extra_connections() {
    for (connections, expected) in [(0, 1), (1, 1), (3, 3), (16, 16), (99, 16)] {
        let scene = Scene::new();
        let path = format!("/c14/{connections}.bin");
        // Os cortes desencontram as conexões, e aí sobra trecho para dividir. O excedente faz cada uma
        // largar a resposta no meio e pedir o próximo trecho em seguida.
        let (source, route) = publish(&path, 24 * MIB, |mode| {
            (mode.cut_at, mode.failures, mode.rate) = (Some(700 * KIB as u64), Some(9), Some(24 * MIB as u64));
            mode.delivers_extra = 4 * MIB as u64;
        });
        let request = Request { connections, ..scene.request(&SERVER.url(&path)) };

        let completed = download_request(&request).await.unwrap();

        same_sha(&completed.path, &source);
        assert_eq!(route.peak(), expected, "configurado: {connections}");
    }
}

#[tokio::test]
async fn criterion_14_server_refusing_extra_connections_goes_on_with_the_working_ones() {
    for status in [429, 503] {
        let scene = Scene::new();
        let path = format!("/c14-cap/{status}.bin");
        let (source, route) = publish(&path, 16 * MIB, |mode| {
            (mode.cap, mode.rate) = (Some((3, status)), Some(4 * MIB as u64));
        });

        let completed = scene.download(&path).await.unwrap();

        same_sha(&completed.path, &source);
        assert_eq!(route.peak(), 3);
        let refusals = route.responses(status);
        assert!((5..=20).contains(&refusals), "{refusals} recusas: as extras deviam sair, e não insistir");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn criterion_14_splitting_does_not_lose_a_connection_the_server_accepts() {
    let scene = Scene::new();
    // O teto é o configurado: uma conexão a mais por um instante já seria recusada e dispensada. Uma
    // das oito fica muda, e as outras dividem o trecho dela até não valer mais a pena. A primeira falha
    // vai para a sonda, que com o excedente também passa de 64 KiB.
    let (source, route) = publish("/c14-split/file.bin", 64 * MIB, |mode| {
        (mode.hang_at, mode.failures) = (Some(64 * KIB as u64), Some(2));
        mode.cap = Some((8, 429));
        mode.delivers_extra = 4 * MIB as u64;
    });
    let request = scene.request(&SERVER.url("/c14-split/file.bin"));
    let timings = Timings { silence: Duration::from_secs(2), ..timings() };

    let completed = within_deadline(download(&request, &timings, &Control::default())).await.unwrap();

    same_sha(&completed.path, &source);
    assert!(route.requests() > 9, "nada foi dividido: {} pedidos", route.requests());
    assert_eq!(route.responses(429), 0);
}

#[tokio::test]
async fn criterion_14_refusal_before_the_first_206_does_not_stop_the_download() {
    let scene = Scene::new();
    let (source, route) = publish("/c14-refusal-early/file.bin", 16 * MIB, |mode| {
        (mode.cap, mode.retry_after, mode.rate) = (Some((3, 429)), Some(3600), Some(4 * MIB as u64));
        mode.delay = Duration::from_millis(50);
    });
    // Quem obedecer ao Retry-After não termina no prazo do teste. O tempo em si não serve de prova: cada
    // trecho que acaba espera o disco.
    let timings = Timings { max_retry_after: Duration::from_secs(3600), ..timings() };
    let control = Control::default();

    let download = scene.download_with("/c14-refusal-early/file.bin", &timings, &control);
    let completed = within_deadline(download).await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(route.peak(), 3);
    let refusals = route.responses(429);
    assert!((5..10).contains(&refusals), "{refusals} recusas: as 5 extras pediram antes da hora");
}

#[tokio::test]
async fn server_refusing_all_for_a_moment_does_not_leave_the_download_with_one_connection() {
    let scene = Scene::new();
    let (source, route) = publish("/instant/file.bin", 16 * MIB, |mode| mode.rate = Some(4 * MIB as u64));
    let control = Control::default();
    let timings = Timings { min_backoff: Duration::from_millis(200), ..timings() };
    let instant = async {
        while route.requests() < 1 {
            sleep(Duration::from_millis(1)).await;
        }
        route.change(|mode| mode.status = Some(503));
        while route.responses(503) < 8 {
            sleep(Duration::from_millis(1)).await;
        }
        route.change(|mode| mode.status = None);
    };

    let download = scene.download_with("/instant/file.bin", &timings, &control);
    let (completed, ()) = within_deadline(async { tokio::join!(download, instant) }).await;

    same_sha(&completed.unwrap().path, &source);
    assert!(route.peak() > 4, "ficou com {} conexões", route.peak());
}

#[tokio::test]
async fn criterion_17_server_name_stays_in_the_folder_and_the_category_picks_the_subfolder() {
    let own = Category { name: "Legendas".into(), extensions: vec!["srt".into()], folder: "subtitles".into() };
    for (index, (suggested, expected)) in [
        ("../../x", "_._.._x"),
        ("/etc/x", "_etc_x"),
        (r"C:\\x", "C__x"),
        ("CON", "_CON"),
        ("package.ZIP", "Compactados/package.ZIP"),
        ("../movie.srt", "subtitles/_._movie.srt"),
    ]
    .into_iter()
    .enumerate()
    {
        let scene = Scene::new();
        let path = format!("/c17/{index}");
        let (source, _) = publish(&path, 2 * MIB, |mode| {
            mode.extra_headers = vec![format!("Content-Disposition: attachment; filename=\"{suggested}\"")];
        });
        let categories = Category::defaults().into_iter().chain([own.clone()]).collect();

        let request = Request { categories, ..scene.request(&SERVER.url(&path)) };
        let completed = download_request(&request).await.unwrap();

        assert_eq!(completed.path, scene.destination().join(expected));
        same_sha(&completed.path, &source);
        assert_eq!(scene.files().len(), 1);
    }
}

#[cfg(feature = "tls")]
mod https {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::LazyLock;

    use fetchrush_faults::{Server, generate};

    use super::*;

    static HTTPS: LazyLock<(Server, String)> = LazyLock::new(Server::https_in_range);

    fn authority(scene: &Scene) -> Option<PathBuf> {
        let path = scene.root.path().join("ca.pem");
        fs::write(&path, &HTTPS.1).unwrap();
        Some(path)
    }

    #[tokio::test]
    async fn criterion_27_https_with_a_test_authority() {
        let scene = Scene::new();
        let content = generate(27, 4 * MIB);
        // Sem taxa, uma resposta cabe no buffer do sistema e acaba antes de a outra conexão chegar.
        let mode = Mode { content: Arc::clone(&content), rate: Some(4 * MIB as u64), ..Mode::default() };
        let route = HTTPS.0.publish("/c27/file.bin", mode);
        let request = Request { ca: authority(&scene), ..scene.request(&HTTPS.0.url("/c27/file.bin")) };

        let completed = download_request(&request).await.unwrap();

        same_sha(&completed.path, &content);
        assert!(route.peak() > 1, "em trechos também com HTTPS");
    }

    #[tokio::test]
    async fn criterion_27_unknown_certificate_is_refused_without_retrying() {
        let scene = Scene::new();
        let route = HTTPS.0.publish("/c27/refused.bin", Mode::default());
        let request = scene.request(&HTTPS.0.url("/c27/refused.bin"));

        // Com os prazos do produto, insistir levaria mais de um minuto.
        let began = Instant::now();
        let result = within_deadline(download(&request, &Timings::default(), &Control::default())).await;

        assert!(matches!(result, Err(Error::Security(_))), "{result:?}");
        assert!(began.elapsed() < Duration::from_secs(20));
        assert_eq!((route.requests(), scene.files()), (0, vec![]));
    }

    #[tokio::test]
    async fn invalid_authority_is_reported_before_using_the_network() {
        let scene = Scene::new();
        let malformed = scene.root.path().join("malformed.pem");
        fs::write(&malformed, "isto não é um certificado").unwrap();
        for ca in [malformed, scene.root.path().join("missing.pem")] {
            let request = Request { ca: Some(ca), ..scene.request(&HTTPS.0.url("/c27/file.bin")) };

            let result = download_request(&request).await;

            assert!(matches!(result, Err(Error::Authority(_))), "{result:?}");
        }
    }

    #[tokio::test]
    async fn criterion_28_redirect_from_https_to_http_is_refused() {
        let scene = Scene::new();
        let (_, open) = publish("/c28/open.bin", MIB, |_| {});
        let redirects = vec![SERVER.url("/c28/open.bin")];
        HTTPS.0.publish("/c28/secure.bin", Mode { redirects, ..Mode::default() });
        let request = Request { ca: authority(&scene), ..scene.request(&HTTPS.0.url("/c28/secure.bin")) };

        let result = download_request(&request).await;

        assert!(matches!(result, Err(Error::Redirect("de https para http"))), "{result:?}");
        assert_eq!((open.requests(), scene.files()), (0, vec![]));
    }
}

#[tokio::test]
async fn criterion_28_ten_redirects_pass_and_eleven_do_not() {
    let (source, _) = publish("/c28/0.bin", MIB, |_| {});
    for step in 1..=11 {
        let redirects = vec![format!("/c28/{}.bin", step - 1)];
        SERVER.publish(&format!("/c28/{step}.bin"), Mode { redirects, ..Mode::default() });
    }
    let (ten, eleven) = (Scene::new(), Scene::new());

    same_sha(&ten.download("/c28/10.bin").await.unwrap().path, &source);
    let result = eleven.download("/c28/11.bin").await;

    assert!(matches!(result, Err(Error::Redirect("mais de 10 seguidos"))), "{result:?}");
    assert!(eleven.files().is_empty());
}

#[tokio::test]
async fn criterion_28_redirect_to_password_or_other_scheme_never_reaches_the_journal() {
    let (_, target) = publish("/c28/target.bin", MIB, |_| {});
    let with_password = SERVER.url("/c28/target.bin").replace("http://", "http://ana:secret@");
    for (case, destination) in [("password", with_password), ("ftp", "ftp://127.0.0.1/x".to_owned())] {
        let scene = Scene::new();
        let path = format!("/c28/to-{case}.bin");
        SERVER.publish(&path, Mode { redirects: vec![destination], ..Mode::default() });

        let result = scene.download(&path).await;

        assert!(matches!(result, Err(Error::Redirect(_))), "{case}: {result:?}");
        assert!(!scene.journal().exists() && scene.files().is_empty());
    }
    assert_eq!(target.requests(), 0);
}

#[tokio::test]
async fn criterion_29a_size_different_from_what_the_browser_saw() {
    let size = 2 * MIB as u64;
    type Change = fn(&mut Mode);
    let cases: [(&str, Change, u64); 4] = [
        ("segments", |_| {}, size + 1),
        ("single", |mode| mode.ignore_range = true, size - 1),
        ("without-size", |mode| mode.body = Body::Chunked, size),
        ("page", |mode| *mode = Mode { extra_headers: vec![], ..Mode::page() }, size),
    ];
    for (case, change, expected) in cases {
        let scene = Scene::new();
        let path = format!("/c29a/{case}.bin");
        publish(&path, size as usize, change);
        let request = Request { expected_size: Some(expected), ..scene.request(&SERVER.url(&path)) };

        let result = download_request(&request).await;

        assert!(matches!(result, Err(Error::SizeMismatch { .. })), "{case}: {result:?}");
        assert!(scene.files().is_empty());
    }
    let scene = Scene::new();
    let (source, _) = publish("/c29a/same.bin", size as usize, |_| {});
    let request = Request { expected_size: Some(size), ..scene.request(&SERVER.url("/c29a/same.bin")) };
    same_sha(&download_request(&request).await.unwrap().path, &source);
}

#[tokio::test]
async fn criterion_29b_page_instead_of_the_file() {
    for name in ["disk.iso", "download"] {
        let scene = Scene::new();
        let path = format!("/c29b/{name}");
        SERVER.publish(&path, Mode::page());

        let result = scene.download(&path).await;

        assert!(matches!(result, Err(Error::Page)), "{result:?}");
        assert!(scene.files().is_empty() && !scene.journal().exists());
    }
    let scene = Scene::new();
    SERVER.publish("/c29b/index.html", Mode::page());
    assert_eq!(scene.download("/c29b/index.html").await.unwrap().path, scene.destination().join("index.html"));
}

/// A sessão venceu entre uma vez e outra. A página não prova que o arquivo mudou.
#[tokio::test]
async fn page_on_resume_or_midway_keeps_the_progress() {
    let scene = Scene::new();
    let with_rate = |mode: &mut Mode| mode.rate = Some(MIB as u64);
    let (source, route) = publish("/expired/disk.iso", 4 * MIB, with_rate);
    let file = Mode { content: Arc::clone(&source), rate: Some(MIB as u64), ..Mode::default() };

    scene.download_until(&route, "/expired/disk.iso", MIB).await;
    route.change(|mode| *mode = Mode::page());
    let on_resume = scene.download("/expired/disk.iso").await;

    // Aqui a sonda e os trechos passam, caem, e só os pedidos seguintes recebem a página.
    route.change(|mode| *mode = Mode { cut_at: Some(64 * KIB as u64), ..file.clone() });
    let control = Control::default();
    let timings = timings();
    let swap_content = async {
        until_downloading(&control, 3 * MIB / 2).await;
        route.change(|mode| *mode = Mode::page());
    };
    let download = scene.download_with("/expired/disk.iso", &timings, &control);
    let (midway, ()) = within_deadline(async { tokio::join!(download, swap_content) }).await;

    route.change(|mode| *mode = file);
    let before = route.bytes();
    let completed = scene.download("/expired/disk.iso").await.unwrap();

    assert!(matches!((&on_resume, &midway), (Err(Error::Page), Err(Error::Page))), "{on_resume:?} {midway:?}");
    same_sha(&completed.path, &source);
    assert_eq!(completed.warnings, []);
    let downloaded = route.bytes() - before;
    assert!(downloaded < 3 * MIB as u64, "baixou de novo o que já tinha: {downloaded} bytes");
}

#[tokio::test]
async fn page_on_single_stream_restart_does_not_become_the_file() {
    let scene = Scene::new();
    let (_, route) = publish("/expired/single.iso", 2 * MIB, |mode| {
        (mode.ignore_range, mode.cut_at, mode.rate) = (true, Some(300 * KIB as u64), Some(MIB as u64));
    });
    let swap_content = async {
        while route.requests() < 1 {
            sleep(Duration::from_millis(1)).await;
        }
        route.change(|mode| *mode = Mode::page());
    };

    let (result, ()) = tokio::join!(scene.download("/expired/single.iso"), swap_content);

    assert!(matches!(result, Err(Error::Page)), "{result:?}");
    assert_eq!(scene.files(), ["single.iso.fetchrush"]);
}

#[tokio::test]
async fn criterion_40_compression_nobody_asked_for() {
    let gzip = |mode: &mut Mode| mode.extra_headers = vec!["Content-Encoding: gzip".to_owned()];
    for name in ["data.tar.gz", "data.tgz"] {
        let scene = Scene::new();
        let path = format!("/c40/{name}");
        let (source, _) = publish(&path, 2 * MIB, gzip);
        same_sha(&scene.download(&path).await.unwrap().path, &source);
    }
    for ignore_range in [false, true] {
        let scene = Scene::new();
        publish("/c40/disk.iso", 2 * MIB, |mode| {
            gzip(mode);
            mode.ignore_range = ignore_range;
        });

        let result = scene.download("/c40/disk.iso").await;

        assert!(matches!(&result, Err(Error::Compressed(how)) if how == "gzip"), "{result:?}");
        assert!(scene.files().is_empty());
    }
}
