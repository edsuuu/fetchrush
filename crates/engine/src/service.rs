//! O que a janela, a linha de comando e a API dividem: a lista, as filas, os ajustes, o
//! `state.json` e a trava que deixa um só processo mexer numa pasta de dados.
//!
//! Nada anda sozinho: quem usa o serviço chama `step` a cada fração de segundo, dentro de um
//! runtime do `tokio`, e `shut_down` antes de sair.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use chrono::{Local, NaiveDateTime};
use futures_util::FutureExt;
use reqwest::Url;
use serde::Deserialize;
use tokio::task::{JoinError, JoinHandle};

use crate::api::PORT_FILE;
use crate::domain::name::numbered;
use crate::domain::state::{
    Attempts, Category, Download, Error, MAIN_QUEUE, Queue, Settings, State, Status, Timings, VERSION,
};
use crate::download::{CONNECTIONS, Completed, Control, Request, Snapshot};
use crate::journal::{Journal, Phase, if_exists};
use crate::limit::Limit;
use crate::probe::address_refused;
use crate::{lock, writer};

/// Quantos endereços entram de uma vez.
const MAX_BATCH: usize = 1000;

/// Um download que alguém quer.
#[derive(Debug, Clone)]
pub struct NewDownload {
    pub url: Url,
    /// Caminho completo. Sem ele, a pasta padrão e as categorias.
    pub folder: Option<PathBuf>,
    /// Sem fila, começa na hora.
    pub queue: Option<String>,
    pub connections: Option<usize>,
    pub expected_size: Option<u64>,
    pub ca: Option<PathBuf>,
}

impl NewDownload {
    pub fn from_url(url: Url) -> Self {
        Self { url, folder: None, queue: None, connections: None, expected_size: None, ca: None }
    }
}

pub struct Service {
    data: PathBuf,
    timings: Timings,
    limit: Arc<Limit>,
    /// Cada download em andamento leva uma cópia: a trava só abre quando ninguém mais escreve.
    lock: Arc<File>,
    inner: Mutex<Inner>,
}

struct Inner {
    state: State,
    running: HashMap<u64, Active>,
    /// Removidos que ainda estavam andando, e se o parcial vai junto.
    removed: HashMap<u64, bool>,
    /// Os que pararam por falha passageira e voltam sozinhos.
    retries: HashMap<u64, Retry>,
    between_retries: Timings,
    /// A janela de cada agenda na conferência anterior.
    windows: HashMap<String, Option<NaiveDateTime>>,
    /// Diários de concluídos. Só saem depois que o `state.json` guardou a conclusão.
    to_delete: Vec<PathBuf>,
    /// Concluídos que `begin` devolve, em vez de baixar outra cópia: os que terminaram de se
    /// concluir na abertura e os de um lote repetido.
    ready: Vec<u64>,
    dirty: bool,
    shutting_down: bool,
}

struct Active {
    control: Arc<Control>,
    task: JoinHandle<Result<Completed, Error>>,
    /// Se uma falha passageira o devolve à fila, em vez de virar erro.
    keeps_trying: bool,
}

struct Retry {
    attempts: Attempts,
    when: Instant,
}

impl Service {
    /// Toma a pasta de dados para este processo e lê o que ficou nela.
    ///
    /// # Errors
    ///
    /// `Error::Busy` se outra instância a segura: nesse caso nada é escrito. Os outros são de
    /// disco, ou um `state.json` gravado por um Fetchrush mais novo.
    pub fn open(data: &Path, timings: Timings) -> Result<Self, Error> {
        fs::create_dir_all(data)?;
        let lock = take_lock(data)?;
        // Porta deixada por quem morreu: com a trava aqui, ninguém mais tem API nesta pasta.
        if_exists(fs::remove_file(data.join(PORT_FILE)))?;
        let state = load(data)?;
        let limit = Arc::new(Limit::new(state.settings.limit));
        let mut inner = Inner {
            state,
            running: HashMap::new(),
            removed: HashMap::new(),
            retries: HashMap::new(),
            between_retries: timings.between_retries(),
            windows: HashMap::new(),
            to_delete: Vec::new(),
            ready: Vec::new(),
            dirty: false,
            shutting_down: false,
        };
        inner.check_journals(data);
        if inner.dirty {
            inner.save(data)?;
        }
        Ok(Self { data: data.to_owned(), timings, limit, lock: Arc::new(lock), inner: Mutex::new(inner) })
    }

