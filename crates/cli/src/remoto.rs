//! `adicionar` e `lista` quando outra instância segura a pasta de dados: pela API dela.

use std::io;
use std::path::{Path, PathBuf, absolute};
use std::process::ExitCode;
use std::time::Duration;

use puxa_motor::dominio::estado::Download;
use puxa_motor::{Erro, Url, api};
use reqwest::{Client, Method, StatusCode, redirect};
use serde_json::{Value, json};

/// API que não responde nisto não conta: ninguém espera para sempre.
const PRAZO: Duration = Duration::from_secs(2);

pub async fn adicionar(dados: &Path, urls: &[Url], fila: &str, pasta: Option<PathBuf>) -> Result<ExitCode, Erro> {
    // O caminho relativo vale a partir de quem pediu, não da pasta de quem vai baixar.
    let pasta = pasta.map(absolute).transpose()?;
    let pasta = pasta.map(|pasta| pasta.into_os_string().into_string());
    let pasta = pasta.transpose().map_err(|_| Erro::Recusado("o nome da pasta não é texto válido".to_owned()))?;
    let enderecos: Vec<&str> = urls.iter().map(Url::as_str).collect();
    let corpo = json!({ "urls": enderecos, "fila": fila, "pasta": pasta });
    let resposta = pedir(dados, Method::POST, Some(corpo)).await?;
    let ids: Vec<u64> = serde_json::from_value(resposta["ids"].clone()).map_err(io::Error::from)?;
    for (id, url) in ids.into_iter().zip(urls) {
        crate::escrever(&format!("{id}  {url}"));
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn lista(dados: &Path, em_json: bool) -> Result<ExitCode, Erro> {
    let resposta = pedir(dados, Method::GET, None).await?;
    let downloads: Vec<Download> = serde_json::from_value(resposta).map_err(io::Error::from)?;
    crate::mostrar_lista(&downloads, em_json)
}

/// `Erro::Ocupado` quando não há API que responda por esta pasta: a pasta só está ocupada.
async fn pedir(dados: &Path, metodo: Method, corpo: Option<Value>) -> Result<Value, Erro> {
    let (porta, token) = api::acesso(dados).ok_or(Erro::Ocupado)?;
    // O token não passa por proxy nem segue para outro endereço.
    let cliente = Client::builder().no_proxy().redirect(redirect::Policy::none()).timeout(PRAZO).build();
    let cliente = cliente.map_err(|erro| Erro::Rede(erro.to_string()))?;
    let pedido = cliente.request(metodo, format!("http://127.0.0.1:{porta}/v1/downloads")).bearer_auth(token);
    let pedido = match corpo {
        Some(corpo) => pedido.json(&corpo),
        None => pedido,
    };
    let resposta = pedido.send().await.map_err(|_| Erro::Ocupado)?;
    let status = resposta.status();
    // Token recusado: quem está na porta não é a instância desta pasta.
    if [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status) {
        return Err(Erro::Ocupado);
    }
    let corpo: Value = resposta.json().await.map_err(|_| Erro::Ocupado)?;
    if status.is_success() {
        return Ok(corpo);
    }
    Err(corpo["erro"].as_str().map_or(Erro::Ocupado, |motivo| Erro::Recusado(motivo.to_owned())))
}
