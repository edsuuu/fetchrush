//! O processo de verdade morrendo no meio, com os prazos do produto.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, LazyLock};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use fetchrush_engine::Span;
use fetchrush_engine::domain::state::{Download, Status};
use fetchrush_engine::journal::{Journal, Phase};
use fetchrush_faults::{Lottery, Mode, Route, Server, generate, sha256};
use tempfile::TempDir;

const MIB: usize = 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(120);

static SERVER: LazyLock<Server> = LazyLock::new(Server::in_range);

struct Scene {
    root: TempDir,
}

impl Scene {
    fn new() -> Self {
        Self { root: tempfile::Builder::new().prefix("fetchrush-").tempdir().unwrap() }
    }

    fn destination(&self) -> PathBuf {
        self.root.path().join("destination")
    }

    fn data(&self) -> PathBuf {
        self.root.path().join("data")
    }

    /// `fetchrush download` deste caminho para a pasta da cena.
    fn fetchrush(&self, path: &str) -> Process {
        let destination = self.destination();
        self.run(&["download", &SERVER.url(path), "-o", destination.to_str().unwrap()])
    }

    fn run(&self, arguments: &[&str]) -> Process {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fetchrush"));
        command.args(arguments).env("FETCHRUSH_DIR", self.data());
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Process(command.spawn().unwrap())
    }

    fn files(&self) -> Vec<String> {
        let names = fs::read_dir(self.destination()).unwrap();
        names.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Os pedaços que os diários garantem estar no disco.
    fn guaranteed(&self) -> Vec<Span> {
        let Ok(folder) = fs::read_dir(self.data().join("journals")) else {
            return Vec::new();
        };
        let paths = folder.map(|entry| entry.unwrap().path());
        let journals = paths.filter(|path| path.extension().is_some_and(|end| end == "json"));
        let segments = journals.filter_map(|path| read_journal(&path)).flat_map(|journal| match journal.phase {
            Phase::DownloadingSegments { segments, .. } => segments,
            _ => Vec::new(),
        });
        segments.collect()
    }

    /// Bytes que os diários garantem.
    fn in_journal(&self) -> u64 {
        self.guaranteed().iter().map(|segment| segment.position - segment.start).sum()
    }

    fn list(&self) -> Vec<Download> {
        let end = self.run(&["list", "--json"]).finish();
        assert!(end.status.success(), "{}", String::from_utf8_lossy(&end.stderr));
        serde_json::from_slice(&end.stdout).unwrap()
    }
}

/// Lido de fora do processo que grava: no Windows, o diário pode estar proibido enquanto é trocado.
fn read_journal(path: &Path) -> Option<Journal> {
    let began = Instant::now();
    loop {
        match Journal::read(path) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && began.elapsed() < Duration::from_secs(1) => {
                sleep(Duration::from_millis(1));
            }
            result => return result.unwrap(),
        }
    }
}

/// Nenhum pedido feito a partir de `before` toca no que o diário já garantia. A sonda, de um byte,
/// não conta.
fn did_not_ask_again(route: &Route, before: usize, saved: &[Span]) {
    for (start, end) in route.ranges().split_off(before).into_iter().filter(|request| *request != (0, 0)) {
        let repeated = saved.iter().any(|segment| start < segment.position && end >= segment.start);
        assert!(!repeated, "pediu {start}-{end} de novo, com {saved:?} no disco");
    }
}

/// Morre junto com o teste, passe ele ou não.
struct Process(Child);

impl Process {
    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }

    fn finish(mut self) -> Output {
        // Lê enquanto espera: com o cano cheio, quem escreve para e o teste esperaria para sempre.
        let mut output = self.0.stdout.take().unwrap();
        let reader = thread::spawn(move || {
            let mut received = Vec::new();
            output.read_to_end(&mut received).map(|_| received)
        });
        let began = Instant::now();
        let status = loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                break status;
            }
            assert!(began.elapsed() < DEADLINE, "o fetchrush não terminou no prazo");
            sleep(Duration::from_millis(20));
        };
        let stdout = reader.join().unwrap().unwrap();
        let mut stderr = Vec::new();
        self.0.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
        Output { status, stdout, stderr }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(condition: impl Fn() -> bool) {
    let began = Instant::now();
    while !condition() {
        assert!(began.elapsed() < DEADLINE, "o download não andou no prazo");
        sleep(Duration::from_millis(5));
    }
}

