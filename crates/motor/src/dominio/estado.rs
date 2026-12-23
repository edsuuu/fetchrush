use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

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
    #[error("defeito do Puxa: {0}")]
    Interno(&'static str),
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
    /// Falhas seguidas sem nenhum byte novo até virar erro.
    pub falhas_sem_progresso: u32,
    /// Vezes que o fluxo único volta ao zero numa execução.
    pub reinicios: u32,
    /// Recomeços por mudança do arquivo até o Puxa desistir dos trechos.
    pub recomecos: u32,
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
            falhas_sem_progresso: 8,
            reinicios: 5,
            recomecos: 3,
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
