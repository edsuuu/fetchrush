use std::error::Error;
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

use crate::dominio::estado::{Erro, Tempos, Tentativas};
use crate::dominio::nome;
use crate::dominio::validador::{Cabecalhos, Validador, aceita_trechos};
use crate::limite::{Limite, Reserva};

const REDIRECIONAMENTOS: usize = 10;

const TETO_DO_ENDERECO: usize = 8 * 1024;

/// Por que uma conexão não serviu.
#[derive(Debug)]
pub(crate) enum Falha {
    /// Vale tentar de novo. Leva a espera que o servidor pediu em `Retry-After`.
    Passageira(Erro, Option<Duration>),
    /// Insistir não muda a resposta.
    Definitiva(Erro),
    /// O arquivo no servidor não é mais o mesmo: nada do que foi baixado serve.
    Mudou,
}

impl From<Erro> for Falha {
    fn from(erro: Erro) -> Self {
        Self::Definitiva(erro)
    }
}

/// Como um download fala com o servidor.
pub(crate) struct Rede {
    /// Segue redirecionamento: só para descobrir a URL final.
    pub segue: Client,
    /// Fica no endereço pedido. Tudo depois da sonda usa este, para nunca juntar respostas de
    /// servidores diferentes.
    pub direto: Client,
    pub tempos: Tempos,
    /// O deste download e o de todos, nesta ordem: ficha do global só se pega para usar logo.
    pub limites: [Arc<Limite>; 2],
    /// O tamanho que quem pediu já viu, quando viu.
    pub tamanho_esperado: Option<u64>,
}

impl Rede {
    pub fn nova(tempos: &Tempos, ca: Option<&Path>) -> Result<Self, Erro> {
        let cliente = |redirecionamento| {
            let construtor = Client::builder()
                .http1_only()
                .connect_timeout(tempos.conectar)
                .pool_max_idle_per_host(0)
                .default_headers(HeaderMap::from_iter([(ACCEPT_ENCODING, HeaderValue::from_static("identity"))]))
                .redirect(redirecionamento);
            let construtor = match ca {
                Some(ca) => com_autoridade(construtor, ca)?,
                None => construtor,
            };
            construtor.build().map_err(|erro| sem_conserto(&motivo(&erro)))
        };
        Ok(Self {
            segue: cliente(Policy::custom(redirecionar))?,
            direto: cliente(Policy::none())?,
            tempos: tempos.clone(),
            limites: Default::default(),
            tamanho_esperado: None,
        })
    }

    /// Segura a conexão até os limites deixarem passar mais estes bytes.
    pub async fn reservar(&self, bytes: usize) -> [Reserva<'_>; 2] {
        let [deste, de_todos] = &self.limites;
        [deste.reservar(bytes).await, de_todos.reservar(bytes).await]
    }

    /// Faz um pedido e espera só o cabeçalho, dentro do prazo de silêncio.
    pub async fn pedir(&self, cliente: &Client, url: &Url, cabecalhos: HeaderMap) -> Result<Response, Falha> {
        match timeout(self.tempos.silencio, cliente.get(url.clone()).headers(cabecalhos).send()).await {
            Err(_) => Err(Falha::Passageira(Erro::Silencio(self.tempos.silencio), None)),
            Ok(Err(erro)) => Err(classificar(erro.without_url())),
            Ok(Ok(resposta)) => Ok(resposta),
        }
    }

    /// Separa o status que passa com o tempo do que não passa.
    pub fn recusar(&self, resposta: &Response) -> Falha {
        let erro = Erro::Http(resposta.status().as_u16());
        if !erro.passa_com_o_tempo() {
            return Falha::Definitiva(erro);
        }
        let segundos = texto(resposta.headers(), &RETRY_AFTER).and_then(|valor| valor.trim().parse().ok());
        let espera = segundos.map(|segundos| Duration::from_secs(segundos).min(self.tempos.retry_after_maximo));
        Falha::Passageira(erro, espera)
    }

    /// Confere, antes do primeiro byte, se a resposta é o arquivo que se quer.
    pub fn conferir(&self, resposta: &Response, nome: &str, total: Option<u64>) -> Result<(), Erro> {
        cabecalhos(resposta).conferir_conteudo(nome)?;
        match self.tamanho_esperado {
            Some(esperado) if total != Some(esperado) => Err(Erro::TamanhoDiferente { esperado, informado: total }),
            _ => Ok(()),
        }
    }
}

