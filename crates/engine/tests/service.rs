//! O serviço: filas, agenda, categorias, estado em disco e trava de instância.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{KIB, MIB, SERVER, Scene, publish, same_sha, timings};
use fetchrush_engine::domain::schedule::Schedule;
use fetchrush_engine::domain::state::{Download, MAIN_QUEUE, Queue, Settings, State, Status, Theme, Timings};
use fetchrush_engine::journal::{Journal, Phase};
use fetchrush_engine::{Category, Error, NaiveDate, NaiveDateTime, NaiveTime, NewDownload, Service, Url};
use fetchrush_faults::Mode;
use tokio::time::sleep;

fn open(scene: &Scene) -> Service {
    open_with(scene, timings())
}

fn open_with(scene: &Scene, timings: Timings) -> Service {
    let service = Service::open(&scene.root.path().join("data"), timings).unwrap();
    // Sem isto o padrão seria a pasta de downloads de verdade.
    let settings = Settings { default_folder: Some(scene.destination()), ..service.snapshot().settings };
    service.set_settings(settings).unwrap();
    service
}

fn hour(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap().and_hms_opt(hour, minute, 0).unwrap()
}

fn noon() -> NaiveDateTime {
    hour(23, 12, 0)
}

/// Dá passos no relógio parado em `now` até a condição valer.
async fn until(service: &Service, now: NaiveDateTime, condition: impl Fn(&State) -> bool) -> State {
    let began = Instant::now();
    loop {
        service.step_at(now).unwrap();
        let snapshot = service.snapshot();
        if condition(&snapshot) {
            return snapshot;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "passou do prazo do teste: {:#?}", snapshot.downloads);
        sleep(Duration::from_millis(5)).await;
    }
}

fn active(snapshot: &State) -> usize {
    let running = |download: &&Download| matches!(download.status, Status::Connecting | Status::Downloading);
    snapshot.downloads.iter().filter(running).count()
}

fn completed(snapshot: &State) -> bool {
    snapshot.downloads.iter().all(|download| matches!(download.status, Status::Completed { .. }))
}

fn path(download: &Download) -> &Path {
    let Status::Completed { path } = &download.status else { panic!("não concluiu: {download:?}") };
    path
}

fn address(route: &str) -> Url {
    Url::parse(&SERVER.url(route)).unwrap()
}

fn queued(route: &str, queue: &str) -> NewDownload {
    NewDownload { queue: Some(queue.to_owned()), ..NewDownload::from_url(address(route)) }
}

fn queue(name: &str, simultaneous: usize, schedule: Option<Schedule>) -> Queue {
    Queue { name: name.to_owned(), simultaneous, enabled: false, schedule }
}

fn night_schedule() -> Schedule {
    let at_hour = |hour| NaiveTime::from_hms_opt(hour, 0, 0).unwrap();
    Schedule { start: at_hour(3), stop: Some(at_hour(6)), day: None }
}

/// Nome, conteúdo e hora da última mudança de tudo o que há na pasta de dados.
fn folder_state(folder: &Path) -> BTreeMap<String, (Vec<u8>, std::time::SystemTime)> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        if entry.path().is_dir() {
            all.extend(folder_state(&entry.path()));
        } else if entry.file_name() != "lock" {
            // No Windows, um arquivo travado nem se lê.
            let changed = entry.metadata().unwrap().modified().unwrap();
            all.insert(entry.path().display().to_string(), (fs::read(entry.path()).unwrap(), changed));
        }
    }
    all
}

