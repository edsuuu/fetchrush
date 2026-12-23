//! Velocidade e tempo restante, medidos pelo avanço do que foi baixado.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use puxa_motor::Faixa;
use puxa_motor::dominio::estado::{Download, Situacao};

/// Média dos últimos segundos. Menos que isso, o número treme; mais, demora a mostrar uma queda.
const JANELA: Duration = Duration::from_secs(3);
/// Antes disto a conta não diz nada.
const MINIMO: Duration = Duration::from_millis(500);

/// Bytes por segundo de um download que está andando.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ritmo {
    pub velocidade: u64,
    pub resta: Option<Duration>,
    /// De cada trecho, pelo início dele, que não muda quando ele é dividido.
    pub trechos: HashMap<u64, u64>,
}

struct Amostra {
    quando: Instant,
    baixados: u64,
    trechos: Vec<Faixa>,
}

#[derive(Default)]
pub struct Medidor {
    amostras: HashMap<u64, VecDeque<Amostra>>,
}

impl Medidor {
    pub fn medir(&mut self, downloads: &[Download], agora: Instant) -> HashMap<u64, Ritmo> {
        let andando = || downloads.iter().filter(|download| download.situacao == Situacao::Baixando);
        let ids: Vec<u64> = andando().map(|download| download.id).collect();
        self.amostras.retain(|id, _| ids.contains(id));
        andando().filter_map(|download| Some((download.id, self.medir_um(download, agora)?))).collect()
    }

    fn medir_um(&mut self, download: &Download, agora: Instant) -> Option<Ritmo> {
        let amostras = self.amostras.entry(download.id).or_default();
        // Voltou atrás: o download recomeçou, e o que veio antes não conta.
        if amostras.back().is_some_and(|ultima| ultima.baixados > download.baixados) {
            amostras.clear();
        }
        amostras.push_back(Amostra { quando: agora, baixados: download.baixados, trechos: download.trechos.clone() });
        while amostras.get(1).is_some_and(|segunda| agora - segunda.quando >= JANELA) {
            amostras.pop_front();
        }
        let antiga = amostras.front().filter(|antiga| agora - antiga.quando >= MINIMO)?;
        let segundos = (agora - antiga.quando).as_secs_f64();
        let por_segundo = |bytes: u64| (bytes as f64 / segundos) as u64;
        let velocidade = por_segundo(download.baixados - antiga.baixados);
        let falta = download.total.map(|total| total.saturating_sub(download.baixados));
        let resta = falta.filter(|_| velocidade > 0).map(|falta| Duration::from_secs(falta.div_ceil(velocidade)));
        let do_trecho = |faixa: &Faixa| {
            let antes = antiga.trechos.iter().find(|antes| antes.inicio == faixa.inicio);
            let posicao = antes.map_or(faixa.inicio, |antes| antes.posicao);
            (faixa.inicio, por_segundo(faixa.posicao.saturating_sub(posicao)))
        };
        Some(Ritmo { velocidade, resta, trechos: download.trechos.iter().map(do_trecho).collect() })
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::exemplos::download;

    fn andando(baixados: u64, trechos: &[(u64, u64, u64)]) -> Download {
        let faixas = trechos.iter().map(|&(inicio, posicao, fim)| Faixa { inicio, posicao, fim });
        Download { total: Some(1000), baixados, trechos: faixas.collect(), ..download(1, "a.iso", Situacao::Baixando) }
    }

    #[test]
    fn mede_o_download_e_cada_trecho_e_preve_o_fim() {
        let mut medidor = Medidor::default();
        let comeco = Instant::now();
        assert!(medidor.medir(&[andando(100, &[(0, 100, 1000)])], comeco).is_empty());

        // O trecho foi dividido no 600, e o novo já recebeu 50.
        let depois = andando(350, &[(0, 300, 600), (600, 650, 1000)]);
        let ritmo = &medidor.medir(&[depois], comeco + Duration::from_secs(1))[&1];
        assert_eq!(ritmo.velocidade, 250);
        assert_eq!(ritmo.resta, Some(Duration::from_secs(3)));
        assert_eq!(ritmo.trechos, HashMap::from([(0, 200), (600, 50)]));
    }

    #[test]
    fn recomeco_zera_a_conta_e_parada_vira_zero_sem_previsao() {
        let mut medidor = Medidor::default();
        let comeco = Instant::now();
        let em = |segundos| comeco + Duration::from_secs(segundos);
        medidor.medir(&[andando(900, &[])], comeco);
        assert!(medidor.medir(&[andando(10, &[])], em(1)).is_empty(), "o recomeço não é velocidade negativa");
        let parado = medidor.medir(&[andando(10, &[])], em(2));
        assert_eq!((parado[&1].velocidade, parado[&1].resta), (0, None));
        assert!(medidor.medir(&[], em(3)).is_empty());
    }
}
