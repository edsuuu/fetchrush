use std::collections::BTreeSet;
use std::fs::File;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures_util::future::try_join_all;
use reqwest::header::{HeaderMap, TRANSFER_ENCODING};
use reqwest::{Response, StatusCode, Url};
use tokio::sync::watch;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::sleep;

use crate::domain::name;
use crate::domain::segments::{Map, Owner, Span};
use crate::domain::state::{Attempts, Category, Error, Timings, Warning};
use crate::domain::validator::Validator;
use crate::journal::{Journal, Phase};
use crate::limit::Limit;
use crate::probe::{self, Failure, Mode, Network, Probe, address_refused, retry};
use crate::segment::{Target, receive, work};
use crate::{lock, writer};

/// Conexões simultâneas que um download aceita.
pub const CONNECTIONS: RangeInclusive<usize> = 1..=16;

/// O que baixar e onde guardar.
#[derive(Debug, Clone)]
pub struct Request {
    pub url: Url,
    pub folder: PathBuf,
    /// Desviam o arquivo para a pasta da categoria. Vazio quando a pessoa escolheu a pasta.
    pub categories: Vec<Category>,
    /// Arquivo que guarda o andamento deste download, e só dele.
    pub journal: PathBuf,
    /// Fora de `CONNECTIONS`, vale o limite mais próximo.
    pub connections: usize,
    /// O tamanho que o navegador viu. Resposta com outro é outra coisa, e o download para.
    pub expected_size: Option<u64>,
    /// PEM com uma autoridade de certificado a mais, além das do sistema.
    pub ca: Option<PathBuf>,
}

impl Request {
    pub fn new(url: Url, folder: PathBuf, journal: PathBuf) -> Self {
        Self { url, folder, categories: Vec::new(), journal, connections: 8, expected_size: None, ca: None }
    }

    fn connections(&self) -> usize {
        self.connections.clamp(*CONNECTIONS.start(), *CONNECTIONS.end())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completed {
    pub path: PathBuf,
    pub size: u64,
    pub warnings: Vec<Warning>,
}

/// Quem exibe lê a foto e quem manda pausa ou muda o limite, de qualquer thread.
#[derive(Default)]
pub struct Control {
    pause: watch::Sender<bool>,
    global_limit: Arc<Limit>,
    limit: Arc<Limit>,
    view: Mutex<View>,
}

#[derive(Default)]
struct View {
    name: Option<String>,
    folder: Option<PathBuf>,
    map: Option<Arc<Mutex<Map>>>,
    resumes: bool,
    warnings: Vec<Warning>,
}

/// O andamento num instante. `total` fica vazio quando o servidor não informou o tamanho.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub name: Option<String>,
    /// Onde o arquivo está sendo escrito.
    pub folder: Option<PathBuf>,
    pub total: Option<u64>,
    pub downloaded: u64,
    pub segments: Vec<Span>,
    pub resumes: bool,
    /// Falta arquivo e nenhuma conexão está trazendo: a rede caiu ou o servidor ainda não respondeu.
    pub stalled: bool,
    pub warnings: Vec<Warning>,
}

impl Control {
    /// Para um download que divide o limite de velocidade com outros.
    pub fn with_global_limit(global_limit: Arc<Limit>) -> Self {
        Self { global_limit, ..Self::default() }
    }

    /// O limite só deste download.
    pub fn limit(&self) -> &Limit {
        &self.limit
    }

    /// Pede para parar. `download` devolve `Error::Paused` com o diário e o `.fetchrush` em dia.
    pub fn pause(&self) {
        self.pause.send_replace(true);
    }

    pub fn snapshot(&self) -> Snapshot {
        let view = lock(&self.view);
        let snapshot = Snapshot {
            name: view.name.clone(),
            folder: view.folder.clone(),
            resumes: view.resumes,
            warnings: view.warnings.clone(),
            ..Snapshot::default()
        };
        let Some(map) = &view.map else { return snapshot };
        let map = lock(map);
        Snapshot {
            total: map.total(),
            downloaded: map.downloaded(),
            segments: map.spans(),
            stalled: map.stalled(),
            ..snapshot
        }
    }