#[tokio::test]
async fn criterion_15_the_queue_never_exceeds_2_active_and_stopping_keeps_progress() {
    let scene = Scene::new();
    let service = open(&scene);
    service.set_settings(Settings { connections: 2, ..service.snapshot().settings }).unwrap();
    service.save_queue(queue(MAIN_QUEUE, 2, None)).unwrap();
    let routes: Vec<_> = (1..=5).map(|number| format!("/s15/{number}.bin")).collect();
    let published: Vec<_> =
        routes.iter().map(|route| publish(route, 2 * MIB, |mode| mode.rate = Some(MIB as u64))).collect();
    service.add(routes.iter().map(|route| queued(route, MAIN_QUEUE)).collect()).unwrap();

    service.step_at(noon()).unwrap();
    assert_eq!(active(&service.snapshot()), 0, "a fila parada não começa nada");

    service.start_queue(MAIN_QUEUE).unwrap();
    until(&service, noon(), |snapshot| {
        assert!(active(snapshot) <= 2);
        snapshot.downloads.iter().filter(|download| download.downloaded >= 256 * KIB as u64).count() == 2
    })
    .await;
    service.stop_queue(MAIN_QUEUE).unwrap();
    let stop = until(&service, noon(), |snapshot| active(snapshot) == 0).await;

    assert!(stop.downloads.iter().all(|download| download.status == Status::Queued));
    assert!(stop.downloads[..2].iter().all(|download| download.downloaded >= 256 * KIB as u64));
    assert!(published[2..].iter().all(|(_, route)| route.requests() == 0));
    let before = published[0].1.ranges().len();

    service.start_queue(MAIN_QUEUE).unwrap();
    let end = until(&service, noon(), |snapshot| {
        assert!(active(snapshot) <= 2);
        completed(snapshot)
    })
    .await;

    for (download, (source, _)) in end.downloads.iter().zip(&published) {
        same_sha(path(download), source);
    }
    let resumed = published[0].1.ranges().split_off(before);
    assert!(resumed.iter().all(|&(start, end)| (start, end) == (0, 0) || start > 0), "{resumed:?}");
}

#[tokio::test]
async fn criterion_16_the_schedule_starts_and_stops_the_queue_on_time() {
    let scene = Scene::new();
    let service = open(&scene);
    publish("/s16/a.bin", 8 * MIB, |mode| mode.rate = Some(256 * KIB as u64));
    service.save_queue(queue("Madrugada", 1, Some(night_schedule()))).unwrap();
    service.add(vec![queued("/s16/a.bin", "Madrugada")]).unwrap();
    let enabled = |snapshot: &State| snapshot.queues.iter().any(|queue| queue.name == "Madrugada" && queue.enabled);

    service.step_at(hour(23, 2, 59)).unwrap();
    assert!(!enabled(&service.snapshot()));
    assert_eq!(active(&service.snapshot()), 0);

    let at_3 = until(&service, hour(23, 3, 0), |snapshot| snapshot.downloads[0].downloaded > 0).await;
    assert!(enabled(&at_3));

    let at_6 = until(&service, hour(23, 6, 0), |snapshot| active(snapshot) == 0).await;
    assert!(!enabled(&at_6));
    assert_eq!(at_6.downloads[0].status, Status::Queued);
    assert!(at_6.downloads[0].downloaded > 0);

    service.shut_down().await.unwrap();
    drop(service);
    let opened_at_4 = open(&scene);
    opened_at_4.step_at(hour(24, 4, 0)).unwrap();
    assert!(enabled(&opened_at_4.snapshot()));
    assert_eq!(active(&opened_at_4.snapshot()), 1);
    opened_at_4.shut_down().await.unwrap();
}

#[tokio::test]
async fn saving_the_queue_only_reapplies_the_schedule_if_it_changed() {
    let scene = Scene::new();
    let service = open(&scene);
    let enabled = || service.snapshot().queues.iter().any(|queue| queue.name == "Madrugada" && queue.enabled);
    let save = |simultaneous, schedule| {
        let enabled = enabled();
        service.save_queue(Queue { enabled, ..queue("Madrugada", simultaneous, Some(schedule)) }).unwrap();
    };
    save(3, night_schedule());
    service.step_at(hour(23, 14, 0)).unwrap();
    assert!(!enabled(), "às 14h a agenda desliga");

    service.start_queue("Madrugada").unwrap();
    save(5, night_schedule());
    service.step_at(hour(23, 14, 1)).unwrap();
    assert!(enabled(), "o que a pessoa ligou à mão fica");

    let other = Schedule { stop: NaiveTime::from_hms_opt(7, 0, 0), ..night_schedule() };
    save(5, other);
    service.step_at(hour(23, 14, 2)).unwrap();
    assert!(!enabled(), "agenda nova vale desde já");
}

