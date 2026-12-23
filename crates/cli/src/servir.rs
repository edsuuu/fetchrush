use std::collections::HashMap;
use std::pin::pin;
use std::process::ExitCode;
use std::time::Duration;

use puxa_motor::dominio::estado::{Download, Situacao};
use puxa_motor::{Erro, Servico};
use tokio::time::sleep;

/// O serviço sem janela: filas e agenda até o Ctrl-C ou, com `ate_concluir`, até acabar o que fazer.
pub async fn servir(servico: &Servico, ate_concluir: bool) -> Result<ExitCode, Erro> {
    let mut sinal = pin!(tokio::signal::ctrl_c());
    let situacoes = |download: Download| (download.id, download.situacao);
    // O que já estava concluído ou com erro não é novidade.
    let mut vistas: HashMap<u64, Situacao> = servico.foto().downloads.into_iter().map(situacoes).collect();
    let mut queixa = String::new();
    let mut falhou = false;
    if !ate_concluir {
        crate::avisar("servindo; Ctrl-C para encerrar");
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
        for (id, situacao) in servico.foto().downloads.into_iter().map(situacoes) {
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
                servico.encerrar().await?;
                // Parar é o jeito normal de sair, a não ser para quem esperava o fim.
                return Ok(if ate_concluir { ExitCode::from(crate::INTERROMPIDO) } else { ExitCode::SUCCESS });
            }
            () = sleep(Duration::from_millis(200)) => {}
        }
    }
    servico.encerrar().await?;
    Ok(if falhou { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