    async fn until_paused<T, E: From<Error>>(&self, job: impl Future<Output = Result<T, E>>) -> Result<T, E> {
        let mut pause = self.pause.subscribe();
        tokio::select! {
            biased;
            _ = pause.wait_for(|paused| *paused) => Err(Error::Paused.into()),
            result = job => result,
        }
    }
}

/// Baixa ou retoma até o fim. Todo caminho termina: em arquivo inteiro ou em erro com motivo.
///
/// Ao concluir, o diário fica em `finishing`: quem chama registra a conclusão e só então o apaga
/// com `Journal::delete`. Chamar de novo com ele no lugar devolve o mesmo resultado sem usar a rede.
///
/// Para interromper, use `Control::pause`: ele espera o disco. Largar o futuro no meio deixa a
/// escrita terminando sozinha, e outro `download` do mesmo diário escreveria junto com ela.
///
/// # Errors
///
/// `Error::Paused` depois de `Control::pause`. Os outros também mantêm o que já foi baixado.
pub async fn download(request: &Request, timings: &Timings, control: &Control) -> Result<Completed, Error> {
    if let Some(reason) = address_refused(&request.url) {
        return Err(Error::Address(reason));
    }
    let network = Network {
        limits: [Arc::clone(&control.limit), Arc::clone(&control.global_limit)],
        expected_size: request.expected_size,
        ..Network::new(timings, request.ca.as_deref())?
    };
    Task { request, control, network, warnings: Vec::new(), restarts: 0 }.execute().await
}

struct Task<'a> {
    request: &'a Request,
    control: &'a Control,
    network: Network,
    warnings: Vec<Warning>,
    restarts: u32,
}

enum Start {
    FromZero,
    Resume(Box<Plan>),
    Completed(Completed),
}

/// Tudo pronto para as conexões começarem.
struct Plan {
    journal: Journal,
    file: File,
    map: Map,
    target: Target,
}

