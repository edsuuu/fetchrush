use std::num::NonZeroU64;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::time::sleep;

use crate::dominio::limite::{Balde, Senha};
use crate::travar;

/// De quanto em quanto tempo quem espera confere se algo mudou.
pub(crate) const CONFERIR: Duration = Duration::from_millis(250);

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

    /// Espera a vez de receber mais estes bytes.
    pub(crate) async fn reservar(&self, bytes: usize) -> Reserva<'_> {
        let senha = travar(&self.0).reservar(bytes, Instant::now());
        // Antes da espera: a conexão pode ser cancelada no meio dela.
        let reserva = Reserva { limite: self, senha, recebidos: 0 };
        loop {
            let falta = travar(&self.0).falta(senha, Instant::now());
            let Some(falta) = falta else { return reserva };
            sleep(falta.min(CONFERIR)).await;
        }
    }
}

/// Bytes já cobrados do limite. Ao sair de cena devolve os que não chegaram, também quando a
/// conexão é cancelada: o limite pode ser de outros downloads, que esperariam por eles.
pub(crate) struct Reserva<'a> {
    limite: &'a Limite,
    senha: Senha,
    pub recebidos: usize,
}

impl Drop for Reserva<'_> {
    fn drop(&mut self) {
        travar(&self.limite.0).acertar(self.senha, self.recebidos, Instant::now());
    }
}