#[tokio::test]
async fn criterion_17_each_category_has_its_folder() {
    let scene = Scene::new();
    let service = open(&scene);
    let captions = Category { name: "Legendas".into(), extensions: vec!["srt".into()], folder: "subtitles".into() };
    service.set_categories(Category::defaults().into_iter().chain([captions]).collect()).unwrap();
    for route in ["/s17/data.zip", "/s17/movie.srt", "/s17/other.zip"] {
        publish(route, KIB, |_| {});
    }
    publish("/s17/outside", KIB, |mode| {
        mode.extra_headers = vec!["Content-Disposition: attachment; filename=\"../../x.zip\"".into()];
    });
    let chosen = scene.destination().join("mine");
    let new = |route| NewDownload::from_url(address(route));
    let requests = vec![new("/s17/data.zip"), new("/s17/movie.srt"), new("/s17/outside")];
    service.add(requests).unwrap();
    service.add(vec![NewDownload { folder: Some(chosen.clone()), ..new("/s17/other.zip") }]).unwrap();

    let end = until(&service, noon(), completed).await;

    let archives = scene.destination().join("Compactados");
    assert_eq!(path(&end.downloads[0]), archives.join("data.zip"));
    assert_eq!(path(&end.downloads[1]), scene.destination().join("subtitles/movie.srt"));
    assert_eq!(path(&end.downloads[2]).parent(), Some(archives.as_path()));
    assert_eq!(path(&end.downloads[3]), chosen.join("other.zip"));
    assert_eq!(end.downloads[0].destination.as_deref(), Some(archives.as_path()));
}

#[tokio::test]
async fn criterion_18_closing_and_opening_keeps_all() {
    let scene = Scene::new();
    let service = open(&scene);
    let settings = Settings {
        connections: 3,
        limit: NonZeroU64::new(50 * MIB as u64),
        theme: Theme::Light,
        reduce_motion: true,
        port: 4756,
        ..service.snapshot().settings
    };
    service.set_settings(settings).unwrap();
    let own = Category { name: "Minha".into(), extensions: vec!["abc".into()], folder: "mine".into() };
    service.set_categories(vec![own]).unwrap();
    service.save_queue(queue("Noite", 4, Some(night_schedule()))).unwrap();
    let (source, route) = publish("/s18/half.bin", 4 * MIB, |mode| mode.rate = Some(MIB as u64));
    publish("/s18/waiting.bin", KIB, |_| {});
    let ids = service.add(vec![NewDownload::from_url(address("/s18/half.bin"))]).unwrap();
    service.add(vec![queued("/s18/waiting.bin", "Noite")]).unwrap();
    until(&service, noon(), |snapshot| snapshot.downloads[0].downloaded >= MIB as u64).await;
    service.pause(ids[0]).unwrap();
    until(&service, noon(), |snapshot| active(snapshot) == 0).await;
    service.shut_down().await.unwrap();
    let before = service.snapshot();
    drop(service);

    let service = Service::open(&scene.root.path().join("data"), timings()).unwrap();
    let after = service.snapshot();

    assert_eq!(after, before);
    assert_eq!(after.downloads[0].status, Status::Paused);
    assert!(after.downloads[0].downloaded >= MIB as u64 && !after.downloads[0].segments.is_empty());
    let requests = route.ranges().len();
    service.resume(ids[0]).unwrap();
    let end =
        until(&service, noon(), |snapshot| matches!(snapshot.downloads[0].status, Status::Completed { .. })).await;
    same_sha(path(&end.downloads[0]), &source);
    let resumed = route.ranges().split_off(requests);
    assert!(resumed.iter().all(|&(start, end)| (start, end) == (0, 0) || start > 0), "{resumed:?}");
}

#[tokio::test]
async fn criterion_38_what_died_while_finishing_opens_completed_without_the_network() {
    let scene = Scene::new();
    let service = open(&scene);
    let (source, route) = publish("/s38/a.bin", KIB, |_| {});
    let new = NewDownload { folder: Some(scene.destination()), ..NewDownload::from_url(address("/s38/a.bin")) };
    let ids = service.add(vec![new.clone()]).unwrap();
    drop(service);
    let journal = scene.root.path().join(format!("data/journals/{}.json", ids[0]));
    let url = address("/s38/a.bin").to_string();
    let phase = Phase::Finishing { final_name: "a.bin".into(), size: KIB as u64 };
    Journal::new(journal.clone(), url.clone(), url, scene.destination(), "a.bin".into(), phase).save().unwrap();
    fs::write(scene.destination().join("a.bin.fetchrush"), &source[..]).unwrap();

    let service = open(&scene);

    same_sha(path(&service.snapshot().downloads[0]), &source);
    assert_eq!(scene.files(), ["a.bin"]);
    assert!(!journal.exists());
    assert_eq!(service.begin(new).unwrap(), ids[0], "o `baixar` de novo entrega o mesmo arquivo");
    assert_eq!(route.requests(), 0);
}