fn publish(path: &str, size: usize, rate: usize) -> (Arc<[u8]>, Arc<Route>) {
    let content = generate(size as u64, size);
    let mode = Mode { content: Arc::clone(&content), rate: Some(rate as u64), ..Mode::default() };
    (content, SERVER.publish(path, mode))
}

/// Mata o `fetchrush` tantas vezes, em momentos sorteados com semente fixa, e deixa a última terminar.
/// `rate` é por conexão: tem de ser baixa para o arquivo não acabar antes da última morte.
fn die_and_resume(path: &str, kills: usize, rate: usize) {
    let scene = Scene::new();
    let (source, route) = publish(path, 64 * MIB, rate);
    let mut lottery = Lottery(7);
    let mut resumes_with_progress = 0;

    for kill in 1..=kills {
        let (before, bytes, saved) = (route.ranges().len(), route.bytes(), scene.guaranteed());
        let guaranteed = scene.in_journal();
        let process = scene.fetchrush(path);
        // Conta a partir do primeiro bloco: com a máquina cheia, só abrir o programa já demora.
        wait_until(|| route.bytes() > bytes + 1);
        sleep(Duration::from_millis(200 + lottery.next_u64() % 1800));
        process.kill();
        did_not_ask_again(&route, before, &saved);
        assert!(scene.in_journal() >= guaranteed, "morte {kill}: a retomada perdeu progresso");
        assert_eq!(scene.files(), ["file.bin.fetchrush"], "kill {kill}");
        resumes_with_progress += usize::from(guaranteed > 0);
    }
    let (before, saved) = (route.ranges().len(), scene.guaranteed());
    let end = scene.fetchrush(path).finish();

    assert!(end.status.success(), "{}", String::from_utf8_lossy(&end.stderr));
    assert_eq!(sha256(&fs::read(scene.destination().join("file.bin")).unwrap()), sha256(&source));
    assert_eq!(scene.files(), ["file.bin"]);
    assert!(resumes_with_progress > 0);
    did_not_ask_again(&route, before, &saved);
}

#[test]
fn criterion_07_killed_5_times_at_random_moments() {
    die_and_resume("/c07/file.bin", 5, 3 * MIB / 2);
}

#[test]
#[ignore = "lento, cerca de 1 min: o critério 7 inteiro"]
fn criterion_07_killed_20_times_at_random_moments() {
    die_and_resume("/c07-whole/file.bin", 20, 3 * MIB / 16);
}

/// Critério 38: o disco como fica quando o processo morre em cada ponto da finalização, com o
/// `state.json` ainda em "na fila", que é como o "baixando" é guardado.
#[test]
fn criterion_38_kill_while_finishing_comes_back_completed() {
    let path = "/c38/file.bin";
    let content = generate(38, MIB);
    let mode = Mode { content: Arc::clone(&content), ..Mode::default() };
    let route = SERVER.publish(path, mode);
    let url = SERVER.url(path);
    let cases = [
        ("antes do nome final", &["file.bin.fetchrush"][..]),
        ("com os dois nomes", &["file.bin.fetchrush", "file.bin"]),
        ("depois de o .fetchrush sumir", &["file.bin"]),
    ];

    for ((point, on_disk), lap) in cases.iter().flat_map(|case| ["list", "download"].map(|lap| (*case, lap))) {
        let scene = Scene::new();
        let destination = scene.destination();
        let added = scene.run(&["add", &url, "-o", destination.to_str().unwrap()]).finish();
        assert!(added.status.success(), "{}", String::from_utf8_lossy(&added.stderr));
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join(on_disk[0]), &content).unwrap();
        if let [first, second] = on_disk {
            fs::hard_link(destination.join(first), destination.join(second)).unwrap();
        }
        let phase = Phase::Finishing { final_name: "file.bin".into(), size: MIB as u64 };
        let journal = scene.data().join("journals/1.json");
        let new =
            Journal::new(journal.clone(), url.clone(), url.clone(), destination.clone(), "file.bin".into(), phase);
        new.save().unwrap();

        if lap == "download" {
            let end = scene.fetchrush(path).finish();
            assert!(end.status.success(), "{point}: {}", String::from_utf8_lossy(&end.stderr));
        }
        let list = scene.list();

        let expected = Status::Completed { path: destination.join("file.bin") };
        assert_eq!(list.len(), 1, "{point}, {lap}");
        assert_eq!(list[0].status, expected, "{point}, {lap}");
        assert_eq!(scene.files(), ["file.bin"], "{point}, {lap}");
        assert_eq!(sha256(&fs::read(destination.join("file.bin")).unwrap()), sha256(&content));
        assert!(!journal.exists(), "{point}, {lap}: o diário ficou para trás");
    }
    assert_eq!(route.requests(), 0, "o arquivo já estava no disco: nada a pedir ao servidor");
}

