use std::error::Error as StdError;
use std::io::{self, ErrorKind};
use std::iter::successors;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_ENCODING, CONTENT_RANGE, CONTENT_TYPE, DATE, ETAG, HeaderMap,
    HeaderName, HeaderValue, IF_RANGE, LAST_MODIFIED, RANGE, RETRY_AFTER,
};
use reqwest::redirect::{Action, Attempt, Policy};
use reqwest::{Client, ClientBuilder, Response, StatusCode, Url};
use tokio::time::timeout;

use crate::domain::name;
use crate::domain::state::{Attempts, Error, Timings};
use crate::domain::validator::{Headers, Validator, accepts_segments};
use crate::limit::{Limit, Reservation};

const MAX_REDIRECTS: usize = 10;

const MAX_ADDRESS: usize = 8 * 1024;

/// Por que uma conexão não serviu.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Vale tentar de novo. Leva a espera que o servidor pediu em `Retry-After`.
    Transient(Error, Option<Duration>),
    /// Insistir não muda a resposta.
    Permanent(Error),
    /// O arquivo no servidor não é mais o mesmo: nada do que foi baixado serve.
    Changed,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Permanent(error)
    }
}

/// Como um download fala com o servidor.
pub(crate) struct Network {
    /// Segue redirecionamento: só para descobrir a URL final.
    pub follows: Client,
    /// Fica no endereço pedido. Tudo depois da sonda usa este, para nunca juntar respostas de
    /// servidores diferentes.
    pub direct: Client,
    pub timings: Timings,
    /// O deste download e o de todos, nesta ordem: ficha do global só se pega para usar logo.
    pub limits: [Arc<Limit>; 2],
    /// O tamanho que quem pediu já viu, quando viu.
    pub expected_size: Option<u64>,
}

impl Network {
    pub fn new(timings: &Timings, ca: Option<&Path>) -> Result<Self, Error> {
        let client = |redirect_policy| {
            let client_builder = Client::builder()
                .http1_only()
                .connect_timeout(timings.connect)
                .pool_max_idle_per_host(0)
                .default_headers(HeaderMap::from_iter([(ACCEPT_ENCODING, HeaderValue::from_static("identity"))]))
                .redirect(redirect_policy);
            let client_builder = match ca {
                Some(ca) => with_authority(client_builder, ca)?,
                None => client_builder,
            };
            client_builder.build().map_err(|error| beyond_repair(&reason(&error)))
        };
        Ok(Self {
            follows: client(Policy::custom(redirect))?,
            direct: client(Policy::none())?,
            timings: timings.clone(),
            limits: Default::default(),
            expected_size: None,
        })
    }

    /// Segura a conexão até os limites deixarem passar mais estes bytes.
    pub async fn reserve(&self, bytes: usize) -> [Reservation<'_>; 2] {
        let [own, everyones] = &self.limits;
        [own.reserve(bytes).await, everyones.reserve(bytes).await]
    }

    /// Faz um pedido e espera só o cabeçalho, dentro do prazo de silêncio.
    pub async fn ask(&self, client: &Client, url: &Url, headers: HeaderMap) -> Result<Response, Failure> {
        match timeout(self.timings.silence, client.get(url.clone()).headers(headers).send()).await {
            Err(_) => Err(Failure::Transient(Error::Silence(self.timings.silence), None)),
            Ok(Err(error)) => Err(classify(error.without_url())),
            Ok(Ok(response)) => Ok(response),
        }
    }

    /// Separa o status que passa com o tempo do que não passa.
    pub fn refuse(&self, response: &Response) -> Failure {
        let error = Error::Http(response.status().as_u16());
        if !error.goes_away_with_time() {
            return Failure::Permanent(error);
        }
        let seconds = text(response.headers(), &RETRY_AFTER).and_then(|value| value.trim().parse().ok());
        let delay = seconds.map(|seconds| Duration::from_secs(seconds).min(self.timings.max_retry_after));
        Failure::Transient(error, delay)
    }

