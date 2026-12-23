//! Janela do Puxa. `telas` desenha um `Quadro` e devolve `Pedido`s; `ponte` leva os pedidos ao motor.

pub mod componentes;
pub mod formato;
pub mod icones;
pub mod janela;
pub mod mapa;
pub mod ponte;
pub mod ritmo;
pub mod telas;
pub mod tema;

#[cfg(test)]
#[path = "../tests/comum/exemplos.rs"]
mod exemplos;
