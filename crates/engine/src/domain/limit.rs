use std::num::NonZeroU64;
use std::time::{Duration, Instant};

/// Quanto de crédito um balde parado junta. Cobre o atraso de quem acorda para receber: sem
/// isso a média fica abaixo do limite.
const SLACK: Duration = Duration::from_millis(100);

/// Balde de fichas. Quem vai receber reserva antes, com um palpite do tamanho, fica com uma senha e
/// espera a vez dela: dez conexões acordam uma de cada vez, não juntas. Cobrar só depois de receber
/// deixaria cada conexão com um bloco a mais, e com 16 delas isso são megabytes.
#[derive(Debug)]
pub struct Bucket {
    rate: Option<NonZeroU64>,
    /// Bytes reservados desde o começo. Só cresce, para a vez de toda senha chegar.
    charged: f64,
    /// Bytes que a taxa já liberou.
    paid: f64,
    /// Reservas de quem saiu da fila antes da vez.
    abandoned: Vec<Ticket>,
    seen: Instant,
}

/// A vez de uma reserva: ela ocupa os últimos `bytes` do total cobrado `until` ela.
#[derive(Debug, Clone, Copy)]
pub struct Ticket {
    until: f64,
    bytes: f64,
}

impl Bucket {
    /// `rate` em bytes por segundo. Vazia, não segura ninguém.
    pub fn new(rate: Option<NonZeroU64>, now: Instant) -> Self {
        Self { rate, charged: 0.0, paid: 0.0, abandoned: Vec::new(), seen: now }
    }

    /// Quem já esperava passa a esperar pela taxa nova.
    pub fn change(&mut self, rate: Option<NonZeroU64>, now: Instant) {
        self.advance(now);
        self.rate = rate;
        self.advance(now);
    }

    pub fn reserve(&mut self, bytes: usize, now: Instant) -> Ticket {
        self.advance(now);
        let bytes = bytes as f64;
        self.charged += bytes;
        Ticket { until: self.charged, bytes }
    }

    /// Troca o palpite pelo que chegou. O que sobrou adianta a vez dos próximos. Quem desiste antes da
    /// vez só adianta quem está atrás: dar o crédito a todos soltaria de uma vez quem está na frente.
    pub fn settle(&mut self, ticket: Ticket, received: usize, now: Instant) {
        self.advance(now);
        if self.paid < ticket.until {
            self.abandoned.push(ticket);
            return;
        }
        let received = received as f64;
        self.charged += (received - ticket.bytes).max(0.0);
        self.paid += (ticket.bytes - received).max(0.0);
    }

    /// Quanto falta para a vez da senha, com a taxa de agora. `None` se já chegou.
    pub fn missing(&mut self, ticket: Ticket, now: Instant) -> Option<Duration> {
        self.advance(now);
        let rate = self.rate?.get() as f64;
        let abandoned =
            self.abandoned.iter().filter(|slot| slot.until < ticket.until).map(|ticket| ticket.bytes).sum::<f64>();
        (self.paid < ticket.until)
            .then(|| Duration::from_secs_f64((ticket.until - abandoned - self.paid).max(0.0) / rate))
    }

