use std::sync::Arc;
use std::time::Duration;

/// Como uma rota responde. Os campos se combinam: `ignora_range` com `corta_em`, por exemplo.
#[derive(Clone)]
pub struct Modo {
    pub conteudo: Arc<[u8]>,
    /// Cabeçalho `ETag` como vai na resposta, com aspas e `W/` quando for o caso.
    pub etag: Option<String>,
    pub ultima_modificacao: Option<String>,
    /// Cabeçalho `Date`.
    pub data: Option<String>,
    pub honra_if_range: bool,
    pub troca: Option<Troca>,
    pub ignora_range: bool,
    /// Bytes que o servidor diz ter além dos que tem.
    pub anuncia_a_mais: u64,
    /// Bytes de lixo (`0xEE`) depois do trecho pedido.
    pub entrega_a_mais: u64,
    pub content_range: ContentRange,
    pub corpo: Corpo,
    /// Fecha a conexão depois de tantos bytes de cada resposta.
    pub corta_em: Option<u64>,
    /// Fica mudo depois de tantos bytes, sem fechar a conexão.
    pub pendura_em: Option<u64>,
    /// Quantas respostas o corte, a pendura e a mudez estragam. `None` estraga todas.
    pub falhas: Option<u64>,
    /// Aceita a conexão e nunca responde.
    pub cala: bool,
    /// Fecha a conexão sem responder, como um servidor fora do ar.
    pub derruba: bool,
    /// Cabeçalhos a mais em toda resposta com arquivo, como `Content-Encoding: gzip`.
    pub extras: Vec<String>,
    /// Responde 403 a quem não manda `Cookie`.
    pub exige_cookie: bool,
    /// Destinos alternados a cada pedido.
    pub redireciona: Vec<String>,
    /// Responde só isto, sem corpo.
    pub status: Option<u16>,
    /// Bytes por segundo de cada conexão.
    pub taxa: Option<u64>,
    /// Conexões atendidas ao mesmo tempo e o status que as outras recebem.
    pub teto: Option<(usize, u16)>,
    /// `Retry-After`, em segundos, nas respostas de `teto` e de `status`.
    pub espere: Option<u64>,
    /// Demora antes do cabeçalho de cada 206. As recusas saem na hora.
    pub atraso: Duration,
}

impl Default for Modo {
    fn default() -> Self {
        Self {
            conteudo: Arc::from([]),
            etag: Some("\"v1\"".to_owned()),
            ultima_modificacao: None,
            data: None,
            honra_if_range: true,
            troca: None,
            ignora_range: false,
            anuncia_a_mais: 0,
            entrega_a_mais: 0,
            content_range: ContentRange::Certo,
            corpo: Corpo::ComTamanho,
            corta_em: None,
            pendura_em: None,
            falhas: None,
            cala: false,
            derruba: false,
            extras: Vec::new(),
            exige_cookie: false,
            redireciona: Vec::new(),
            status: None,
            taxa: None,
            teto: None,
            espere: None,
            atraso: Duration::ZERO,
        }
    }
}

/// O arquivo muda depois que a rota entregou `depois_de` bytes, somando todas as conexões.
#[derive(Clone)]
pub struct Troca {
    pub depois_de: u64,
    pub conteudo: Arc<[u8]>,
    pub etag: Option<String>,
}

/// O que vai no `Content-Range`. Os dois erros poupam `bytes=0-0`, senão a sonda já os descobriria.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentRange {
    Certo,
    InicioErrado,
    TotalErrado,
    SemTotal,
}

/// Como o corpo acaba. Sem tamanho, `Range` é ignorado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Corpo {
    ComTamanho,
    Chunked,
    AteFechar,
}

pub(crate) struct Pedido {
    pub caminho: String,
    pub intervalo: Option<(u64, u64)>,
    pub if_range: Option<String>,
    pub cookie: bool,
}

pub(crate) struct Resposta {
    pub status: u16,
    pub cabecalhos: Vec<String>,
    pub conteudo: Arc<[u8]>,
    pub inicio: usize,
    pub fim: usize,
    pub lixo: u64,
}

impl Resposta {
    pub fn vazia(status: u16, cabecalho: Option<String>) -> Self {
        let cabecalhos = cabecalho.into_iter().chain(["Content-Length: 0".to_owned()]).collect();
        Self { status, cabecalhos, conteudo: Arc::from([]), inicio: 0, fim: 0, lixo: 0 }
    }
}

impl Modo {
    /// A página de login que alguns servidores devolvem com 200 no lugar do arquivo.
    pub fn pagina() -> Self {
        Self {
            conteudo: Arc::from(&b"<!doctype html><title>Entrar</title>"[..]),
            etag: None,
            ignora_range: true,
            extras: vec!["Content-Type: text/html; charset=utf-8".to_owned()],
            ..Self::default()
        }
    }

    pub(crate) fn responder(&self, pedido: &Pedido, trocado: Option<&Troca>) -> Resposta {
        let (conteudo, etag) = trocado.map_or((&self.conteudo, &self.etag), |troca| (&troca.conteudo, &troca.etag));
        let real = conteudo.len() as u64;
        let anunciado = real + self.anuncia_a_mais;

        let mut cabecalhos: Vec<String> =
            [("ETag", etag), ("Last-Modified", &self.ultima_modificacao), ("Date", &self.data)]
                .into_iter()
                .filter_map(|(nome, valor)| valor.as_ref().map(|valor| format!("{nome}: {valor}")))
                .chain(self.extras.iter().cloned())
                .collect();

        let mesma_versao = pedido.if_range.as_ref().is_none_or(|validador| {
            !self.honra_if_range
                || Some(validador) == etag.as_ref()
                || Some(validador) == self.ultima_modificacao.as_ref()
        });
        let aceita_intervalo = !self.ignora_range && self.corpo == Corpo::ComTamanho && mesma_versao;
        let Some((inicio, fim)) = pedido.intervalo.filter(|_| aceita_intervalo) else {
            cabecalhos.extend(match self.corpo {
                Corpo::ComTamanho => Some(format!("Content-Length: {anunciado}")),
                Corpo::Chunked => Some("Transfer-Encoding: chunked".to_owned()),
                Corpo::AteFechar => None,
            });
            return Resposta {
                status: 200,
                cabecalhos,
                conteudo: Arc::clone(conteudo),
                inicio: 0,
                fim: conteudo.len(),
                lixo: 0,
            };
        };
        if inicio >= anunciado {
            return Resposta::vazia(416, Some(format!("Content-Range: bytes */{anunciado}")));
        }

        let sonda = (inicio, fim) == (0, 0);
        let ultimo = anunciado - 1;
        let desvio = u64::from(self.content_range == ContentRange::InicioErrado && !sonda && inicio < ultimo);
        let (inicio, fim) = (inicio + desvio, (fim.min(ultimo) + desvio).min(ultimo));
        let total = match self.content_range {
            ContentRange::SemTotal => "*".to_owned(),
            ContentRange::TotalErrado if !sonda => (anunciado + 1).to_string(),
            _ => anunciado.to_string(),
        };
        cabecalhos.push(format!("Content-Range: bytes {inicio}-{fim}/{total}"));
        cabecalhos.push(format!("Content-Length: {}", fim - inicio + 1 + self.entrega_a_mais));
        Resposta {
            status: 206,
            cabecalhos,
            conteudo: Arc::clone(conteudo),
            inicio: inicio.min(real) as usize,
            fim: (fim + 1).min(real) as usize,
            lixo: self.entrega_a_mais,
        }
    }
}