#[tokio::test]
async fn criterion_24_repeated_batch_only_skips_what_is_still_whole_in_the_folder() {
    let scene = Scene::new();
    let service = open(&scene);
    let routes = ["keeps", "gone", "changes", "missing"].map(|name| format!("/batch/{name}.bin"));
    routes.iter().for_each(|route| drop(publish(route, KIB, |_| {})));
    let batch = routes
        .each_ref()
        .map(|route| NewDownload { folder: Some(scene.destination()), ..NewDownload::from_url(address(route)) });
    let mut ids: Vec<_> = batch[..3].iter().map(|new| service.begin(new.clone()).unwrap()).collect();
    until(&service, noon(), completed).await;
    fs::remove_file(scene.destination().join("gone.bin")).unwrap();
    fs::write(scene.destination().join("changes.bin"), "other").unwrap();

    // Esperar numa fila não é ter parado no meio de um lote.
    let in_queue = NewDownload { queue: Some(MAIN_QUEUE.to_owned()), ..batch[3].clone() };
    ids.extend(service.add(vec![in_queue]).unwrap());
    service.continue_batch(&batch);
    assert_eq!(service.begin(batch[0].clone()).unwrap(), 5);
    service.remove(5, true).unwrap();

    assert_eq!(service.begin(batch[3].clone()).unwrap(), ids[3]);
    service.pause(ids[3]).unwrap();
    service.continue_batch(&batch);

    assert_eq!(batch.map(|new| service.begin(new).unwrap()), [ids[0], 6, 7, ids[3]]);
}

#[tokio::test]
async fn criterion_39_the_second_instance_neither_opens_nor_writes() {
    let scene = Scene::new();
    let data = scene.root.path().join("data");
    let first = open(&scene);
    first.add(vec![queued("/s39/a.bin", MAIN_QUEUE)]).unwrap();
    let before = folder_state(&data);

    let second = Service::open(&data, timings());

    assert!(matches!(second, Err(Error::Busy)));
    assert_eq!(folder_state(&data), before);
    drop(first);
    assert!(Service::open(&data, timings()).is_ok());
}