    pub(crate) fn data(&self) -> &Path {
        &self.data
    }

    pub(crate) fn timings(&self) -> &Timings {
        &self.timings
    }

    /// Tudo como está agora, com o andamento de quem está baixando.
    pub fn snapshot(&self) -> State {
        let inner = self.lock();
        // ponytail: copia a lista inteira a cada chamada. Se pesar na janela, com dezenas de milhares de
        // itens, devolver só o que mudou.
        let mut state = inner.state.clone();
        for download in &mut state.downloads {
            let Some(active) = inner.running.get(&download.id) else { continue };
            let view = active.control.snapshot();
            if download.status == Status::Queued {
                let arriving = view.name.is_some() && !view.stalled;
                download.status = if arriving { Status::Downloading } else { Status::Connecting };
            }
            note_progress(download, view);
        }
        state
    }

    /// Se este serviço ainda tem o que fazer sozinho: algo andando, ou na fila com chance de andar.
    pub fn has_work(&self) -> bool {
        let inner = self.lock();
        let will_run = |download: &Download| {
            let queue_runs = |name: &String| {
                inner
                    .state
                    .queues
                    .iter()
                    .any(|queue| &queue.name == name && (queue.enabled || queue.schedule.is_some()))
            };
            download.status == Status::Queued && download.queue.as_ref().is_none_or(queue_runs)
        };
        !inner.running.is_empty() || inner.state.downloads.iter().any(will_run)
    }

    /// Entram todos ou nenhum. O que está na lista com erro, com o mesmo endereço e a mesma pasta,
    /// volta para a fila e continua de onde parou.
    ///
    /// # Errors
    ///
    /// Endereço, pasta ou fila que não servem, mais de 1.000 de uma vez, ou disco.
    pub fn add(&self, new_downloads: Vec<NewDownload>) -> Result<Vec<u64>, Error> {
        if new_downloads.len() > MAX_BATCH {
            return Err(refused("mais de 1.000 endereços de uma vez"));
        }
        let mut inner = self.lock();
        new_downloads.iter().try_for_each(|new| inner.check(new))?;
        let before = inner.state.clone();
        let enter = |new| match inner.with_error(&new) {
            Some(id) => inner.proceed(id, new),
            None => inner.include(&self.data, new),
        };
        let ids = new_downloads.into_iter().map(enter).collect();
        if let Err(error) = inner.save(&self.data) {
            inner.state = before;
            return Err(error.into());
        }
        Ok(ids)
    }

    /// Chamado antes de começar um lote. Se ele repete um que parou no meio, o que já está inteiro
    /// na pasta não é baixado de novo por `begin`. Sem nada pendente, é um pedido novo.
    pub fn continue_batch(&self, new_downloads: &[NewDownload]) {
        let mut inner = self.lock();
        let Inner { state, ready, .. } = &mut *inner;
        let in_batch = state.downloads.iter().filter(|download| new_downloads.iter().any(|new| is_same(download, new)));
        let (completed, pending): (Vec<_>, Vec<_>) = in_batch.partition(|download| is_completed(download));
        // O que está numa fila não veio de um lote.
        let stopped_midway = pending.iter().any(|download| download.queue.is_none())
            || completed.iter().any(|download| ready.contains(&download.id));
        if stopped_midway {
            let whole = completed.into_iter().filter(|download| is_whole(download));
            ready.extend(whole.map(|download| download.id));
        }
    }

