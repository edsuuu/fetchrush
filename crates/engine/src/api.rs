//! A API local, por onde a extensão do navegador e a segunda linha de comando falam com quem
//! segura a pasta de dados. Escuta só em `127.0.0.1` e exige o token de `api.token`.

use std::convert::Infallible;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST, HeaderMap, ORIGIN};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::domain::state::{Error, MAIN_QUEUE, readable_reason};
use crate::journal::if_exists;
use crate::probe::{Network, Target, address_refused, retry};
use crate::service::{NewDownload, Service};

const MAX_BODY: usize = 64 * 1024;
const TOKEN_FILE: &str = "api.token";
/// Só existe enquanto há uma API no ar: é como a outra linha de comando acha a porta.
pub(crate) const PORT_FILE: &str = "api.port";

/// Status e motivo de um pedido recusado.
type Refusal = (StatusCode, String);

/// A API no ar. Largar fecha a porta e as conexões abertas.
pub struct Api {
    port: u16,
    task: JoinHandle<()>,
    port_file: PathBuf,
}

impl Api {
    /// Precisa de um runtime do `tokio`. Os downloads só andam com os passos do serviço.
    ///
    /// # Errors
    ///
    /// Porta que o sistema não dá, ou disco ao guardar o token e a porta.
    pub async fn open(service: Arc<Service>, port: u16) -> Result<Self, Error> {
        let token = token(service.data())?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.map_err(|error| port_refused(&error))?;
        let port_file = service.data().join(PORT_FILE);
        fs::write(&port_file, port.to_string())?;
        let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        let context = Arc::new(Context { service, token, hosts });
        Ok(Self { port, task: tokio::spawn(accept(listener, context)), port_file })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.task.abort();
        // O que sobrar sai quando outra instância tomar a pasta.
        let _ = fs::remove_file(&self.port_file);
    }
}

/// O token desta pasta de dados, criado na primeira vez, num arquivo que só o dono lê.
///
/// # Errors
///
/// Disco, ou o sistema sem gerador de números aleatórios.
pub fn token(data: &Path) -> io::Result<String> {
    let path = data.join(TOKEN_FILE);
    if let Some(saved) = if_exists(fs::read_to_string(&path))? {
        let saved = saved.trim();
        if saved.len() == 64 && saved.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            only_the_owner(&path)?;
            return Ok(saved.to_owned());
        }
    }
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();

    // Nasce já fechado e entra de uma vez: nunca há um token pela metade nem aberto a outros.
    let temporary = data.join("api.token.tmp");
    if_exists(fs::remove_file(&temporary))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    Ok(token)
}

/// No Windows vale a permissão da pasta de dados, que já é do usuário.
fn only_the_owner(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Porta e token de quem está com a API no ar nesta pasta de dados.
pub fn access(data: &Path) -> Option<(u16, String)> {
    let read = |name| fs::read_to_string(data.join(name)).ok();
    let port = read(PORT_FILE)?.trim().parse().ok()?;
    Some((port, read(TOKEN_FILE)?.trim().to_owned()))
}

async fn accept(listener: TcpListener, context: Arc<Context>) {
    // Morre junto com esta tarefa, e as conexões com ele.
    let mut connections = JoinSet::new();
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        while connections.try_join_next().is_some() {}
        let context = Arc::clone(&context);
        connections.spawn(async move {
            let serve = service_fn(move |request| {
                let context = Arc::clone(&context);
                async move { Ok::<_, Infallible>(context.respond(request).await) }
            });
            // Com relógio, quem abre a conexão e não manda o cabeçalho é largado.
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), serve);
            // Cliente que desiste no meio não interessa a ninguém.
            let _ = connection.await;
        });
    }
}

struct Context {
    service: Arc<Service>,
    token: String,
    /// Os únicos `Host` aceitos: um site que aponta o nome dele para cá não passa.
    hosts: [String; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    url: Option<String>,
    /// Vários de uma vez entram todos ou nenhum.
    #[serde(default)]
    urls: Vec<String>,
    folder: Option<PathBuf>,
    queue: Option<String>,
    /// O que o navegador viu.
    size: Option<u64>,
    /// Quem pede vai cancelar o próprio download se ouvir 201.
    #[serde(default)]
    take_over: bool,
}

impl Context {
    async fn respond(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let (status, body) = match self.serve(request).await {
            Ok(served) => served,
            // Todo motivo sai por aqui, e a extensão mostra como veio.
            Err((status, reason)) => (status, json!({ "error": readable_reason(&reason) })),
        };
        let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
        *response.status_mut() = status;
        response.headers_mut().insert(CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
        response
    }

    async fn serve(&self, request: Request<Incoming>) -> Result<(StatusCode, Value), Refusal> {
        if !self.is_local(request.headers()) {
            return Err(refusal(StatusCode::FORBIDDEN, "pedido de fora do Fetchrush"));
        }
        if !self.has_the_token(request.headers()) {
            return Err(refusal(StatusCode::UNAUTHORIZED, "token ausente ou errado"));
        }
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/v1/ping") => Ok((StatusCode::OK, json!({ "fetchrush": env!("CARGO_PKG_VERSION") }))),
            (&Method::GET, "/v1/downloads") => Ok((StatusCode::OK, json!(self.service.snapshot().downloads))),
            (&Method::POST, "/v1/downloads") => {
                let body = Limited::new(request.into_body(), MAX_BODY).collect().await;
                let body = body.map_err(|_| refusal(StatusCode::PAYLOAD_TOO_LARGE, "corpo acima de 64 KiB"))?;
                let body = serde_json::from_slice(&body.to_bytes()).map_err(|_| {
                    refusal(StatusCode::BAD_REQUEST, "pedido inválido: o corpo não é o que a API espera")
                })?;
                let ids = self.add(body).await?;
                Ok((StatusCode::CREATED, json!({ "ids": ids })))
            }
            (&Method::DELETE, path) if path.starts_with("/v1/downloads/") => {
                self.remove(&path["/v1/downloads/".len()..], request.uri().query())?;
                Ok((StatusCode::OK, json!({})))
            }
            _ => Err(refusal(StatusCode::NOT_FOUND, "não há nada neste caminho")),
        }
    }

