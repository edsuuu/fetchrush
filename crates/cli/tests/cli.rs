//! Os comandos do `fetchrush` sobre a mesma pasta de dados: fila, lista, Ctrl-C e a trava.

mod interrupter;

use std::collections::BTreeMap;
use std::fs;
use std::io::{PipeReader, PipeWriter, Read, Write, pipe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::{Arc, LazyLock};
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime};

use fetchrush_faults::{Mode, Route, Server, generate, sha256};
use interrupter::{Interrupter, own_console};
use serde_json::Value;
use tempfile::TempDir;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
const DEADLINE: Duration = Duration::from_secs(60);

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

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fetchrush"));
        // A pasta atual é a da cena: um `-o` esquecido não escreve fora dela.
        command.args(arguments).current_dir(self.root.path()).env("FETCHRUSH_DIR", self.data());
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        own_console(&mut command);
        command
    }

    fn start(&self, arguments: &[&str]) -> Process {
        let mut child = self.command(arguments).spawn().unwrap();
        // Lidos à parte: um processo com o cano cheio nunca terminaria.
        let stdout = read(child.stdout.take().unwrap());
        let stderr = read(child.stderr.take().unwrap());
        Process { child, stdout: Some(stdout), stderr: Some(stderr) }
    }

    fn fetchrush(&self, arguments: &[&str]) -> Output {
        self.start(arguments).finish()
    }

    /// Roda com a saída e o erro já sem leitor, como num `| head` que terminou.
    fn fetchrush_without_reader(&self, arguments: &[&str]) -> ExitStatus {
        let mut child = self.command(arguments).spawn().unwrap();
        drop((child.stdout.take(), child.stderr.take()));
        Process { child, stdout: None, stderr: None }.wait()
    }

    fn list(&self) -> Vec<Value> {
        let end = self.fetchrush(&["list", "--json"]);
        assert!(end.status.success(), "{}", text(&end.stderr));
        serde_json::from_slice(&end.stdout).unwrap()
    }

    fn files(&self) -> Vec<String> {
        let names = fs::read_dir(self.destination()).unwrap();
        let mut names: Vec<_> = names.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Bytes que o diário do download garante.
    fn guaranteed(&self, id: u64) -> u64 {
        let Ok(journal) = fs::read(self.data().join(format!("journals/{id}.json"))) else { return 0 };
        let journal: Value = serde_json::from_slice(&journal).unwrap();
        let Some(segments) = journal["phase"]["downloading_segments"]["segments"].as_array() else { return 0 };
        segments.iter().map(|segment| segment["position"].as_u64().unwrap() - segment["start"].as_u64().unwrap()).sum()
    }
}

fn read(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut all = Vec::new();
        pipe.read_to_end(&mut all).unwrap();
        all
    })
}

/// Um cano entupido: quem escreve nele espera até alguém ler tudo. O byte lido aqui prova que a escrita
/// maior que o cano já tomou a vez.
fn clogged_pipe() -> (PipeReader, PipeWriter) {
    let (mut reader, writer) = pipe().unwrap();
    let mut plug = writer.try_clone().unwrap();
    thread::spawn(move || plug.write_all(&vec![b'\n'; MIB]));
    reader.read_exact(&mut [0]).unwrap();
    (reader, writer)
}

/// Morre junto com o teste, passe ele ou não.
struct Process {
    child: Child,
    stdout: Option<thread::JoinHandle<Vec<u8>>>,
    stderr: Option<thread::JoinHandle<Vec<u8>>>,
}

impl Process {
    fn alive(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn wait(&mut self) -> ExitStatus {
        let began = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(began.elapsed() < DEADLINE, "o fetchrush não terminou no prazo");
            sleep(Duration::from_millis(10));
        }
    }

