use std::fmt;
use std::io;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::schedule::Schedule;
use super::segments::Span;

/// Versão do formato de `state.json`.
pub const VERSION: u32 = 1;

/// A fila que sempre existe.
pub const MAIN_QUEUE: &str = "Principal";

/// Por que um download parou. O texto vai para a pessoa como está.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("endereço inválido: {0}")]
    Address(&'static str),
    #[error("redirecionamento recusado: {0}")]
    Redirect(&'static str),
    #[error("o servidor respondeu com o código {0}")]
    Http(u16),
    #[error("o servidor devolveu uma página, talvez peça login")]
    Page,
    #[error("o servidor comprimiu o arquivo ({0}) sem o Fetchrush pedir")]
    Compressed(String),
    #[error("o servidor informou {}, e o esperado eram {expected} bytes", .reported.map_or("nenhum tamanho".to_owned(), |bytes| format!("{bytes} bytes")))]
    SizeMismatch { expected: u64, reported: Option<u64> },
    #[error("a conexão segura foi recusada: {0}")]
    Security(String),
    #[error("autoridade de certificado: {0}")]
    Authority(String),
    #[error("o servidor respondeu um intervalo diferente do pedido")]
    WrongRange,
    #[error("o servidor entregou menos do que anunciou: {received} de {announced} bytes")]
    ShortDelivery { received: u64, announced: u64 },
    #[error("o servidor interrompe o envio e não aceita retomada")]
    Interrupted,
    #[error("o servidor ficou {} s sem enviar nada", .0.as_secs_f32())]
    Silence(Duration),
    #[error("não foi possível falar com o servidor: {0}")]
    Network(String),
    #[error("disco: {0}")]
    Disk(#[from] io::Error),
    #[error("pausado")]
    Paused,
    #[error("o Fetchrush já está aberto nesta pasta de dados")]
    Busy,
    /// Um comando que não dá para cumprir, com o motivo.
    #[error("{0}")]
    Refused(String),
    #[error("defeito do Fetchrush: {0}")]
    Internal(&'static str),
}

impl Error {
    /// Se tentar mais tarde pode dar certo sem ninguém mexer em nada. `Interrupted` fica de fora:
    /// quem corta e não retoma faria o arquivo inteiro ser baixado de novo a cada vez.
    pub fn goes_away_with_time(&self) -> bool {
        matches!(self, Self::Network(_) | Self::Silence(_) | Self::Http(408 | 429 | 500..=599))
    }
}

/// Do texto do sistema, do `hyper` e do `rustls` para o português. Os números são os do macOS, do Linux
/// e do Windows, onde a frase muda com o idioma do sistema.
const NETWORK_REASONS: [(&[&str], &str); 6] = [
    (&["connection refused", "os error 61)", "os error 111)", "os error 10061)"], "o servidor recusou a conexão"),
    (
        &["timed out", "deadline has elapsed", "os error 60)", "os error 110)", "os error 10060)"],
        "o servidor demorou demais para responder",
    ),
    (
        &["lookup address", "nodename nor servname", "name resolution", "os error 11001)", "os error 11004)"],
        "o endereço do servidor não foi encontrado",
    ),
    (
        &[
            "unreachable",
            "network is down",
            "no route to host",
            "os error 10050)",
            "os error 10051)",
            "os error 10065)",
        ],
        "a rede está fora do ar ou não chega ao servidor",
    ),
    (
        &[
            "reset",
            "broken pipe",
            "aborted",
            "connection closed",
            "end of file",
            "eof",
            "error reading a body",
            "os error 10053)",
            "os error 10054)",
        ],
        "a conexão caiu antes do fim",
    ),
    (&[], "a conexão falhou"),
];
const SECURITY_REASONS: [(&[&str], &str); 4] = [
    (&["expired"], "o certificado do servidor venceu"),
    (&["notvalidforname", "not valid for name"], "o certificado do servidor é de outro endereço"),
    (&["certificate", "unknownissuer"], "o certificado do servidor não é de confiança"),
    (&[], "o servidor e o Fetchrush não se entenderam"),
];
/// Os números são só os do Windows. "Input/output error" vem antes: fora dele, é o número 5.
const DISK_REASONS: [(&[&str], &str); 7] = [
    (&["input/output error"], "o disco não respondeu direito"),
    (&["no space left", "quota", "os error 112)"], "não há espaço livre"),
    (&["permission denied", "not permitted", "os error 5)"], "o sistema não deu permissão"),
    (&["read-only", "os error 19)"], "o disco só aceita leitura"),
    (&["no such file", "os error 2)", "os error 3)"], "a pasta ou o arquivo não existe"),
    (&["os error 32)", "os error 33)"], "outro programa está usando o arquivo"),
    (&[], "a leitura ou a gravação falhou"),
];
const REQUEST_REASONS: [(&[&str], &str); 1] = [(&[], "o endereço ou a configuração de rede não serve")];

/// O motivo como a pessoa lê. O texto técnico, em inglês, fica como veio no `state.json` e no
/// `list --json`: só a tela e o terminal passam por aqui.
pub fn readable_reason(reason: &str) -> String {
    let Some((what, technical)) = reason.split_once(": ") else { return reason.to_owned() };
    let known: &[(&[&str], &str)] = match what {
        "não foi possível falar com o servidor" => &NETWORK_REASONS,
        "a conexão segura foi recusada" => &SECURITY_REASONS,
        "não foi possível fazer o pedido" => &REQUEST_REASONS,
        // O do `check_folder` já nasce em português e diz o que fazer.
        "disco" if !technical.starts_with("a pasta ") => &DISK_REASONS,
        _ => return reason.to_owned(),
    };
    let technical = technical.to_lowercase();
    let matches = |fragments: &[&str]| fragments.is_empty() || fragments.iter().any(|one| technical.contains(one));
    let cause = known.iter().find(|(fragments, _)| matches(fragments));
    cause.map_or_else(|| reason.to_owned(), |(_, cause)| format!("{what}: {cause}"))
}

/// Tipos de arquivo que vão para uma pasta própria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    /// Com ou sem ponto, em maiúsculas ou não.
    pub extensions: Vec<String>,
    /// Dentro da pasta padrão, ou um caminho completo.
    pub folder: PathBuf,
}

impl Category {
    /// As que já vêm prontas.
    pub fn defaults() -> Vec<Self> {
        let ready = [
            ("Compactados", "zip rar 7z tar gz tgz bz2 tbz2 xz txz zst br"),
            ("Documentos", "pdf epub doc docx odt rtf txt md csv xls xlsx ods ppt pptx odp"),
            ("Música", "mp3 m4a aac flac ogg opus wav wma"),
            ("Programas", "exe msi msix dmg pkg deb rpm appimage flatpak apk jar iso img"),
            ("Vídeos", "mp4 mkv webm avi mov m4v mpg mpeg wmv ogv"),
        ];
        let category = |(name, extensions): (&str, &str)| Self {
            name: name.to_owned(),
            extensions: extensions.split(' ').map(str::to_owned).collect(),
            folder: PathBuf::from(name),
        };
        ready.map(category).into()
    }
}

/// O que a pessoa precisa saber de um download que seguiu em frente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Warning {
    FileChanged,
    UnstableVersion,
    SizeUnknown,
}

impl fmt::Display for Warning {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::FileChanged => "o arquivo mudou no servidor; o download recomeçou",
            Self::UnstableVersion => "o servidor não manteve a mesma versão entre os pedidos",
            Self::SizeUnknown => "o servidor não informou o tamanho",
        })
    }
}

