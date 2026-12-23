//! As opções do `puxa baixar` chegam ao motor.
#![cfg(feature = "tls")]

use std::fs;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

use puxa_falhas::{Modo, Servidor, gerar};
use tempfile::TempDir;

fn puxa(raiz: &TempDir, opcoes: &[&str]) -> Output {
    let mut comando = Command::new(env!("CARGO_BIN_EXE_puxa"));
    comando.args(["baixar", "-o"]).arg(raiz.path().join("destino")).args(opcoes);
    comando.env("PUXA_DIR", raiz.path().join("dados")).output().unwrap()
}

#[test]
fn baixa_com_autoridade_limite_e_conexoes_e_recusa_sem_a_autoridade() {
    let raiz = tempfile::Builder::new().prefix("puxa-").tempdir().unwrap();
    let (servidor, autoridade) = Servidor::https_na_faixa();
    let conteudo = gerar(3, 4 * 1024 * 1024);
    let rota = servidor.publicar("/dados.bin", Modo { conteudo: Arc::clone(&conteudo), ..Modo::default() });
    let ca = raiz.path().join("ca.pem");
    fs::write(&ca, autoridade).unwrap();
    let url = servidor.url("/dados.bin");

    let recusado = puxa(&raiz, &[&url]);
    let comeco = Instant::now();
    let baixado = puxa(&raiz, &[&url, "--ca", ca.to_str().unwrap(), "--limite", "2M", "--conexoes", "2"]);

    assert_eq!(recusado.status.code(), Some(1));
    let motivo = String::from_utf8(recusado.stderr).unwrap();
    assert!(motivo.starts_with("erro: a conexão segura foi recusada: ") && motivo.lines().count() == 1, "{motivo}");
    assert!(baixado.status.success(), "{}", String::from_utf8_lossy(&baixado.stderr));
    assert!(fs::read(raiz.path().join("destino/dados.bin")).unwrap() == conteudo[..]);
    assert!(comeco.elapsed() > Duration::from_millis(1500), "4 MiB a 2 MiB/s");
    assert_eq!(rota.pico(), 2);
}