    /// Começar agora, fora de qualquer fila. Se o mesmo endereço já está na lista para a mesma
    /// pasta e não terminou, continua aquele.
    ///
    /// # Errors
    ///
    /// Os de `add`.
    pub fn begin(&self, new: NewDownload) -> Result<u64, Error> {
        self.change(|inner| {
            inner.check(&new)?;
            let ready = &inner.ready;
            let matching = inner.state.downloads.iter().filter(|download| {
                is_same(download, &new) && (!is_completed(download) || ready.contains(&download.id))
            });
            // O que falta vem antes do que está pronto.
            let Some(download) = matching.min_by_key(|download| is_completed(download)) else {
                return Ok(inner.include(&self.data, NewDownload { queue: None, ..new }));
            };
            let id = download.id;
            if is_completed(download) {
                return Ok(id);
            }
            Ok(inner.proceed(id, NewDownload { queue: None, ..new }))
        })
    }

    pub fn pause(&self, id: u64) -> Result<(), Error> {
        self.change(|inner| {
            let download = inner.download(id)?;
            if !matches!(download.status, Status::Completed { .. }) {
                download.status = Status::Paused;
            }
            Ok(())
        })
    }

    pub fn pause_all(&self) -> Result<(), Error> {
        self.change(|inner| {
            for download in &mut inner.state.downloads {
                if download.status == Status::Queued {
                    download.status = Status::Paused;
                }
            }
            Ok(())
        })
    }

    /// Volta para a fila o que está pausado ou com erro. Quem espera uma falha passar tenta já.
    pub fn resume(&self, id: u64) -> Result<(), Error> {
        self.change(|inner| {
            inner.retries.remove(&id);
            let download = inner.download(id)?;
            if matches!(download.status, Status::Paused | Status::Error { .. }) {
                download.status = Status::Queued;
            }
            Ok(())
        })
    }

    /// Tira da lista. O arquivo concluído nunca é apagado.
    ///
    /// # Errors
    ///
    /// Download que não existe, ou disco: com a pasta fora do ar, o download continua na lista.
    pub fn remove(&self, id: u64, delete_partial: bool) -> Result<(), Error> {
        self.change(|inner| {
            inner.download(id)?;
            match inner.running.get(&id) {
                // Os arquivos saem quando ele parar de escrever.
                Some(active) => {
                    active.control.pause();
                    inner.removed.insert(id, delete_partial);
                }
                None => discard(&journal_of(&self.data, id), delete_partial)?,
            }
            inner.retries.remove(&id);
            inner.state.downloads.retain(|download| download.id != id);
            Ok(())
        })
    }

    pub fn start_queue(&self, name: &str) -> Result<(), Error> {
        self.change(|inner| {
            inner.queue(name)?.enabled = true;
            Ok(())
        })
    }

    /// Os que estão andando voltam para "na fila", com o progresso guardado.
    pub fn stop_queue(&self, name: &str) -> Result<(), Error> {
        self.change(|inner| {
            inner.queue(name)?.enabled = false;
            Ok(())
        })
    }

    /// Cria a fila, ou troca a de mesmo nome.
    pub fn save_queue(&self, queue: Queue) -> Result<(), Error> {
        if queue.name.trim().is_empty() {
            return Err(refused("a fila precisa de um nome"));
        }
        if queue.simultaneous == 0 {
            return Err(refused("a fila precisa de pelo menos um download por vez"));
        }
        if queue.schedule.is_some_and(|schedule| schedule.stop == Some(schedule.start)) {
            return Err(refused("o início e a parada da agenda são iguais"));
        }
        // Aceita, ela desligaria a fila e sumiria no passo seguinte.
        if queue.schedule.is_some_and(|schedule| schedule.is_over(Local::now().naive_local())) {
            return Err(refused("esse horário já passou; escolha outro dia"));
        }
        self.change(|inner| {
            // Só agenda mudada volta a valer do começo: salvar o resto não desfaz o que a pessoa ligou à mão.
            if inner.queue(&queue.name).is_ok_and(|current| current.schedule != queue.schedule) {
                inner.windows.remove(&queue.name);
            }
            match inner.queue(&queue.name) {
                Ok(current) => *current = queue,
                Err(_) => inner.state.queues.push(queue),
            }
            Ok(())
        })
    }