    fn advance(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.seen);
        self.seen = now;
        let Some(rate) = self.rate else {
            self.paid = self.charged;
            self.abandoned.clear();
            return;
        };
        let rate = rate.get() as f64;
        let abandoned = self.abandoned.iter().map(|ticket| ticket.bytes).sum::<f64>();
        let cap = self.charged - abandoned + rate * SLACK.as_secs_f64();
        // Crédito devolvido pode passar do teto: é tempo que alguém já esperou.
        self.paid = (self.paid + rate * elapsed.as_secs_f64()).min(cap).max(self.paid);
        // A vez de quem desistiu não gasta tempo.
        while let Some(index) = self.abandoned.iter().position(|slot| slot.until - slot.bytes <= self.paid) {
            self.paid += self.abandoned.swap_remove(index).bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn with_rate(rate: u64) -> (Bucket, Instant) {
        let now = Instant::now();
        (Bucket::new(NonZeroU64::new(rate), now), now)
    }

    #[test]
    fn each_ticket_waits_for_its_turn() {
        let (mut bucket, now) = with_rate(1000);

        let tickets = [(); 3].map(|()| bucket.reserve(500, now));

        let waits = tickets.map(|ticket| bucket.missing(ticket, now).unwrap().as_millis());
        assert_eq!(waits, [500, 1000, 1500]);
        assert_eq!(bucket.missing(tickets[1], now + SECOND), None);
        assert!(bucket.missing(tickets[2], now + SECOND).is_some());
    }

    #[test]
    fn settling_the_guess_delays_or_advances_the_next_without_blocking_anyone() {
        let (mut bucket, now) = with_rate(1000);
        let [largest, smallest, queued] = [500, 1000, 1000].map(|bytes| bucket.reserve(bytes, now));
        let now = now + 3 * SECOND / 2;

        bucket.settle(largest, 1500, now);
        let after_the_largest = bucket.reserve(500, now);
        assert_eq!(bucket.missing(queued, now), Some(SECOND));
        assert_eq!(bucket.missing(after_the_largest, now), Some(5 * SECOND / 2));

        bucket.settle(smallest, 0, now);
        assert_eq!(bucket.missing(queued, now), None);
        assert_eq!(bucket.missing(after_the_largest, now), Some(3 * SECOND / 2));
    }

    #[test]
    fn giving_up_in_line_only_advances_those_behind() {
        let (mut bucket, now) = with_rate(1000);
        let [foreground, gives_up, behind, also_gives_up] = [(); 4].map(|()| bucket.reserve(1000, now));

        bucket.settle(gives_up, 0, now);
        bucket.settle(also_gives_up, 0, now);

        assert_eq!(bucket.missing(foreground, now), Some(SECOND));
        assert_eq!(bucket.missing(behind, now), Some(2 * SECOND));
        assert_eq!(bucket.missing(foreground, now + SECOND), None);
        assert_eq!(bucket.missing(behind, now + SECOND), Some(SECOND));
        assert_eq!(bucket.missing(behind, now + 2 * SECOND), None);
        let after = now + 3600 * SECOND;
        let new = bucket.reserve(1100, after);
        assert_eq!(bucket.missing(new, after), Some(SECOND), "desistência não vira rajada");
    }

    #[test]
    fn doubled_guess_does_not_reduce_the_speed() {
        let (mut bucket, began) = with_rate(1000);
        let mut now = began;
        for _ in 0..10 {
            let ticket = bucket.reserve(1000, now);
            now += bucket.missing(ticket, now).unwrap_or_default();
            bucket.settle(ticket, 500, now);
        }
        let seconds = (now - began).as_secs_f64();
        assert!((5.0..=5.6).contains(&seconds), "5000 bytes a 1000 B/s levaram {seconds} s");
    }

    #[test]
    fn changing_the_rate_applies_to_who_already_waits() {
        let (mut bucket, now) = with_rate(10);
        let ticket = bucket.reserve(1000, now);
        assert_eq!(bucket.missing(ticket, now), Some(100 * SECOND));

        bucket.change(NonZeroU64::new(1000), now);
        assert_eq!(bucket.missing(ticket, now), Some(SECOND));
        bucket.change(None, now);
        assert_eq!(bucket.missing(ticket, now), None);
    }

    #[test]
    fn idle_or_unlimited_time_does_not_become_a_burst() {
        let (mut bucket, now) = with_rate(1000);
        let after = now + 3600 * SECOND;
        let ticket = bucket.reserve(1100, after);
        assert_eq!(bucket.missing(ticket, after), Some(SECOND), "só 100 ms de crédito");

        let (mut bucket, now) = (Bucket::new(None, now), now);
        bucket.reserve(1_000_000, now);
        bucket.change(NonZeroU64::new(1000), now + SECOND);
        let ticket = bucket.reserve(1000, now + SECOND);
        assert_eq!(bucket.missing(ticket, now + SECOND), Some(SECOND));
    }
}
