//! Horário de uma fila: quando ela liga e desliga. A hora entra como parâmetro.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agenda {
    pub inicio: NaiveTime,
    /// Sem parada, a agenda só liga.
    pub parada: Option<NaiveTime>,
    /// Sem data, repete todo dia.
    pub dia: Option<NaiveDate>,
}

impl Agenda {
    /// A janela em curso, identificada pelo instante em que abriu.
    pub fn janela(&self, agora: NaiveDateTime) -> Option<NaiveDateTime> {
        // A de ontem pode atravessar a meia-noite.
        let dias = [Some(agora.date()), agora.date().pred_opt()];
        let permitidos = dias.into_iter().flatten().filter(|dia| self.dia.is_none_or(|unico| unico == *dia));
        permitidos.map(|dia| dia.and_time(self.inicio)).find(|&abriu| abriu <= agora && agora < self.fecha(abriu))
    }

    /// `Some(true)` liga a fila, `Some(false)` desliga e `None` deixa como a pessoa pôs. `vista` é a
    /// janela da conferência anterior, e não existe na primeira. Só a mudança de janela age, para
    /// não desfazer a cada instante o que a pessoa ligou ou parou à mão.
    pub fn decidir(&self, vista: Option<Option<NaiveDateTime>>, agora: NaiveDateTime) -> Option<bool> {
        let janela = self.janela(agora);
        if vista == Some(janela) {
            return None;
        }
        match janela {
            Some(_) => Some(true),
            None => self.parada.map(|_| false),
        }
    }

    /// Uma agenda de data única cuja janela já passou.
    pub fn acabou(&self, agora: NaiveDateTime) -> bool {
        self.dia.is_some_and(|dia| agora >= self.fecha(dia.and_time(self.inicio)))
    }

    /// Sem parada, a janela vai até o fim do dia em que abriu.
    fn fecha(&self, abriu: NaiveDateTime) -> NaiveDateTime {
        let dia = abriu.date();
        let seguinte = dia.succ_opt().unwrap_or(dia);
        match self.parada {
            Some(parada) if parada > self.inicio => dia.and_time(parada),
            Some(parada) => seguinte.and_time(parada),
            None => seguinte.and_time(NaiveTime::MIN),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn em(dia: u32, hora: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, dia).unwrap().and_hms_opt(hora, 0, 0).unwrap()
    }

    fn agenda(inicio: u32, parada: Option<u32>, dia: Option<u32>) -> Agenda {
        let as_horas = |hora| NaiveTime::from_hms_opt(hora, 0, 0).unwrap();
        let dia = dia.map(|dia| em(dia, 0).date());
        Agenda { inicio: as_horas(inicio), parada: parada.map(as_horas), dia }
    }

    /// O que a agenda manda em cada instante, lembrando a janela do anterior.
    fn ao_longo(agenda: Agenda, instantes: &[NaiveDateTime]) -> Vec<Option<bool>> {
        let mut vista = None;
        let decidir = |&agora| {
            let ordem = agenda.decidir(vista, agora);
            vista = Some(agenda.janela(agora));
            ordem
        };
        instantes.iter().map(decidir).collect()
    }

    #[test]
    fn so_age_quando_a_janela_muda() {
        let diaria = agenda(3, Some(6), None);

        let ordens = ao_longo(diaria, &[em(1, 2), em(1, 3), em(1, 4), em(1, 6), em(1, 7), em(2, 3)]);

        assert_eq!(ordens, [Some(false), Some(true), None, Some(false), None, Some(true)]);
    }

    #[test]
    fn janela_que_atravessa_a_meia_noite_e_uma_so() {
        let noturna = agenda(22, Some(6), None);

        let ordens = ao_longo(noturna, &[em(1, 23), em(2, 1), em(2, 6), em(2, 22)]);

        assert_eq!(ordens, [Some(true), None, Some(false), Some(true)]);
    }

    #[test]
    fn sem_parada_liga_e_nunca_desliga() {
        let so_inicio = agenda(3, None, None);

        let ordens = ao_longo(so_inicio, &[em(1, 2), em(1, 3), em(2, 1), em(2, 3)]);

        assert_eq!(ordens, [None, Some(true), None, Some(true)]);
    }

    #[test]
    fn data_unica_vale_naquele_dia_e_acaba() {
        let unica = agenda(22, Some(2), Some(5));

        let ordens = ao_longo(unica, &[em(4, 23), em(5, 22), em(6, 1), em(6, 2), em(6, 22)]);

        assert_eq!(ordens, [Some(false), Some(true), None, Some(false), None]);
        assert!(!unica.acabou(em(6, 1)) && unica.acabou(em(6, 2)));
        assert!(!agenda(3, Some(6), None).acabou(em(30, 23)));
    }
}