    /// O `Host` é o desta API e quem chama não é um site.
    fn is_local(&self, headers: &HeaderMap) -> bool {
        let host = headers.get(HOST).and_then(|host| host.to_str().ok());
        let from_extension =
            |source: &hyper::header::HeaderValue| source.as_bytes().starts_with(b"chrome-extension://");
        host.is_some_and(|host| self.hosts.iter().any(|accepted| accepted == host))
            && headers.get_all(ORIGIN).iter().all(from_extension)
    }

    fn has_the_token(&self, headers: &HeaderMap) -> bool {
        let sent = headers.get(AUTHORIZATION).and_then(|value| value.as_bytes().strip_prefix(b"Bearer "));
        sent.is_some_and(|sent| sent.ct_eq(self.token.as_bytes()).into())
    }

    async fn add(&self, body: Body) -> Result<Vec<u64>, Refusal> {
        let Body { url, mut urls, folder, queue, size, take_over } = body;
        urls.extend(url);
        let urls = urls.iter().map(|url| parse_address(url)).collect::<Result<Vec<_>, _>>()?;
        if urls.is_empty() {
            return Err(refusal(StatusCode::BAD_REQUEST, "faltou a url"));
        }
        if urls.len() > 1 && (size.is_some() || take_over) {
            return Err(refusal(StatusCode::BAD_REQUEST, "`size` e `take_over` valem para um endereço só"));
        }
        if take_over {
            let Some(size) = size.filter(|size| *size > 0) else {
                return Err(refusal(StatusCode::UNPROCESSABLE_ENTITY, "o navegador não informou o tamanho"));
            };
            self.probe(&urls[0], size).await?;
        }
        // Quem vai ter o download cancelado não pode esperar uma fila parada: começa na hora.
        let queue = queue.or_else(|| (!take_over).then(|| MAIN_QUEUE.to_owned()));
        let new_downloads = urls.into_iter().map(|url| NewDownload {
            folder: folder.clone(),
            queue: queue.clone(),
            expected_size: size,
            ..NewDownload::from_url(url)
        });
        self.service.add(new_downloads.collect()).map_err(|error| {
            let status = match error {
                Error::Address(_) | Error::Refused(_) => StatusCode::BAD_REQUEST,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, error.to_string())
        })
    }

    /// Tira da lista de quem está no ar, que é quem para o download e solta os arquivos dele.
    fn remove(&self, id: &str, query: Option<&str>) -> Result<(), Refusal> {
        let id = id.parse().map_err(|_| refusal(StatusCode::BAD_REQUEST, "o id é um número"))?;
        let delete_partial = match query {
            None => false,
            Some("delete_partial=true") => true,
            // Um nome escrito errado viraria um parcial que a pessoa pediu para apagar e ficou.
            Some(_) => return Err(refusal(StatusCode::BAD_REQUEST, "a única opção é `delete_partial=true`")),
        };
        self.service.remove(id, delete_partial).map_err(|error| {
            let status = match error {
                Error::Refused(_) => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, error.to_string())
        })
    }

    /// Pede o arquivo como o download vai pedir. Sem o mesmo tamanho que o navegador viu, o
    /// navegador é que deve continuar.
    async fn probe(&self, url: &Url, size: u64) -> Result<(), Refusal> {
        let probing = async {
            let timings = self.service.timings();
            let network = Network { expected_size: Some(size), ..Network::new(timings, None)? };
            let target = Target { client: &network.follows, url, by_segments: true, name: None };
            retry(&network, target).await.map(drop)
        };
        let deadline = self.service.timings().take_over_probe;
        let reason = match timeout(deadline, probing).await {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(error)) => error.to_string(),
            Err(_) => "o servidor não respondeu a tempo".to_owned(),
        };
        Err((StatusCode::UNPROCESSABLE_ENTITY, reason))
    }
}

fn parse_address(text: &str) -> Result<Url, Refusal> {
    let url = Url::parse(text).map_err(|_| refusal(StatusCode::BAD_REQUEST, "endereço inválido"))?;
    match address_refused(&url) {
        Some(reason) => Err((StatusCode::BAD_REQUEST, Error::Address(reason).to_string())),
        None => Ok(url),
    }
}

fn port_refused(error: &io::Error) -> Error {
    let reason = match error.kind() {
        io::ErrorKind::AddrInUse => "outro programa já usa essa porta",
        io::ErrorKind::PermissionDenied => "o sistema não deixa usar essa porta",
        _ => "o sistema recusou essa porta",
    };
    Error::Refused(reason.to_owned())
}

fn refusal(status: StatusCode, reason: &str) -> Refusal {
    (status, reason.to_owned())
}
