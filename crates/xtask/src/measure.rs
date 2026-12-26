use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use fetchrush_faults::{Mode, Server, generate, sha256};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::{Outcome, binary, cargo, succeed, temporary_folder};

const FILE: &str = "ubuntu-26.04-desktop-arm64.iso";
const MIB: usize = 32;
const RATE_KIB: u64 = 1024;
const MIN_TIMES: f64 = 4.0;
const BUILD: Duration = Duration::from_secs(60 * 60);
const DOWNLOAD: Duration = Duration::from_secs(180);

pub async fn measure(root: &Path) -> Outcome {
    succeed(cargo(root).args(["build", "--release", "--locked", "-p", "fetchrush-cli"]), BUILD).await?;
    let server = Server::in_range();
    let content = generate(1, MIB << 20);
    let sha = sha256(&content);
    let path = format!("/{FILE}");
    server.publish(&path, Mode { content, rate: Some(RATE_KIB << 10), ..Mode::default() });
    let url = server.url(&path);

    let (one, _) =
        timeout(DOWNLOAD, download(root, &url, 1, &sha)).await.map_err(|_| "1 conexão passou do prazo")??;
    let (eight, frames) =
        timeout(DOWNLOAD, download(root, &url, 8, &sha)).await.map_err(|_| "8 conexões passaram do prazo")??;
    let total = MIB << 20;
    if frames.last().is_none_or(|frame| frame["downloaded"] != total) {
        return Err("o traço não chegou ao fim do arquivo".into());
    }

    let times = one / eight;
    let measurements = json!({
        "date": chrono::Local::now().date_naive().to_string(),
        "machine": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "condition": "servidor de falhas do projeto em 127.0.0.1, limitado a 1 MiB/s por conexão; \
                      tempo do processo `fetchrush download` inteiro, compilado em release. Em um site de verdade, \
                      o ganho depende de o servidor limitar cada conexão.",
        "file_mib": MIB,
        "rate_per_connection_kib_s": RATE_KIB,
        "seconds_1_connection": hundredths(one),
        "seconds_8_connections": hundredths(eight),
        "times_faster": hundredths(times),
        "sha256_matches": true,
    });
    let trace = json!({ "file": FILE, "total": total, "connections": 8, "frames": frames });
    // A página é publicada só com `site/`: ela leva a própria cópia.
    for folder in ["docs/evidence", "site/data"] {
        fs::write(root.join(folder).join("measurements.json"), format!("{measurements:#}\n"))?;
        fs::write(root.join(folder).join("trace.json"), format!("{trace}\n"))?;
    }
    println!("1 conexão: {one:.2} s   8 conexões: {eight:.2} s   {times:.2} vezes mais rápido");
    if times < MIN_TIMES {
        return Err(format!("8 conexões deviam ser pelo menos {MIN_TIMES} vezes mais rápidas que 1").into());
    }
    Ok(())
}

/// Os segundos do processo inteiro e um quadro por linha que ele escreveu.
async fn download(root: &Path, url: &str, connections: usize, sha: &str) -> Outcome<(f64, Vec<Value>)> {
    let folder = temporary_folder()?;
    let destination = folder.path().join("destination");
    let began = Instant::now();
    let mut child = Command::new(binary(root, "release", "fetchrush"))
        .args(["download", url, "--json", "--connections", &connections.to_string(), "-o"])
        .arg(&destination)
        .env("FETCHRUSH_DIR", folder.path().join("data"))
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("sem a saída do fetchrush")?).lines();
    let mut frames = Vec::new();
    while let Some(line) = lines.next_line().await? {
        let download: Value = serde_json::from_str(&line)?;
        if download["segments"].as_array().is_some_and(|segments| !segments.is_empty()) {
            frames.push(json!({
                "ms": began.elapsed().as_millis() as u64,
                "downloaded": download["downloaded"],
                "segments": download["segments"],
            }));
        }
    }
    let status = child.wait().await?;
    let seconds = began.elapsed().as_secs_f64();
    if !status.success() {
        return Err(format!("o fetchrush saiu com {status} com {connections} conexões").into());
    }
    if sha256(&fs::read(destination.join(FILE))?) != sha {
        return Err(format!("SHA-256 diferente com {connections} conexões").into());
    }
    Ok((seconds, frames))
}

fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}