    /// Os downloads dela vão para a principal. Os de uma fila parada chegam pausados, para não
    /// começarem sozinhos.
    pub fn remove_queue(&self, name: &str) -> Result<(), Error> {
        if name == MAIN_QUEUE {
            return Err(refused("a fila principal não pode ser removida"));
        }
        self.change(|inner| {
            let enabled = inner.queue(name)?.enabled;
            inner.state.queues.retain(|queue| queue.name != name);
            inner.windows.remove(name);
            for download in &mut inner.state.downloads {
                if download.queue.as_deref() == Some(name) {
                    download.queue = Some(MAIN_QUEUE.to_owned());
                    if !enabled && download.status == Status::Queued {
                        download.status = Status::Paused;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn set_categories(&self, categories: Vec<Category>) -> Result<(), Error> {
        for (position, category) in categories.iter().enumerate() {
            if category.name.trim().is_empty() || categories[..position].iter().any(|one| one.name == category.name) {
                return Err(refused("cada categoria precisa de um nome só dela"));
            }
            let leaves =
                !category.folder.is_absolute() && category.folder.components().any(|c| c == Component::ParentDir);
            if category.folder.as_os_str().is_empty() || leaves {
                return Err(refused("a pasta da categoria é um nome dentro da pasta padrão ou um caminho completo"));
            }
        }
        self.change(|inner| {
            inner.state.categories = categories;
            Ok(())
        })
    }

    pub fn set_settings(&self, settings: Settings) -> Result<(), Error> {
        if !CONNECTIONS.contains(&settings.connections) {
            return Err(refused("use de 1 a 16 conexões"));
        }
        if settings.default_folder.as_ref().is_some_and(|folder| !folder.is_absolute()) {
            return Err(refused("a pasta padrão precisa do caminho completo"));
        }
        if settings.port == 0 {
            return Err(refused("a porta 0 não serve"));
        }
        self.change(|inner| {
            self.limit.change(settings.limit);
            inner.state.settings = settings;
            Ok(())
        })
    }

    /// Muda o limite de velocidade só enquanto este serviço estiver aberto.
    pub fn throttle(&self, rate: Option<NonZeroU64>) {
        self.limit.change(rate);
    }

    /// `step_at` com o relógio do computador.
    pub fn step(&self) -> Result<(), Error> {
        self.step_at(Local::now().naive_local())
    }

    /// Recolhe quem terminou, obedece à agenda e começa o que couber.
    ///
    /// # Errors
    ///
    /// Disco, ao guardar o estado ou apagar o que foi removido. O próximo passo tenta de novo.
    pub fn step_at(&self, now: NaiveDateTime) -> Result<(), Error> {
        let mut inner = self.lock();
        let collected = inner.collect(&self.data);
        inner.apply_schedules(now);
        inner.brake();
        for id in inner.startable() {
            self.launch(&mut inner, id, true);
        }
        if inner.dirty {
            inner.save(&self.data)?;
        }
        collected
    }

    /// Cuida de um download só, sem filas nem agenda: é o `fetchrush download`. Quem o chamou espera na
    /// linha de comando, então a falha que não passou nas tentativas do download vira erro.
    ///
    /// # Errors
    ///
    /// Os de `step_at`.
    pub fn step_for(&self, id: u64) -> Result<(), Error> {
        let mut inner = self.lock();
        let collected = inner.collect(&self.data);
        let can_start = !inner.running.contains_key(&id)
            && inner.state.downloads.iter().any(|download| download.id == id && download.status == Status::Queued);
        if can_start {
            self.launch(&mut inner, id, false);
        }
        if inner.dirty {
            inner.save(&self.data)?;
        }
        collected
    }

    /// Para os downloads e guarda o progresso. O que estava andando volta a andar na próxima
    /// abertura. Depois disto o serviço não começa mais nada.
    ///
    /// # Errors
    ///
    /// Disco.
    pub async fn shut_down(&self) -> Result<(), Error> {
        let running = {
            let mut inner = self.lock();
            inner.shutting_down = true;
            std::mem::take(&mut inner.running)
        };
        running.values().for_each(|active| active.control.pause());
        let mut failure = Ok(());
        for (id, active) in running {
            let Active { control, task, keeps_trying } = active;
            let result = task.await;
            let noted = self.lock().finished(&self.data, id, keeps_trying, control.snapshot(), result);
            failure = failure.and(noted);
        }
        self.lock().save(&self.data)?;
        failure
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Inner) -> Result<T, Error>) -> Result<T, Error> {
        let mut inner = self.lock();
        let finished = change(&mut inner)?;
        inner.brake();
        inner.save(&self.data)?;
        Ok(finished)
    }

    fn launch(&self, inner: &mut Inner, id: u64, keeps_trying: bool) {
        if inner.shutting_down {
            return;
        }
        let State { downloads, settings, categories, .. } = &mut inner.state;
        let Some(download) = downloads.iter_mut().find(|download| download.id == id) else { return };
        let folder = download.folder.clone().or_else(|| settings.default_folder.clone()).or_else(downloads_folder);
        let (Ok(url), Some(folder)) = (Url::parse(&download.url), folder) else {
            download.status = Status::Error { reason: "defina a pasta padrão e confira o endereço".to_owned() };
            inner.dirty = true;
            return;
        };
        let request = Request {
            categories: if download.folder.is_none() { categories.clone() } else { Vec::new() },
            connections: download.connections.unwrap_or(settings.connections),
            expected_size: download.expected_size,
            ca: download.ca.clone(),
            ..Request::new(url, folder, journal_of(&self.data, id))
        };
        let control = Arc::new(Control::with_global_limit(Arc::clone(&self.limit)));
        let (for_download, lock, timings) = (Arc::clone(&control), Arc::clone(&self.lock), self.timings.clone());
        let task = tokio::spawn(async move {
            let _lock = lock;
            crate::download::download(&request, &timings, &for_download).await
        });
        inner.running.insert(id, Active { control, task, keeps_trying });
    }
}

/// Sem `shut_down`, pelo menos ninguém continua baixando para um serviço que não existe mais.
impl Drop for Service {
    fn drop(&mut self) {
        self.lock().running.values().for_each(|active| active.control.pause());
    }
}

impl Inner {
    fn download(&mut self, id: u64) -> Result<&mut Download, Error> {
        let download = self.state.downloads.iter_mut().find(|download| download.id == id);
        download.ok_or_else(|| Error::Refused(format!("não há download {id}")))
    }

    fn queue(&mut self, name: &str) -> Result<&mut Queue, Error> {
        let queue = self.state.queues.iter_mut().find(|queue| queue.name == name);
        queue.ok_or_else(|| Error::Refused(format!("não há fila chamada {name}")))
    }

    fn check(&mut self, new: &NewDownload) -> Result<(), Error> {
        if let Some(reason) = address_refused(&new.url) {
            return Err(Error::Address(reason));
        }
        if [&new.folder, &new.ca].into_iter().flatten().any(|path| !path.is_absolute()) {
            return Err(refused("a pasta e o certificado precisam do caminho completo"));
        }
        match &new.queue {
            Some(name) => self.queue(name).map(drop),
            None => Ok(()),
        }
    }

    fn include(&mut self, data: &Path, new: NewDownload) -> u64 {
        // Um `state.json` perdido ou mais velho não pode dar a um download o diário de outro.
        let mut id = self.state.next_id;
        while journal_of(data, id).exists() {
            id += 1;
        }
        self.state.next_id = id + 1;
        let NewDownload { url, folder, queue, connections, expected_size, ca } = new;
        self.state.downloads.push(Download {
            id,
            url: url.into(),
            folder,
            destination: None,
            name: None,
            queue,
            status: Status::Queued,
            failure: None,
            total: None,
            downloaded: 0,
            segments: Vec::new(),
            resumes: None,
            warnings: Vec::new(),
            connections,
            expected_size,
            ca,
        });
        id
    }

    /// O que parou com erro e este pedido repete.
    fn with_error(&self, new: &NewDownload) -> Option<u64> {
        let idle = |download: &&Download| matches!(download.status, Status::Error { .. }) && is_same(download, new);
        self.state.downloads.iter().find(idle).map(|download| download.id)
    }

    /// Volta a andar do ponto em que parou, com o que foi pedido agora.
    fn proceed(&mut self, id: u64, new: NewDownload) -> u64 {
        self.retries.remove(&id);
        if let Ok(download) = self.download(id) {
            download.status = Status::Queued;
            download.queue = new.queue;
            download.connections = new.connections;
            download.expected_size = new.expected_size;
            download.ca = new.ca;
        }
        id
    }

    /// O diário sabe mais do que o `state.json` de um processo que morreu. O que morreu ao
    /// finalizar termina aqui, sem rede.
    fn check_journals(&mut self, data: &Path) {
        for download in &mut self.state.downloads {
            let path = journal_of(data, download.id);
            // Diário que não abre fica como está: o próprio download dirá o motivo.
            let Ok(Some(journal)) = Journal::read(&path) else { continue };
            if journal.url != download.url {
                continue;
            }
            if matches!(download.status, Status::Completed { .. }) {
                self.to_delete.push(path);
                self.dirty = true;
                continue;
            }
            download.name = Some(numbered(&journal.name, journal.number));
            download.destination = Some(journal.folder.clone());
            download.warnings.clone_from(&journal.warnings);
            match &journal.phase {
                Phase::DownloadingSegments { total, segments, .. } => {
                    download.total = Some(*total);
                    download.downloaded = segments.iter().map(|segment| segment.position - segment.start).sum();
                    download.segments.clone_from(segments);
                    download.resumes = Some(true);
                }
                Phase::DownloadingStream => {
                    download.downloaded = 0;
                    download.segments.clear();
                    download.resumes = Some(false);
                }
                Phase::Finishing { final_name, size } => {
                    let reachable = journal.check_folder().is_ok();
                    let finished = reachable.then(|| writer::resume_finalization(journal.clone(), final_name, *size));
                    let Some(Ok(Some(final_path))) = finished else { continue };
                    complete(download, final_path, *size);
                    self.ready.push(download.id);
                    self.to_delete.push(path);
                    self.dirty = true;
                }
            }
        }
        if self.state.queues.iter().all(|queue| queue.name != MAIN_QUEUE) {
            self.state.queues.extend(State::default().queues);
        }
    }

    fn collect(&mut self, data: &Path) -> Result<(), Error> {
        let finished = self.running.iter().filter(|(_, active)| active.task.is_finished());
        let finished: Vec<u64> = finished.map(|(id, _)| *id).collect();
        let mut failure = Ok(());
        for id in finished {
            let Some(active) = self.running.get_mut(&id) else { continue };
            // Pode não estar pronto ainda para o `tokio`: fica para o próximo passo.
            let Some(result) = (&mut active.task).now_or_never() else { continue };
            let (snapshot, keeps_trying) = (active.control.snapshot(), active.keeps_trying);
            self.running.remove(&id);
            failure = failure.and(self.finished(data, id, keeps_trying, snapshot, result));
        }
        failure
    }

    fn finished(
        &mut self,
        data: &Path,
        id: u64,
        keeps_trying: bool,
        snapshot: Snapshot,
        result: Result<Result<Completed, Error>, JoinError>,
    ) -> Result<(), Error> {
        if let Some(delete_partial) = self.removed.remove(&id) {
            return Ok(discard(&journal_of(data, id), delete_partial)?);
        }
        self.dirty = true;
        let Ok(download) = self.download(id) else { return Ok(()) };
        note_progress(download, snapshot);
        let downloaded = download.downloaded;
        let (reason, transient) = match result {
            Ok(Ok(Completed { path, size, warnings })) => {
                complete(download, path, size);
                download.warnings = warnings;
                self.retries.remove(&id);
                self.to_delete.push(journal_of(data, id));
                return Ok(());
            }
            // Quem pausou já deixou a situação certa.
            Ok(Err(Error::Paused)) => return Ok(()),
            Ok(Err(error)) => (error.to_string(), keeps_trying && error.goes_away_with_time()),
            Err(_) => ("defeito do Fetchrush: o download morreu".to_owned(), false),
        };
        let retry = transient && self.schedule_retry(id, downloaded);
        let Ok(download) = self.download(id) else { return Ok(()) };
        if retry {
            download.failure = Some(reason);
        } else if download.status == Status::Queued {
            download.status = Status::Error { reason };
            download.failure = None;
        }
        Ok(())
    }

    /// Quando tentar de novo. `false` se já basta.
    fn schedule_retry(&mut self, id: u64, downloaded: u64) -> bool {
        let new = || Retry { attempts: Attempts::since(0), when: Instant::now() };
        let retry = self.retries.entry(id).or_insert_with(new);
        let Some(delay) = retry.attempts.failed(downloaded, &self.between_retries) else {
            self.retries.remove(&id);
            return false;
        };
        retry.when = Instant::now() + delay;
        true
    }

    fn apply_schedules(&mut self, now: NaiveDateTime) {
        for queue in &mut self.state.queues {
            let Some(schedule) = queue.schedule else { continue };
            if let Some(enabled) = schedule.decide(self.windows.get(&queue.name).copied(), now) {
                self.dirty |= queue.enabled != enabled;
                queue.enabled = enabled;
            }
            self.windows.insert(queue.name.clone(), schedule.window(now));
            if schedule.is_over(now) {
                queue.schedule = None;
                self.dirty = true;
            }
        }
    }

    /// Quantos downloads cada fila ligada aceita ao mesmo tempo.
    fn slots(&self) -> HashMap<&str, usize> {
        let enabled = self.state.queues.iter().filter(|queue| queue.enabled);
        enabled.map(|queue| (queue.name.as_str(), queue.simultaneous)).collect()
    }

    /// Pausa o que não pode mais andar: pausado, de fila parada ou além do limite dela.
    fn brake(&self) {
        let mut slots = self.slots();
        for download in &self.state.downloads {
            let Some(active) = self.running.get(&download.id) else { continue };
            let fits = download.status == Status::Queued && take_slot(&mut slots, download.queue.as_deref());
            if !fits {
                active.control.pause();
            }
        }
    }

    /// Os que podem começar agora, na ordem da lista.
    fn startable(&self) -> Vec<u64> {
        let mut slots = self.slots();
        // Quem está andando já ocupa a vaga, mesmo que ainda esteja parando.
        for download in &self.state.downloads {
            if self.running.contains_key(&download.id) {
                take_slot(&mut slots, download.queue.as_deref());
            }
        }
        let now = Instant::now();
        // Quem espera uma falha passar não segura a vaga de quem pode andar.
        let idle = self.state.downloads.iter().filter(|download| {
            download.status == Status::Queued
                && !self.running.contains_key(&download.id)
                && self.retries.get(&download.id).is_none_or(|retry| retry.when <= now)
        });
        let with_slot = idle.filter(|download| take_slot(&mut slots, download.queue.as_deref()));
        with_slot.map(|download| download.id).collect()
    }

    fn save(&mut self, data: &Path) -> io::Result<()> {
        self.dirty = true;
        save_state(data, &self.state)?;
        self.dirty = false;
        self.to_delete.drain(..).try_for_each(|journal| Journal::delete(&journal))
    }
}

/// Toma uma vaga da fila, se ela tem. Sem fila, sempre tem.
fn take_slot(slots: &mut HashMap<&str, usize>, queue: Option<&str>) -> bool {
    let Some(queue) = queue else { return true };
    let Some(left) = slots.get_mut(queue).filter(|left| **left > 0) else { return false };
    *left -= 1;
    true
}

/// Antes de o servidor responder, a foto não tem nada: o que já se sabia continua.
fn note_progress(download: &mut Download, snapshot: Snapshot) {
    if snapshot.name.is_none() {
        return;
    }
    download.name = snapshot.name;
    download.destination = snapshot.folder;
    download.total = snapshot.total;
    download.downloaded = snapshot.downloaded;
    download.segments = snapshot.segments;
    download.resumes = Some(snapshot.resumes);
    download.warnings = snapshot.warnings;
    // O servidor respondeu: o que quer que fosse, passou.
    download.failure = None;
}

fn complete(download: &mut Download, path: PathBuf, size: u64) {
    download.name = path.file_name().map(|name| name.to_string_lossy().into_owned());
    download.destination = path.parent().map(Path::to_owned);
    download.total = Some(size);
    download.downloaded = size;
    download.failure = None;
    download.status = Status::Completed { path };
}

fn is_completed(download: &Download) -> bool {
    matches!(download.status, Status::Completed { .. })
}

fn is_same(download: &Download, new: &NewDownload) -> bool {
    download.url == new.url.as_str() && download.folder == new.folder
}

/// Se o arquivo concluído ainda está onde ficou, com o tamanho que tinha.
fn is_whole(download: &Download) -> bool {
    let Status::Completed { path } = &download.status else { return false };
    fs::metadata(path).is_ok_and(|file| file.is_file() && Some(file.len()) == download.total)
}

fn refused(reason: &str) -> Error {
    Error::Refused(reason.to_owned())
}

fn journal_of(data: &Path, id: u64) -> PathBuf {
    data.join(format!("journals/{id}.json"))
}

fn downloads_folder() -> Option<PathBuf> {
    Some(directories::UserDirs::new()?.download_dir()?.to_owned())
}

/// Sai o diário e, se pedido, o `.fetchrush` dele.
fn discard(path: &Path, delete_partial: bool) -> io::Result<()> {
    match Journal::read(path)? {
        Some(journal) if delete_partial => journal.discard(),
        _ => Journal::delete(path),
    }
}

/// Se outra instância segura a trava, o arquivo já existe e nada muda nele.
fn take_lock(data: &Path) -> Result<File, Error> {
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(data.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// O `state.json` ou, se ele não serve, o anterior. O que não dá para ler é guardado, não apagado.
fn load(data: &Path) -> Result<State, Error> {
    for name in ["state.json", "state.json.bak"] {
        let path = data.join(name);
        let Some(text) = if_exists(fs::read(&path))? else { continue };
        if let Some(state) = parse_state(&text)? {
            return Ok(state);
        }
        keep_corrupt(&path)?;
    }
    Ok(State::default())
}

fn parse_state(text: &[u8]) -> Result<Option<State>, Error> {
    #[derive(Deserialize)]
    struct Format {
        version: u32,
    }
    // Lido à parte: um formato novo pode não caber nos tipos de hoje, e regravá-lo perderia dados.
    if serde_json::from_slice::<Format>(text).is_ok_and(|format| format.version > VERSION) {
        return Err(refused("o state.json foi gravado por um Fetchrush mais novo; atualize o Fetchrush"));
    }
    Ok(serde_json::from_slice(text).ok())
}

fn keep_corrupt(path: &Path) -> io::Result<()> {
    let free = |number: u32| {
        let suffix = if number == 0 { String::new() } else { format!(".{number}") };
        path.with_file_name(format!("state.json.corrupt{suffix}"))
    };
    let mut number = 0;
    while free(number).try_exists()? {
        number += 1;
    }
    fs::rename(path, free(number))
}

/// O novo entra de uma vez e o anterior fica em `.bak`.
fn save_state(data: &Path, state: &State) -> io::Result<()> {
    let current = data.join("state.json");
    let temporary = data.join("state.json.tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(&serde_json::to_vec(state)?)?;
    file.sync_all()?;
    if_exists(fs::rename(&current, data.join("state.json.bak")))?;
    fs::rename(temporary, current)
}
