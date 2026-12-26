use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

/// Como uma rota responde. Os campos se combinam: `ignore_range` com `cut_at`, por exemplo.
#[derive(Clone)]
pub struct Mode {
    pub content: Arc<[u8]>,
    /// Cabeçalho `ETag` como vai na resposta, com aspas e `W/` quando for o caso.
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Cabeçalho `Date`.
    pub date: Option<String>,
    pub honor_if_range: bool,
    pub swap: Option<Swap>,
    pub ignore_range: bool,
    /// Bytes que o servidor diz ter além dos que tem.
    pub overstates_by: u64,
    /// Bytes de lixo (`0xEE`) depois do trecho pedido.
    pub delivers_extra: u64,
    pub content_range: ContentRange,
    pub body: Body,
    /// Fecha a conexão depois de tantos bytes de cada resposta.
    pub cut_at: Option<u64>,
    /// Fica mudo depois de tantos bytes, sem fechar a conexão.
    pub hang_at: Option<u64>,
    /// Fica mudo a partir desta posição do arquivo, em toda resposta e sem fechar a conexão: até o modo
    /// mudar, ninguém termina.
    pub holds_from: Option<u64>,
    /// Quantas respostas o corte, a pendura e a mudez estragam. `None` estraga todas.
    pub failures: Option<u64>,
    /// Aceita a conexão e nunca responde.
    pub mute: bool,
    /// Fecha a conexão sem responder, como um servidor fora do ar.
    pub refuses: bool,
    /// Cabeçalhos a mais em toda resposta com arquivo, como `Content-Encoding: gzip`.
    pub extra_headers: Vec<String>,
    /// Responde 403 a quem não manda `Cookie`.
    pub requires_cookie: bool,
    /// Destinos alternados a cada pedido.
    pub redirects: Vec<String>,
    /// Responde só isto, sem corpo.
    pub status: Option<u16>,
    /// Bytes por segundo de cada conexão.
    pub rate: Option<u64>,
    /// Quantos bytes cada resposta já pode ter entregado. Quem diz é o teste, no lugar do relógio.
    pub allowance: Option<watch::Receiver<u64>>,
    /// Conexões atendidas ao mesmo tempo e o status que as outras recebem.
    pub cap: Option<(usize, u16)>,
    /// `Retry-After`, em segundos, nas respostas de `cap` e de `status`.
    pub retry_after: Option<u64>,
    /// Demora antes do cabeçalho de cada 206. As recusas saem na hora.
    pub delay: Duration,
}

impl Default for Mode {
    fn default() -> Self {
        Self {
            content: Arc::from([]),
            etag: Some("\"v1\"".to_owned()),
            last_modified: None,
            date: None,
            honor_if_range: true,
            swap: None,
            ignore_range: false,
            overstates_by: 0,
            delivers_extra: 0,
            content_range: ContentRange::Correct,
            body: Body::WithSize,
            cut_at: None,
            hang_at: None,
            holds_from: None,
            failures: None,
            mute: false,
            refuses: false,
            extra_headers: Vec::new(),
            requires_cookie: false,
            redirects: Vec::new(),
            status: None,
            rate: None,
            allowance: None,
            cap: None,
            retry_after: None,
            delay: Duration::ZERO,
        }
    }
}

/// O arquivo muda depois que a rota entregou `after` bytes, somando todas as conexões.
#[derive(Clone)]
pub struct Swap {
    pub after: u64,
    pub content: Arc<[u8]>,
    pub etag: Option<String>,
}

/// O que vai no `Content-Range`. Os dois erros poupam `bytes=0-0`, senão a sonda já os descobriria.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentRange {
    Correct,
    WrongStart,
    WrongTotal,
    WithoutTotal,
}

/// Como o corpo acaba. Sem tamanho, `Range` é ignorado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Body {
    WithSize,
    Chunked,
    UntilClose,
}

pub(crate) struct Request {
    pub path: String,
    pub range: Option<(u64, u64)>,
    pub if_range: Option<String>,
    pub cookie: bool,
}

pub(crate) struct Reply {
    pub status: u16,
    pub headers: Vec<String>,
    pub content: Arc<[u8]>,
    pub start: usize,
    pub end: usize,
    pub garbage: u64,
}

impl Reply {
    pub fn empty(status: u16, header: Option<String>) -> Self {
        let headers = header.into_iter().chain(["Content-Length: 0".to_owned()]).collect();
        Self { status, headers, content: Arc::from([]), start: 0, end: 0, garbage: 0 }
    }
}

impl Mode {
    /// A página de login que alguns servidores devolvem com 200 no lugar do arquivo.
    pub fn page() -> Self {
        Self {
            content: Arc::from(&b"<!doctype html><title>Entrar</title>"[..]),
            etag: None,
            ignore_range: true,
            extra_headers: vec!["Content-Type: text/html; charset=utf-8".to_owned()],
            ..Self::default()
        }
    }

    pub(crate) fn respond(&self, request: &Request, swapped: Option<&Swap>) -> Reply {
        let (content, etag) = swapped.map_or((&self.content, &self.etag), |swap| (&swap.content, &swap.etag));
        let real = content.len() as u64;
        let announced = real + self.overstates_by;

        let mut headers: Vec<String> = [("ETag", etag), ("Last-Modified", &self.last_modified), ("Date", &self.date)]
            .into_iter()
            .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name}: {value}")))
            .chain(self.extra_headers.iter().cloned())
            .collect();

        let same_version = request.if_range.as_ref().is_none_or(|validator| {
            !self.honor_if_range || Some(validator) == etag.as_ref() || Some(validator) == self.last_modified.as_ref()
        });
        let accepts_range = !self.ignore_range && self.body == Body::WithSize && same_version;
        let Some((start, end)) = request.range.filter(|_| accepts_range) else {
            headers.extend(match self.body {
                Body::WithSize => Some(format!("Content-Length: {announced}")),
                Body::Chunked => Some("Transfer-Encoding: chunked".to_owned()),
                Body::UntilClose => None,
            });
            return Reply {
                status: 200,
                headers,
                content: Arc::clone(content),
                start: 0,
                end: content.len(),
                garbage: 0,
            };
        };
        if start >= announced {
            return Reply::empty(416, Some(format!("Content-Range: bytes */{announced}")));
        }

        let probe = (start, end) == (0, 0);
        let last = announced - 1;
        let shift = u64::from(self.content_range == ContentRange::WrongStart && !probe && start < last);
        let (start, end) = (start + shift, (end.min(last) + shift).min(last));
        let total = match self.content_range {
            ContentRange::WithoutTotal => "*".to_owned(),
            ContentRange::WrongTotal if !probe => (announced + 1).to_string(),
            _ => announced.to_string(),
        };
        headers.push(format!("Content-Range: bytes {start}-{end}/{total}"));
        headers.push(format!("Content-Length: {}", end - start + 1 + self.delivers_extra));
        Reply {
            status: 206,
            headers,
            content: Arc::clone(content),
            start: start.min(real) as usize,
            end: (end + 1).min(real) as usize,
            garbage: self.delivers_extra,
        }
    }
}
