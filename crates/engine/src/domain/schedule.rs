//! Horário de uma fila: quando ela liga e desliga. A hora entra como parâmetro.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub start: NaiveTime,
    /// Sem parada, a agenda só liga.
    pub stop: Option<NaiveTime>,
    /// Sem data, repete todo dia.
    pub day: Option<NaiveDate>,
}

impl Schedule {
    /// A janela em curso, identificada pelo instante em que abriu.
    pub fn window(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        // A de ontem pode atravessar a meia-noite.
        let days = [Some(now.date()), now.date().pred_opt()];
        let allowed = days.into_iter().flatten().filter(|day| self.day.is_none_or(|only| only == *day));
        allowed.map(|day| day.and_time(self.start)).find(|&opened| opened <= now && now < self.closes(opened))
    }

    /// `Some(true)` liga a fila, `Some(false)` desliga e `None` deixa como a pessoa pôs. `previous` é a
    /// janela da conferência anterior, e não existe na primeira. Só a mudança de janela age, para
    /// não desfazer a cada instante o que a pessoa ligou ou parou à mão.
    pub fn decide(&self, previous: Option<Option<NaiveDateTime>>, now: NaiveDateTime) -> Option<bool> {
        let window = self.window(now);
        if previous == Some(window) {
            return None;
        }
        match window {
            Some(_) => Some(true),
            None => self.stop.map(|_| false),
        }
    }

    /// Uma agenda de data única cuja janela já passou.
    pub fn is_over(&self, now: NaiveDateTime) -> bool {
        self.day.is_some_and(|day| now >= self.closes(day.and_time(self.start)))
    }

    /// Sem parada, a janela vai até o fim do dia em que abriu.
    fn closes(&self, opened: NaiveDateTime) -> NaiveDateTime {
        let day = opened.date();
        let following = day.succ_opt().unwrap_or(day);
        match self.stop {
            Some(stop) if stop > self.start => day.and_time(stop),
            Some(stop) => following.and_time(stop),
            None => following.and_time(NaiveTime::MIN),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap().and_hms_opt(hour, 0, 0).unwrap()
    }

    fn schedule(start: u32, stop: Option<u32>, day: Option<u32>) -> Schedule {
        let at_hour = |hour| NaiveTime::from_hms_opt(hour, 0, 0).unwrap();
        let day = day.map(|day| at(day, 0).date());
        Schedule { start: at_hour(start), stop: stop.map(at_hour), day }
    }

    /// O que a agenda manda em cada instante, lembrando a janela do anterior.
    fn over_time(schedule: Schedule, instants: &[NaiveDateTime]) -> Vec<Option<bool>> {
        let mut view = None;
        let decide = |&now| {
            let sorting = schedule.decide(view, now);
            view = Some(schedule.window(now));
            sorting
        };
        instants.iter().map(decide).collect()
    }

    #[test]
    fn only_acts_when_the_window_changes() {
        let daily = schedule(3, Some(6), None);

        let decisions = over_time(daily, &[at(1, 2), at(1, 3), at(1, 4), at(1, 6), at(1, 7), at(2, 3)]);

        assert_eq!(decisions, [Some(false), Some(true), None, Some(false), None, Some(true)]);
    }

    #[test]
    fn window_across_midnight_is_a_single_one() {
        let night = schedule(22, Some(6), None);

        let decisions = over_time(night, &[at(1, 23), at(2, 1), at(2, 6), at(2, 22)]);

        assert_eq!(decisions, [Some(true), None, Some(false), Some(true)]);
    }

    #[test]
    fn without_a_stop_starts_and_never_stops() {
        let only_start = schedule(3, None, None);

        let decisions = over_time(only_start, &[at(1, 2), at(1, 3), at(2, 1), at(2, 3)]);

        assert_eq!(decisions, [None, Some(true), None, Some(true)]);
    }

    #[test]
    fn single_date_applies_that_day_and_ends() {
        let only = schedule(22, Some(2), Some(5));

        let decisions = over_time(only, &[at(4, 23), at(5, 22), at(6, 1), at(6, 2), at(6, 22)]);

        assert_eq!(decisions, [Some(false), Some(true), None, Some(false), None]);
        assert!(!only.is_over(at(6, 1)) && only.is_over(at(6, 2)));
        assert!(!schedule(3, Some(6), None).is_over(at(30, 23)));
    }
}
