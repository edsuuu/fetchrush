use std::collections::HashMap;
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use puxa_motor::api::Api;
use puxa_motor::dominio::estado::{Download, Situacao};
use puxa_motor::{Erro, Servico, pasta_de_dados};
use tokio::time::sleep;

/// O serviço sem janela: filas, agenda e API até o Ctrl-C ou, com `ate_concluir`, até acabar o que
/// fazer. Sem porta, sem API.
pub async fn servir(servico: Arc<Servico>, porta: Option<u16>, ate_concluir: bool) -> Result<ExitCode, Erro> {
    let mut sinal = pin!(tokio::signal::ctrl_c());
    let situacoes = |download: Download| (download.id, download.situacao);
    // O que já estava concluído ou com erro não é novidade.
    let mut vistas: HashMap<u64, Situacao> = servico.foto().downloads.into_iter().map(situacoes).collect();
    let mut falhas: HashMap<u64, String> = HashMap::new();
    let mut queixa = String::new();
    let mut falhou = false;
    let api = match porta {
        Some(porta) => abrir_api(&servico, porta).await,
        None => None,
    };
    if !ate_concluir {
        crate::avisar(&apresentacao(api.as_ref()));
    }
    loop {
        match servico.passo() {
            Ok(()) => queixa.clear(),
            // O passo seguinte tenta de novo: dizer uma vez basta.
            Err(erro) if erro.to_string() != queixa => {
                queixa = erro.to_string();
                falhou = true;
                crate::avisar(&format!("erro: {queixa}"));
            }
            Err(_) => {}
        }
        let downloads = servico.foto().downloads;
        for download in &downloads {
            match download.falha_passageira() {
                // Uma vez por queda, e não a cada volta.
                Some(falha) if falhas.insert(download.id, falha.to_owned()).is_none() => {
                    crate::avisar(&format!("aviso: download {}: {falha}; tentando de novo sozinho", download.id));
                }
                Some(_) => {}
                None => drop(falhas.remove(&download.id)),
            }
        }
        for (id, situacao) in downloads.into_iter().map(situacoes) {
            if vistas.insert(id, situacao.clone()).as_ref() == Some(&situacao) {
                continue;
            }
            match situacao {
                Situacao::Concluido { caminho } => {
                    crate::escrever(&format!("download {id} concluído: {}", caminho.display()));
                }
                Situacao::Erro { motivo } => {
                    falhou = true;
                    crate::avisar(&format!("erro: download {id}: {motivo}"));
                }
                _ => {}
            }
        }
        if ate_concluir && !servico.tem_trabalho() {
            break;
        }
        tokio::select! {
            _ = &mut sinal => {
                // Antes: ninguém recebe um "sim" de quem está saindo.
                drop(api);
                servico.encerrar().await?;
                // Parar é o jeito normal de sair, a não ser para quem esperava o fim.
                return Ok(if ate_concluir { ExitCode::from(crate::INTERROMPIDO) } else { ExitCode::SUCCESS });
            }
            () = sleep(Duration::from_millis(200)) => {}
        }
    }
    drop(api);
    servico.encerrar().await?;
    Ok(if falhou { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Porta ocupada não impede as filas de andar.
async fn abrir_api(servico: &Arc<Servico>, porta: u16) -> Option<Api> {
    match Api::abrir(Arc::clone(servico), porta).await {
        Ok(api) => Some(api),
        Err(erro) => {
            crate::avisar(&format!("aviso: a porta {porta} não abriu ({erro}); servindo sem a API"));
            None
        }
    }
}

/// O token não aparece: só o arquivo onde ele está.
fn apresentacao(api: Option<&Api>) -> String {
    let Some(api) = api else { return "servindo; Ctrl-C para encerrar".to_owned() };
    let token = pasta_de_dados().unwrap_or_default().join("api.token");
    format!("servindo; API em 127.0.0.1:{}, token em {}; Ctrl-C para encerrar", api.porta(), token.display())
}
