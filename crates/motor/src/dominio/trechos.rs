use serde::{Deserialize, Serialize};

/// Abaixo disto, abrir outra conexão custa mais do que rende.
const TRECHO_MINIMO: u64 = 1024 * 1024;

/// Um trecho visto de fora: na tela e no diário. `fim` é o primeiro byte que não é dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faixa {
    pub inicio: u64,
    pub posicao: u64,
    pub fim: u64,
}

#[derive(Debug)]
struct Trecho {
    inicio: u64,
    /// Até onde está no disco.
    posicao: u64,
    /// Até onde a rede já entregou. Fica à frente de `posicao` enquanto há bloco na fila do disco.
    recebido: u64,
    fim: u64,
    ativo: bool,
}

/// Os trechos de um download. Cobrem `[0, total)` sem buraco nem sobreposição, e há sempre um.
#[derive(Debug)]
pub struct Mapa {
    trechos: Vec<Trecho>,
    total: Option<u64>,
}

impl Mapa {
    /// Trechos iguais, um por conexão. `None` para arquivo de 0 byte, que só existe em fluxo único.
    pub fn em_trechos(total: u64, conexoes: usize) -> Option<Self> {
        if total == 0 {
            return None;
        }
        let quantidade = (total / TRECHO_MINIMO).clamp(1, conexoes.max(1) as u64);
        let tamanho = total / quantidade;
        let trechos = (0..quantidade)
            .map(|indice| {
                let inicio = indice * tamanho;
                let fim = if indice + 1 == quantidade {
                    total
                } else {
                    inicio + tamanho
                };
                Trecho {
                    inicio,
                    posicao: inicio,
                    recebido: inicio,
                    fim,
                    ativo: false,
                }
            })
            .collect();
        Some(Self {
            trechos,
            total: Some(total),
        })
    }

    /// Um trecho só, do começo ao fim. Sem tamanho conhecido, quem diz onde acaba é `encerrar`.
    pub fn fluxo_unico(total: Option<u64>) -> Self {
        let fim = total.unwrap_or(u64::MAX);
        Self {
            trechos: vec![Trecho {
                inicio: 0,
                posicao: 0,
                recebido: 0,
                fim,
                ativo: false,
            }],
            total,
        }
    }

    /// Refaz o mapa do diário. `None` se as faixas não cobrem `[0, total)` exatamente.
    pub fn restaurar(total: u64, faixas: &[Faixa]) -> Option<Self> {
        let mut faixas = faixas.to_vec();
        faixas.sort_unstable_by_key(|faixa| faixa.inicio);
        let mut coberto = 0;
        for faixa in &faixas {
            let coerente =
                faixa.inicio < faixa.fim && (faixa.inicio..=faixa.fim).contains(&faixa.posicao);
            if faixa.inicio != coberto || !coerente {
                return None;
            }
            coberto = faixa.fim;
        }
        if coberto != total || faixas.is_empty() {
            return None;
        }
        let trechos = faixas
            .into_iter()
            .map(
                |Faixa {
                     inicio,
                     posicao,
                     fim,
                 }| Trecho {
                    inicio,
                    posicao,
                    recebido: posicao,
                    fim,
                    ativo: false,
                },
            )
            .collect();
        Some(Self {
            trechos,
            total: Some(total),
        })
    }

    /// Entrega a uma conexão livre um trecho parado que ainda não acabou.
    pub fn proximo(&mut self) -> Option<usize> {
        let indice = self
            .trechos
            .iter()
            .position(|trecho| !trecho.ativo && trecho.recebido < trecho.fim)?;
        self.trechos[indice].ativo = true;
        Some(indice)
    }

    /// O que falta pedir à rede: `(posição, fim)`. `None` quando o trecho já veio inteiro.
    pub fn falta(&self, indice: usize) -> Option<(u64, u64)> {
        let trecho = &self.trechos[indice];
        (trecho.recebido < trecho.fim).then_some((trecho.recebido, trecho.fim))
    }

    /// Dá lugar a um bloco que chegou: onde ele começa e quantos bytes cabem no trecho. O que
    /// passa do fim é para descartar.
    pub fn receber(&mut self, indice: usize, tamanho: usize) -> (u64, usize) {
        let trecho = &mut self.trechos[indice];
        let posicao = trecho.recebido;
        let cabem = (trecho.fim - posicao).min(tamanho as u64);
        trecho.recebido += cabem;
        (posicao, cabem as usize)
    }

    /// Registra um bloco escrito no disco e diz se o trecho acabou. Bloco fora de ordem não
    /// avança: o mapa nunca afirma um byte que não está lá.
    pub fn escrito(&mut self, indice: usize, posicao: u64, tamanho: usize) -> bool {
        let trecho = &mut self.trechos[indice];
        if trecho.posicao == posicao {
            trecho.posicao += tamanho as u64;
        }
        trecho.posicao == trecho.fim
    }

