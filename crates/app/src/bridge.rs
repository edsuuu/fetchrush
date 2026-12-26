//! O serviço numa thread própria. A janela manda pedidos e lê o último quadro: disco e rede nunca a
//! fazem esperar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::runtime::Runtime;

use fetchrush_engine::api::{self, Api};
use fetchrush_engine::domain::state::{Queue, Settings, State};
use fetchrush_engine::{
    Category, Error, Local, NaiveDateTime, NewDownload, Service, Timings, Url, address_refused, readable_reason,
};

use crate::pace::{Meter, Pace};

const WITH_DOWNLOAD: Duration = Duration::from_millis(100);
const WITHOUT_DOWNLOAD: Duration = Duration::from_millis(400);

/// Tudo que a tela mostra da lista.
#[derive(Debug, Default, PartialEq)]
pub struct Listing {
    pub state: State,
    /// Só de quem está baixando há tempo bastante para medir.
    pub paces: HashMap<u64, Pace>,
}

#[derive(Debug, Clone, Default)]
pub enum List {
    #[default]
    Opening,
    Open(Arc<Listing>),
    /// Outra instância segura a pasta de dados. Nada foi escrito nela.
    AlreadyOpen,
    /// A pasta de dados não abriu. Nada foi escrito nela.
    Failed(String),
}

/// A API local, por onde a extensão do navegador fala com a janela.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ApiStatus {
    /// Esta janela não foi aberta para ter API.
    #[default]
    Disabled,
    Listening {
        port: u16,
        token: String,
    },
    Failed {
        port: u16,
        reason: String,
    },
}

/// O que a tela lê a cada quadro.
#[derive(Debug, Clone, Default)]
pub struct Board {
    pub list: List,
    /// Muda junto com `list`.
    pub revision: u64,
    /// Do último pedido de formulário: o id do primeiro download que entrou, ou zero quando o
    /// pedido não cria download. Vazio enquanto não chega.
    pub reply: Option<Result<u64, String>>,
    pub api: ApiStatus,
    /// Do computador, para a régua da agenda.
    pub now: NaiveDateTime,
    /// Um comando ou uma gravação que não deu certo.
    pub complaint: Option<String>,
}

/// O que a pessoa pediu.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Entram todos ou nenhum.
    Add {
        urls: Vec<String>,
        folder: Option<PathBuf>,
        /// Sem fila, começa na hora.
        queue: Option<String>,
    },
    Pause(Vec<u64>),
    PauseAll,
    Resume(Vec<u64>),
    Remove {
        ids: Vec<u64>,
        delete_partial: bool,
    },
    StartQueue(String),
    StopQueue(String),
    SaveQueue(Queue),
    RemoveQueue(String),
    SetCategories(Vec<Category>),
    Configure(Box<Settings>),
    DismissComplaint,
    /// Do sistema: quem atende é a janela.
    ChooseFolder,
    RevealInFolder(PathBuf),
    Close,
}

impl Request {
    /// Se quem pediu está com o formulário aberto esperando o resultado.
    fn expects_reply(&self) -> bool {
        matches!(
            self,
            Self::Add { .. } | Self::SaveQueue(_) | Self::RemoveQueue(_) | Self::SetCategories(_) | Self::Configure(_)
        )
    }
}

/// O endereço, ou por que o Fetchrush não o usa. É a mesma regra do motor.
pub fn parse_address(text: &str) -> Result<Url, String> {
    let url =
        Url::parse(text).map_err(|_| "endereço incompleto; use um como https://exemplo.org/arquivo".to_owned())?;
    match address_refused(&url) {
        Some(reason) => Err(format!("endereço inválido: {reason}")),
        None => Ok(url),
    }
}

type Notify = Box<dyn Fn() + Send>;

pub struct Bridge {
    requests: Option<Sender<Request>>,
    board: Arc<Mutex<Board>>,
    thread: Option<JoinHandle<()>>,
}

impl Bridge {
    /// `changed` é chamado a cada quadro novo. Sem `with_api`, a porta da extensão não é aberta.
    pub fn open(data: PathBuf, timings: Timings, with_api: bool, changed: impl Fn() + Send + 'static) -> Self {
        let (requests, incoming) = channel();
        let board = Arc::new(Mutex::new(Board::default()));
        let for_thread = Arc::clone(&board);
        let thread = thread::spawn(move || {
            let changed: Notify = Box::new(changed);
            if let Err(error) = serve(&data, timings, with_api, &incoming, &for_thread, &changed) {
                let mut board = lock(&for_thread);
                board.list = match error {
                    Error::Busy => List::AlreadyOpen,
                    error => List::Failed(error.to_string()),
                };
                board.revision += 1;
                drop(board);
                changed();
            }
        });
        Self { requests: Some(requests), board, thread: Some(thread) }
    }

    pub fn board(&self) -> Board {
        Board { now: Local::now().naive_local(), ..lock(&self.board).clone() }
    }

    pub fn ask(&self, request: Request) {
        if request == Request::DismissComplaint {
            lock(&self.board).complaint = None;
            return;
        }
        if request.expects_reply() {
            lock(&self.board).reply = None;
        }
        if let Some(requests) = &self.requests {
            // Só falha se a lista não abriu, e aí a tela não tem o que pedir.
            requests.send(request).ok();
        }
    }

    pub fn complain(&self, complaint: String) {
        lock(&self.board).complaint = Some(complaint);
    }

    /// Pausa o que está andando e guarda o progresso. Chamar de novo não faz nada.
    pub fn close(&mut self) {
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.close();
    }
}

