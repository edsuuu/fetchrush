//! Um teste por critério de `docs/goal.md`, contra o servidor de falhas em `127.0.0.1`.
//! O critério 7, que mata o processo, está em `crates/cli/tests/kill.rs`.

mod common;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use fetchrush_engine::journal::{Journal, Phase};
use fetchrush_engine::{Control, Error, Request, Timings, Url, Warning, download};
use fetchrush_faults::{Body, ContentRange, Mode, Route, Swap, generate};
use tokio::time::sleep;

fn publish_redirector(path: &str, destinations: [&str; 2]) -> Arc<Route> {
    let redirects = destinations.map(str::to_owned).to_vec();
    SERVER.publish(path, Mode { redirects, ..Mode::default() })
}

fn segment_ranges(route: &Route) -> Vec<(u64, u64)> {
    route.ranges().into_iter().filter(|range| *range != (0, 0)).collect()
}

#[tokio::test]
async fn criterion_01_64_mib_file_in_8_segments() {
    let scene = Scene::new();
    let (source, route) = publish("/c01/file.bin", 64 * MIB, |_| {});

    let completed = scene.download("/c01/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    // Quem acaba antes ainda pode dividir o trecho de outro: há 8 pedidos ou mais.
    let segments = segment_ranges(&route);
    let size = 8 * MIB as u64;
    assert!((0..8).all(|segment| segments.contains(&(segment * size, (segment + 1) * size - 1))), "{segments:?}");
    let mut if_ranges = route.if_ranges();
    assert_eq!(if_ranges.remove(0), None, "a sonda ainda não conhece o validador");
    assert!(if_ranges.iter().all(|validator| validator.as_deref() == Some("\"v1\"")));
}

#[tokio::test]
async fn criterion_02_server_that_cuts_every_response() {
    let scene = Scene::new();
    let (source, route) = publish("/c02/file.bin", 8 * MIB, |mode| mode.cut_at = Some(300 * KIB as u64));

    let completed = scene.download("/c02/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert!(route.requests() > 8 * MIB / (300 * KIB), "cada resposta traz no máximo 300 KiB");
}

#[tokio::test]
async fn criterion_03_server_that_ignores_range() {
    let scene = Scene::new();
    let (source, route) = publish("/c03/file.bin", 4 * MIB, |mode| mode.ignore_range = true);
    let control = Control::default();

    let completed = within_deadline(scene.download_with("/c03/file.bin", &timings(), &control)).await.unwrap();

    same_sha(&completed.path, &source);
    assert!(!control.snapshot().resumes);
    assert_eq!(route.requests(), 1, "o corpo da sonda já é o arquivo");
}

/// Devolve a versão nova e a rota de um arquivo que muda depois de 4 MiB, com cortes para haver
/// pedido depois da troca.
fn publish_with_swap(path: &str, honor_if_range: bool) -> (Arc<[u8]>, Arc<Route>) {
    let new = generate(99, 16 * MIB);
    let (_, route) = publish(path, 16 * MIB, |mode| {
        mode.cut_at = Some(300 * KIB as u64);
        mode.honor_if_range = honor_if_range;
        mode.swap = Some(Swap { after: 4 * MIB as u64, content: Arc::clone(&new), etag: Some("\"v2\"".into()) });
    });
    (new, route)
}

#[tokio::test]
async fn criterion_04_file_that_changes_with_if_range_honored() {
    let scene = Scene::new();
    let (new, route) = publish_with_swap("/c04/file.bin", true);

    let completed = scene.download("/c04/file.bin").await.unwrap();

    same_sha(&completed.path, &new);
    assert!(route.requests_after_the_swap() > 0);
    assert_eq!(completed.warnings, [Warning::FileChanged]);
    assert_eq!(scene.files(), ["file.bin"]);
}

#[tokio::test]
async fn criterion_05_file_that_changes_with_if_range_ignored() {
    let scene = Scene::new();
    let (new, route) = publish_with_swap("/c05/file.bin", false);

    let completed = scene.download("/c05/file.bin").await.unwrap();

    same_sha(&completed.path, &new);
    assert!(route.requests_after_the_swap() > 0);
    assert_eq!(completed.warnings, [Warning::FileChanged]);
    assert_eq!(scene.files(), ["file.bin"]);
}

#[tokio::test]
async fn file_that_changes_during_the_pause_restarts_from_zero() {
    let scene = Scene::new();
    let with_rate = |mode: &mut Mode| mode.rate = Some(MIB as u64);
    let (_, route) = publish("/pause/file.bin", 4 * MIB, with_rate);
    let new = generate(50, 4 * MIB);

    scene.download_until(&route, "/pause/file.bin", MIB).await;
    let before = route.requests();
    route.change(|mode| (mode.content, mode.etag) = (Arc::clone(&new), Some("\"v2\"".into())));
    let completed = scene.download("/pause/file.bin").await.unwrap();

    same_sha(&completed.path, &new);
    assert_eq!(completed.warnings, [Warning::FileChanged]);
    assert_eq!(scene.files(), ["file.bin"]);
    assert!(
        !route.if_ranges()[before..].contains(&Some("\"v1\"".to_owned())),
        "a sonda da retomada já mostrava que a versão é outra"
    );
}

#[tokio::test]
async fn criterion_06a_server_that_announces_more_than_it_has() {
    let scene = Scene::new();
    publish("/c06a/file.bin", 2 * MIB, |mode| mode.overstates_by = 1000);

    let result = scene.download("/c06a/file.bin").await;

    assert!(matches!(result, Err(Error::ShortDelivery { .. })), "{result:?}");
    assert_eq!(scene.files(), ["file.bin.fetchrush"]);
}

#[tokio::test]
async fn criterion_06b_content_range_with_wrong_start_writes_nothing() {
    let scene = Scene::new();
    publish("/c06b/file.bin", 4 * MIB, |mode| mode.content_range = ContentRange::WrongStart);

    let result = scene.download("/c06b/file.bin").await;

    assert!(matches!(result, Err(Error::WrongRange)), "{result:?}");
    assert_eq!(scene.files(), ["file.bin.fetchrush"]);
    let partial = fs::read(scene.destination().join("file.bin.fetchrush")).unwrap();
    assert!(partial.iter().all(|byte| *byte == 0), "byte escrito fora do lugar");
}

#[tokio::test]
async fn criterion_06b_content_range_with_wrong_total_never_completes_with_wrong_content() {
    let scene = Scene::new();
    let (source, _) = publish("/c06b2/file.bin", 4 * MIB, |mode| mode.content_range = ContentRange::WrongTotal);

    let completed = scene.download("/c06b2/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(completed.warnings, [Warning::FileChanged, Warning::UnstableVersion]);
}

#[tokio::test]
async fn criterion_06c_segment_excess_is_discarded() {
    let scene = Scene::new();
    let (source, _) = publish("/c06c/file.bin", 4 * MIB, |mode| mode.delivers_extra = 5000);

    let completed = scene.download("/c06c/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
}

#[tokio::test]
async fn criterion_08_without_a_strong_validator_uses_one_connection_and_restarts_from_zero() {
    let instant = Some("Wed, 23 Dec 2026 10:00:00 GMT".to_owned());
    let cases = [
        ("without-validator", None, None, None),
        ("weak-etag", Some("W/\"v1\"".to_owned()), instant.clone(), Some("Wed, 23 Dec 2026 11:00:00 GMT".to_owned())),
        ("same-date", None, instant.clone(), instant.clone()),
        ("without-date", None, instant, None),
    ];
    for (case, etag, last_modified, date) in cases {
        let scene = Scene::new();
        let path = format!("/c08/{case}.bin");
        let (source, route) = publish(&path, 2 * MIB, |mode| {
            (mode.etag, mode.last_modified, mode.date) = (etag, last_modified, date);
            mode.rate = Some(4 * MIB as u64);
        });

        scene.download_until(&route, &path, 400 * KIB).await;
        let completed = scene.download(&path).await.unwrap();

        same_sha(&completed.path, &source);
        assert_eq!(route.ranges(), [(0, 0), (0, 0)], "{case}: só as sondas pedem intervalo");
        assert_eq!((route.requests(), route.full_restarts()), (4, 1), "{case}: uma sonda e um corpo por vez");
    }
}

#[tokio::test]
async fn last_modified_with_a_later_date_downloads_in_segments() {
    let scene = Scene::new();
    let (source, route) = publish("/lm/file.bin", 4 * MIB, |mode| {
        mode.etag = None;
        mode.last_modified = Some("Wed, 23 Dec 2026 10:00:00 GMT".into());
        mode.date = Some("Wed, 23 Dec 2026 10:00:01 GMT".into());
        mode.cut_at = Some(300 * KIB as u64);
    });

    let completed = scene.download("/lm/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!((route.full_restarts(), completed.warnings), (0, vec![]));
}

#[tokio::test]
async fn criterion_09_only_the_partial_exists_until_the_end() {
    let scene = Scene::new();
    let (source, _) = publish("/c09/name.ext", 4 * MIB, |mode| mode.rate = Some(2 * MIB as u64));
    let control = Control::default();
    let timings = timings();
    let download = scene.download_with("/c09/name.ext", &timings, &control);
    tokio::pin!(download);

    let mut seen_statuses = 0;
    let completed = within_deadline(async {
        loop {
            tokio::select! {
                result = &mut download => break result.unwrap(),
                () = sleep(Duration::from_millis(20)) => {
                    let snapshot = control.snapshot();
                    if snapshot.downloaded > 0 && Some(snapshot.downloaded) < snapshot.total {
                        assert_eq!(scene.files(), ["name.ext.fetchrush"]);
                        seen_statuses += 1;
                    }
                }
            }
        }
    })
    .await;

    assert!(seen_statuses > 3, "o teste precisa olhar a pasta durante o download");
    assert_eq!(scene.files(), ["name.ext"]);
    same_sha(&completed.path, &source);
}

#[tokio::test]
async fn criterion_10_taken_name_becomes_name_1() {
    let scene = Scene::new();
    let (source, _) = publish("/c10/name.ext", 2 * MIB, |_| {});
    fs::write(scene.destination().join("name.ext"), "do usuário").unwrap();

    let completed = scene.download("/c10/name.ext").await.unwrap();

    assert_eq!(completed.path, scene.destination().join("name (1).ext"));
    same_sha(&completed.path, &source);
    assert_eq!(fs::read(scene.destination().join("name.ext")).unwrap(), "do usuário".as_bytes());
    assert_eq!(scene.files(), ["name (1).ext", "name.ext"]);
}

#[tokio::test]
async fn criterion_10_name_taken_during_the_download_is_not_overwritten() {
    let scene = Scene::new();
    let (source, _) = publish("/c10b/name.ext", 2 * MIB, |mode| mode.rate = Some(4 * MIB as u64));
    let control = Control::default();
    let timings = timings();
    let intruder = async {
        while control.snapshot().downloaded == 0 {
            sleep(Duration::from_millis(2)).await;
        }
        fs::write(scene.destination().join("name.ext"), "chegou depois").unwrap();
    };

    let download = scene.download_with("/c10b/name.ext", &timings, &control);
    let (completed, ()) = within_deadline(async { tokio::join!(download, intruder) }).await;

    same_sha(&completed.unwrap().path, &source);
    assert_eq!(fs::read(scene.destination().join("name.ext")).unwrap(), b"chegou depois");
    assert_eq!(scene.files(), ["name (1).ext", "name.ext"]);
}

#[tokio::test]
async fn criterion_34a_edge_sizes() {
    for size in [0, 1, 300 * KIB, MIB + 1] {
        let scene = Scene::new();
        let path = format!("/c34a/{size}.bin");
        let (source, _) = publish(&path, size, |_| {});

        let completed = scene.download(&path).await.unwrap();

        same_sha(&completed.path, &source);
        assert_eq!((completed.size, completed.warnings), (size as u64, vec![]));
    }
}

#[tokio::test]
async fn criterion_34b_whole_chunked_completes_without_total() {
    let scene = Scene::new();
    let (source, _) = publish("/c34b/file.bin", 2 * MIB, |mode| {
        mode.body = Body::Chunked;
        mode.rate = Some(8 * MIB as u64);
    });
    let control = Control::default();
    let timings = timings();
    let inspect = async {
        while control.snapshot().downloaded == 0 {
            sleep(Duration::from_millis(2)).await;
        }
        control.snapshot()
    };

    let download = scene.download_with("/c34b/file.bin", &timings, &control);
    let (completed, snapshot) = within_deadline(async { tokio::join!(download, inspect) }).await;

    let completed = completed.unwrap();
    same_sha(&completed.path, &source);
    assert_eq!((snapshot.total, snapshot.resumes, completed.warnings), (None, false, vec![]));
}

#[tokio::test]
async fn criterion_34c_cut_chunked_never_completes_with_the_piece() {
    let scene = Scene::new();
    let truncated = |failures| {
        move |mode: &mut Mode| {
            (mode.body, mode.cut_at, mode.failures) = (Body::Chunked, Some(300 * KIB as u64), failures);
        }
    };
    let (_, route) = publish("/c34c/always.bin", 2 * MIB, truncated(None));
    let (source, _) = publish("/c34c/once.bin", 2 * MIB, truncated(Some(1)));

    let always = scene.download("/c34c/always.bin").await;

    assert!(matches!(always, Err(Error::Interrupted)), "{always:?}");
    assert_eq!(scene.files(), ["always.bin.fetchrush"]);
    assert_eq!(route.full_restarts(), 5);
    let other = Scene::new();
    same_sha(&other.download("/c34c/once.bin").await.unwrap().path, &source);
}

#[tokio::test]
async fn criterion_34d_body_that_ends_by_closing_completes_with_a_warning() {
    let scene = Scene::new();
    let (source, _) = publish("/c34d/file.bin", 2 * MIB, |mode| mode.body = Body::UntilClose);

    let completed = scene.download("/c34d/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(completed.warnings, [Warning::SizeUnknown]);
}

#[tokio::test]
async fn criterion_35_segments_stay_on_the_probed_mirror_even_after_resuming() {
    let scene = Scene::new();
    let mirror = |etag: &str| {
        let etag = Some(etag.to_owned());
        move |mode: &mut Mode| (mode.etag, mode.rate) = (etag, Some(MIB as u64))
    };
    let (source, a) = publish("/c35/a/file.bin", 8 * MIB, mirror("\"a\""));
    let (_, b) = publish("/c35/b/file.bin", 8 * MIB, mirror("\"b\""));
    let redirector = publish_redirector("/c35/file.bin", ["/c35/a/file.bin", "/c35/b/file.bin"]);

    scene.download_until(&a, "/c35/file.bin", 2 * MIB).await;
    let resume_probe = a.requests();
    let completed = scene.download("/c35/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(completed.warnings, []);
    assert_eq!((redirector.requests(), b.requests(), a.full_restarts()), (1, 0, 0));
    let requests_again: u64 = a.ranges()[resume_probe + 1..].iter().map(|(start, end)| end - start + 1).sum();
    assert!(requests_again <= 6 * MIB as u64, "a retomada pediu {requests_again} bytes, e 2 MiB já estavam no disco");
}

#[tokio::test]
async fn dead_final_url_goes_back_to_the_original_without_losing_progress() {
    let scene = Scene::new();
    let with_rate = |mode: &mut Mode| mode.rate = Some(MIB as u64);
    let (source, old) = publish("/dead/old.bin", 4 * MIB, with_rate);
    let (_, new) = publish("/dead/new.bin", 4 * MIB, with_rate);
    publish_redirector("/dead/file.bin", ["/dead/old.bin", "/dead/new.bin"]);

    scene.download_until(&old, "/dead/file.bin", 2 * MIB).await;
    old.change(|mode| mode.status = Some(403));
    let completed = scene.download("/dead/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(completed.warnings, []);
    assert!(new.bytes() < 3 * MIB as u64, "baixou de novo o que já tinha: {} bytes", new.bytes());
}

#[tokio::test]
async fn criterion_36_server_that_cuts_and_does_not_resume_ends_in_error() {
    let scene = Scene::new();
    let (_, route) = publish("/c36a/file.bin", 2 * MIB, |mode| {
        (mode.ignore_range, mode.cut_at) = (true, Some(300 * KIB as u64));
    });

    let result = scene.download("/c36a/file.bin").await;

    assert!(matches!(result, Err(Error::ShortDelivery { .. })), "{result:?}");
    assert_eq!(route.full_restarts(), 5);
    assert_eq!(scene.files(), ["file.bin.fetchrush"]);
}

#[tokio::test]
async fn criterion_36_server_that_lies_about_the_size_without_range_ends_in_error() {
    let scene = Scene::new();
    let (_, route) = publish("/c36b/file.bin", 2 * MIB, |mode| {
        (mode.ignore_range, mode.overstates_by) = (true, 1000);
    });

    let result = scene.download("/c36b/file.bin").await;

    assert!(matches!(result, Err(Error::ShortDelivery { .. })), "{result:?}");
    assert_eq!(route.full_restarts(), 5);
    assert_eq!(scene.files(), ["file.bin.fetchrush"]);
}

#[tokio::test]
async fn criterion_37_mute_connection_is_abandoned() {
    let scene = Scene::new();
    let timings = Timings { silence: Duration::from_millis(300), ..timings() };
    let (source, route) = publish("/c37/hang.bin", 2 * MIB, |mode| mode.hang_at = Some(700 * KIB as u64));
    let (other, _) = publish("/c37/mute.bin", 2 * MIB, |mode| (mode.mute, mode.failures) = (true, Some(3)));

    let hung = within_deadline(scene.download_with("/c37/hang.bin", &timings, &Control::default())).await.unwrap();
    let muted = Scene::new();
    let muted_completed =
        within_deadline(muted.download_with("/c37/mute.bin", &timings, &Control::default())).await.unwrap();

    same_sha(&hung.path, &source);
    assert!(route.requests() > 3, "cada trecho de 1 MiB precisa de mais de uma conexão");
    same_sha(&muted_completed.path, &other);
}

#[tokio::test]
async fn server_that_only_goes_mute_ends_in_a_silence_error() {
    let scene = Scene::new();
    let timings = Timings { silence: Duration::from_millis(30), ..timings() };
    publish("/mute/file.bin", MIB, |mode| mode.mute = true);

    let result = within_deadline(scene.download_with("/mute/file.bin", &timings, &Control::default())).await;

    assert!(matches!(result, Err(Error::Silence(_))), "{result:?}");
    assert!(scene.files().is_empty());
}

#[tokio::test]
async fn kill_while_finishing_completes_without_asking_for_the_file_again() {
    let scene = Scene::new();
    let (source, route) = publish("/end/name.ext", 2 * MIB, |_| {});
    let expected = scene.download("/end/name.ext").await.unwrap();
    let (partial, end) = (scene.destination().join("name.ext.fetchrush"), scene.destination().join("name.ext"));
    let requests = route.requests();

    // O diário ainda diz `finishing`: quem apaga é quem chamou. Cada passo monta no disco um
    // ponto em que o processo pode ter morrido.
    let with_the_final_name = scene.download("/end/name.ext").await.unwrap();
    fs::hard_link(&end, &partial).unwrap();
    let with_both_names = scene.download("/end/name.ext").await.unwrap();
    assert_eq!(scene.files(), ["name.ext"]);
    fs::rename(&end, &partial).unwrap();
    let with_only_the_partial = scene.download("/end/name.ext").await.unwrap();

    assert_eq!([&with_the_final_name, &with_both_names, &with_only_the_partial], [&expected; 3]);
    assert_eq!(scene.files(), ["name.ext"]);
    assert_eq!(route.requests(), requests);
    same_sha(&end, &source);
}

#[tokio::test]
async fn partial_that_vanished_or_shrank_restarts_from_zero() {
    let scene = Scene::new();
    let (source, route) = publish("/gone/file.bin", 4 * MIB, |mode| mode.rate = Some(MIB as u64));
    let partial = scene.destination().join("file.bin.fetchrush");

    scene.download_until(&route, "/gone/file.bin", MIB).await;
    fs::File::options().write(true).open(&partial).unwrap().set_len(10).unwrap();
    scene.download_until(&route, "/gone/file.bin", MIB).await;
    fs::remove_file(&partial).unwrap();
    let completed = scene.download("/gone/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(scene.files(), ["file.bin"]);
}

#[tokio::test]
async fn deleted_partial_does_not_become_another_download_in_any_phase() {
    for case in ["segments", "single-stream", "finishing"] {
        let scene = Scene::new();
        let paths = ["v1", "v2"].map(|version| format!("/{case}/{version}/disk.img"));
        let with_rate = |mode: &mut Mode| mode.rate = Some(2 * MIB as u64);
        let (first, route) = publish(&paths[0], 4 * MIB, with_rate);
        let (_, other) = publish(&paths[1], 4 * MIB, with_rate);
        let second = generate(50, 4 * MIB);
        other.change(|mode| mode.content = Arc::clone(&second));
        route.change(|mode| mode.ignore_range = case == "single-stream");

        if case == "finishing" {
            // O disco de quem morreu antes de dar o nome final e depois perdeu o `.fetchrush`.
            fs::remove_file(scene.download(&paths[0]).await.unwrap().path).unwrap();
        } else {
            scene.download_until(&route, &paths[0], MIB).await;
            fs::remove_file(scene.destination().join("disk.img.fetchrush")).unwrap();
        }
        scene.download_until(&other, &paths[1], MIB).await;
        let before = other.bytes();
        let end = scene.download(&paths[0]).await.unwrap();
        let other_end = scene.download(&paths[1]).await.unwrap();

        same_sha(&end.path, &first);
        same_sha(&other_end.path, &second);
        assert_eq!(scene.files(), ["disk (1).img", "disk.img"], "{case}");
        assert!(other.bytes() - before < 4 * MIB as u64, "{case}: o segundo perdeu o progresso");
    }
}

#[tokio::test]
async fn unavailable_folder_gives_an_error_and_its_return_continues_from_where_it_stopped() {
    let scene = Scene::new();
    let (source, route) = publish("/outside/file.bin", 4 * MIB, |mode| mode.rate = Some(MIB as u64));

    scene.download_until(&route, "/outside/file.bin", 2 * MIB).await;
    scene.without_the_folder("/outside/file.bin").await;
    let before = route.bytes();
    let completed = scene.download("/outside/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(scene.files(), ["file.bin"]);
    let downloaded = route.bytes() - before;
    assert!(downloaded < 3 * MIB as u64, "baixou de novo o que já tinha: {downloaded} bytes");
}

#[tokio::test]
async fn unavailable_folder_when_finishing_does_not_lose_the_complete_file() {
    let scene = Scene::new();
    let (source, route) = publish("/outside-at-end/name.ext", 2 * MIB, |_| {});
    let end = scene.download("/outside-at-end/name.ext").await.unwrap().path;
    fs::rename(&end, scene.destination().join("name.ext.fetchrush")).unwrap();
    let requests = route.requests();

    scene.without_the_folder("/outside-at-end/name.ext").await;
    let completed = scene.download("/outside-at-end/name.ext").await.unwrap();

    assert_eq!((completed.path, route.requests()), (end.clone(), requests));
    assert_eq!(scene.files(), ["name.ext"]);
    same_sha(&end, &source);
}

#[tokio::test]
async fn partial_that_does_not_open_is_not_treated_as_missing() {
    let scene = Scene::new();
    let (source, route) = publish("/locked/file.bin", 4 * MIB, |mode| mode.rate = Some(MIB as u64));
    let partial = scene.destination().join("file.bin.fetchrush");

    scene.download_until(&route, "/locked/file.bin", 2 * MIB).await;
    let released = fs::metadata(&partial).unwrap().permissions();
    let mut locked = released.clone();
    locked.set_readonly(true);
    fs::set_permissions(&partial, locked).unwrap();
    scene.disk_error_keeps_the_journal("/locked/file.bin").await;
    fs::set_permissions(&partial, released).unwrap();
    let before = route.bytes();
    let completed = scene.download("/locked/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!(scene.files(), ["file.bin"]);
    assert!(route.bytes() - before < 3 * MIB as u64);
}

#[tokio::test]
async fn journal_that_does_not_open_is_not_treated_as_missing() {
    let scene = Scene::new();
    let (_, route) = publish("/locked-journal/file.bin", MIB, |_| {});
    fs::create_dir_all(scene.journal()).unwrap();

    let result = scene.download("/locked-journal/file.bin").await;

    assert!(matches!(result, Err(Error::Disk(_))), "{result:?}");
    assert_eq!((route.requests(), scene.files()), (0, vec![]));
}

#[tokio::test]
async fn journal_never_promises_a_byte_missing_from_the_file() {
    let scene = Scene::new();
    let (source, _) = publish("/journal/file.bin", 8 * MIB, |mode| mode.rate = Some(MIB as u64 / 2));
    let control = Control::default();
    let timings = timings();
    let check = async {
        let mut checked = 0;
        while checked < 3 {
            sleep(Duration::from_millis(60)).await;
            let Some(journal) = Journal::read(&scene.journal()).unwrap() else {
                continue;
            };
            let Phase::DownloadingSegments { segments, .. } = &journal.phase else {
                break;
            };
            // O diário nasce antes do `.fetchrush`, ainda sem prometer nada.
            if segments.iter().all(|segment| segment.position == segment.start) {
                continue;
            }
            let partial = fs::read(journal.partial()).unwrap();
            for segment in segments {
                let promised = segment.start as usize..segment.position as usize;
                assert!(partial[promised.clone()] == source[promised]);
            }
            checked += 1;
        }
        checked
    };

    let download = scene.download_with("/journal/file.bin", &timings, &control);
    let (completed, checked) = within_deadline(async { tokio::join!(download, check) }).await;

    same_sha(&completed.unwrap().path, &source);
    assert!(checked > 0, "o teste precisa olhar o diário com progresso");
}

#[tokio::test]
async fn permanent_server_error_stops_at_once() {
    let scene = Scene::new();
    let (_, route) = publish("/404/file.bin", MIB, |mode| mode.status = Some(404));

    let result = scene.download("/404/file.bin").await;

    assert!(matches!(result, Err(Error::Http(404))), "{result:?}");
    assert_eq!(route.requests(), 1);
}

#[tokio::test]
async fn address_with_password_or_other_scheme_never_reaches_the_disk() {
    for url in ["http://ana:secret@127.0.0.1:4751/x", "ftp://127.0.0.1/x"] {
        let scene = Scene::new();
        let request = Request::new(Url::parse(url).unwrap(), scene.destination(), scene.journal());

        let result = within_deadline(download(&request, &timings(), &Control::default())).await;

        assert!(matches!(result, Err(Error::Address(_))), "{result:?}");
        assert!(!scene.journal().exists() && scene.files().is_empty());
    }
}

#[tokio::test]
async fn probe_with_asterisk_total_falls_to_a_single_stream() {
    let scene = Scene::new();
    let (source, route) =
        publish("/asterisk/file.bin", 2 * MIB, |mode| mode.content_range = ContentRange::WithoutTotal);

    let completed = scene.download("/asterisk/file.bin").await.unwrap();

    same_sha(&completed.path, &source);
    assert_eq!((route.requests(), route.ranges()), (2, vec![(0, 0)]));
}

#[tokio::test]
async fn server_down_for_a_moment_does_not_bring_down_the_download() {
    let scene = Scene::new();
    let (source, route) = publish("/503/file.bin", 2 * MIB, |mode| mode.status = Some(503));
    let go_back = async {
        while route.requests() < 3 {
            sleep(Duration::from_millis(1)).await;
        }
        route.change(|mode| mode.status = None);
    };

    let (completed, ()) = tokio::join!(scene.download("/503/file.bin"), go_back);

    same_sha(&completed.unwrap().path, &source);
}