    /// O servidor terminou um corpo sem tamanho: o arquivo acaba no último byte recebido.
    pub fn encerrar(&mut self) {
        if let ([trecho], None) = (&mut self.trechos[..], self.total) {
            trecho.fim = trecho.recebido;
            self.total = Some(trecho.recebido);
        }
    }

    pub fn completo(&self) -> bool {
        self.total.is_some()
            && self
                .trechos
                .iter()
                .all(|trecho| trecho.posicao == trecho.fim)
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn baixados(&self) -> u64 {
        self.trechos
            .iter()
            .map(|trecho| trecho.posicao - trecho.inicio)
            .sum()
    }

    pub fn faixas(&self) -> Vec<Faixa> {
        self.trechos
            .iter()
            .map(
                |&Trecho {
                     inicio,
                     posicao,
                     fim,
                     ..
                 }| Faixa {
                    inicio,
                    posicao,
                    fim,
                },
            )
            .collect()
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn cortes(mapa: &Mapa) -> Vec<(u64, u64)> {
        mapa.faixas()
            .iter()
            .map(|faixa| (faixa.inicio, faixa.fim))
            .collect()
    }

    #[test]
    fn quantidade_de_trechos_acompanha_o_tamanho() {
        let quantidade =
            |total, conexoes| Mapa::em_trechos(total, conexoes).map(|mapa| mapa.faixas().len());

        assert_eq!(quantidade(0, 8), None);
        assert_eq!(quantidade(1, 8), Some(1));
        assert_eq!(quantidade(MIB + 1, 8), Some(1));
        assert_eq!(quantidade(3 * MIB, 8), Some(3));
        assert_eq!(quantidade(64 * MIB, 8), Some(8));
        assert_eq!(quantidade(64 * MIB, 0), Some(1));
    }

    #[test]
    fn trechos_cobrem_o_arquivo_sem_buraco_mesmo_com_total_absurdo() {
        for total in [1, 10 * MIB + 7, u64::MAX] {
            let cortes = cortes(&Mapa::em_trechos(total, 7).unwrap());

            assert_eq!((cortes[0].0, cortes.last().unwrap().1), (0, total));
            assert!(cortes.windows(2).all(|par| par[0].1 == par[1].0));
        }
    }

    #[test]
    fn excedente_do_trecho_e_descartado() {
        let mut mapa = Mapa::em_trechos(100, 1).unwrap();
        let indice = mapa.proximo().unwrap();

        assert_eq!(mapa.receber(indice, 60), (0, 60));
        assert_eq!(mapa.receber(indice, 60), (60, 40));
        assert_eq!(mapa.receber(indice, 60), (100, 0));
        assert_eq!(mapa.falta(indice), None);
    }

    #[test]
    fn so_conta_o_que_foi_escrito_e_em_ordem() {
        let mut mapa = Mapa::em_trechos(100, 1).unwrap();
        mapa.receber(0, 100);
        assert_eq!(mapa.baixados(), 0);

        assert!(!mapa.escrito(0, 60, 40));
        assert_eq!(mapa.baixados(), 0);
        assert!(!mapa.escrito(0, 0, 60));
        assert!(!mapa.completo());
        assert!(mapa.escrito(0, 60, 40));
        assert!(mapa.completo());
    }

    #[test]
    fn restaura_so_diario_que_cobre_o_arquivo() {
        let faixa = |inicio, posicao, fim| Faixa {
            inicio,
            posicao,
            fim,
        };

        let mapa = Mapa::restaurar(100, &[faixa(50, 70, 100), faixa(0, 10, 50)]).unwrap();
        assert_eq!((mapa.baixados(), mapa.falta(0)), (30, Some((10, 50))));

        for ruins in [
            vec![],
            vec![faixa(0, 0, 99)],
            vec![faixa(0, 0, 50), faixa(51, 51, 100)],
            vec![faixa(0, 0, 60), faixa(50, 50, 100)],
            vec![faixa(0, 101, 100)],
            vec![faixa(0, 0, 100), faixa(100, 100, 100)],
        ] {
            assert!(Mapa::restaurar(100, &ruins).is_none(), "{ruins:?}");
        }
    }

    #[test]
    fn sem_tamanho_so_completa_quando_o_servidor_encerra() {
        let mut mapa = Mapa::fluxo_unico(None);
        mapa.receber(0, 10);
        mapa.escrito(0, 0, 10);
        assert_eq!((mapa.completo(), mapa.total()), (false, None));

        mapa.encerrar();

        assert_eq!((mapa.completo(), mapa.total()), (true, Some(10)));
        assert!(Mapa::fluxo_unico(Some(0)).completo());
    }

    #[test]
    fn conexao_livre_recebe_trecho_parado_e_inacabado() {
        let mut mapa = Mapa::em_trechos(2 * MIB, 2).unwrap();

        assert_eq!(
            [mapa.proximo(), mapa.proximo(), mapa.proximo()],
            [Some(0), Some(1), None]
        );
    }
}
