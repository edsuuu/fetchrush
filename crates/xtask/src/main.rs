//! Ferramentas do projeto: `cargo xtask <comando>`.

mod capture;
mod measure;
mod rules;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus};
use std::time::Duration;

use clap::{Parser, Subcommand};
use tempfile::TempDir;
use tokio::process::Command;
use tokio::time::timeout;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(name = "cargo xtask")]
struct Arguments {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Tira cada regra I1 a I9 do código, numa cópia, e confere que o teste dela falha.
    Rules,
    /// Mede 1 contra 8 conexões e grava a medida e o traço que o site reproduz.
    Measure,
    /// Refaz as imagens da página: a janela com downloads andando e as telas de `docs/evidence/design`.
    Capture,
}

#[tokio::main]
async fn main() -> ExitCode {
    let task = Arguments::parse().task;
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let job = async {
        match task {
            Task::Rules => rules::check(root).await,
            Task::Measure => measure::measure(root).await,
            Task::Capture => capture::capture(root).await,
        }
    };
    // Quem perde a corrida é largado: os processos abertos morrem e a pasta temporária some.
    let result = tokio::select! {
        result = job => result,
        () = interrupted() => Err("interrompido".into()),
    };
    let Err(error) = result else { return ExitCode::SUCCESS };
    eprintln!("erro: {error}");
    ExitCode::FAILURE
}

async fn interrupted() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// No macOS, em `/private/tmp`: o caminho aparece na imagem e não diz nada sobre quem gravou.
fn temporary_folder() -> Outcome<TempDir> {
    let mut folder = tempfile::Builder::new();
    folder.prefix("fetchrush-");
    Ok(if cfg!(target_os = "macos") { folder.tempdir_in("/private/tmp")? } else { folder.tempdir()? })
}

/// Um binário do projeto, já compilado.
fn binary(root: &Path, profile: &str, name: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    target.join(profile).join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn cargo(folder: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(folder).kill_on_drop(true);
    if std::env::var_os("CARGO_BUILD_JOBS").is_none() {
        command.env("CARGO_BUILD_JOBS", "2");
    }
    command
}

/// Espera o comando dar certo dentro do prazo. Estourado o prazo, ele é morto.
async fn succeed(command: &mut Command, limit: Duration) -> Outcome {
    let mut child = command.kill_on_drop(true).spawn()?;
    let status: ExitStatus = timeout(limit, child.wait()).await.map_err(|_| "o comando passou do prazo")??;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} saiu com {status}", command.as_std().get_program()).into())
    }
}