/// Onde está um download. `Connecting` e `Downloading` só aparecem na foto de quem está andando: no
/// disco ele é `Queued`, e é assim que volta depois de um fechamento. `Connecting` também vale no meio
/// do arquivo, enquanto nenhuma conexão traz nada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Status {
    Queued,
    Connecting,
    Downloading,
    Paused,
    Completed { path: PathBuf },
    Error { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// A que a pessoa escolheu. Sem ela, vale a pasta padrão, e as categorias decidem.
    pub folder: Option<PathBuf>,
    /// Onde o arquivo está de fato, depois que o servidor disse o nome dele.
    pub destination: Option<PathBuf>,
    pub name: Option<String>,
    /// Sem fila, começa na hora.
    pub queue: Option<String>,
    pub status: Status,
    /// Por que a última tentativa parou, quando o Fetchrush vai tentar de novo sozinho.
    pub failure: Option<String>,
    /// Vazio enquanto o servidor não informar.
    pub total: Option<u64>,
    pub downloaded: u64,
    pub segments: Vec<Span>,
    /// Vazio antes da primeira resposta do servidor.
    pub resumes: Option<bool>,
    pub warnings: Vec<Warning>,
    /// Sem este número, vale o dos ajustes.
    pub connections: Option<usize>,
    /// O tamanho que o navegador viu.
    pub expected_size: Option<u64>,
    /// Autoridade de certificado a mais.
    pub ca: Option<PathBuf>,
}

