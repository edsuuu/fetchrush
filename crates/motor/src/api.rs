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

use crate::diario::se_existe;
use crate::dominio::estado::{Erro, FILA_PRINCIPAL};
use crate::servico::{Novo, Servico};
use crate::sonda::{Alvo, Rede, endereco_recusado, insistir};

const CORPO_MAXIMO: usize = 64 * 1024;
const ARQUIVO_DO_TOKEN: &str = "api.token";
/// Só existe enquanto há uma API no ar: é como a outra linha de comando acha a porta.
pub(crate) const ARQUIVO_DA_PORTA: &str = "api.porta";

/// Status e motivo de um pedido recusado.
type Recusa = (StatusCode, String);

/// A API no ar. Largar fecha a porta e as conexões abertas.
pub struct Api {
    porta: u16,
    tarefa: JoinHandle<()>,
    arquivo_da_porta: PathBuf,
}

impl Api {
    /// Precisa de um runtime do `tokio`. Os downloads só andam com os passos do serviço.
    ///
    /// # Errors
    ///
    /// Porta ocupada, ou disco ao guardar o token e a porta.
    pub async fn abrir(servico: Arc<Servico>, porta: u16) -> io::Result<Self> {
        let token = token(servico.dados())?;
        let escuta = TcpListener::bind((Ipv4Addr::LOCALHOST, porta)).await?;
        let arquivo_da_porta = servico.dados().join(ARQUIVO_DA_PORTA);
        fs::write(&arquivo_da_porta, porta.to_string())?;
        let hosts = [format!("127.0.0.1:{porta}"), format!("localhost:{porta}")];
        let contexto = Arc::new(Contexto { servico, token, hosts });
        Ok(Self { porta, tarefa: tokio::spawn(aceitar(escuta, contexto)), arquivo_da_porta })
    }

    pub fn porta(&self) -> u16 {
        self.porta
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.tarefa.abort();
        // O que sobrar sai quando outra instância tomar a pasta.
        let _ = fs::remove_file(&self.arquivo_da_porta);
    }
}

/// O token desta pasta de dados, criado na primeira vez, num arquivo que só o dono lê.
///
/// # Errors
///
/// Disco, ou o sistema sem gerador de números aleatórios.
pub fn token(dados: &Path) -> io::Result<String> {
    let caminho = dados.join(ARQUIVO_DO_TOKEN);
    if let Some(guardado) = se_existe(fs::read_to_string(&caminho))? {
        let guardado = guardado.trim();
        if guardado.len() == 64 && guardado.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            so_o_dono(&caminho)?;
            return Ok(guardado.to_owned());
        }
    }
    let mut sorteados = [0; 32];
    getrandom::fill(&mut sorteados).map_err(|erro| io::Error::other(erro.to_string()))?;
    let token: String = sorteados.iter().map(|byte| format!("{byte:02x}")).collect();

    // Nasce já fechado e entra de uma vez: nunca há um token pela metade nem aberto a outros.
    let provisorio = dados.join("api.token.tmp");
    se_existe(fs::remove_file(&provisorio))?;
    let mut opcoes = OpenOptions::new();
    opcoes.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opcoes, 0o600);
    let mut arquivo = opcoes.open(&provisorio)?;
    arquivo.write_all(token.as_bytes())?;
    arquivo.sync_all()?;
    fs::rename(provisorio, caminho)?;
    Ok(token)
}