    fn finish(mut self) -> Output {
        let status = self.wait();
        let join_reader = |reader: Option<thread::JoinHandle<Vec<u8>>>| reader.unwrap().join().unwrap();
        Output { status, stdout: join_reader(self.stdout.take()), stderr: join_reader(self.stderr.take()) }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn wait_until(condition: impl Fn() -> bool) {
    let began = Instant::now();
    while !condition() {
        assert!(began.elapsed() < DEADLINE, "o download não andou no prazo");
        sleep(Duration::from_millis(5));
    }
}

fn publish(path: &str, size: usize, rate: usize) -> (Arc<[u8]>, Arc<Route>) {
    let content = generate(size as u64 + 7, size);
    let mode = Mode { content: Arc::clone(&content), rate: Some(rate as u64), ..Mode::default() };
    (content, SERVER.publish(path, mode))
}

/// Conteúdo e hora da última mudança do que só quem segura a trava pode gravar, e os nomes de tudo.
fn folder_state(data: &Path) -> BTreeMap<String, Option<(Vec<u8>, SystemTime)>> {
    let mut all = BTreeMap::new();
    for folder in [data.to_owned(), data.join("journals")] {
        for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let name = entry.file_name().into_string().unwrap();
            // O diário do download em andamento muda sozinho, e o provisório dele vai e volta.
            if name == "1.tmp" {
                continue;
            }
            let state = name.starts_with("state.json");
            let seen = state.then(|| (fs::read(entry.path()).unwrap(), entry.metadata().unwrap().modified().unwrap()));
            all.insert(name, seen);
        }
    }
    all
}

#[test]
fn criterion_39_with_the_lock_taken_every_command_exits_with_code_3() {
    let scene = Scene::new();
    publish("/c39/a.bin", 8 * MIB, 32 * KIB);
    let (_, route_b) = publish("/c39/b.bin", KIB, MIB);
    let (a, b) = (SERVER.url("/c39/a.bin"), SERVER.url("/c39/b.bin"));
    let mut slow = scene.start(&["download", &a, "-o", "destination"]);
    wait_until(|| scene.guaranteed(1) > 0);
    let before = folder_state(&scene.data());

    let commands: [&[&str]; 7] = [
        &["download", &b, "-o", "destination-b"],
        &["remove", "1", "--delete-partial"],
        &["serve"],
        &["serve", "--until-done"],
        &["add", &b],
        &["list"],
        &["list", "--json"],
    ];
    for command in commands {
        let end = scene.fetchrush(command);

        assert_eq!(end.status.code(), Some(3), "{command:?}");
        // Um `download` não tem API: `add`, `list` e `remove` não têm a quem pedir.
        let output = match command[0] {
            "add" | "list" | "remove" => "feche a outra instância ou espere ela terminar",
            _ => "use `fetchrush add <URL>` ou feche a outra instância",
        };
        assert_eq!(
            text(&end.stderr),
            format!("erro: o Fetchrush já está aberto nesta pasta de dados; {output}\n"),
            "{command:?}"
        );
        assert_eq!(text(&end.stdout), "", "{command:?}");
    }

    assert!(slow.alive(), "os comandos não esperaram o primeiro acabar");
    assert_eq!(folder_state(&scene.data()), before);
    assert_eq!(route_b.requests(), 0);
    assert!(!scene.root.path().join("destination-b").exists());
    assert_eq!(scene.files(), ["a.bin.fetchrush"]);

    drop(slow);
    let list = scene.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["status"]["type"], "queued");
    assert!(list[0]["downloaded"].as_u64().unwrap() > 0, "o progresso de quem morreu está na lista");
}

fn interrupt(interrupter: &mut Interrupter, process: Process) -> Output {
    interrupter.interrupt(process.child.id());
    process.finish()
}

#[test]
fn criterion_24_ctrl_c_on_serve_leaves_it_queued_with_the_progress() {
    let mut interrupter = Interrupter::start();
    let scene = Scene::new();
    publish("/c24-serve/a.bin", 8 * MIB, 128 * KIB);
    assert!(scene.fetchrush(&["add", &SERVER.url("/c24-serve/a.bin"), "-o", "destination"]).status.success());
    let process = scene.start(&["serve", "--no-api"]);
    wait_until(|| scene.guaranteed(1) > 0);

    let interrupted = interrupt(&mut interrupter, process);

    assert_eq!(interrupted.status.code(), Some(0), "{}", text(&interrupted.stderr));
    let list = scene.list();
    assert_eq!(list[0]["status"]["type"], "queued");
    assert_eq!(list[0]["downloaded"].as_u64(), Some(scene.guaranteed(1)));
    assert_eq!(scene.files(), ["a.bin.fetchrush"]);
}