    /// Confere, antes do primeiro byte, se a resposta é o arquivo que se quer.
    pub fn check(&self, response: &Response, name: &str, total: Option<u64>) -> Result<(), Error> {
        headers(response).check_content(name)?;
        match self.expected_size {
            Some(expected) if total != Some(expected) => Err(Error::SizeMismatch { expected, reported: total }),
            _ => Ok(()),
        }
    }
}

/// Por que o Fetchrush não usa este endereço, se não usa. Vale para o que a pessoa deu e para onde o
/// servidor mandar: os dois vão para o diário, e senha não vai para arquivo.
pub fn address_refused(url: &Url) -> Option<&'static str> {
    if !["http", "https"].contains(&url.scheme()) {
        return Some("só http e https");
    }
    if url.as_str().len() > MAX_ADDRESS {
        return Some("endereço com mais de 8 KiB");
    }
    let has_password = !url.username().is_empty() || url.password().is_some();
    has_password.then_some("usuário e senha no endereço não são aceitos")
}

fn redirect(attempt: Attempt) -> Action {
    // O primeiro endereço da lista é o pedido, não um redirecionamento.
    let too_many = attempt.previous().len() > MAX_REDIRECTS;
    let secure = attempt.previous().last().is_some_and(|previous| previous.scheme() == "https");
    let refusal = if too_many {
        Some("mais de 10 seguidos")
    } else if secure && attempt.url().scheme() == "http" {
        Some("de https para http")
    } else {
        address_refused(attempt.url())
    };
    match refusal {
        Some(reason) => attempt.error(Error::Redirect(reason)),
        None => attempt.follow(),
    }
}

/// Acrescenta uma autoridade às do sistema. Não existe opção para aceitar qualquer certificado.
#[cfg(feature = "tls")]
fn with_authority(client_builder: ClientBuilder, ca: &Path) -> Result<ClientBuilder, Error> {
    let read = || {
        let pem = std::fs::read(ca).map_err(|error| error.to_string())?;
        let certificates = reqwest::Certificate::from_pem_bundle(&pem).map_err(|error| reason(&error))?;
        if certificates.is_empty() { Err("nenhum certificado PEM no arquivo".to_owned()) } else { Ok(certificates) }
    };
    let certificates = read().map_err(|reason| Error::Authority(format!("{}: {reason}", ca.display())))?;
    Ok(client_builder.tls_certs_merge(certificates))
}

#[cfg(not(feature = "tls"))]
fn with_authority(_: ClientBuilder, _: &Path) -> Result<ClientBuilder, Error> {
    Err(Error::Authority("este Fetchrush foi compilado sem HTTPS".to_owned()))
}

/// O que o servidor permite fazer com o arquivo.
pub(crate) struct Probe {
    pub final_url: Url,
    pub name: String,
    pub mode: Mode,
}

pub(crate) enum Mode {
    Segments {
        total: u64,
        validator: Validator,
    },
    /// O corpo desta resposta já é o arquivo.
    Single(Response),
}

/// De onde sondar e o que já se sabe do arquivo.
#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub client: &'a Client,
    pub url: &'a Url,
    /// Sem isto, pede o arquivo inteiro de uma vez.
    pub by_segments: bool,
    /// O nome de um download que está sendo retomado. Vazio, quem dá o nome é a resposta.
    pub name: Option<&'a str>,
}

/// Primeiro pedido de um download.
async fn probe(network: &Network, Target { client, url, by_segments, name }: Target<'_>) -> Result<Probe, Failure> {
    let first_byte = if by_segments { range_headers(0, 1, None)? } else { HeaderMap::new() };
    let mut response = network.ask(client, url, first_byte).await?;
    let final_url = response.url().clone();
    let name_of = |response: &Response| {
        let disposition = response.headers().get(CONTENT_DISPOSITION).map(HeaderValue::as_bytes);
        name.map_or_else(|| name::choose(disposition, final_url.path()), str::to_owned)
    };

    if by_segments
        && response.status() == StatusCode::PARTIAL_CONTENT
        && let Some((total, validator)) = accepts_segments(&headers(&response))
    {
        let name = name_of(&response);
        network.check(&response, &name, Some(total))?;
        return Ok(Probe { final_url, name, mode: Mode::Segments { total, validator } });
    }
    // Arquivo de 0 byte não tem como atender `bytes=0-0` e responde 416.
    if by_segments && [StatusCode::PARTIAL_CONTENT, StatusCode::RANGE_NOT_SATISFIABLE].contains(&response.status()) {
        response = network.ask(&network.direct, &final_url, HeaderMap::new()).await?;
    }
    if response.status() != StatusCode::OK {
        return Err(network.refuse(&response));
    }
    let name = name_of(&response);
    network.check(&response, &name, response.content_length())?;
    Ok(Probe { final_url, name, mode: Mode::Single(response) })
}

