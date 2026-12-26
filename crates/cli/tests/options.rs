//! As opções do `fetchrush download` chegam ao motor.
#![cfg(feature = "tls")]

use std::fs;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fetchrush_faults::{Mode, Server, generate};
use tempfile::TempDir;

fn fetchrush(root: &TempDir, options: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fetchrush"));
    command.args(["download", "-o"]).arg(root.path().join("destination")).args(options);
    command.env("FETCHRUSH_DIR", root.path().join("data")).output().unwrap()
}

#[test]
fn downloads_with_authority_limit_and_connections_and_refuses_without_the_authority() {
    let root = tempfile::Builder::new().prefix("fetchrush-").tempdir().unwrap();
    let (server, authority) = Server::https_in_range();
    let content = generate(3, 4 * 1024 * 1024);
    // Sem taxa, a primeira resposta cabe no buffer do sistema e acaba antes de a segunda conexão chegar.
    let mode = Mode { content: Arc::clone(&content), rate: Some(2 * 1024 * 1024), ..Mode::default() };
    let route = server.publish("/data.bin", mode);
    let ca = root.path().join("ca.pem");
    fs::write(&ca, authority).unwrap();
    let url = server.url("/data.bin");

    let refused = fetchrush(&root, &[&url]);
    let began = Instant::now();
    let downloaded = fetchrush(&root, &[&url, "--ca", ca.to_str().unwrap(), "--limit", "2M", "--connections", "2"]);

    assert_eq!(refused.status.code(), Some(1));
    let reason = String::from_utf8(refused.stderr).unwrap();
    assert!(reason.starts_with("erro: a conexão segura foi recusada: ") && reason.lines().count() == 1, "{reason}");
    assert!(downloaded.status.success(), "{}", String::from_utf8_lossy(&downloaded.stderr));
    assert!(fs::read(root.path().join("destination/data.bin")).unwrap() == content[..]);
    assert!(began.elapsed() > Duration::from_millis(1500), "4 MiB a 2 MiB/s");
    assert_eq!(route.peak(), 2);
}