#[test]
fn criterion_24_ctrl_c_pauses_cleanly_and_running_again_resumes() {
    let mut interrupter = Interrupter::start();
    let scene = Scene::new();
    let (source, route) = publish("/c24/a.bin", 8 * MIB, 128 * KIB);
    let url = SERVER.url("/c24/a.bin");
    let process = scene.start(&["download", &url, "-o", "destination"]);
    wait_until(|| scene.guaranteed(1) > 0);

    let interrupted = interrupt(&mut interrupter, process);

    let messages = text(&interrupted.stderr);
    assert_eq!(interrupted.status.code(), Some(130), "{messages}");
    assert!(messages.ends_with("erro: pausado; rode o mesmo comando para continuar\n"), "{messages}");
    let list = scene.list();
    assert_eq!(list[0]["status"]["type"], "paused");
    let saved = scene.guaranteed(1);
    assert_eq!(list[0]["downloaded"].as_u64(), Some(saved));

    let requests = route.ranges().len();
    let end = scene.fetchrush(&["download", &url, "-o", "destination"]);

    assert!(end.status.success(), "{}", text(&end.stderr));
    assert_eq!(sha256(&fs::read(scene.destination().join("a.bin")).unwrap()), sha256(&source));
    let requests: u64 = route.ranges()[requests + 1..].iter().map(|(start, end)| end - start + 1).sum();
    assert_eq!(requests, 8 * MIB as u64 - saved);
    assert_eq!(scene.list().len(), 1);
}

#[test]
fn criterion_24_ctrl_c_on_the_second_address_and_running_again_does_not_repeat_the_first() {
    let mut interrupter = Interrupter::start();
    let scene = Scene::new();
    let (_, route_a) = publish("/c24-batch/a.bin", MIB, 100 * MIB);
    let (source_b, _) = publish("/c24-batch/b.bin", 8 * MIB, 128 * KIB);
    publish("/c24-batch/c.bin", KIB, MIB);
    let [a, b, c] = ["a", "b", "c"].map(|name| SERVER.url(&format!("/c24-batch/{name}.bin")));
    let command = ["download", &a, &b, &c, "-o", "destination"];
    let process = scene.start(&command);
    wait_until(|| scene.guaranteed(2) > 0);

    let interrupted = interrupt(&mut interrupter, process);

    let messages = text(&interrupted.stderr);
    assert_eq!(interrupted.status.code(), Some(130), "{messages}");
    assert!(messages.ends_with("erro: pausado; rode o mesmo comando para continuar\n"), "{messages}");
    let requests = route_a.requests();

    let end = scene.fetchrush(&command);

    assert!(end.status.success(), "{}", text(&end.stderr));
    assert_eq!(scene.files(), ["a.bin", "b.bin", "c.bin"]);
    assert_eq!(route_a.requests(), requests, "o que já estava pronto não volta à rede");
    assert_eq!(sha256(&fs::read(scene.destination().join("b.bin")).unwrap()), sha256(&source_b));
    let shown = text(&end.stdout);
    let names: Vec<_> = shown.lines().map(|line| Path::new(line).file_name().unwrap()).collect();
    assert_eq!(names, ["a.bin", "b.bin", "c.bin"]);
}

/// Entre o arquivo ficar pronto e o `fetchrush` perceber passa até um quarto de segundo. Se o Ctrl-C
/// demorar mais que isso, a saída entupida segura o processo ao mostrar o caminho: ele não acaba antes.
#[test]
fn criterion_24_ctrl_c_with_the_file_just_completed_does_not_repeat_it() {
    publish("/c24-ready/a.bin", KIB, MIB);
    // Só responde na repetição: o lote não pode acabar antes do Ctrl-C.
    SERVER.publish("/c24-ready/b.bin", Mode { mute: true, ..Mode::default() });
    let [a, b] = ["a", "b"].map(|name| SERVER.url(&format!("/c24-ready/{name}.bin")));
    let mut interrupter = Interrupter::start();
    let mut interrupt_when_a_is_ready = |scene: &Scene, command: &[&str]| {
        let (stdout, clogged) = clogged_pipe();
        let mut child = scene.command(command).stdout(clogged).spawn().unwrap();
        let stderr = Some(read(child.stderr.take().unwrap()));
        let mut process = Process { child, stdout: None, stderr };
        wait_until(|| scene.destination().join("a.bin").exists());
        interrupter.interrupt(process.child.id());
        process.stdout = Some(read(stdout));
        process.finish()
    };

    let alone = Scene::new();
    let end = interrupt_when_a_is_ready(&alone, &["download", &a, "-o", "destination"]);
    assert_eq!(end.status.code(), Some(0), "não ficou nada para continuar: {}", text(&end.stderr));

    let batch = Scene::new();
    let command = ["download", &a, &b, "-o", "destination"];
    let end = interrupt_when_a_is_ready(&batch, &command);
    assert_eq!(end.status.code(), Some(130), "{}", text(&end.stderr));
    publish("/c24-ready/b.bin", KIB, MIB);
    assert!(batch.fetchrush(&command).status.success());
    assert_eq!(batch.files(), ["a.bin", "b.bin"]);
}