/// Repete a sonda enquanto a falha for passageira.
pub(crate) async fn retry(network: &Network, target: Target<'_>) -> Result<Probe, Error> {
    let mut attempts = Attempts::since(0);
    loop {
        let (error, requested) = match probe(network, target).await {
            Ok(probe) => return Ok(probe),
            Err(Failure::Transient(error, requested)) => (error, requested),
            Err(Failure::Permanent(error)) => return Err(error),
            Err(Failure::Changed) => return Err(Error::Internal("a sonda não compara versões")),
        };
        let Some(delay) = attempts.failed(0, &network.timings) else {
            return Err(error);
        };
        tokio::time::sleep(requested.unwrap_or(delay)).await;
    }
}

/// Pede `[start, end)`. No HTTP o último byte entra no intervalo.
pub(crate) fn range_headers(start: u64, end: u64, validator: Option<&Validator>) -> Result<HeaderMap, Failure> {
    let value =
        |text: &str| HeaderValue::from_str(text).map_err(|_| Failure::Permanent(Error::Internal("cabeçalho inválido")));
    let mut headers = HeaderMap::from_iter([(RANGE, value(&format!("bytes={start}-{}", end - 1))?)]);
    if let Some(validator) = validator {
        headers.insert(IF_RANGE, value(validator.if_range())?);
    }
    Ok(headers)
}

pub(crate) fn headers(response: &Response) -> Headers<'_> {
    let read = |name| text(response.headers(), name);
    Headers {
        etag: read(&ETAG),
        last_modified: read(&LAST_MODIFIED),
        date: read(&DATE),
        content_range: read(&CONTENT_RANGE),
        content_type: read(&CONTENT_TYPE),
        encoding: read(&CONTENT_ENCODING),
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).map(|value| value.to_str().unwrap_or_default())
}

/// Separa a falha de rede que passa com o tempo da que é uma recusa.
fn classify(error: reqwest::Error) -> Failure {
    if let Some(Error::Redirect(reason)) = causes(&error).find_map(|cause| cause.downcast_ref()) {
        return Failure::Permanent(Error::Redirect(reason));
    }
    let text = reason(&error);
    // É assim que o `tokio-rustls` devolve o que o TLS recusou: certificado, versão ou protocolo.
    let from_tls = |cause: &io::Error| cause.kind() == ErrorKind::InvalidData;
    if error.is_connect() && causes(&error).any(|cause| cause.downcast_ref().is_some_and(from_tls)) {
        return Failure::Permanent(Error::Security(text));
    }
    if error.is_redirect() || error.is_builder() {
        return Failure::Permanent(beyond_repair(&text));
    }
    Failure::Transient(Error::Network(text), None)
}

/// Não é a rede: esperar por ela não muda nada.
fn beyond_repair(reason: &str) -> Error {
    Error::Refused(format!("não foi possível fazer o pedido: {reason}"))
}

/// O erro e tudo que o causou. O `source` de um `io::Error` pula o erro que ele embrulha.
fn causes(error: &reqwest::Error) -> impl Iterator<Item = &(dyn StdError + 'static)> {
    successors(Some(error as &(dyn StdError + 'static)), |&cause| {
        let wrapped = cause.downcast_ref::<io::Error>().and_then(io::Error::get_ref);
        wrapped.map(|error| error as &(dyn StdError + 'static)).or_else(|| cause.source())
    })
}

/// A causa mais funda é a que diz algo, e não traz o endereço, que pode ter token.
fn reason(error: &reqwest::Error) -> String {
    causes(error).last().map(ToString::to_string).unwrap_or_default()
}
