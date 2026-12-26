use std::num::NonZeroU64;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::time::sleep;

use crate::domain::limit::{Bucket, Ticket};
use crate::lock;

/// De quanto em quanto tempo quem espera confere se algo mudou.
pub(crate) const CHECK: Duration = Duration::from_millis(250);

/// Limite de velocidade que pode mudar com o download andando. O mesmo pode valer para vários
/// downloads. O padrão é sem limite.
#[derive(Debug)]
pub struct Limit(Mutex<Bucket>);

impl Default for Limit {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Limit {
    /// Em bytes por segundo.
    pub fn new(rate: Option<NonZeroU64>) -> Self {
        Self(Mutex::new(Bucket::new(rate, Instant::now())))
    }

    pub fn change(&self, rate: Option<NonZeroU64>) {
        lock(&self.0).change(rate, Instant::now());
    }

    /// Espera a vez de receber mais estes bytes.
    pub(crate) async fn reserve(&self, bytes: usize) -> Reservation<'_> {
        let ticket = lock(&self.0).reserve(bytes, Instant::now());
        // Antes da espera: a conexão pode ser cancelada no meio dela.
        let reservation = Reservation { limit: self, ticket, received: 0 };
        loop {
            let missing = lock(&self.0).missing(ticket, Instant::now());
            let Some(missing) = missing else { return reservation };
            sleep(missing.min(CHECK)).await;
        }
    }
}

/// Bytes já cobrados do limite. Ao sair de cena devolve os que não chegaram, também quando a
/// conexão é cancelada: o limite pode ser de outros downloads, que esperariam por eles.
pub(crate) struct Reservation<'a> {
    limit: &'a Limit,
    ticket: Ticket,
    pub received: usize,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        lock(&self.limit.0).settle(self.ticket, self.received, Instant::now());
    }
}
