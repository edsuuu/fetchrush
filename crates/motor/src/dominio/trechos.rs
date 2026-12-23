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
    dono: Dono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dono {
    Ninguem,
    /// Uma conexão cuida dele e está pedindo ao servidor.
    Pedindo,
    /// A conexão dele falhou e espera para tentar de novo.
    Esperando,
    /// O servidor aceitou o pedido e o corpo está chegando.
    Recebendo,
}

/// Os trechos de um download. O índice de um trecho não muda. Eles cobrem `[0, total)` sem
/// buraco nem sobreposição, e há sempre um.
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
                let fim = if indice + 1 == quantidade { total } else { inicio + tamanho };
                Trecho { inicio, posicao: inicio, recebido: inicio, fim, dono: Dono::Ninguem }
            })
            .collect();
        Some(Self { trechos, total: Some(total) })
    }

    /// Um trecho só, do começo ao fim. Sem tamanho conhecido, quem diz onde acaba é `encerrar`.
    pub fn fluxo_unico(total: Option<u64>) -> Self {
        let fim = total.unwrap_or(u64::MAX);
        Self { trechos: vec![Trecho { inicio: 0, posicao: 0, recebido: 0, fim, dono: Dono::Ninguem }], total }
    }

    /// Refaz o mapa do diário. `None` se as faixas não cobrem `[0, total)` exatamente.
    pub fn restaurar(total: u64, faixas: &[Faixa]) -> Option<Self> {
        let mut faixas = faixas.to_vec();
        faixas.sort_unstable_by_key(|faixa| faixa.inicio);
        let mut coberto = 0;
        for faixa in &faixas {
            let coerente = faixa.inicio < faixa.fim && (faixa.inicio..=faixa.fim).contains(&faixa.posicao);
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
            .map(|Faixa { inicio, posicao, fim }| Trecho {
                inicio,
                posicao,
                recebido: posicao,
                fim,
                dono: Dono::Ninguem,
            })
            .collect();
        Some(Self { trechos, total: Some(total) })
    }

    /// Entrega a uma conexão livre um trecho parado que ainda não acabou; sem nenhum, a metade final
    /// do que mais falta; sem o que dividir, o de quem só está esperando para tentar de novo.
    pub fn proximo(&mut self) -> Option<usize> {
        let parado =
            self.trechos.iter().position(|trecho| trecho.dono == Dono::Ninguem && trecho.recebido < trecho.fim);
        let indice = parado.or_else(|| self.dividir()).or_else(|| self.assumir())?;
        self.trechos[indice].dono = Dono::Pedindo;
        Some(indice)
    }

    /// Corta a partir do que a rede já entregou, e não do disco: o que está na fila tem dono.
    fn dividir(&mut self) -> Option<usize> {
        let falta = |trecho: &Trecho| trecho.fim - trecho.recebido;
        let maior = (0..self.trechos.len()).max_by_key(|&indice| falta(&self.trechos[indice]))?;
        let falta = falta(&self.trechos[maior]);
        (falta >= 2 * TRECHO_MINIMO).then(|| self.cortar(maior, self.trechos[maior].fim - falta / 2))
    }

    /// Quem espera pode ter um minuto pela frente. Quem assume ia sair, então o download não perde
    /// conexão. O trecho antigo acaba onde parou, e é assim que o dono descobre.
    fn assumir(&mut self) -> Option<usize> {
        let esperando =
            self.trechos.iter().position(|trecho| trecho.dono == Dono::Esperando && trecho.recebido < trecho.fim)?;
        Some(self.cortar(esperando, self.trechos[esperando].recebido))
    }

    /// O trecho passa a acabar em `inicio`, e o resto vira um trecho novo.
    fn cortar(&mut self, indice: usize, inicio: u64) -> usize {
        let fim = std::mem::replace(&mut self.trechos[indice].fim, inicio);
        self.trechos.push(Trecho { inicio, posicao: inicio, recebido: inicio, fim, dono: Dono::Ninguem });
        self.trechos.len() - 1
    }

    /// Diz o que a conexão do trecho está fazendo. Quem está recebendo ainda vai chamar `proximo`: é
    /// com isso que `desistir` conta.
    pub fn marcar(&mut self, indice: usize, dono: Dono) {
        self.trechos[indice].dono = dono;
    }

    /// Solta o trecho de uma conexão que o servidor não quer, se há outra recebendo: ela passa por
    /// `proximo` quando acabar e fica com ele. Sem outra, o trecho continua com quem perguntou.
    pub fn desistir(&mut self, indice: usize) -> bool {
        let sobra = self.trechos.iter().enumerate().any(|(i, trecho)| i != indice && trecho.dono == Dono::Recebendo);
        if sobra {
            self.trechos[indice].dono = Dono::Ninguem;
        }
        sobra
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
        self.total.is_some() && self.trechos.iter().all(|trecho| trecho.posicao == trecho.fim)
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn baixados(&self) -> u64 {
        self.trechos.iter().map(|trecho| trecho.posicao - trecho.inicio).sum()
    }

    /// Na ordem em que os trechos nasceram: o que sai de um corte vai para o fim da lista. Trecho
    /// assumido antes do primeiro byte ficou vazio e não aparece.
    pub fn faixas(&self) -> Vec<Faixa> {
        let com_algo = self.trechos.iter().filter(|trecho| trecho.inicio < trecho.fim);
        com_algo.map(|&Trecho { inicio, posicao, fim, .. }| Faixa { inicio, posicao, fim }).collect()
    }
}

#[cfg(test)]
mod testes {
    use puxa_falhas::Sorteio;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn cortes(mapa: &Mapa) -> Vec<(u64, u64)> {
        mapa.faixas().iter().map(|faixa| (faixa.inicio, faixa.fim)).collect()
    }

    #[test]
    fn quantidade_de_trechos_acompanha_o_tamanho() {
        let quantidade = |total, conexoes| Mapa::em_trechos(total, conexoes).map(|mapa| mapa.faixas().len());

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
        let faixa = |inicio, posicao, fim| Faixa { inicio, posicao, fim };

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

        assert_eq!([mapa.proximo(), mapa.proximo(), mapa.proximo()], [Some(0), Some(1), None]);
    }

    #[test]
    fn conexao_livre_assume_a_metade_final_do_trecho_que_mais_falta() {
        let mut mapa = Mapa::em_trechos(8 * MIB, 2).unwrap();
        let (rapida, lenta) = (mapa.proximo().unwrap(), mapa.proximo().unwrap());
        mapa.receber(rapida, 4 * MIB as usize);
        mapa.receber(lenta, MIB as usize);

        let nova = mapa.proximo().unwrap();

        // Nada disso chegou ao disco: o corte respeita o que está na fila.
        assert_eq!(mapa.falta(lenta), Some((5 * MIB, 6 * MIB + MIB / 2)));
        assert_eq!(mapa.falta(nova), Some((6 * MIB + MIB / 2, 8 * MIB)));
        assert_eq!(mapa.proximo(), None, "1,5 MiB não vale outra conexão");
    }

    #[test]
    fn divide_a_partir_de_2_mib_e_nao_antes() {
        for (total, divide) in [(2 * MIB, true), (2 * MIB - 1, false)] {
            let mut mapa = Mapa::em_trechos(total, 1).unwrap();
            mapa.proximo();

            assert_eq!(mapa.proximo().is_some(), divide, "{total}");
        }
    }

    #[test]
    fn so_desiste_do_trecho_se_outra_conexao_vai_ficar_com_ele() {
        let mut mapa = Mapa::em_trechos(2 * MIB, 2).unwrap();
        let (uma, outra) = (mapa.proximo().unwrap(), mapa.proximo().unwrap());
        assert!(!mapa.desistir(uma), "a outra também está só pedindo");

        mapa.marcar(outra, Dono::Recebendo);

        assert!(mapa.desistir(uma));
        mapa.receber(outra, MIB as usize);
        mapa.marcar(outra, Dono::Pedindo);
        assert_eq!(mapa.proximo(), Some(uma));
        assert!(!mapa.desistir(uma));
    }

    #[test]
    fn conexao_livre_assume_o_trecho_de_quem_so_espera_e_o_dono_descobre() {
        let mut mapa = Mapa::em_trechos(2 * MIB, 2).unwrap();
        let (parou_no_meio, nem_comecou) = (mapa.proximo().unwrap(), mapa.proximo().unwrap());
        mapa.receber(parou_no_meio, 100);
        assert_eq!(mapa.proximo(), None, "quem está pedindo fica com o trecho");
        mapa.marcar(parou_no_meio, Dono::Esperando);
        mapa.marcar(nem_comecou, Dono::Esperando);

        let assumidos = [(); 2].map(|()| mapa.proximo().unwrap());

        assert_eq!(assumidos.map(|indice| mapa.falta(indice)), [Some((100, MIB)), Some((MIB, 2 * MIB))]);
        assert_eq!([parou_no_meio, nem_comecou].map(|indice| mapa.falta(indice)), [None, None]);
        assert_eq!(mapa.proximo(), None, "cada trecho é assumido uma vez");
        assert_eq!(cortes(&mapa), [(0, 100), (100, MIB), (MIB, 2 * MIB)]);
    }

    /// Regra I7. Sorteia dividir, receber, escrever, desistir, esperar, assumir, terminar e morrer, e confere a cada
    /// passo que os trechos cobrem o arquivo e que cada byte foi escrito uma vez só.
    #[test]
    fn regra_i7_em_10_mil_sequencias_sorteadas() {
        for semente in 0..10_000 {
            let mut sorteio = Sorteio(semente);
            let mut ate = |teto: u64| sorteio.proximo() % teto;
            let teto = [1, MIB, 40 * MIB][ate(3) as usize];
            let total = 1 + ate(teto);
            let mut mapa = Mapa::em_trechos(total, 1 + ate(16) as usize).unwrap();
            // Por conexão: o trecho dela e os blocos que estão na fila do disco.
            let mut conexoes: Vec<Option<usize>> = vec![None; 1 + ate(16) as usize];
            let mut fila: Vec<(usize, u64, usize)> = Vec::new();
            let mut escritos: Vec<(u64, u64)> = Vec::new();
            let mut passos = 0;

            while !mapa.completo() {
                passos += 1;
                assert!(passos < 10_000, "semente {semente}: não termina");
                let qual = ate(conexoes.len() as u64) as usize;
                match (ate(20), conexoes[qual]) {
                    (0, _) if passos % 7 == 0 => {
                        mapa = Mapa::restaurar(total, &mapa.faixas()).unwrap();
                        conexoes.fill(None);
                        fila.clear();
                    }
                    (1..=6, _) if !fila.is_empty() => {
                        let (indice, posicao, tamanho) = fila.remove(0);
                        mapa.escrito(indice, posicao, tamanho);
                        escritos.push((posicao, posicao + tamanho as u64));
                    }
                    (7, Some(indice)) => {
                        if mapa.desistir(indice) {
                            conexoes[qual] = None;
                        }
                    }
                    (8, Some(indice)) => mapa.marcar(indice, Dono::Esperando),
                    (_, Some(indice)) if mapa.falta(indice).is_some() => {
                        let (posicao, cabem) = mapa.receber(indice, 1 + ate(total / 8 + 1) as usize);
                        fila.push((indice, posicao, cabem));
                        let recebendo = mapa.falta(indice).is_some();
                        mapa.marcar(indice, if recebendo { Dono::Recebendo } else { Dono::Pedindo });
                    }
                    (_, _) => conexoes[qual] = mapa.proximo(),
                }
                assert!(Mapa::restaurar(total, &mapa.faixas()).is_some(), "semente {semente}: buraco ou sobra");
            }
            escritos.sort_unstable();
            let seguidos = escritos.windows(2).all(|par| par[0].1 == par[1].0);
            assert!(seguidos && escritos[0].0 == 0 && escritos.last().unwrap().1 == total, "semente {semente}");
        }
    }
}
