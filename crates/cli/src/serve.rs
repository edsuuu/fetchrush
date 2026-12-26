use std::collections::HashMap;
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use fetchrush_engine::api::Api;
use fetchrush_engine::domain::state::{Download, Status};
use fetchrush_engine::{Error, Service, data_folder, readable_reason};
use tokio::time::sleep;

/// O serviço sem janela: filas, agenda e API até o Ctrl-C ou, com `until_done`, até acabar o que
/// fazer. Sem porta, sem API.
pub async fn serve(service: Arc<Service>, port: Option<u16>, until_done: bool) -> Result<ExitCode, Error> {
    let mut signal = pin!(tokio::signal::ctrl_c());
    let statuses = |download: Download| (download.id, download.status);
    // O que já estava concluído ou com erro não é novidade.
    let mut seen_statuses: HashMap<u64, Status> = service.snapshot().downloads.into_iter().map(statuses).collect();
    let mut failures: HashMap<u64, String> = HashMap::new();
    let mut complaint = String::new();
    let mut failed = false;
    let api = match port {
        Some(port) => open_api(&service, port).await,
        None => None,
    };
    if !until_done {
        crate::warn(&greeting(api.as_ref()));
    }
    loop {
        match service.step() {
            Ok(()) => complaint.clear(),
            // O passo seguinte tenta de novo: dizer uma vez basta.
            Err(error) if error.to_string() != complaint => {
                complaint = error.to_string();
                failed = true;
                crate::warn(&format!("erro: {complaint}"));
            }
            Err(_) => {}
        }
        let downloads = service.snapshot().downloads;
        for download in &downloads {
            match download.transient_failure() {
                // Uma vez por queda, e não a cada volta.
                Some(failure) if failures.insert(download.id, failure.to_owned()).is_none() => {
                    crate::warn(&format!("aviso: download {}: {failure}; tentando de novo sozinho", download.id));
                }
                Some(_) => {}
                None => drop(failures.remove(&download.id)),
            }
        }
        for (id, status) in downloads.into_iter().map(statuses) {
            if seen_statuses.insert(id, status.clone()).as_ref() == Some(&status) {
                continue;
            }
            match status {
                Status::Completed { path } => {
                    crate::write(&format!("download {id} concluído: {}", path.display()));
                }
                Status::Error { reason } => {
                    failed = true;
                    crate::warn(&format!("erro: download {id}: {reason}"));
                }
                _ => {}
            }
        }
        if until_done && !service.has_work() {
            break;
        }
        tokio::select! {
            _ = &mut signal => {
                // Antes: ninguém recebe um "sim" de quem está saindo.
                drop(api);
                service.shut_down().await?;
                // Parar é o jeito normal de sair, a não ser para quem esperava o fim.
                return Ok(if until_done { ExitCode::from(crate::INTERRUPTED) } else { ExitCode::SUCCESS });
            }
            () = sleep(Duration::from_millis(200)) => {}
        }
    }
    drop(api);
    service.shut_down().await?;
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Porta ocupada não impede as filas de andar.
async fn open_api(service: &Arc<Service>, port: u16) -> Option<Api> {
    match Api::open(Arc::clone(service), port).await {
        Ok(api) => Some(api),
        Err(error) => {
            let reason = readable_reason(&error.to_string());
            crate::warn(&format!("aviso: a porta {port} não abriu ({reason}); servindo sem a API"));
            None
        }
    }
}

/// O token não aparece: só o arquivo onde ele está.
fn greeting(api: Option<&Api>) -> String {
    let Some(api) = api else { return "servindo; Ctrl-C para encerrar".to_owned() };
    let token = data_folder().unwrap_or_default().join("api.token");
    format!("servindo; API em 127.0.0.1:{}, token em {}; Ctrl-C para encerrar", api.port(), token.display())
}