impl Task<'_> {
    async fn execute(&mut self) -> Result<Completed, Error> {
        let mut start = self.resume().await?;
        loop {
            let plan = match start {
                Start::Completed(completed) => return Ok(completed),
                Start::Resume(plan) => *plan,
                Start::FromZero => {
                    let by_segments = self.restarts < self.network.timings.restarts;
                    if !by_segments {
                        self.warn(Warning::UnstableVersion);
                    }
                    let target = probe::Target {
                        client: &self.network.follows,
                        url: &self.request.url,
                        by_segments,
                        name: None,
                    };
                    let probe = self.control.until_paused(retry(&self.network, target)).await?;
                    let Probe { final_url, name, mode } = probe;
                    match mode {
                        Mode::Single(response) => return self.single_stream(final_url, name, response).await,
                        Mode::Segments { total, validator } => self.prepare(final_url, name, total, validator).await?,
                    }
                }
            };
            match self.in_segments(plan).await {
                Ok(completed) => return Ok(completed),
                Err(Failure::Changed) => self.changed(),
                Err(Failure::Permanent(error) | Failure::Transient(error, _)) => return Err(error),
            }
            start = Start::FromZero;
        }
    }

    /// Decide pelo diário o que ainda serve. O que não serve sai do disco aqui.
    async fn resume(&mut self) -> Result<Start, Error> {
        let Some(mut journal) = Journal::read(&self.request.journal)? else {
            return Ok(Start::FromZero);
        };
        if journal.url != self.request.url.as_str() {
            return Err(Error::Internal("o diário é de outro endereço"));
        }
        self.warnings.clone_from(&journal.warnings);
        // Antes de abrir qualquer arquivo: um disco que volta no meio da conferência não pode ter o
        // `.fetchrush` dado como ausente e apagado em seguida.
        let saved = journal.clone();
        on_disk(move || saved.check_folder()).await?;

        match journal.phase.clone() {
            Phase::Finishing { final_name, size } => {
                let finalized = journal.clone();
                let path = on_disk(move || writer::resume_finalization(finalized, &final_name, size)).await?;
                if let Some(path) = path {
                    return Ok(Start::Completed(Completed { path, size, warnings: self.warnings.clone() }));
                }
            }
            Phase::DownloadingSegments { total, validator, segments } => {
                let leftovers =
                    (Map::restore(total, &segments), writer::reopen(&journal, total)?, Url::parse(&journal.final_url));
                if let (Some(map), Some(file), Ok(final_url)) = leftovers {
                    let (url, mode) = self.probe_again(&final_url, &journal.name).await?;
                    if matches!(mode, Mode::Segments { total: seen, validator: ref other } if seen == total && *other == validator)
                    {
                        journal.final_url = url.to_string();
                        let name = journal.name.clone();
                        return Ok(Start::Resume(Box::new(Plan {
                            journal,
                            file,
                            map,
                            target: Target { url, validator, total, name },
                        })));
                    }
                    self.changed();
                }
            }
            Phase::DownloadingStream => {}
        }
        on_disk(move || journal.discard()).await?;
        Ok(Start::FromZero)
    }

    /// Volta à URL final guardada. Só se ela morreu é que vale perguntar de novo à original.
    async fn probe_again(&self, final_url: &Url, name: &str) -> Result<(Url, Mode), Error> {
        let at_final =
            probe::Target { client: &self.network.direct, url: final_url, by_segments: true, name: Some(name) };
        let probe = match self.control.until_paused(retry(&self.network, at_final)).await {
            Err(error) if !matches!(error, Error::Paused) => {
                let at_original = probe::Target { client: &self.network.follows, url: &self.request.url, ..at_final };
                self.control.until_paused(retry(&self.network, at_original)).await?
            }
            result => result?,
        };
        Ok((probe.final_url, probe.mode))
    }

    async fn prepare(&self, url: Url, name: String, total: u64, validator: Validator) -> Result<Plan, Error> {
        let map = Map::in_segments(total, self.request.connections())
            .ok_or(Error::Internal("trechos de um arquivo vazio"))?;
        let phase = Phase::DownloadingSegments { total, validator: validator.clone(), segments: map.spans() };
        let (journal, file) = self.create(&url, name.clone(), phase, total).await?;
        Ok(Plan { journal, file, map, target: Target { url, validator, total, name } })
    }

    async fn create(&self, final_url: &Url, name: String, phase: Phase, size: u64) -> Result<(Journal, File), Error> {
        let Request { url, folder, categories, journal, .. } = self.request;
        let folder = name::category(&name, categories).map_or(folder.clone(), |one| folder.join(&one.folder));
        let mut journal = Journal::new(journal.clone(), url.to_string(), final_url.to_string(), folder, name, phase);
        journal.warnings.clone_from(&self.warnings);
        on_disk(move || {
            let file = writer::create(&mut journal, size)?;
            Ok::<_, Error>((journal, file))
        })
        .await
    }

    async fn in_segments(&self, plan: Plan) -> Result<Completed, Failure> {
        let Plan { journal, file, map, target } = plan;
        let map = Arc::new(Mutex::new(map));
        self.show(&journal, &map, true);

        let copy = file.try_clone().map_err(Error::from)?;
        let interval = self.network.timings.save_journal;
        let (blocks, writer_task) = writer::start(copy, Arc::clone(&map), Some(journal.clone()), interval);
        let connections = (0..self.request.connections()).map(|_| work(&self.network, &target, &map, &blocks));
        let result = self.control.until_paused(try_join_all(connections)).await;
        drop(blocks);
        finish(writer_task).await?;

        match result {
            Ok(_) if lock(&map).complete() => Ok(self.complete(file, journal, target.total).await?),
            Ok(_) => Err(Error::Internal("as conexões acabaram e sobrou trecho").into()),
            Err(Failure::Changed) => {
                on_disk(move || journal.discard()).await?;
                Err(Failure::Changed)
            }
            Err(failure) => Err(failure),
        }
    }

    /// Uma resposta só, do primeiro ao último byte. Sem posição para retomar, toda falha volta ao zero.
    async fn single_stream(&mut self, url: Url, name: String, response: Response) -> Result<Completed, Error> {
        let (journal, file) = self.create(&url, name, Phase::DownloadingStream, 0).await?;
        let mut response = Some(response);
        let mut attempts = Attempts::since(0);
        let mut stops = BTreeSet::new();
        let mut full_restarts = 0;
        loop {
            let (error, requested) = match self.receive_all(&url, response.take(), &journal, &file).await {
                Ok(size) => return self.complete(file, journal, size).await,
                Err(Failure::Transient(error, requested)) => (error, requested),
                Err(Failure::Permanent(error)) => return Err(error),
                Err(Failure::Changed) => return Err(Error::Internal("fluxo único não compara versões")),
            };
            if let Some(map) = &lock(&self.control.view).map {
                lock(map).mark(0, Owner::Waiting);
            }
            let snapshot = self.control.snapshot();
            stops.insert(snapshot.downloaded);
            let delay = attempts.failed(snapshot.downloaded, &self.network.timings);
            let Some(delay) = delay.filter(|_| full_restarts < self.network.timings.full_restarts) else {
                return Err(match (error, snapshot.total) {
                    // Parar sempre no mesmo byte não é queda: o servidor não tem o que anunciou.
                    (Error::Interrupted, Some(announced)) if stops.len() == 1 => {
                        Error::ShortDelivery { received: snapshot.downloaded, announced }
                    }
                    (error, _) => error,
                });
            };
            let pause = async {
                sleep(requested.unwrap_or(delay)).await;
                Ok::<_, Error>(())
            };
            self.control.until_paused(pause).await?;
            full_restarts += 1;
        }
    }

    async fn receive_all(
        &mut self,
        url: &Url,
        response: Option<Response>,
        journal: &Journal,
        file: &File,
    ) -> Result<u64, Failure> {
        let response = match response {
            Some(response) => response,
            None => self.control.until_paused(self.network.ask(&self.network.direct, url, HeaderMap::new())).await?,
        };
        if response.status() != StatusCode::OK {
            return Err(self.network.refuse(&response));
        }
        let size = response.content_length();
        self.network.check(&response, &journal.name, size)?;
        let encoding = response.headers().get(TRANSFER_ENCODING).and_then(|value| value.to_str().ok());
        let until_close =
            size.is_none() && !encoding.is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));

        let map = Arc::new(Mutex::new(Map::single_stream(size)));
        self.show(journal, &map, false);
        let copy = file.try_clone().map_err(Error::from)?;
        let copy = on_disk(move || {
            copy.set_len(0)?;
            copy.set_len(size.unwrap_or(0))?;
            Ok::<_, Error>(copy)
        })
        .await?;
        let (blocks, writer_task) = writer::start(copy, Arc::clone(&map), None, self.network.timings.save_journal);
        lock(&map).mark(0, Owner::Receiving);
        let result = self.control.until_paused(receive(&self.network, response, &map, 0, &blocks)).await;
        drop(blocks);
        finish(writer_task).await?;
        result?;

        let mut map = lock(&map);
        map.finish();
        if !map.complete() {
            return Err(Failure::Transient(Error::Interrupted, None));
        }
        let total = map.downloaded();
        drop(map);
        if until_close {
            self.warn(Warning::SizeUnknown);
        }
        Ok(total)
    }

    async fn complete(&self, file: File, mut journal: Journal, size: u64) -> Result<Completed, Error> {
        journal.warnings.clone_from(&self.warnings);
        let path = on_disk(move || writer::finalize(file, journal, size)).await?;
        Ok(Completed { path, size, warnings: self.warnings.clone() })
    }

    fn show(&self, journal: &Journal, map: &Arc<Mutex<Map>>, resumes: bool) {
        *lock(&self.control.view) = View {
            name: Some(name::numbered(&journal.name, journal.number)),
            folder: Some(journal.folder.clone()),
            map: Some(Arc::clone(map)),
            resumes,
            warnings: self.warnings.clone(),
        };
    }

    fn changed(&mut self) {
        self.restarts += 1;
        self.warn(Warning::FileChanged);
    }

    fn warn(&mut self, warning: Warning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
            lock(&self.control.view).warnings.clone_from(&self.warnings);
        }
    }
}

async fn on_disk<T, E>(job: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, Error>
where
    T: Send + 'static,
    E: Into<Error> + Send + 'static,
{
    let result = spawn_blocking(job).await.map_err(|_| Error::Internal("a tarefa de disco morreu"))?;
    result.map_err(Into::into)
}

/// Espera o escritor esvaziar a fila. O erro dele explica mais do que o das conexões que ele derrubou.
async fn finish(writer_task: JoinHandle<std::io::Result<()>>) -> Result<(), Error> {
    Ok(writer_task.await.map_err(|_| Error::Internal("o escritor morreu"))??)
}