/// Por que o Puxa não usa este endereço, se não usa. Vale para o que a pessoa deu e para onde o
/// servidor mandar: os dois vão para o diário, e senha não vai para arquivo.
pub fn endereco_recusado(url: &Url) -> Option<&'static str> {
    if !["http", "https"].contains(&url.scheme()) {
        return Some("só http e https");
    }
    if url.as_str().len() > TETO_DO_ENDERECO {
        return Some("endereço com mais de 8 KiB");
    }
    let tem_senha = !url.username().is_empty() || url.password().is_some();
    tem_senha.then_some("usuário e senha no endereço não são aceitos")
}

fn redirecionar(tentativa: Attempt) -> Action {
    // O primeiro endereço da lista é o pedido, não um redirecionamento.
    let demais = tentativa.previous().len() > REDIRECIONAMENTOS;
    let era_seguro = tentativa.previous().last().is_some_and(|anterior| anterior.scheme() == "https");
    let recusa = if demais {
        Some("mais de 10 seguidos")
    } else if era_seguro && tentativa.url().scheme() == "http" {
        Some("de https para http")
    } else {
        endereco_recusado(tentativa.url())
    };
    match recusa {
        Some(motivo) => tentativa.error(Erro::Redirecionamento(motivo)),
        None => tentativa.follow(),
    }
}

/// Acrescenta uma autoridade às do sistema. Não existe opção para aceitar qualquer certificado.
#[cfg(feature = "tls")]
fn com_autoridade(construtor: ClientBuilder, ca: &Path) -> Result<ClientBuilder, Erro> {
    let ler = || {
        let pem = std::fs::read(ca).map_err(|erro| erro.to_string())?;
        let certificados = reqwest::Certificate::from_pem_bundle(&pem).map_err(|erro| motivo(&erro))?;
        if certificados.is_empty() { Err("nenhum certificado PEM no arquivo".to_owned()) } else { Ok(certificados) }
    };
    let certificados = ler().map_err(|motivo| Erro::Autoridade(format!("{}: {motivo}", ca.display())))?;
    Ok(construtor.tls_certs_merge(certificados))
}

#[cfg(not(feature = "tls"))]
fn com_autoridade(_: ClientBuilder, _: &Path) -> Result<ClientBuilder, Erro> {
    Err(Erro::Autoridade("este Puxa foi compilado sem HTTPS".to_owned()))
}

/// O que o servidor permite fazer com o arquivo.
pub(crate) struct Sonda {
    pub url_final: Url,
    pub nome: String,
    pub modo: Modo,
}

pub(crate) enum Modo {
    Trechos {
        total: u64,
        validador: Validador,
    },
    /// O corpo desta resposta já é o arquivo.
    Unico(Response),
}

/// De onde sondar e o que já se sabe do arquivo.
#[derive(Clone, Copy)]
pub(crate) struct Alvo<'a> {
    pub cliente: &'a Client,
    pub url: &'a Url,
    /// Sem isto, pede o arquivo inteiro de uma vez.
    pub por_trechos: bool,
    /// O nome de um download que está sendo retomado. Vazio, quem dá o nome é a resposta.
    pub nome: Option<&'a str>,
}

/// Primeiro pedido de um download.
async fn sondar(rede: &Rede, Alvo { cliente, url, por_trechos, nome }: Alvo<'_>) -> Result<Sonda, Falha> {
    let primeiro_byte = if por_trechos { intervalo(0, 1, None)? } else { HeaderMap::new() };
    let mut resposta = rede.pedir(cliente, url, primeiro_byte).await?;
    let url_final = resposta.url().clone();
    let nomear = |resposta: &Response| {
        let disposicao = resposta.headers().get(CONTENT_DISPOSITION).map(HeaderValue::as_bytes);
        nome.map_or_else(|| nome::escolher(disposicao, url_final.path()), str::to_owned)
    };

    if por_trechos
        && resposta.status() == StatusCode::PARTIAL_CONTENT
        && let Some((total, validador)) = aceita_trechos(&cabecalhos(&resposta))
    {
        let nome = nomear(&resposta);
        rede.conferir(&resposta, &nome, Some(total))?;
        return Ok(Sonda { url_final, nome, modo: Modo::Trechos { total, validador } });
    }
    // Arquivo de 0 byte não tem como atender `bytes=0-0` e responde 416.
    if por_trechos && [StatusCode::PARTIAL_CONTENT, StatusCode::RANGE_NOT_SATISFIABLE].contains(&resposta.status()) {
        resposta = rede.pedir(&rede.direto, &url_final, HeaderMap::new()).await?;
    }
    if resposta.status() != StatusCode::OK {
        return Err(rede.recusar(&resposta));
    }
    let nome = nomear(&resposta);
    rede.conferir(&resposta, &nome, resposta.content_length())?;
    Ok(Sonda { url_final, nome, modo: Modo::Unico(resposta) })
}

