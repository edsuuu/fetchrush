use std::fmt;
use std::io;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Por que um download parou. O texto vai para a pessoa como está.
#[derive(Debug, thiserror::Error)]
pub enum Erro {
    #[error("endereço inválido: {0}")]
    Endereco(String),
    #[error("o servidor respondeu com o código {0}")]
    Http(u16),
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
        Self {
            maior: posicao,
            sem_progresso: 0,
        }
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
        (self.sem_progresso < tempos.falhas_sem_progresso)
            .then_some(espera.min(tempos.espera_maxima))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn oitava_falha_sem_progresso_encerra_e_a_espera_dobra_ate_o_teto() {
        let tempos = Tempos::default();
        let mut tentativas = Tentativas::desde(0);

        let esperas: Vec<_> = (0..8)
            .map(|_| {
                tentativas
                    .falhou(0, &tempos)
                    .map(|espera| espera.as_millis())
            })
            .collect();

        let em_ms = [500, 1000, 2000, 4000, 8000, 16_000, 30_000].map(Some);
        assert_eq!(esperas[..7], em_ms);
        assert_eq!(esperas[7], None);
    }

    #[test]
    fn so_passar_da_maior_posicao_conta_como_progresso() {
        let tempos = Tempos {
            falhas_sem_progresso: 2,
            ..Tempos::default()
        };
        let mut tentativas = Tentativas::desde(0);

        assert_eq!(
            tentativas.falhou(300, &tempos),
            Some(Duration::from_millis(500))
        );
        assert!(tentativas.falhou(300, &tempos).is_some());
        assert!(tentativas.falhou(301, &tempos).is_some());
        assert!(tentativas.falhou(200, &tempos).is_some());
        assert!(tentativas.falhou(301, &tempos).is_none());
    }
}