/// Mata o `fetchrush add` enquanto ele grava o `state.json`. O que um comando anterior confirmou
/// não se perde, e o arquivo nunca é dado como corrompido.
#[test]
fn kill_while_saving_the_state_does_not_lose_the_list() {
    let scene = Scene::new();
    // Uma lista grande, para a gravação durar o bastante para ser interrompida.
    let urls: Vec<String> = (0..1000).map(|number| SERVER.url(&format!("/state/{number}"))).collect();
    // Em partes: no Windows, um comando não passa de 32767 caracteres.
    for part in urls.chunks(250) {
        let batch: Vec<&str> = std::iter::once("add").chain(part.iter().map(String::as_str)).collect();
        assert!(scene.run(&batch).finish().status.success());
    }
    let [state, temporary] = ["state.json", "state.json.tmp"].map(|name| scene.data().join(name));
    let size = || fs::metadata(&state).map(|data| data.len()).ok();
    let mut confirmed = 1000;
    let mut midway_through_saving = 0;

    for round in 0..12 {
        let url = SERVER.url(&format!("/state/extra-{round}"));
        let before = size();
        let mut process = scene.run(&["add", &url]);
        let began = Instant::now();
        // O provisório apareceu, ou alguém está mexendo direto no arquivo: é agora.
        while !temporary.exists() && size() == before && process.0.try_wait().unwrap().is_none() {
            assert!(began.elapsed() < DEADLINE, "o `adicionar` não gravou nem terminou");
        }
        process.kill();
        midway_through_saving += usize::from(temporary.exists());

        let now = scene.list().len();

        assert!((confirmed..=confirmed + 1).contains(&now), "rodada {round}: {now} de {confirmed}");
        confirmed = now;
        // Apagado para a rodada seguinte saber quando a gravação dela começou.
        let _ = fs::remove_file(&temporary);
        let leftover = fs::read_dir(scene.data()).unwrap().map(|entry| entry.unwrap().file_name());
        assert!(leftover.into_iter().all(|name| !name.to_string_lossy().contains("corrupt")), "rodada {round}");
    }
    assert!(midway_through_saving > 0, "nenhuma morte pegou a gravação: o teste não provou nada");
}

/// Os dois estados que o teste acima raramente acerta: metade do provisório escrita, e a janela
/// entre os dois `rename`, em que não há `state.json`.
#[test]
fn state_interrupted_between_save_steps_comes_back_whole() {
    let scene = Scene::new();
    let add = |name: &str| {
        let end = scene.run(&["add", &SERVER.url(name)]).finish();
        assert!(end.status.success(), "{}", String::from_utf8_lossy(&end.stderr));
    };
    let urls = || scene.list().into_iter().map(|download| download.url).collect::<Vec<_>>();
    let [state, previous, temporary] =
        ["state.json", "state.json.bak", "state.json.tmp"].map(|name| scene.data().join(name));
    add("/two/a");
    add("/two/b");
    let both = urls();

    fs::write(&temporary, &fs::read(&state).unwrap()[..40]).unwrap();
    assert_eq!(urls(), both);

    // Morreu depois de guardar o anterior e antes de pôr o novo no lugar: vale o anterior, e o
    // comando que gravava não tinha chegado a confirmar.
    fs::rename(&state, &previous).unwrap();
    assert_eq!(urls(), both);
    add("/two/c");

    assert_eq!(urls().len(), 3);
    assert!(!scene.data().join("state.json.corrupt").exists());
}