impl Download {
    /// A falha que o Fetchrush espera passar. Quem a pessoa pausou não espera nada.
    pub fn transient_failure(&self) -> Option<&str> {
        self.failure.as_deref().filter(|_| matches!(self.status, Status::Queued | Status::Connecting))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub name: String,
    pub simultaneous: usize,
    pub enabled: bool,
    pub schedule: Option<Schedule>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub connections: usize,
    /// Bytes por segundo, somando todos os downloads.
    pub limit: Option<NonZeroU64>,
    /// Sem ela, a pasta de downloads do sistema.
    pub default_folder: Option<PathBuf>,
    pub theme: Theme,
    pub reduce_motion: bool,
    /// Da API local.
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            connections: 8,
            limit: None,
            default_folder: None,
            theme: Theme::default(),
            reduce_motion: false,
            port: 4260,
        }
    }
}

/// Tudo o que sobrevive a fechar o programa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    pub next_id: u64,
    pub downloads: Vec<Download>,
    pub queues: Vec<Queue>,
    pub categories: Vec<Category>,
    pub settings: Settings,
}

impl Default for State {
    fn default() -> Self {
        let main = Queue { name: MAIN_QUEUE.to_owned(), simultaneous: 3, enabled: true, schedule: None };
        Self {
            version: VERSION,
            next_id: 1,
            downloads: Vec::new(),
            queues: vec![main],
            categories: Category::defaults(),
            settings: Settings::default(),
        }
    }
}

/// Prazos e tetos. O produto usa o padrão; os testes passam valores curtos.
#[derive(Debug, Clone)]
pub struct Timings {
    pub connect: Duration,
    /// Espera por um cabeçalho ou por um bloco. Não conta o tempo em que o Fetchrush é que segura.
    pub silence: Duration,
    pub min_backoff: Duration,
    pub max_backoff: Duration,
    pub max_retry_after: Duration,
    pub save_journal: Duration,
    /// Quanto a API espera o servidor antes de dizer ao navegador que continue ele.
    pub take_over_probe: Duration,
    /// Falhas seguidas sem nenhum byte novo até virar erro.
    pub failures_without_progress: u32,
    /// Vezes que o fluxo único volta ao zero numa execução.
    pub full_restarts: u32,
    /// Recomeços por mudança do arquivo até o Fetchrush desistir dos trechos.
    pub restarts: u32,
    /// Entre uma volta e outra de um download da lista que parou por falha passageira. Dobra até o teto.
    pub min_retry_delay: Duration,
    pub max_retry_delay: Duration,
    /// Voltas seguidas sem nenhum byte novo até virar erro.
    pub retries_without_progress: u32,
}

impl Timings {
    /// A mesma regra de tentativas, contada em voltas do download inteiro.
    pub fn between_retries(&self) -> Self {
        Self {
            min_backoff: self.min_retry_delay,
            max_backoff: self.max_retry_delay,
            failures_without_progress: self.retries_without_progress,
            ..self.clone()
        }
    }
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            silence: Duration::from_secs(30),
            min_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(30),
            max_retry_after: Duration::from_secs(60),
            save_journal: Duration::from_secs(1),
            take_over_probe: Duration::from_secs(10),
            failures_without_progress: 8,
            full_restarts: 5,
            restarts: 3,
            min_retry_delay: Duration::from_secs(30),
            max_retry_delay: Duration::from_secs(5 * 60),
            // Cada volta leva pelo menos 1 min tentando e 5 esperando: um dia inteiro sem rede.
            retries_without_progress: 240,
        }
    }
}

/// Conta falhas seguidas. Progresso é passar da maior posição já alcançada: voltar ao zero e
/// chegar ao mesmo lugar não é.
#[derive(Debug)]
pub struct Attempts {
    largest: u64,
    without_progress: u32,
}

impl Attempts {
    pub fn since(position: u64) -> Self {
        Self { largest: position, without_progress: 0 }
    }

