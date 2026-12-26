//! `add`, `list` e `remove` com outra instância segurando a pasta de dados: pela API dela, ou código 3.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use fetchrush_faults::{Mode, Server, generate, listen_in_range, sha256};
use serde_json::{Value, json};
use tempfile::TempDir;

const KIB: usize = 1024;
const DEADLINE: Duration = Duration::from_secs(60);

const WITHOUT_API: &str =
    "erro: o Fetchrush já está aberto nesta pasta de dados; feche a outra instância ou espere ela terminar\n";
const WITH_SUGGESTION: &str =
    "erro: o Fetchrush já está aberto nesta pasta de dados; use `fetchrush add <URL>` ou feche a outra instância\n";

static SERVER: LazyLock<Server> = LazyLock::new(Server::in_range);

struct Scene {
    root: TempDir,
}

impl Scene {
    fn new() -> Self {
        let scene = Self { root: tempfile::Builder::new().prefix("fetchrush-").tempdir().unwrap() };
        fs::create_dir(scene.data()).unwrap();
        scene
    }

    fn destination(&self) -> PathBuf {
        self.root.path().join("destination")
    }

    fn data(&self) -> PathBuf {
        self.root.path().join("data")
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fetchrush"));
        command.args(arguments).current_dir(self.root.path()).env("FETCHRUSH_DIR", self.data());
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    fn start(&self, arguments: &[&str]) -> Process {
        Process(self.command(arguments).spawn().unwrap())
    }

    /// Para comandos curtos: a saída cabe no cano.
    fn fetchrush(&self, arguments: &[&str]) -> Output {
        finish(self.start(arguments))
    }

    /// Com um proxy no ambiente, que não pode ficar no caminho até a API em 127.0.0.1.
    fn fetchrush_with_proxy(&self, arguments: &[&str]) -> Output {
        let mut command = self.command(arguments);
        command.env("http_proxy", "http://127.0.0.1:9").env("HTTP_PROXY", "http://127.0.0.1:9");
        finish(Process(command.spawn().unwrap()))
    }
    /// Sobe o `fetchrush serve` numa porta da faixa e só volta com a API no ar.
    fn serve(&self) -> Process {
        // Um por vez: entre escolher a porta e o `serve` abrir, outro teste pegaria a mesma.
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        // Os testes que rodam ao lado também usam a faixa: quem perde a porta tenta outra.
        for _ in 0..5 {
            let port = listen_in_range().local_addr().unwrap().port().to_string();
            let process = self.start(&["serve", "--port", &port]);
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(5) {
                if fs::read_to_string(self.data().join("api.port")).is_ok_and(|open| open == port) {
                    return process;
                }
                sleep(Duration::from_millis(10));
            }
        }
        panic!("o fetchrush serve não abriu a API");
    }

    fn list(&self) -> Vec<Value> {
        let end = self.fetchrush(&["list", "--json"]);
        assert!(end.status.success(), "{}", text(&end.stderr));
        serde_json::from_slice(&end.stdout).unwrap()
    }
}

/// Morre junto com o teste, passe ele ou não.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn finish(mut process: Process) -> Output {
    let began = Instant::now();
    let status = loop {
        if let Some(status) = process.0.try_wait().unwrap() {
            break status;
        }
        assert!(began.elapsed() < DEADLINE, "o fetchrush não terminou no prazo");
        sleep(Duration::from_millis(10));
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    process.0.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    process.0.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
    Output { status, stdout, stderr }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn wait_until(condition: impl Fn() -> bool) {
    let began = Instant::now();
    while !condition() {
        assert!(began.elapsed() < DEADLINE, "passou do prazo do teste");
        sleep(Duration::from_millis(10));
    }
}

fn publish(path: &str, size: usize) -> Vec<u8> {
    let content = generate(size as u64 + 3, size);
    SERVER.publish(path, Mode { content: content.clone(), ..Mode::default() });
    content.to_vec()
}

fn refused(end: &Output, code: i32, message: &str) {
    assert_eq!((end.status.code(), text(&end.stderr)), (Some(code), message.to_owned()));
    assert_eq!(text(&end.stdout), "");
}

#[test]
fn criterion_39_add_and_list_use_the_api_of_the_folder_holder() {
    let scene = Scene::new();
    let source = publish("/remote/a.bin", 300 * KIB);
    publish("/remote/b.bin", KIB);
    let [a, b] = ["a", "b"].map(|name| SERVER.url(&format!("/remote/{name}.bin")));
    let _serve = scene.serve();

    let end = scene.fetchrush_with_proxy(&["add", &a, &b, "-o", "destination"]);

    assert!(end.status.success(), "{}", text(&end.stderr));
    assert_eq!(text(&end.stdout), format!("1  {a}\n2  {b}\n"));
    wait_until(|| scene.list().iter().all(|download| download["status"]["type"] == "completed"));
    // O `-o` relativo vale a partir da pasta de quem pediu, não da de quem baixa.
    assert_eq!(sha256(&fs::read(scene.destination().join("a.bin")).unwrap()), sha256(&source));
    let human = text(&scene.fetchrush_with_proxy(&["list"]).stdout);
    assert!(human.contains("concluído") && human.contains("a.bin") && human.contains("b.bin"), "{human}");
}

#[test]
fn criterion_39_what_the_other_instance_refuses_prints_one_line_and_nothing_is_added() {
    let scene = Scene::new();
    let url = SERVER.url("/refusal/a.bin");
    let _serve = scene.serve();

    let end = scene.fetchrush(&["add", &url, "--queue", "Nenhuma"]);
    refused(&end, 1, "erro: não há fila chamada Nenhuma\n");
    let end = scene.fetchrush(&["add", &url, "ftp://127.0.0.1/a"]);
    refused(&end, 1, "erro: endereço inválido: só http e https\n");

    assert_eq!(scene.list(), Vec::<Value>::new());
    let end = scene.fetchrush(&["list"]);
    assert_eq!(text(&end.stdout), "nenhum download\n");
}

/// Quem está no ar é que para o download e solta os arquivos: o parcial só sai se a pessoa pedir.
#[test]
fn criterion_39_remove_uses_the_api_of_the_folder_holder() {
    let scene = Scene::new();
    let content = generate(9, 4 * 1024 * KIB);
    for name in ["stays", "goes"] {
        let mode = Mode { content: content.clone(), rate: Some(32 * KIB as u64), ..Mode::default() };
        SERVER.publish(&format!("/remove/{name}.bin"), mode);
    }
    let [stays, goes] = ["stays", "goes"].map(|name| SERVER.url(&format!("/remove/{name}.bin")));
    let _serve = scene.serve();
    assert!(scene.fetchrush(&["add", &stays, &goes, "-o", "destination"]).status.success());
    let partial = |name: &str| scene.destination().join(format!("{name}.bin.fetchrush"));
    wait_until(|| partial("stays").exists() && partial("goes").exists());

    for command in [&["remove", "1"][..], &["remove", "2", "--delete-partial"]] {
        let end = scene.fetchrush_with_proxy(command);
        assert!(end.status.success(), "{command:?}: {}", text(&end.stderr));
        assert_eq!(text(&end.stdout), "");
    }

    assert_eq!(scene.list(), Vec::<Value>::new());
    wait_until(|| !partial("goes").exists());
    assert!(partial("stays").exists());
    refused(&scene.fetchrush(&["remove", "1"]), 1, "erro: não há download 1\n");
}

#[test]
fn criterion_39_with_the_folder_busy_the_other_commands_suggest_add() {
    let scene = Scene::new();
    let url = SERVER.url("/busy/a.bin");
    let _serve = scene.serve();

    let commands: [&[&str]; 2] = [&["download", &url, "-o", "destination"], &["serve", "--until-done"]];
    for command in commands {
        refused(&scene.fetchrush(command), 3, WITH_SUGGESTION);
    }
    assert!(!scene.destination().exists());
}

#[test]
fn criterion_39_without_an_api_on_the_other_side_add_list_and_remove_exit_with_code_3() {
    let scene = Scene::new();
    let content = generate(9, 4 * 1024 * KIB);
    SERVER.publish("/no-api/slow.bin", Mode { content, rate: Some(32 * KIB as u64), ..Mode::default() });
    let url = SERVER.url("/no-api/slow.bin");
    // O `download` segura a pasta e não abre API.
    let _download = scene.start(&["download", &url, "-o", "destination"]);
    wait_until(|| scene.data().join("journals/1.json").exists());

    refused(&scene.fetchrush(&["add", &url]), 3, WITHOUT_API);
    refused(&scene.fetchrush(&["list"]), 3, WITHOUT_API);
    refused(&scene.fetchrush(&["remove", "1"]), 3, WITHOUT_API);

    // Alguém na porta que aceita e não responde: desiste em 2 s.
    let mute = listen_in_range();
    fs::write(scene.data().join("api.port"), mute.local_addr().unwrap().port().to_string()).unwrap();
    fs::write(scene.data().join("api.token"), "0".repeat(64)).unwrap();
    for command in [&["add", &url][..], &["list", "--json"]] {
        let began = Instant::now();

        refused(&scene.fetchrush(command), 3, WITHOUT_API);

        let took = began.elapsed();
        assert!((Duration::from_secs(2)..Duration::from_secs(5)).contains(&took), "{command:?}: {took:?}");
    }
}

#[test]
fn criterion_39_api_that_rejects_this_folder_token_does_not_count() {
    let scene = Scene::new();
    let _serve = scene.serve();
    fs::write(scene.data().join("api.token"), "0".repeat(64)).unwrap();

    refused(&scene.fetchrush(&["list"]), 3, WITHOUT_API);
}

#[test]
fn without_a_port_option_the_settings_one_applies_and_a_busy_one_only_warns() {
    let scene = Scene::new();
    let source = publish("/settings/a.bin", KIB);
    let url = SERVER.url("/settings/a.bin");
    let busy = listen_in_range();
    let port = busy.local_addr().unwrap().port();
    let state = json!({
        "version": 1, "next_id": 1, "downloads": [], "categories": [],
        "queues": [{ "name": "Principal", "simultaneous": 3, "enabled": true, "schedule": null }],
        "settings": { "port": port },
    });
    fs::write(scene.data().join("state.json"), state.to_string()).unwrap();
    assert!(scene.fetchrush(&["add", &url, "-o", "destination"]).status.success());

    let end = scene.fetchrush(&["serve", "--until-done"]);

    assert!(end.status.success(), "{}", text(&end.stderr));
    let warning = format!("aviso: a porta {port} não abriu");
    assert!(text(&end.stderr).starts_with(&warning), "{}", text(&end.stderr));
    assert_eq!(sha256(&fs::read(scene.destination().join("a.bin")).unwrap()), sha256(&source));
}

#[test]
fn invalid_port_prints_one_line() {
    let scene = Scene::new();

    let end = scene.fetchrush(&["serve", "--port", "0"]);

    refused(&end, 2, "erro: '0' não serve em --port <PORTA>: use de 1 a 65535; veja fetchrush --help\n");
}
