//! `add`, `list` e `remove` quando outra instância segura a pasta de dados: pela API dela.

use std::io;
use std::path::{Path, PathBuf, absolute};
use std::process::ExitCode;
use std::time::Duration;

use fetchrush_engine::domain::state::Download;
use fetchrush_engine::{Error, Url, api};
use reqwest::{Client, Method, StatusCode, redirect};
use serde_json::{Value, json};

/// API que não responde nisto não conta: ninguém espera para sempre.
const DEADLINE: Duration = Duration::from_secs(2);

pub async fn add(data: &Path, urls: &[Url], queue: &str, folder: Option<PathBuf>) -> Result<ExitCode, Error> {
    // O caminho relativo vale a partir de quem pediu, não da pasta de quem vai baixar.
    let folder = folder.map(absolute).transpose()?;
    let folder = folder.map(|folder| folder.into_os_string().into_string());
    let folder = folder.transpose().map_err(|_| Error::Refused("o nome da pasta não é texto válido".to_owned()))?;
    let addresses: Vec<&str> = urls.iter().map(Url::as_str).collect();
    let body = json!({ "urls": addresses, "queue": queue, "folder": folder });
    let response = ask(data, Method::POST, "/v1/downloads", Some(body)).await?;
    let ids: Vec<u64> = serde_json::from_value(response["ids"].clone()).map_err(io::Error::from)?;
    for (id, url) in ids.into_iter().zip(urls) {
        crate::write(&format!("{id}  {url}"));
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn list(data: &Path, as_json: bool) -> Result<ExitCode, Error> {
    let response = ask(data, Method::GET, "/v1/downloads", None).await?;
    let downloads: Vec<Download> = serde_json::from_value(response).map_err(io::Error::from)?;
    crate::show_list(&downloads, as_json)
}

pub async fn remove(data: &Path, id: u64, delete_partial: bool) -> Result<ExitCode, Error> {
    let option = if delete_partial { "?delete_partial=true" } else { "" };
    ask(data, Method::DELETE, &format!("/v1/downloads/{id}{option}"), None).await?;
    Ok(ExitCode::SUCCESS)
}

/// `Error::Busy` quando não há API que responda por esta pasta: a pasta só está ocupada.
async fn ask(data: &Path, method: Method, path: &str, body: Option<Value>) -> Result<Value, Error> {
    let (port, token) = api::access(data).ok_or(Error::Busy)?;
    // O token não passa por proxy nem segue para outro endereço.
    let client = Client::builder().no_proxy().redirect(redirect::Policy::none()).timeout(DEADLINE).build();
    let client = client.map_err(|error| Error::Network(error.to_string()))?;
    let request = client.request(method, format!("http://127.0.0.1:{port}{path}")).bearer_auth(token);
    let request = match body {
        Some(body) => request.json(&body),
        None => request,
    };
    let response = request.send().await.map_err(|_| Error::Busy)?;
    let status = response.status();
    // Token recusado: quem está na porta não é a instância desta pasta.
    if [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status) {
        return Err(Error::Busy);
    }
    let body: Value = response.json().await.map_err(|_| Error::Busy)?;
    if status.is_success() {
        return Ok(body);
    }
    Err(body["error"].as_str().map_or(Error::Busy, |reason| Error::Refused(reason.to_owned())))
}
