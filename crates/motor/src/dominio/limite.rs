use std::num::NonZeroU64;
use std::time::{Duration, Instant};

/// Quanto de crédito um balde parado junta. Cobre o atraso de quem acorda para receber: sem
/// isso a média fica abaixo do limite.
const FOLGA: Duration = Duration::from_millis(100);

/// Balde de fichas. Quem vai receber reserva antes, com um palpite do tamanho, fica com uma senha e
/// espera a vez dela: dez conexões acordam uma de cada vez, não juntas. Cobrar só depois de receber
/// deixaria cada conexão com um bloco a mais, e com 16 delas isso são megabytes.
#[derive(Debug)]
pub struct Balde {
    taxa: Option<NonZeroU64>,
    /// Bytes reservados desde o começo. Só cresce, para a vez de toda senha chegar.
    cobrado: f64,
    /// Bytes que a taxa já liberou.
    pago: f64,
    visto: Instant,
}

/// A vez de uma reserva: o total cobrado até ela.
#[derive(Debug, Clone, Copy)]
pub struct Senha(f64);

impl Balde {
    /// `taxa` em bytes por segundo. Vazia, não segura ninguém.
    pub fn novo(taxa: Option<NonZeroU64>, agora: Instant) -> Self {
        Self { taxa, cobrado: 0.0, pago: 0.0, visto: agora }
    }

    /// Quem já esperava passa a esperar pela taxa nova.
    pub fn mudar(&mut self, taxa: Option<NonZeroU64>, agora: Instant) {
        self.passar(agora);
        self.taxa = taxa;
        if taxa.is_none() {
            self.pago = self.cobrado;
        }
    }

    pub fn reservar(&mut self, bytes: usize, agora: Instant) -> Senha {
        self.passar(agora);
        self.cobrado += bytes as f64;
        Senha(self.cobrado)
    }

    /// Troca o palpite pelo que chegou. O que sobrou adianta a vez dos próximos.
    pub fn acertar(&mut self, reservados: usize, recebidos: usize, agora: Instant) {
        self.passar(agora);
        self.cobrado += recebidos.saturating_sub(reservados) as f64;
        self.pago += reservados.saturating_sub(recebidos) as f64;
    }

    /// Quanto falta para a vez da senha, com a taxa de agora. `None` se já chegou.
    pub fn falta(&mut self, senha: Senha, agora: Instant) -> Option<Duration> {
        self.passar(agora);
        let taxa = self.taxa?.get() as f64;
        (self.pago < senha.0).then(|| Duration::from_secs_f64((senha.0 - self.pago) / taxa))
    }

    fn passar(&mut self, agora: Instant) {
        let passou = agora.saturating_duration_since(self.visto);
        self.visto = agora;
        self.pago = match self.taxa {
            None => self.cobrado,
            Some(taxa) => {
                let taxa = taxa.get() as f64;
                let teto = self.cobrado + taxa * FOLGA.as_secs_f64();
                // Crédito devolvido pode passar do teto: é tempo que alguém já esperou.
                (self.pago + taxa * passou.as_secs_f64()).min(teto).max(self.pago)
            }
        };
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const SEGUNDO: Duration = Duration::from_secs(1);

    fn com_taxa(taxa: u64) -> (Balde, Instant) {
        let agora = Instant::now();
        (Balde::novo(NonZeroU64::new(taxa), agora), agora)
    }

    #[test]
    fn cada_senha_espera_a_sua_vez() {
        let (mut balde, agora) = com_taxa(1000);

        let senhas = [(); 3].map(|()| balde.reservar(500, agora));

        let esperas = senhas.map(|senha| balde.falta(senha, agora).unwrap().as_millis());
        assert_eq!(esperas, [500, 1000, 1500]);
        assert_eq!(balde.falta(senhas[1], agora + SEGUNDO), None);
        assert!(balde.falta(senhas[2], agora + SEGUNDO).is_some());
    }

    #[test]
    fn acertar_o_palpite_atrasa_ou_adianta_os_proximos_sem_travar_ninguem() {
        let (mut balde, agora) = com_taxa(1000);
        let na_fila = balde.reservar(1000, agora);

        balde.acertar(500, 1500, agora);
        let depois_do_maior = balde.reservar(500, agora);
        assert_eq!(balde.falta(depois_do_maior, agora), Some(5 * SEGUNDO / 2));

        balde.acertar(1000, 0, agora);
        assert_eq!(balde.falta(na_fila, agora), None);
        assert_eq!(balde.falta(depois_do_maior, agora), Some(3 * SEGUNDO / 2));
    }

    #[test]
    fn palpite_dobrado_nao_reduz_a_velocidade() {
        let (mut balde, comeco) = com_taxa(1000);
        let mut agora = comeco;
        for _ in 0..10 {
            let senha = balde.reservar(1000, agora);
            agora += balde.falta(senha, agora).unwrap_or_default();
            balde.acertar(1000, 500, agora);
        }
        let segundos = (agora - comeco).as_secs_f64();
        assert!((5.0..=5.6).contains(&segundos), "5000 bytes a 1000 B/s levaram {segundos} s");
    }

    #[test]
    fn mudar_a_taxa_vale_para_quem_ja_espera() {
        let (mut balde, agora) = com_taxa(10);
        let senha = balde.reservar(1000, agora);
        assert_eq!(balde.falta(senha, agora), Some(100 * SEGUNDO));

        balde.mudar(NonZeroU64::new(1000), agora);
        assert_eq!(balde.falta(senha, agora), Some(SEGUNDO));
        balde.mudar(None, agora);
        assert_eq!(balde.falta(senha, agora), None);
    }

    #[test]
    fn tempo_parado_ou_sem_limite_nao_vira_rajada() {
        let (mut balde, agora) = com_taxa(1000);
        let depois = agora + 3600 * SEGUNDO;
        let senha = balde.reservar(1100, depois);
        assert_eq!(balde.falta(senha, depois), Some(SEGUNDO), "só 100 ms de crédito");

        let (mut balde, agora) = (Balde::novo(None, agora), agora);
        balde.reservar(1_000_000, agora);
        balde.mudar(NonZeroU64::new(1000), agora + SEGUNDO);
        let senha = balde.reservar(1000, agora + SEGUNDO);
        assert_eq!(balde.falta(senha, agora + SEGUNDO), Some(SEGUNDO));
    }
}