/// No Windows vale a permissão da pasta de dados, que já é do usuário.
fn so_o_dono(caminho: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::set_permissions(caminho, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    #[cfg(not(unix))]
    let _ = caminho;
    Ok(())
}

/// Porta e token de quem está com a API no ar nesta pasta de dados.
pub fn acesso(dados: &Path) -> Option<(u16, String)> {
    let ler = |nome| fs::read_to_string(dados.join(nome)).ok();
    let porta = ler(ARQUIVO_DA_PORTA)?.trim().parse().ok()?;
    Some((porta, ler(ARQUIVO_DO_TOKEN)?.trim().to_owned()))
}

async fn aceitar(escuta: TcpListener, contexto: Arc<Contexto>) {
    // Morre junto com esta tarefa, e as conexões com ele.
    let mut conexoes = JoinSet::new();
    loop {
        let Ok((fluxo, _)) = escuta.accept().await else {
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        while conexoes.try_join_next().is_some() {}
        let contexto = Arc::clone(&contexto);
        conexoes.spawn(async move {
            let atender = service_fn(move |pedido| {
                let contexto = Arc::clone(&contexto);
                async move { Ok::<_, Infallible>(contexto.responder(pedido).await) }
            });
            // Com relógio, quem abre a conexão e não manda o cabeçalho é largado.
            let conexao = http1::Builder::new()
                .timer(TokioTimer::new())
                .keep_alive(false)
                .serve_connection(TokioIo::new(fluxo), atender);
            // Cliente que desiste no meio não interessa a ninguém.
            let _ = conexao.await;
        });
    }
}

struct Contexto {
    servico: Arc<Servico>,
    token: String,
    /// Os únicos `Host` aceitos: um site que aponta o nome dele para cá não passa.
    hosts: [String; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Corpo {
    url: Option<String>,
    /// Vários de uma vez entram todos ou nenhum.
    #[serde(default)]
    urls: Vec<String>,
    pasta: Option<PathBuf>,
    fila: Option<String>,
    /// O que o navegador viu.
    tamanho: Option<u64>,
    /// Quem pede vai cancelar o próprio download se ouvir 201.
    #[serde(default)]
    assumir: bool,
}

impl Contexto {
    async fn responder(&self, pedido: Request<Incoming>) -> Response<Full<Bytes>> {
        let (status, corpo) = match self.atender(pedido).await {
            Ok(atendido) => atendido,
            Err((status, motivo)) => (status, json!({ "erro": motivo })),
        };
        let mut resposta = Response::new(Full::new(Bytes::from(corpo.to_string())));
        *resposta.status_mut() = status;
        resposta.headers_mut().insert(CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
        resposta
    }

    async fn atender(&self, pedido: Request<Incoming>) -> Result<(StatusCode, Value), Recusa> {
        if !self.de_casa(pedido.headers()) {
            return Err(recusa(StatusCode::FORBIDDEN, "pedido de fora do Puxa"));
        }
        if !self.tem_o_token(pedido.headers()) {
            return Err(recusa(StatusCode::UNAUTHORIZED, "token ausente ou errado"));
        }
        match (pedido.method(), pedido.uri().path()) {
            (&Method::GET, "/v1/ping") => Ok((StatusCode::OK, json!({ "puxa": env!("CARGO_PKG_VERSION") }))),
            (&Method::GET, "/v1/downloads") => Ok((StatusCode::OK, json!(self.servico.foto().downloads))),
            (&Method::POST, "/v1/downloads") => {
                let corpo = Limited::new(pedido.into_body(), CORPO_MAXIMO).collect().await;
                let corpo = corpo.map_err(|_| recusa(StatusCode::PAYLOAD_TOO_LARGE, "corpo acima de 64 KiB"))?;
                let corpo = serde_json::from_slice(&corpo.to_bytes())
                    .map_err(|erro| recusa(StatusCode::BAD_REQUEST, &format!("pedido inválido: {erro}")))?;
                let ids = self.adicionar(corpo).await?;
                Ok((StatusCode::CREATED, json!({ "ids": ids })))
            }
            _ => Err(recusa(StatusCode::NOT_FOUND, "não há nada neste caminho")),
        }
    }

    /// O `Host` é o desta API e quem chama não é um site.
    fn de_casa(&self, cabecalhos: &HeaderMap) -> bool {
        let host = cabecalhos.get(HOST).and_then(|host| host.to_str().ok());
        let da_extensao = |origem: &hyper::header::HeaderValue| origem.as_bytes().starts_with(b"chrome-extension://");
        host.is_some_and(|host| self.hosts.iter().any(|aceito| aceito == host))
            && cabecalhos.get_all(ORIGIN).iter().all(da_extensao)
    }

    fn tem_o_token(&self, cabecalhos: &HeaderMap) -> bool {
        let enviado = cabecalhos.get(AUTHORIZATION).and_then(|valor| valor.as_bytes().strip_prefix(b"Bearer "));
        enviado.is_some_and(|enviado| enviado.ct_eq(self.token.as_bytes()).into())
    }

    async fn adicionar(&self, corpo: Corpo) -> Result<Vec<u64>, Recusa> {
        let Corpo { url, mut urls, pasta, fila, tamanho, assumir } = corpo;
        urls.extend(url);
        let urls = urls.iter().map(|url| ler_endereco(url)).collect::<Result<Vec<_>, _>>()?;
        if urls.is_empty() {
            return Err(recusa(StatusCode::BAD_REQUEST, "faltou a url"));
        }
        if urls.len() > 1 && (tamanho.is_some() || assumir) {
            return Err(recusa(StatusCode::BAD_REQUEST, "tamanho e assumir valem para um endereço só"));
        }
        if assumir {
            let Some(tamanho) = tamanho.filter(|tamanho| *tamanho > 0) else {
                return Err(recusa(StatusCode::UNPROCESSABLE_ENTITY, "o navegador não informou o tamanho"));
            };
            self.sondar(&urls[0], tamanho).await?;
        }
        // Quem vai ter o download cancelado não pode esperar uma fila parada: começa na hora.
        let fila = fila.or_else(|| (!assumir).then(|| FILA_PRINCIPAL.to_owned()));
        let novos = urls.into_iter().map(|url| Novo {
            pasta: pasta.clone(),
            fila: fila.clone(),
            tamanho_esperado: tamanho,
            ..Novo::da_url(url)
        });
        self.servico.adicionar(novos.collect()).map_err(|erro| {
            let status = match erro {
                Erro::Endereco(_) | Erro::Recusado(_) => StatusCode::BAD_REQUEST,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, erro.to_string())
        })
    }

    /// Pede o arquivo como o download vai pedir. Sem o mesmo tamanho que o navegador viu, o
    /// navegador é que deve continuar.
    async fn sondar(&self, url: &Url, tamanho: u64) -> Result<(), Recusa> {
        let sondagem = async {
            let tempos = self.servico.tempos();
            let rede = Rede { tamanho_esperado: Some(tamanho), ..Rede::nova(tempos, None)? };
            let alvo = Alvo { cliente: &rede.segue, url, por_trechos: true, nome: None };
            insistir(&rede, alvo).await.map(drop)
        };
        let prazo = self.servico.tempos().sonda_do_assumir;
        let motivo = match timeout(prazo, sondagem).await {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(erro)) => erro.to_string(),
            Err(_) => "o servidor não respondeu a tempo".to_owned(),
        };
        Err((StatusCode::UNPROCESSABLE_ENTITY, motivo))
    }
}

fn ler_endereco(texto: &str) -> Result<Url, Recusa> {
    let url = Url::parse(texto).map_err(|_| recusa(StatusCode::BAD_REQUEST, "endereço inválido"))?;
    match endereco_recusado(&url) {
        Some(motivo) => Err((StatusCode::BAD_REQUEST, Erro::Endereco(motivo).to_string())),
        None => Ok(url),
    }
}

fn recusa(status: StatusCode, motivo: &str) -> Recusa {
    (status, motivo.to_owned())
}