fn lock(board: &Mutex<Board>) -> MutexGuard<'_, Board> {
    board.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Até a janela fechar.
fn serve(
    data: &Path,
    timings: Timings,
    with_api: bool,
    incoming: &Receiver<Request>,
    board: &Mutex<Board>,
    changed: &Notify,
) -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let service = Arc::new(Service::open(data, timings)?);
    let _inside = runtime.enter();
    let mut meter = Meter::default();
    let mut last = Arc::new(Listing::default());
    let mut step_complaint = String::new();
    let mut reply = None;
    let mut api = None;
    // A porta em que a API está ou tentou estar.
    let mut tried_port = None;
    loop {
        if let Err(error) = service.step() {
            // O passo seguinte tenta de novo: dizer uma vez basta.
            let error = error.to_string();
            if error != step_complaint {
                lock(board).complaint = Some(format!("não deu para guardar a lista: {error}"));
                step_complaint = error;
            }
        } else {
            step_complaint.clear();
        }
        let state = service.snapshot();
        let port = state.settings.port;
        let mut opened = None;
        if with_api && tried_port != Some(port) {
            tried_port = Some(port);
            // A anterior fecha antes: na mesma porta, a nova não abriria.
            drop(api.take());
            let (new_api, status) = open_api(&runtime, &service, data, port);
            api = new_api;
            opened = Some(status);
        }
        let paces = meter.measure(&state.downloads, Instant::now());
        let listing = Listing { state, paces };
        let mut current = lock(board);
        let is_new = matches!(current.list, List::Opening) || *last != listing;
        if is_new {
            last = Arc::new(listing);
            current.list = List::Open(Arc::clone(&last));
            current.revision += 1;
        }
        // Tudo junto: quem acabou de entrar já está na lista, e a porta nova não aparece com o formulário
        // dela ainda aberto.
        let api_changed = opened.is_some();
        if let Some(status) = opened {
            current.api = status;
        }
        let replied = reply.is_some();
        if replied {
            current.reply = reply.take();
        }
        drop(current);
        if is_new || api_changed || replied {
            changed();
        }
        let pause = if service.has_work() { WITH_DOWNLOAD } else { WITHOUT_DOWNLOAD };
        let first = incoming.recv_timeout(pause);
        if first == Err(RecvTimeoutError::Disconnected) {
            break;
        }
        for request in first.into_iter().chain(incoming.try_iter()) {
            // Salvar os ajustes também é o jeito de tentar de novo uma porta que estava ocupada.
            if matches!(request, Request::Configure(_)) && api.is_none() {
                tried_port = None;
            }
            let wants_reply = request.expects_reply();
            let finished = obey(&service, request).map_err(|error| error.to_string());
            if wants_reply {
                reply = Some(finished);
            } else if let Err(error) = finished {
                lock(board).complaint = Some(error);
                changed();
            }
        }
    }
    // Antes: ninguém recebe um "sim" de quem está saindo.
    drop(api);
    runtime.block_on(service.shut_down())
}

fn open_api(runtime: &Runtime, service: &Arc<Service>, data: &Path, port: u16) -> (Option<Api>, ApiStatus) {
    let open = runtime.block_on(Api::open(Arc::clone(service), port)).and_then(|api| Ok((api, api::token(data)?)));
    match open {
        Ok((api, token)) => (Some(api), ApiStatus::Listening { port, token }),
        Err(error) => (None, ApiStatus::Failed { port, reason: readable_reason(&error.to_string()) }),
    }
}

// ponytail: cada download grava o `state.json` uma vez. Pausar ou remover milhares de uma vez leva
// minutos; se alguém precisar, o serviço ganha as versões em lote.
/// Devolve o id do primeiro download que entrou, ou zero.
fn obey(service: &Service, request: Request) -> Result<u64, Error> {
    let finished = match request {
        Request::Add { urls, folder, queue } => return add(service, &urls, folder, queue),
        Request::Pause(ids) => ids.into_iter().try_for_each(|id| service.pause(id)),
        Request::PauseAll => service.pause_all(),
        Request::Resume(ids) => ids.into_iter().try_for_each(|id| service.resume(id)),
        Request::Remove { ids, delete_partial } => {
            ids.into_iter().try_for_each(|id| service.remove(id, delete_partial))
        }
        Request::StartQueue(name) => service.start_queue(&name),
        Request::StopQueue(name) => service.stop_queue(&name),
        Request::SaveQueue(queue) => service.save_queue(queue),
        Request::RemoveQueue(name) => service.remove_queue(&name),
        Request::SetCategories(categories) => service.set_categories(categories),
        Request::Configure(settings) => service.set_settings(*settings),
        Request::DismissComplaint | Request::ChooseFolder | Request::RevealInFolder(_) | Request::Close => Ok(()),
    };
    finished.map(|()| 0)
}

fn add(service: &Service, urls: &[String], folder: Option<PathBuf>, queue: Option<String>) -> Result<u64, Error> {
    let parse = |text: &String| {
        let url = parse_address(text).map_err(Error::Refused)?;
        Ok(NewDownload { folder: folder.clone(), queue: queue.clone(), ..NewDownload::from_url(url) })
    };
    let mut new_downloads = urls.iter().map(parse).collect::<Result<Vec<_>, Error>>()?;
    // Um só e sem fila continua o mesmo endereço pendente, em vez de baixar outra cópia.
    if queue.is_none() && new_downloads.len() == 1 {
        return service.begin(new_downloads.remove(0));
    }
    let ids = service.add(new_downloads)?;
    ids.first().copied().ok_or_else(|| Error::Refused("faltou o endereço".to_owned()))
}