#[test]
fn criterion_24_repeating_the_failed_batch_only_downloads_what_was_missing() {
    let scene = Scene::new();
    let (_, route_a) = publish("/c24-failure/a.bin", KIB, MIB);
    let [a, b] = ["a", "b"].map(|name| SERVER.url(&format!("/c24-failure/{name}.bin")));
    let command = ["download", &a, &b, "-o", "destination"];
    assert_eq!(scene.fetchrush(&command).status.code(), Some(1));
    publish("/c24-failure/b.bin", KIB, MIB);
    let requests = route_a.requests();

    assert!(scene.fetchrush(&command).status.success());

    assert_eq!(scene.files(), ["a.bin", "b.bin"]);
    assert_eq!(route_a.requests(), requests);

    // Sem nada pendente é um pedido novo, como sempre foi com um endereço só.
    assert!(scene.fetchrush(&command).status.success());
    assert_eq!(scene.files(), ["a (1).bin", "a.bin", "b (1).bin", "b.bin"]);
}

#[test]
fn criterion_24_add_remove_serve_and_list() {
    let scene = Scene::new();
    let (source, _) = publish("/queue/a.bin", MIB, 100 * MIB);
    let (_, route_b) = publish("/queue/b.bin", MIB, 100 * MIB);
    let (a, b) = (SERVER.url("/queue/a.bin"), SERVER.url("/queue/b.bin"));

    let added = scene.fetchrush(&["add", &a, &b, "-o", "destination"]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert_eq!(text(&added.stdout), format!("1  {a}\n2  {b}\n"));
    let list = scene.list();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|download| download["status"]["type"] == "queued" && download["queue"] == "Principal"));
    assert!(scene.fetchrush(&["remove", "2"]).status.success());

    let served = scene.fetchrush(&["serve", "--no-api", "--until-done"]);

    assert!(served.status.success(), "{}", text(&served.stderr));
    let path = scene.destination().join("a.bin");
    assert!(text(&served.stdout).contains(path.to_str().unwrap()), "{}", text(&served.stdout));
    assert_eq!(sha256(&fs::read(path).unwrap()), sha256(&source));
    assert_eq!(route_b.requests(), 0);
    assert_eq!(scene.list()[0]["status"]["type"], "completed");
    let human = text(&scene.fetchrush(&["list"]).stdout);
    assert!(human.contains("concluído") && human.contains("100%") && human.contains("a.bin"), "{human}");
}

