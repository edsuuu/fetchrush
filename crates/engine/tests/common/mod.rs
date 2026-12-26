//! O que os testes do motor dividem: o servidor, a pasta de cada teste e os prazos curtos.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use fetchrush_engine::journal::Journal;
use fetchrush_engine::{Completed, Control, Error, Request, Timings, Url, download};
use fetchrush_faults::{Mode, Route, Server, generate, sha256};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

pub const KIB: usize = 1024;
pub const MIB: usize = 1024 * KIB;
/// O fim do arquivo que o servidor só entrega depois da pausa de `download_until`.
pub const HELD: usize = 64 * KIB;
pub const DEADLINE: Duration = Duration::from_secs(60);

pub static SERVER: LazyLock<Server> = LazyLock::new(Server::in_range);

/// Pasta de destino e pasta de dados de um teste, apagadas no fim.
pub struct Scene {
    pub root: TempDir,
}

impl Scene {
    pub fn new() -> Self {
        let scene = Self { root: tempfile::Builder::new().prefix("fetchrush-").tempdir().unwrap() };
        fs::create_dir(scene.destination()).unwrap();
        scene
    }

    pub fn destination(&self) -> PathBuf {
        self.root.path().join("destination")
    }

    /// O diário do primeiro endereço que a cena baixou.
    pub fn journal(&self) -> PathBuf {
        self.root.path().join("data/journals/1.json")
    }

    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.destination())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    pub fn request(&self, url: &str) -> Request {
        self.locate(url).unwrap()
    }

    fn locate(&self, url: &str) -> Result<Request, Error> {
        let url = Url::parse(url).unwrap();
        let journal = Journal::locate(&self.root.path().join("data"), &url, &self.destination())?;
        Ok(Request::new(url, self.destination(), journal))
    }

    pub async fn download_with(&self, path: &str, timings: &Timings, control: &Control) -> Result<Completed, Error> {
        download(&self.locate(&SERVER.url(path))?, timings, control).await
    }

    pub async fn download(&self, path: &str) -> Result<Completed, Error> {
        within_deadline(self.download_with(path, &timings(), &Control::default())).await
    }

    /// Baixa até passar de `bytes` e pausa, como quem fecha o programa no meio. `route` é quem entrega o
    /// arquivo, também quando `path` redireciona.
    pub async fn download_until(&self, route: &Route, path: &str, bytes: usize) {
        let control = Control::default();
        control.limit().change(NonZeroU64::new(MIB as u64));
        // O andamento só conta o que o disco já guardou. Com o disco parado, a rede traria o resto do
        // arquivo antes da pausa: quem impede é o servidor, que segura o fim, e não uma conta de tempo.
        route.change(|mode| mode.holds_from = Some((mode.content.len() - HELD) as u64));
        let timings = Timings { silence: DEADLINE, ..timings() };
        let pause = async {
            while control.snapshot().downloaded < bytes as u64 {
                sleep(Duration::from_millis(2)).await;
            }
            control.pause();
        };
        let (result, ()) =
            within_deadline(async { tokio::join!(self.download_with(path, &timings, &control), pause) }).await;
        assert!(matches!(result, Err(Error::Paused)), "devia pausar no meio: {result:?}");
        route.change(|mode| mode.holds_from = None);
    }

    /// Roda com o disco externo desligado e liga de novo.
    pub async fn without_the_folder(&self, path: &str) {
        let kept = self.root.path().join("unavailable");
        fs::rename(self.destination(), &kept).unwrap();
        self.disk_error_keeps_the_journal(path).await;
        assert!(!self.destination().exists(), "não é o Fetchrush que cria a pasta de um disco que sumiu");
        fs::rename(kept, self.destination()).unwrap();
    }

    pub async fn disk_error_keeps_the_journal(&self, path: &str) {
        let before = fs::read(self.journal()).unwrap();
        let result = self.download(path).await;
        assert!(matches!(result, Err(Error::Disk(_))), "{result:?}");
        assert_eq!(fs::read(self.journal()).unwrap(), before);
    }
}

pub fn timings() -> Timings {
    Timings {
        connect: Duration::from_secs(5),
        silence: Duration::from_secs(5),
        min_backoff: Duration::from_millis(5),
        max_backoff: Duration::from_millis(40),
        save_journal: Duration::from_millis(50),
        min_retry_delay: Duration::from_millis(20),
        max_retry_delay: Duration::from_millis(80),
        ..Timings::default()
    }
}

pub async fn within_deadline<T>(job: impl Future<Output = T>) -> T {
    timeout(DEADLINE, job).await.expect("passou do prazo do teste")
}

pub fn publish(path: &str, size: usize, change: impl FnOnce(&mut Mode)) -> (Arc<[u8]>, Arc<Route>) {
    let content = generate(size as u64 + 1, size);
    let mut mode = Mode { content: Arc::clone(&content), ..Mode::default() };
    change(&mut mode);
    (content, SERVER.publish(path, mode))
}

#[track_caller]
pub fn same_sha(path: &Path, source: &[u8]) {
    assert_eq!(sha256(&fs::read(path).unwrap()), sha256(source));
}
