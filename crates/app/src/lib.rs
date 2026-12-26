//! Janela do Fetchrush. `screens` desenha um `Board` e devolve `Request`s; `bridge` leva os pedidos ao motor.

pub mod bridge;
pub mod components;
pub mod format;
pub mod icons;
pub mod map;
pub mod pace;
pub mod screens;
pub mod theme;
pub mod window;

#[cfg(test)]
#[path = "../tests/common/samples.rs"]
mod samples;
