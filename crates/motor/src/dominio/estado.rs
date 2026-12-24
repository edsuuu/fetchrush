use std::fmt;
use std::io;
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::agenda::Agenda;
use super::trechos::Faixa;

/// Versão do formato de `estado.json`.
pub const VERSAO: u32 = 1;

/// A fila que sempre existe.
pub const FILA_PRINCIPAL: &str = "Principal";

/// Por que um download parou. O texto vai para a pessoa como está.
#[derive(Debug, thiserror::Error)]
pub enum Erro {
    #[error("endereço inválido: {0}")]
    Endereco(&'static str),
    #[error("redirecionamento recusado: {0}")]
    Redirecionamento(&'static str),
    #[error("o servidor respondeu com o código {0}")]
    Http(u16),
    #[error("o servidor devolveu uma página, talvez peça login")]
    Pagina,
    #[error("o servidor comprimiu o arquivo ({0}) sem o Puxa pedir")]
    Comprimido(String),
    #[error("o servidor informou {}, e o esperado eram {esperado} bytes", .informado.map_or("nenhum tamanho".to_owned(), |bytes| format!("{bytes} bytes")))]
    TamanhoDiferente { esperado: u64, informado: Option<u64> },
    #[error("a conexão segura foi recusada: {0}")]
    Seguranca(String),
    #[error("autoridade de certificado: {0}")]
    Autoridade(String),
    #[error("o servidor respondeu um intervalo diferente do pedido")]
    IntervaloErrado,
    #[error("o servidor entregou menos do que anunciou: {recebidos} de {anunciados} bytes")]
    EntregouMenos { recebidos: u64, anunciados: u64 },
    #[error("o servidor interrompe o envio e não aceita retomada")]
    Interrompido,
    #[error("o servidor ficou {} s sem enviar nada", .0.as_secs_f32())]
    Silencio(Duration),
    #[error("não foi possível falar com o servidor: {0}")]
    Rede(String),
    #[error("disco: {0}")]
    Disco(#[from] io::Error),
    #[error("pausado")]
    Pausado,
    #[error("o Puxa já está aberto nesta pasta de dados")]
    Ocupado,
    /// Um comando que não dá para cumprir, com o motivo.
    #[error("{0}")]
    Recusado(String),
    #[error("defeito do Puxa: {0}")]
    Interno(&'static str),
}

impl Erro {
    /// Se tentar mais tarde pode dar certo sem ninguém mexer em nada. `Interrompido` fica de fora:
    /// quem corta e não retoma faria o arquivo inteiro ser baixado de novo a cada vez.
    pub fn passa_com_o_tempo(&self) -> bool {
        matches!(self, Self::Rede(_) | Self::Silencio(_) | Self::Http(408 | 429 | 500..=599))
    }
}

/// Tipos de arquivo que vão para uma pasta própria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Categoria {
    pub nome: String,
    /// Com ou sem ponto, em maiúsculas ou não.
    pub extensoes: Vec<String>,
    /// Dentro da pasta padrão, ou um caminho completo.
    pub pasta: PathBuf,
}

impl Categoria {
    /// As que já vêm prontas.
    pub fn padrao() -> Vec<Self> {
        let prontas = [
            ("Compactados", "zip rar 7z tar gz tgz bz2 tbz2 xz txz zst br"),
            ("Documentos", "pdf epub doc docx odt rtf txt md csv xls xlsx ods ppt pptx odp"),
            ("Música", "mp3 m4a aac flac ogg opus wav wma"),
            ("Programas", "exe msi msix dmg pkg deb rpm appimage flatpak apk jar iso img"),
            ("Vídeos", "mp4 mkv webm avi mov m4v mpg mpeg wmv ogv"),
        ];
        let categoria = |(nome, extensoes): (&str, &str)| Self {
            nome: nome.to_owned(),
            extensoes: extensoes.split(' ').map(str::to_owned).collect(),
            pasta: PathBuf::from(nome),
        };
        prontas.map(categoria).into()
    }
}

/// O que a pessoa precisa saber de um download que seguiu em frente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aviso {
    ArquivoMudou,
    VersaoInstavel,
    TamanhoNaoInformado,
}

impl fmt::Display for Aviso {
    fn fmt(&self, formatador: &mut fmt::Formatter) -> fmt::Result {
        formatador.write_str(match self {
            Self::ArquivoMudou => "o arquivo mudou no servidor; o download recomeçou",
            Self::VersaoInstavel => "o servidor não manteve a mesma versão entre os pedidos",
            Self::TamanhoNaoInformado => "o servidor não informou o tamanho",
        })
    }
}

/// Onde está um download. `Conectando` e `Baixando` só aparecem na foto de quem está baixando: no
/// disco ele é `NaFila`, e é assim que volta depois de um fechamento.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Situacao {
    NaFila,
    Conectando,
    Baixando,
    Pausado,
    Concluido { caminho: PathBuf },
    Erro { motivo: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// A que a pessoa escolheu. Sem ela, vale a pasta padrão, e as categorias decidem.
    pub pasta: Option<PathBuf>,
    /// Onde o arquivo está de fato, depois que o servidor disse o nome dele.
    pub destino: Option<PathBuf>,
    pub nome: Option<String>,
    /// Sem fila, começa na hora.
    pub fila: Option<String>,
    pub situacao: Situacao,
    /// Por que a última tentativa parou, quando o Puxa vai tentar de novo sozinho.
    pub falha: Option<String>,
    /// Vazio enquanto o servidor não informar.
    pub total: Option<u64>,
    pub baixados: u64,
    pub trechos: Vec<Faixa>,
    /// Vazio antes da primeira resposta do servidor.
    pub retoma: Option<bool>,
    pub avisos: Vec<Aviso>,
    /// Sem este número, vale o dos ajustes.
    pub conexoes: Option<usize>,
    /// O tamanho que o navegador viu.
    pub tamanho_esperado: Option<u64>,
    /// Autoridade de certificado a mais.
    pub ca: Option<PathBuf>,
}

impl Download {
    /// A falha que o Puxa espera passar. Quem a pessoa pausou não espera nada.
    pub fn falha_passageira(&self) -> Option<&str> {
        self.falha.as_deref().filter(|_| matches!(self.situacao, Situacao::NaFila | Situacao::Conectando))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fila {
    pub nome: String,
    pub simultaneos: usize,
    pub ligada: bool,
    pub agenda: Option<Agenda>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tema {
    #[default]
    Escuro,
    Claro,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    pub conexoes: usize,
    /// Bytes por segundo, somando todos os downloads.
    pub limite: Option<NonZeroU64>,
    /// Sem ela, a pasta de downloads do sistema.
    pub pasta_padrao: Option<PathBuf>,
    pub tema: Tema,
    pub reduzir_movimento: bool,
    /// Da API local.
    pub porta: u16,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            conexoes: 8,
            limite: None,
            pasta_padrao: None,
            tema: Tema::default(),
            reduzir_movimento: false,
            porta: 4260,
        }
    }
}

/// Tudo o que sobrevive a fechar o programa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Estado {
    pub versao: u32,
    pub proximo_id: u64,
    pub downloads: Vec<Download>,
    pub filas: Vec<Fila>,
    pub categorias: Vec<Categoria>,
    pub ajustes: Ajustes,
}

impl Default for Estado {
    fn default() -> Self {
        let principal = Fila { nome: FILA_PRINCIPAL.to_owned(), simultaneos: 3, ligada: true, agenda: None };
        Self {
            versao: VERSAO,
            proximo_id: 1,
            downloads: Vec::new(),
            filas: vec![principal],
            categorias: Categoria::padrao(),
            ajustes: Ajustes::default(),
        }
    }
}

/// Prazos e tetos. O produto usa o padrão; os testes passam valores curtos.
#[derive(Debug, Clone)]
pub struct Tempos {
    pub conectar: Duration,
    /// Espera por um cabeçalho ou por um bloco. Não conta o tempo em que o Puxa é que segura.
    pub silencio: Duration,
    pub espera_minima: Duration,
    pub espera_maxima: Duration,
    pub retry_after_maximo: Duration,
    pub gravar_diario: Duration,
    /// Quanto a API espera o servidor antes de dizer ao navegador que continue ele.
    pub sonda_do_assumir: Duration,
    /// Falhas seguidas sem nenhum byte novo até virar erro.
    pub falhas_sem_progresso: u32,
    /// Vezes que o fluxo único volta ao zero numa execução.
    pub reinicios: u32,
    /// Recomeços por mudança do arquivo até o Puxa desistir dos trechos.
    pub recomecos: u32,
    /// Entre uma volta e outra de um download da lista que parou por falha passageira. Dobra até o teto.
    pub volta_minima: Duration,
    pub volta_maxima: Duration,
    /// Voltas seguidas sem nenhum byte novo até virar erro.
    pub voltas_sem_progresso: u32,
}

impl Tempos {
    /// A mesma regra de tentativas, contada em voltas do download inteiro.
    pub fn entre_voltas(&self) -> Self {
        Self {
            espera_minima: self.volta_minima,
            espera_maxima: self.volta_maxima,
            falhas_sem_progresso: self.voltas_sem_progresso,
            ..self.clone()
        }
    }
}

impl Default for Tempos {
    fn default() -> Self {
        Self {
            conectar: Duration::from_secs(15),
            silencio: Duration::from_secs(30),
            espera_minima: Duration::from_millis(500),
            espera_maxima: Duration::from_secs(30),
            retry_after_maximo: Duration::from_secs(60),
            gravar_diario: Duration::from_secs(1),
            sonda_do_assumir: Duration::from_secs(10),
            falhas_sem_progresso: 8,
            reinicios: 5,
            recomecos: 3,
            volta_minima: Duration::from_secs(30),
            volta_maxima: Duration::from_secs(5 * 60),
            // Cada volta leva pelo menos 1 min tentando e 5 esperando: um dia inteiro sem rede.
            voltas_sem_progresso: 240,
        }
    }
}

/// Conta falhas seguidas. Progresso é passar da maior posição já alcançada: voltar ao zero e
/// chegar ao mesmo lugar não é.
#[derive(Debug)]
pub struct Tentativas {
    maior: u64,
    sem_progresso: u32,
}

impl Tentativas {
    pub fn desde(posicao: u64) -> Self {
        Self { maior: posicao, sem_progresso: 0 }
    }

    /// Quanto esperar antes de tentar de novo, ou `None` se já basta.
    pub fn falhou(&mut self, posicao: u64, tempos: &Tempos) -> Option<Duration> {
        if posicao > self.maior {
            self.maior = posicao;
            self.sem_progresso = 0;
        } else {
            self.sem_progresso += 1;
        }
        let dobras = self.sem_progresso.saturating_sub(1).min(20);
        let espera = tempos.espera_minima.saturating_mul(1 << dobras);
        (self.sem_progresso < tempos.falhas_sem_progresso).then_some(espera.min(tempos.espera_maxima))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn oitava_falha_sem_progresso_encerra_e_a_espera_dobra_ate_o_teto() {
        let tempos = Tempos::default();
        let mut tentativas = Tentativas::desde(0);

        let esperas: Vec<_> = (0..8).map(|_| tentativas.falhou(0, &tempos).map(|espera| espera.as_millis())).collect();

        let em_ms = [500, 1000, 2000, 4000, 8000, 16_000, 30_000].map(Some);
        assert_eq!(esperas[..7], em_ms);
        assert_eq!(esperas[7], None);
    }

    #[test]
    fn so_passar_da_maior_posicao_conta_como_progresso() {
        let tempos = Tempos { falhas_sem_progresso: 2, ..Tempos::default() };
        let mut tentativas = Tentativas::desde(0);

        assert_eq!(tentativas.falhou(300, &tempos), Some(Duration::from_millis(500)));
        assert!(tentativas.falhou(300, &tempos).is_some());
        assert!(tentativas.falhou(301, &tempos).is_some());
        assert!(tentativas.falhou(200, &tempos).is_some());
        assert!(tentativas.falhou(301, &tempos).is_none());
    }
}
