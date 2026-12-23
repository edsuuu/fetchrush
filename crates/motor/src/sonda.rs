use std::error::Error;
use std::time::Duration;

use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_RANGE, DATE, ETAG, HeaderMap, HeaderName, HeaderValue, IF_RANGE,
    LAST_MODIFIED, RANGE, RETRY_AFTER,
};
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode, Url};
use tokio::time::timeout;

use crate::dominio::estado::{Erro, Tempos, Tentativas};
use crate::dominio::validador::{Cabecalhos, Validador, aceita_trechos};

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

/// Os clientes HTTP de um download.
pub(crate) struct Rede {
    /// Segue redirecionamento: só para descobrir a URL final.
    pub segue: Client,
    /// Fica no endereço pedido. Tudo depois da sonda usa este, para nunca juntar respostas de
    /// servidores diferentes.
    pub direto: Client,
    pub tempos: Tempos,
}

impl Rede {
    pub fn nova(tempos: &Tempos) -> Result<Self, Erro> {
        let cliente = |redirecionamento| {
            Client::builder()
                .http1_only()
                .connect_timeout(tempos.conectar)
                .pool_max_idle_per_host(0)
                .default_headers(HeaderMap::from_iter([(
                    ACCEPT_ENCODING,
                    HeaderValue::from_static("identity"),
                )]))
                .redirect(redirecionamento)
                .build()
                .map_err(motivo)
        };
        Ok(Self {
            segue: cliente(Policy::limited(10))?,
            direto: cliente(Policy::none())?,
            tempos: tempos.clone(),
        })
    }

    /// Faz um pedido e espera só o cabeçalho, dentro do prazo de silêncio.
    pub async fn pedir(
        &self,
        cliente: &Client,
        url: &Url,
        cabecalhos: HeaderMap,
    ) -> Result<Response, Falha> {
        match timeout(
            self.tempos.silencio,
            cliente.get(url.clone()).headers(cabecalhos).send(),
        )
        .await
        {
            Err(_) => Err(Falha::Passageira(
                Erro::Silencio(self.tempos.silencio),
                None,
            )),
            Ok(Err(erro)) if erro.is_redirect() || erro.is_builder() => {
                Err(Falha::Definitiva(motivo(erro)))
            }
            Ok(Err(erro)) => Err(Falha::Passageira(motivo(erro), None)),
            Ok(Ok(resposta)) => Ok(resposta),
        }
    }

    /// Separa o status que passa com o tempo do que não passa.
    pub fn recusar(&self, resposta: &Response) -> Falha {
        let status = resposta.status();
        let erro = Erro::Http(status.as_u16());
        let passa = status.is_server_error()
            || [StatusCode::REQUEST_TIMEOUT, StatusCode::TOO_MANY_REQUESTS].contains(&status);
        if !passa {
            return Falha::Definitiva(erro);
        }
        let segundos =
            texto(resposta.headers(), &RETRY_AFTER).and_then(|valor| valor.trim().parse().ok());
        let espera = segundos
            .map(|segundos| Duration::from_secs(segundos).min(self.tempos.retry_after_maximo));
        Falha::Passageira(erro, espera)
    }
}

/// O que o servidor permite fazer com o arquivo.
pub(crate) struct Sonda {
    pub url_final: Url,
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

/// Primeiro pedido de um download. Sem `por_trechos`, pede o arquivo inteiro de uma vez.
async fn sondar(
    rede: &Rede,
    cliente: &Client,
    url: &Url,
    por_trechos: bool,
) -> Result<Sonda, Falha> {
    let primeiro_byte = if por_trechos {
        intervalo(0, 1, None)?
    } else {
        HeaderMap::new()
    };
    let mut resposta = rede.pedir(cliente, url, primeiro_byte).await?;
    let url_final = resposta.url().clone();

    if por_trechos
        && resposta.status() == StatusCode::PARTIAL_CONTENT
        && let Some((total, validador)) = aceita_trechos(&cabecalhos(&resposta))
    {
        return Ok(Sonda {
            url_final,
            modo: Modo::Trechos { total, validador },
        });
    }
    // Arquivo de 0 byte não tem como atender `bytes=0-0` e responde 416.
    if por_trechos
        && [
            StatusCode::PARTIAL_CONTENT,
            StatusCode::RANGE_NOT_SATISFIABLE,
        ]
        .contains(&resposta.status())
    {
        resposta = rede
            .pedir(&rede.direto, &url_final, HeaderMap::new())
            .await?;
    }
    if resposta.status() != StatusCode::OK {
        return Err(rede.recusar(&resposta));
    }
    Ok(Sonda {
        url_final,
        modo: Modo::Unico(resposta),
    })
}

/// Repete a sonda enquanto a falha for passageira.
pub(crate) async fn insistir(
    rede: &Rede,
    cliente: &Client,
    url: &Url,
    por_trechos: bool,
) -> Result<Sonda, Erro> {
    let mut tentativas = Tentativas::desde(0);
    loop {
        let (erro, pedida) = match sondar(rede, cliente, url, por_trechos).await {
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
pub(crate) fn intervalo(
    inicio: u64,
    fim: u64,
    validador: Option<&Validador>,
) -> Result<HeaderMap, Falha> {
    let valor = |texto: &str| {
        HeaderValue::from_str(texto)
            .map_err(|_| Falha::Definitiva(Erro::Interno("cabeçalho inválido")))
    };
    let mut cabecalhos =
        HeaderMap::from_iter([(RANGE, valor(&format!("bytes={inicio}-{}", fim - 1))?)]);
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
    }
}

fn texto<'a>(cabecalhos: &'a HeaderMap, nome: &HeaderName) -> Option<&'a str> {
    cabecalhos
        .get(nome)
        .map(|valor| valor.to_str().unwrap_or_default())
}

/// A causa mais funda, que é a que diz algo. O endereço fica de fora: pode ter token.
pub(crate) fn motivo(erro: reqwest::Error) -> Erro {
    let erro = erro.without_url();
    let mut causa: &dyn Error = &erro;
    while let Some(proxima) = causa.source() {
        causa = proxima;
    }
    Erro::Rede(causa.to_string())
}
