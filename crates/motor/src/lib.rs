//! Motor de downloads do Puxa: baixa em trechos, retoma o que caiu e nunca entrega arquivo
//! misturado ou pela metade. As regras I1 a I10 estão em `docs/arquitetura.md`.

pub mod api;
pub mod diario;
pub mod dominio;
mod download;
mod escritor;
mod limite;
pub mod servico;
mod sonda;
mod trecho;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
pub use dominio::estado::{Aviso, Categoria, Erro, Tempos};
pub use dominio::trechos::Faixa;
pub use download::{CONEXOES, Concluido, Controle, Foto, Pedido, baixar};
pub use limite::Limite;
pub use reqwest::Url;
pub use servico::{Novo, Servico};
pub use sonda::endereco_recusado;

/// `PUXA_DIR`, ou a pasta de dados do sistema para o Puxa. `None` se o sistema não diz qual é.
pub fn pasta_de_dados() -> Option<PathBuf> {
    let escolhida = std::env::var_os("PUXA_DIR").filter(|pasta| !pasta.is_empty()).map(PathBuf::from);
    escolhida.or_else(|| Some(directories::ProjectDirs::from("", "", "puxa")?.data_dir().to_owned()))
}

/// Nenhuma mudança sob estas travas para no meio, então o valor segue bom depois de um pânico.
pub(crate) fn travar<T>(trava: &Mutex<T>) -> MutexGuard<'_, T> {
    trava.lock().unwrap_or_else(PoisonError::into_inner)
}