/// Repete a sonda enquanto a falha for passageira.
pub(crate) async fn insistir(rede: &Rede, alvo: Alvo<'_>) -> Result<Sonda, Erro> {
    let mut tentativas = Tentativas::desde(0);
    loop {
        let (erro, pedida) = match sondar(rede, alvo).await {
            Ok(sonda) => return Ok(sonda),
            Err(Falha::Passageira(erro, pedida)) => (erro, pedida),
            Err(Falha::Definitiva(erro)) => return Err(erro),
            Err(Falha::Mudou) => return Err(Erro::Interno("a sonda não compara versões")),
        };
        let Some(espera) = tentativas.falhou(0, &rede.tempos) else {
            return Err(erro);
        };
        tokio::time::sleep(pedida.unwrap_or(espera)).await;
    }
}

/// Pede `[inicio, fim)`. No HTTP o último byte entra no intervalo.
pub(crate) fn intervalo(inicio: u64, fim: u64, validador: Option<&Validador>) -> Result<HeaderMap, Falha> {
    let valor =
        |texto: &str| HeaderValue::from_str(texto).map_err(|_| Falha::Definitiva(Erro::Interno("cabeçalho inválido")));
    let mut cabecalhos = HeaderMap::from_iter([(RANGE, valor(&format!("bytes={inicio}-{}", fim - 1))?)]);
    if let Some(validador) = validador {
        cabecalhos.insert(IF_RANGE, valor(validador.if_range())?);
    }
    Ok(cabecalhos)
}

pub(crate) fn cabecalhos(resposta: &Response) -> Cabecalhos<'_> {
    let ler = |nome| texto(resposta.headers(), nome);
    Cabecalhos {
        etag: ler(&ETAG),
        ultima_modificacao: ler(&LAST_MODIFIED),
        data: ler(&DATE),
        content_range: ler(&CONTENT_RANGE),
        tipo: ler(&CONTENT_TYPE),
        codificacao: ler(&CONTENT_ENCODING),
    }
}

fn texto<'a>(cabecalhos: &'a HeaderMap, nome: &HeaderName) -> Option<&'a str> {
    cabecalhos.get(nome).map(|valor| valor.to_str().unwrap_or_default())
}

/// Separa a falha de rede que passa com o tempo da que é uma recusa.
fn classificar(erro: reqwest::Error) -> Falha {
    if let Some(Erro::Redirecionamento(motivo)) = causas(&erro).find_map(|causa| causa.downcast_ref()) {
        return Falha::Definitiva(Erro::Redirecionamento(motivo));
    }
    let texto = motivo(&erro);
    // É assim que o `tokio-rustls` devolve o que o TLS recusou: certificado, versão ou protocolo.
    let do_tls = |causa: &io::Error| causa.kind() == ErrorKind::InvalidData;
    if erro.is_connect() && causas(&erro).any(|causa| causa.downcast_ref().is_some_and(do_tls)) {
        return Falha::Definitiva(Erro::Seguranca(texto));
    }
    if erro.is_redirect() || erro.is_builder() {
        return Falha::Definitiva(sem_conserto(&texto));
    }
    Falha::Passageira(Erro::Rede(texto), None)
}

/// Não é a rede: esperar por ela não muda nada.
fn sem_conserto(motivo: &str) -> Erro {
    Erro::Recusado(format!("não foi possível fazer o pedido: {motivo}"))
}

/// O erro e tudo que o causou. O `source` de um `io::Error` pula o erro que ele embrulha.
fn causas(erro: &reqwest::Error) -> impl Iterator<Item = &(dyn Error + 'static)> {
    successors(Some(erro as &(dyn Error + 'static)), |&causa| {
        let embrulhado = causa.downcast_ref::<io::Error>().and_then(io::Error::get_ref);
        embrulhado.map(|erro| erro as &(dyn Error + 'static)).or_else(|| causa.source())
    })
}

/// A causa mais funda é a que diz algo, e não traz o endereço, que pode ter token.
fn motivo(erro: &reqwest::Error) -> String {
    causas(erro).last().map(ToString::to_string).unwrap_or_default()
}