#[tokio::test]
async fn unreadable_state_uses_the_previous_one_and_is_never_deleted() {
    let scene = Scene::new();
    let data = scene.root.path().join("data");
    let service = open(&scene);
    service.add(vec![queued("/state/1.bin", MAIN_QUEUE)]).unwrap();
    service.add(vec![queued("/state/2.bin", MAIN_QUEUE)]).unwrap();
    drop(service);
    let read = |name: &str| fs::read_to_string(data.join(name)).unwrap();

    fs::write(data.join("state.json"), "{ truncated").unwrap();
    let from_previous = Service::open(&data, timings()).unwrap();
    assert_eq!(from_previous.snapshot().downloads.len(), 1);
    assert_eq!(read("state.json.corrupt"), "{ truncated");
    drop(from_previous);

    fs::write(data.join("state.json"), "garbage").unwrap();
    fs::write(data.join("state.json.bak"), "more garbage").unwrap();
    let empty = Service::open(&data, timings()).unwrap();
    assert!(empty.snapshot().downloads.is_empty());
    let saved = [read("state.json.corrupt"), read("state.json.corrupt.1"), read("state.json.corrupt.2")];
    assert_eq!(saved, ["{ truncated", "garbage", "more garbage"]);
    drop(empty);

    fs::write(data.join("state.json"), r#"{"version":999}"#).unwrap();
    let from_the_future = Service::open(&data, timings());
    assert!(matches!(from_the_future, Err(Error::Refused(_))));
    assert_eq!(read("state.json"), r#"{"version":999}"#);
}

#[tokio::test]
async fn one_refused_address_in_the_batch_lets_none_in() {
    let scene = Scene::new();
    let service = open(&scene);
    let bad = NewDownload::from_url(Url::parse("ftp://127.0.0.1/x").unwrap());

    let result = service.add(vec![NewDownload::from_url(address("/batch/a.bin")), bad]);

    assert!(matches!(result, Err(Error::Address(_))), "{result:?}");
    let without_queue = service.add(vec![queued("/batch/a.bin", "Nenhuma")]);
    assert!(matches!(without_queue, Err(Error::Refused(_))), "{without_queue:?}");
    assert!(service.snapshot().downloads.is_empty());
}

#[tokio::test]
async fn removing_only_deletes_the_partial_when_asked_and_works_while_downloading() {
    let scene = Scene::new();
    let service = open(&scene);
    let begin = |route: &str| {
        publish(route, 4 * MIB, |mode| mode.rate = Some(256 * KIB as u64));
        service.add(vec![NewDownload::from_url(address(route))]).unwrap()[0]
    };
    let progressed = |snapshot: &State| snapshot.downloads.iter().all(|download| download.downloaded > 0);

    let keeps = begin("/remove/keeps.bin");
    until(&service, noon(), progressed).await;
    service.pause(keeps).unwrap();
    until(&service, noon(), |snapshot| active(snapshot) == 0).await;
    service.remove(keeps, false).unwrap();
    let leaves = begin("/remove/leaves.bin");
    until(&service, noon(), progressed).await;
    service.remove(leaves, true).unwrap();
    until(&service, noon(), |_| !service.has_work()).await;

    assert!(service.snapshot().downloads.is_empty());
    assert_eq!(scene.files(), ["keeps.bin.fetchrush"]);
    assert_eq!(fs::read_dir(scene.root.path().join("data/journals")).unwrap().count(), 0);
}

#[tokio::test]
async fn error_stays_in_the_list_with_the_reason_and_resume_tries_again() {
    let scene = Scene::new();
    let service = open(&scene);
    let (_, route) = publish("/error/a.bin", KIB, |mode| mode.status = Some(404));
    let id = service.add(vec![NewDownload::from_url(address("/error/a.bin"))]).unwrap()[0];
    let failed = |snapshot: &State| matches!(snapshot.downloads[0].status, Status::Error { .. });

    let snapshot = until(&service, noon(), failed).await;
    service.resume(id).unwrap();
    until(&service, noon(), failed).await;

    let Status::Error { reason } = &snapshot.downloads[0].status else { panic!() };
    assert_eq!(reason, "o servidor respondeu com o código 404");
    assert_eq!(route.responses(404), 2);
}

fn waiting(download: &Download) -> bool {
    download.status == Status::Queued && download.transient_failure().is_some()
}

/// Um download que recebeu 1 MiB, parou, e vai esperar muito até tentar de novo.
async fn stops_saying_downloading(url: &str, silence: Duration, break_it: impl FnOnce(&mut Mode)) {
    let scene = Scene::new();
    let hour = Duration::from_secs(3600);
    let service = open_with(&scene, Timings { silence, min_backoff: hour, max_backoff: hour, ..timings() });
    publish(url, 4 * MIB, break_it);
    service.add(vec![queued(url, MAIN_QUEUE)]).unwrap();

    let received = |snapshot: &State| snapshot.downloads[0].downloaded == MIB as u64;
    let stalled = |snapshot: &State| received(snapshot) && snapshot.downloads[0].status == Status::Connecting;
    until(&service, noon(), received).await;
    let began = Instant::now();
    until(&service, noon(), stalled).await;

    assert!(began.elapsed() < Duration::from_secs(4), "{:?} dizendo que baixa", began.elapsed());
    service.shut_down().await.unwrap();
}

#[tokio::test]
async fn dropped_connections_stop_saying_downloading_right_away() {
    let cut = |mode: &mut Mode| mode.cut_at = Some(256 * KIB as u64);
    stops_saying_downloading("/stall/cut.bin", Duration::from_secs(30), cut).await;
}

#[tokio::test]
async fn mute_connections_stop_saying_downloading_before_the_silence_deadline() {
    let mute = |mode: &mut Mode| mode.hang_at = Some(256 * KIB as u64);
    stops_saying_downloading("/stall/mute.bin", Duration::from_secs(6), mute).await;
}

#[tokio::test]
async fn single_stream_waiting_to_restart_does_not_say_downloading() {
    let cut = |mode: &mut Mode| {
        mode.ignore_range = true;
        mode.cut_at = Some(MIB as u64);
    };
    stops_saying_downloading("/stall/single.bin", Duration::from_secs(30), cut).await;
}

#[tokio::test]
async fn server_down_beyond_the_attempts_does_not_stop_the_download() {
    let scene = Scene::new();
    let service = open(&scene);
    let (source, route) = publish("/drop/a.bin", 4 * MIB, |mode| {
        mode.rate = Some(MIB as u64);
        mode.cut_at = Some(256 * KIB as u64);
    });
    service.add(vec![queued("/drop/a.bin", MAIN_QUEUE)]).unwrap();
    until(&service, noon(), |snapshot| snapshot.downloads[0].downloaded >= MIB as u64).await;

    route.change(|mode| mode.refuses = true);
    until(&service, noon(), |snapshot| waiting(&snapshot.downloads[0])).await;
    let (at_the_drop, requests) = (route.ranges().len(), route.requests());
    // Três voltas inteiras: 8 tentativas na URL final e 8 na original, em cada uma.
    let idle = until(&service, noon(), |snapshot| {
        assert!(!matches!(snapshot.downloads[0].status, Status::Error { .. }), "{:?}", snapshot.downloads[0]);
        route.requests() >= requests + 48 && waiting(&snapshot.downloads[0])
    })
    .await;
    assert!(idle.downloads[0].downloaded >= MIB as u64, "o que já baixou continua contado");
    route.change(|mode| mode.refuses = false);
    let end = until(&service, noon(), completed).await;

    same_sha(path(&end.downloads[0]), &source);
    assert_eq!((end.downloads[0].failure.as_deref(), scene.files().len()), (None, 1));
    let after = route.ranges().split_off(at_the_drop);
    assert!(after.iter().all(|&(start, end)| (start, end) == (0, 0) || start > 0), "{after:?}");
}

#[tokio::test]
async fn waiting_for_the_network_does_not_hold_the_slot_and_eventually_gives_up() {
    let scene = Scene::new();
    let service = open_with(&scene, Timings { retries_without_progress: 3, ..timings() });
    service.save_queue(Queue { enabled: true, ..queue(MAIN_QUEUE, 1, None) }).unwrap();
    let (_, dead) = publish("/slot/dead.bin", KIB, |mode| mode.refuses = true);
    publish("/slot/alive.bin", KIB, |_| {});
    let in_queue = |route| queued(route, MAIN_QUEUE);
    service.add(vec![in_queue("/slot/dead.bin"), in_queue("/slot/alive.bin")]).unwrap();

    let alive = |snapshot: &State| matches!(snapshot.downloads[1].status, Status::Completed { .. });
    let snapshot = until(&service, noon(), alive).await;
    assert!(!matches!(snapshot.downloads[0].status, Status::Error { .. }), "{:?}", snapshot.downloads[0]);
    let failed = |snapshot: &State| matches!(snapshot.downloads[0].status, Status::Error { .. });
    let snapshot = until(&service, noon(), failed).await;

    assert_eq!(dead.requests(), 3 * 8);
    assert_eq!(snapshot.downloads[0].failure, None, "o motivo passou para o erro");
    assert!(!service.has_work());
}

#[tokio::test]
async fn resuming_does_not_wait_for_the_next_retry() {
    let scene = Scene::new();
    let service = open_with(&scene, Timings { min_retry_delay: Duration::from_secs(3600), ..timings() });
    let (_, route) = publish("/now/a.bin", KIB, |mode| mode.status = Some(503));
    let id = service.add(vec![queued("/now/a.bin", MAIN_QUEUE)]).unwrap()[0];
    let snapshot = until(&service, noon(), |snapshot| waiting(&snapshot.downloads[0])).await;
    assert_eq!(snapshot.downloads[0].transient_failure(), Some("o servidor respondeu com o código 503"));
    route.change(|mode| mode.status = None);

    service.resume(id).unwrap();

    until(&service, noon(), completed).await;
}

#[tokio::test]
async fn adding_again_what_stopped_with_error_continues_the_same_one() {
    let scene = Scene::new();
    let service = open(&scene);
    let (source, route) = publish("/again/a.bin", 4 * MIB, |mode| {
        mode.rate = Some(MIB as u64);
        mode.cut_at = Some(256 * KIB as u64);
    });
    let request = || vec![NewDownload { folder: Some(scene.destination()), ..queued("/again/a.bin", MAIN_QUEUE) }];
    let ids = service.add(request()).unwrap();
    until(&service, noon(), |snapshot| snapshot.downloads[0].downloaded >= MIB as u64).await;
    route.change(|mode| mode.status = Some(403));
    until(&service, noon(), |snapshot| matches!(snapshot.downloads[0].status, Status::Error { .. })).await;
    let before = route.ranges().len();
    route.change(|mode| mode.status = None);

    assert_eq!(service.add(request()).unwrap(), ids);

    let end = until(&service, noon(), completed).await;
    same_sha(path(&end.downloads[0]), &source);
    assert_eq!(scene.files(), ["a.bin"]);
    let after = route.ranges().split_off(before);
    assert!(after.iter().all(|&(start, end)| (start, end) == (0, 0) || start > 0), "{after:?}");
}

#[tokio::test]
async fn in_the_download_command_a_lasting_failure_becomes_an_error() {
    let scene = Scene::new();
    let service = open(&scene);
    publish("/only-one/a.bin", KIB, |mode| mode.refuses = true);
    let id = service.begin(NewDownload::from_url(address("/only-one/a.bin"))).unwrap();
    let began = Instant::now();

    while !matches!(service.snapshot().downloads[0].status, Status::Error { .. }) {
        service.step_for(id).unwrap();
        assert!(began.elapsed() < Duration::from_secs(60), "{:?}", service.snapshot().downloads[0]);
        sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn settings_limit_applies_to_what_the_service_downloads() {
    let scene = Scene::new();
    let service = open(&scene);
    service.set_settings(Settings { limit: NonZeroU64::new(512 * KIB as u64), ..service.snapshot().settings }).unwrap();
    publish("/limit/a.bin", MIB, |_| {});
    service.add(vec![NewDownload::from_url(address("/limit/a.bin"))]).unwrap();
    let began = Instant::now();

    until(&service, noon(), completed).await;

    assert!(began.elapsed() > Duration::from_millis(1500), "1 MiB a 512 KiB/s: {:?}", began.elapsed());
}

#[tokio::test]
async fn new_id_does_not_take_a_leftover_journal() {
    let scene = Scene::new();
    let journals = scene.root.path().join("data/journals");
    fs::create_dir_all(&journals).unwrap();
    fs::write(journals.join("1.json"), "leftover").unwrap();
    let service = open(&scene);

    let ids = service.add(vec![queued("/id/a.bin", MAIN_QUEUE)]).unwrap();

    assert_eq!(ids, [2]);
}

#[tokio::test]
async fn pause_all_remove_queue_and_what_the_commands_refuse() {
    let scene = Scene::new();
    let service = open(&scene);
    service.save_queue(queue("Depois", 1, None)).unwrap();
    service.add(vec![queued("/queues/a.bin", "Depois"), queued("/queues/b.bin", MAIN_QUEUE)]).unwrap();

    service.remove_queue("Depois").unwrap();
    let snapshot = service.snapshot();
    assert_eq!(snapshot.downloads[0].queue.as_deref(), Some(MAIN_QUEUE));
    assert_eq!(snapshot.downloads[0].status, Status::Paused, "a fila estava parada: não começa sozinho");
    assert_eq!(snapshot.downloads[1].status, Status::Queued);
    service.pause_all().unwrap();
    assert!(service.snapshot().downloads.iter().all(|download| download.status == Status::Paused));

    let before = service.snapshot();
    let leaves_the_folder = Category { name: "Fora".into(), extensions: vec!["x".into()], folder: "../outside".into() };
    let same_time = Schedule { stop: Some(night_schedule().start), ..night_schedule() };
    let refused = [
        service.remove_queue(MAIN_QUEUE),
        service.start_queue("Depois"),
        service.save_queue(queue(" ", 1, None)),
        service.save_queue(queue("Zero", 0, None)),
        service.save_queue(queue("Iguais", 1, Some(same_time))),
        service.set_categories(vec![leaves_the_folder]),
        service.set_settings(Settings { connections: 17, ..before.settings.clone() }),
        service.set_settings(Settings { default_folder: Some("relative".into()), ..before.settings.clone() }),
    ];
    assert!(refused.iter().all(|result| matches!(result, Err(Error::Refused(_)))), "{refused:?}");
    assert_eq!(service.snapshot(), before);
}