#[test]
fn deleted_partial_does_not_become_another_download_of_the_same_name_and_size() {
    let scene = Scene::new();
    let (first, _) = publish("/v1/disk.img", 16 * MIB, MIB / 2);
    let (_, route) = publish("/v2/disk.img", 16 * MIB, MIB / 2);
    let second = generate(2, 16 * MIB);
    route.change(|mode| (mode.content, mode.etag) = (Arc::clone(&second), Some("\"v2\"".into())));
    let die_midway = |path| {
        let guaranteed = scene.in_journal();
        let process = scene.fetchrush(path);
        wait_until(|| scene.in_journal() > guaranteed);
        process.kill();
    };

    die_midway("/v1/disk.img");
    fs::remove_file(scene.destination().join("disk.img.fetchrush")).unwrap();
    die_midway("/v2/disk.img");
    let before = route.bytes();
    let ends = ["/v1/disk.img", "/v2/disk.img"].map(|path| scene.fetchrush(path).finish());

    for (end, source) in ends.iter().zip([first, second]) {
        assert!(end.status.success(), "{}", String::from_utf8_lossy(&end.stderr));
        let path = String::from_utf8_lossy(&end.stdout);
        assert_eq!(sha256(&fs::read(path.trim_end()).unwrap()), sha256(&source), "{path}");
    }
    let mut files = scene.files();
    files.sort();
    assert_eq!(files, ["disk (1).img", "disk.img"]);
    assert!(route.bytes() - before < 16 * MIB as u64, "o segundo perdeu o progresso");
}

#[test]
fn criterion_35_after_a_kill_asks_the_saved_mirror_directly() {
    let scene = Scene::new();
    let (source, mirror) = publish("/c35/a/file.bin", 16 * MIB, MIB);
    let (_, other) = publish("/c35/b/file.bin", 16 * MIB, MIB);
    other.change(|mode| mode.etag = Some("\"other\"".into()));
    let redirects = vec!["/c35/a/file.bin".to_owned(), "/c35/b/file.bin".to_owned()];
    let redirector = SERVER.publish("/c35/file.bin", Mode { redirects, ..Mode::default() });

    let process = scene.fetchrush("/c35/file.bin");
    wait_until(|| scene.in_journal() > 0);
    process.kill();
    let end = scene.fetchrush("/c35/file.bin").finish();

    assert!(end.status.success(), "{}", String::from_utf8_lossy(&end.stderr));
    assert_eq!(sha256(&fs::read(scene.destination().join("file.bin")).unwrap()), sha256(&source));
    assert_eq!((redirector.requests(), other.requests(), mirror.full_restarts()), (1, 0, 0));
}

#[test]
fn criterion_03_the_person_is_told_it_does_not_resume() {
    let scene = Scene::new();
    let (_, route) = publish("/c03/file.bin", MIB, 100 * MIB);
    route.change(|mode| mode.ignore_range = true);

    let end = scene.fetchrush("/c03/file.bin").finish();

    assert!(end.status.success());
    let messages = String::from_utf8(end.stderr).unwrap();
    assert!(messages.contains("não retoma"), "{messages}");
    let path = String::from_utf8(end.stdout).unwrap();
    assert_eq!(path.trim_end(), scene.destination().join("file.bin").to_str().unwrap());
}

#[test]
fn error_prints_one_line_and_exits_nonzero() {
    let scene = Scene::new();

    let end = scene.fetchrush("/missing").finish();

    assert_eq!(end.status.code(), Some(1));
    assert_eq!(String::from_utf8(end.stderr).unwrap(), "erro: o servidor respondeu com o código 404\n");
}