#[test]
fn download_with_json_prints_lines_with_progress_and_segments() {
    let scene = Scene::new();
    publish("/json/a.bin", 4 * MIB, MIB);

    let end = scene.fetchrush(&["download", &SERVER.url("/json/a.bin"), "-o", "destination", "--json"]);

    assert!(end.status.success(), "{}", text(&end.stderr));
    let lines: Vec<Value> = text(&end.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let running =
        |line: &Value| line["status"]["type"] == "downloading" && !line["segments"].as_array().unwrap().is_empty();
    assert!(lines.iter().any(running), "{lines:?}");
    let last = lines.last().unwrap();
    assert_eq!(last["status"]["type"], "completed");
    // Os dois lados pela pasta real: no macOS, o `/var` do `TMPDIR` é um atalho para `/private/var`.
    let real = |path: PathBuf| fs::canonicalize(path).unwrap();
    let reported = PathBuf::from(last["status"]["path"].as_str().unwrap());
    assert_eq!(real(reported), real(scene.destination().join("a.bin")));
    assert_eq!(last["downloaded"], last["total"]);
}

#[test]
fn error_exits_with_code_1_in_one_line_and_the_other_addresses_go_on() {
    let scene = Scene::new();
    publish("/error/ok.bin", KIB, MIB);
    let (bad, ok) = (SERVER.url("/error/missing"), SERVER.url("/error/ok.bin"));
    let one_line = |arguments: &[&str], expected: &str| {
        let end = scene.fetchrush(arguments);
        assert_eq!(end.status.code(), Some(1), "{arguments:?}");
        assert_eq!(text(&end.stderr), format!("{expected}\n"), "{arguments:?}");
    };

    let end = scene.fetchrush(&["download", "ftp://127.0.0.1/x", &bad, &ok, "-o", "destination"]);
    assert_eq!(end.status.code(), Some(1));
    let start = "erro: endereço inválido: só http e https\nerro: o servidor respondeu com o código 404\n";
    assert!(text(&end.stderr).starts_with(start), "{}", text(&end.stderr));
    assert_eq!(scene.files(), ["ok.bin"]);

    one_line(&["remove", "99"], "erro: não há download 99");
    one_line(&["add", &ok, "--queue", "Nenhuma"], "erro: não há fila chamada Nenhuma");
    assert!(scene.fetchrush(&["add", &bad, "-o", "destination"]).status.success());
    // É o mesmo que o `download` deixou com erro, e não outra cópia.
    one_line(&["serve", "--no-api", "--until-done"], "erro: download 1: o servidor respondeu com o código 404");
}

#[test]
fn criterion_24_wrong_argument_prints_one_line() {
    let scene = Scene::new();
    let url = "http://127.0.0.1:9/a";
    let cases: [(&[&str], &str); 8] = [
        (
            &["download", "not-a-url"],
            "'not-a-url' não serve em <URLS>...: não é um endereço completo, como https://exemplo.org/arquivo",
        ),
        (&["download", "--connections", "99", url], "'99' não serve em --connections <N>: use de 1 a 16"),
        (&["remove", "a\nb"], "'a b' não serve em <ID>: use o número que aparece no `fetchrush list`"),
        (&["download"], "faltou <URLS>..."),
        (&["download", url, "--connections"], "falta o valor de --connections <N>"),
        (&["list", "--nothing"], "o fetchrush não conhece --nothing"),
        (&["nothing"], "o fetchrush não conhece nothing"),
        (&["list", "--json=1"], "não entendi o comando"),
    ];
    for (arguments, expected) in cases {
        let end = scene.fetchrush(arguments);

        assert_eq!(end.status.code(), Some(2), "{arguments:?}");
        assert_eq!(text(&end.stderr), format!("erro: {expected}; veja fetchrush --help\n"), "{arguments:?}");
        assert_eq!(text(&end.stdout), "", "{arguments:?}");
    }
    assert!(!scene.data().exists(), "argumento errado não chega à pasta de dados");

    for arguments in [["--help"], ["--version"]] {
        let end = scene.fetchrush(&arguments);
        assert!(end.status.success() && !end.stdout.is_empty(), "{arguments:?}");
    }
    assert!(text(&scene.fetchrush(&[]).stderr).contains("Uso: fetchrush"));
}

/// O que não for trocado aqui volta para o inglês do `clap`, também num comando novo.
#[test]
fn help_has_no_english_from_the_library() {
    let scene = Scene::new();
    let mut requests = vec![vec!["--help"], vec!["help"], vec!["help", "download"], vec!["help", "help"]];
    requests.extend(["download", "add", "list", "remove", "serve"].map(|command| vec![command, "--help"]));
    for request in requests {
        let end = scene.fetchrush(&request);

        let help = text(&end.stdout);
        assert!(end.status.success() && !help.is_empty(), "{request:?}: {}", text(&end.stderr));
        for english in ["Usage:", "Commands:", "Arguments:", "Options:", "[OPTIONS]", "[default", "Print "] {
            assert!(!help.contains(english), "{request:?} traz {english:?}:\n{help}");
        }
    }
    for request in [vec!["--help"], vec!["download", "-h"]] {
        let help = text(&scene.fetchrush(&request).stdout);
        assert!(
            help.contains("Uso: fetchrush") && help.contains("Opções:") && help.contains("Mostra esta ajuda"),
            "{help}"
        );
    }
}

#[test]
fn reader_closing_the_pipe_does_not_bring_down_the_download() {
    let scene = Scene::new();
    publish("/pipe/a.bin", KIB, MIB);
    let (source, _) = publish("/pipe/b.bin", 2 * MIB, 4 * MIB);
    publish("/pipe/c.bin", KIB, MIB);
    let [a, b, c, bad] = ["a.bin", "b.bin", "c.bin", "missing"].map(|name| SERVER.url(&format!("/pipe/{name}")));
    assert!(scene.fetchrush(&["add", &bad, &a, &b, "-o", "destination"]).status.success());

    // Um conclui e outro falha enquanto o maior ainda anda: cada um tenta escrever num cano fechado.
    assert_eq!(scene.fetchrush_without_reader(&["serve", "--no-api", "--until-done"]).code(), Some(1));

    let statuses: Vec<_> = scene.list().iter().map(|download| download["status"]["type"].clone()).collect();
    assert_eq!(statuses, ["error", "completed", "completed"]);
    assert_eq!(sha256(&fs::read(scene.destination().join("b.bin")).unwrap()), sha256(&source));

    assert_eq!(scene.fetchrush_without_reader(&["download", &bad, &c, "-o", "destination"]).code(), Some(1));
    assert!(scene.destination().join("c.bin").exists(), "o endereço seguinte foi baixado");
}
