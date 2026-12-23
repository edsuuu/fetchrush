use std::num::NonZeroU64;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::time::sleep;

use crate::dominio::limite::Balde;
use crate::travar;

/// De quanto em quanto tempo quem espera confere se o limite mudou.
const CONFERIR: Duration = Duration::from_millis(250);

/// Limite de velocidade que pode mudar com o download andando. O mesmo pode valer para vários
/// downloads. O padrão é sem limite.
#[derive(Debug)]
pub struct Limite(Mutex<Balde>);

impl Default for Limite {
    fn default() -> Self {
        Self::novo(None)
    }
}

impl Limite {
    /// Em bytes por segundo.
    pub fn novo(taxa: Option<NonZeroU64>) -> Self {
        Self(Mutex::new(Balde::novo(taxa, Instant::now())))
    }

    pub fn mudar(&self, taxa: Option<NonZeroU64>) {
        travar(&self.0).mudar(taxa, Instant::now());
    }

    pub(crate) fn acertar(&self, reservados: usize, recebidos: usize) {
        travar(&self.0).acertar(reservados, recebidos, Instant::now());
    }

    pub(crate) async fn reservar(&self, bytes: usize) {
        let senha = travar(&self.0).reservar(bytes, Instant::now());
        loop {
            let falta = travar(&self.0).falta(senha, Instant::now());
            let Some(falta) = falta else { return };
            sleep(falta.min(CONFERIR)).await;
        }
    }
}
