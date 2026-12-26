//! Motor de downloads do Fetchrush: baixa em trechos, retoma o que caiu e nunca entrega arquivo
//! misturado ou pela metade. As regras I1 a I10 estão em `docs/architecture.md`.

pub mod api;
pub mod domain;
mod download;
pub mod journal;
mod limit;
mod probe;
mod segment;
pub mod service;
mod writer;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
pub use domain::segments::Span;
pub use domain::state::{Category, Error, Timings, Warning, readable_reason};
pub use download::{CONNECTIONS, Completed, Control, Request, Snapshot, download};
pub use limit::Limit;
pub use probe::address_refused;
pub use reqwest::Url;
pub use service::{NewDownload, Service};

/// `FETCHRUSH_DIR`, ou a pasta de dados do sistema para o Fetchrush. `None` se o sistema não diz qual é.
pub fn data_folder() -> Option<PathBuf> {
    let chosen = std::env::var_os("FETCHRUSH_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    chosen.or_else(|| Some(directories::ProjectDirs::from("", "", "fetchrush")?.data_dir().to_owned()))
}

/// Nenhuma mudança sob estas travas para no meio, então o valor segue bom depois de um pânico.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