    /// Quanto esperar antes de tentar de novo, ou `None` se já basta.
    pub fn failed(&mut self, position: u64, timings: &Timings) -> Option<Duration> {
        if position > self.largest {
            self.largest = position;
            self.without_progress = 0;
        } else {
            self.without_progress += 1;
        }
        let doublings = self.without_progress.saturating_sub(1).min(20);
        let delay = timings.min_backoff.saturating_mul(1 << doublings);
        (self.without_progress < timings.failures_without_progress).then_some(delay.min(timings.max_backoff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eighth_failure_without_progress_ends_and_the_wait_doubles_up_to_the_cap() {
        let timings = Timings::default();
        let mut attempts = Attempts::since(0);

        let waits: Vec<_> = (0..8).map(|_| attempts.failed(0, &timings).map(|delay| delay.as_millis())).collect();

        let in_ms = [500, 1000, 2000, 4000, 8000, 16_000, 30_000].map(Some);
        assert_eq!(waits[..7], in_ms);
        assert_eq!(waits[7], None);
    }

    #[test]
    fn system_reason_becomes_portuguese_on_the_three_systems() {
        let network = [
            ("Connection refused (os error 61)", "recusou"),
            ("Connection refused (os error 111)", "recusou"),
            ("Nenhuma conexão pôde ser feita (os error 10061)", "recusou"),
            ("operation timed out", "demorou"),
            ("Operation timed out (os error 60)", "demorou"),
            (
                "failed to lookup address information: nodename nor servname provided, or not known",
                "não foi encontrado",
            ),
            ("failed to lookup address information: Temporary failure in name resolution", "não foi encontrado"),
            ("Este host não é conhecido. (os error 11001)", "não foi encontrado"),
            ("Network is unreachable (os error 101)", "fora do ar"),
            ("Connection reset by peer (os error 104)", "caiu"),
            ("connection closed before message completed", "caiu"),
            ("something nobody has seen yet", "a conexão falhou"),
        ];
        for (technical, expected) in network {
            let stored = Error::Network(technical.to_owned()).to_string();
            let shown = readable_reason(&stored);
            assert!(shown.starts_with("não foi possível falar com o servidor: "), "{shown}");
            assert!(shown.contains(expected) && !shown.contains(technical), "{technical}: {shown}");
        }
        let certificate = Error::Security("invalid peer certificate: UnknownIssuer".to_owned()).to_string();
        assert_eq!(
            readable_reason(&certificate),
            "a conexão segura foi recusada: o certificado do servidor não é de confiança"
        );
        let disk = [
            ("Input/output error (os error 5)", "não respondeu"),
            ("Acesso negado. (os error 5)", "permissão"),
            ("Permission denied (os error 13)", "permissão"),
            ("No space left on device (os error 28)", "espaço"),
            ("Espaço insuficiente no disco. (os error 112)", "espaço"),
            ("Read-only file system (os error 30)", "só aceita leitura"),
            ("No such file or directory (os error 2)", "não existe"),
            ("expected value at line 1 column 1", "falhou"),
        ];
        for (technical, expected) in disk {
            let shown = readable_reason(&Error::from(io::Error::other(technical)).to_string());
            assert!(shown.starts_with("disco: ") && shown.contains(expected), "{technical}: {shown}");
            assert!(!shown.contains(technical), "{shown}");
        }
        assert_eq!(
            readable_reason("não foi possível fazer o pedido: relative URL without a base"),
            "não foi possível fazer o pedido: o endereço ou a configuração de rede não serve"
        );
        let offline = Error::from(io::Error::other("a pasta /Volumes/Fotos não está acessível; reconecte o disco"));
        assert_eq!(readable_reason(&offline.to_string()), offline.to_string());
        for already in [Error::Page, Error::Http(503), Error::Address("falta o servidor")] {
            assert_eq!(readable_reason(&already.to_string()), already.to_string());
        }
    }

    #[test]
    fn only_passing_the_highest_position_counts_as_progress() {
        let timings = Timings { failures_without_progress: 2, ..Timings::default() };
        let mut attempts = Attempts::since(0);

        assert_eq!(attempts.failed(300, &timings), Some(Duration::from_millis(500)));
        assert!(attempts.failed(300, &timings).is_some());
        assert!(attempts.failed(301, &timings).is_some());
        assert!(attempts.failed(200, &timings).is_some());
        assert!(attempts.failed(301, &timings).is_none());
    }
}
