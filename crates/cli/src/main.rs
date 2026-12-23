use std::io::{IsTerminal, stderr};
use std::path::{Path, PathBuf, absolute};
use std::pin::pin;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use puxa_motor::diario::Diario;
use puxa_motor::{Controle, Erro, Foto, Pedido, Tempos, Url, baixar};

const CONEXOES: usize = 8;

/// Baixa arquivos da web em trechos e retoma o que caiu.
#[derive(Parser)]
#[command(name = "puxa", version)]
struct Argumentos {
    #[command(subcommand)]
    comando: Comando,
}

#[derive(Subcommand)]
enum Comando {
    /// Baixa um endereço e termina quando o arquivo está pronto. Rodar de novo retoma.
    Baixar {
        url: Url,
        /// Pasta onde o arquivo fica.
        #[arg(short = 'o', long, default_value = ".")]
        pasta: PathBuf,
    },
}

fn main() -> ExitCode {
    let Comando::Baixar { url, pasta } = Argumentos::parse().comando;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let resultado = runtime
        .map_err(Erro::from)
        .and_then(|runtime| runtime.block_on(comando_baixar(url, &pasta)));
    match resultado {
        Ok(caminho) => {
            println!("{}", caminho.display());
            ExitCode::SUCCESS
        }
        Err(erro) => {
            eprintln!("erro: {erro}");
            ExitCode::FAILURE
        }
    }
}

async fn comando_baixar(url: Url, pasta: &Path) -> Result<PathBuf, Erro> {
    let dados =
        puxa_motor::pasta_de_dados().ok_or_else(|| std::io::Error::other("defina PUXA_DIR"))?;
    let pasta = absolute(pasta)?;
    let diario = Diario::localizar(&dados, &url, &pasta)?;
    let pedido = Pedido {
        url,
        pasta,
        diario,
        conexoes: CONEXOES,
    };
    let (tempos, controle) = (Tempos::default(), Controle::default());

    let mut download = pin!(baixar(&pedido, &tempos, &controle));
    let mut anunciado = false;
    let resultado = loop {
        let terminou = tokio::select! {
            resultado = &mut download => Some(resultado),
            () = tokio::time::sleep(Duration::from_millis(250)) => None,
        };
        anunciado = mostrar(&controle.foto(), anunciado);
        if let Some(resultado) = terminou {
            break resultado;
        }
    };
    if anunciado && stderr().is_terminal() {
        eprintln!();
    }
    let concluido = resultado?;
    for aviso in &concluido.avisos {
        eprintln!("aviso: {aviso}");
    }
    Diario::apagar(&pedido.diario)?;
    Ok(concluido.caminho)
}

/// Diz uma vez como o download começou e, no terminal, atualiza o andamento na mesma linha.
fn mostrar(foto: &Foto, anunciado: bool) -> bool {
    let Some(nome) = &foto.nome else {
        return anunciado;
    };
    if !anunciado {
        eprintln!("{nome}: {}", como_comecou(foto));
    }
    if stderr().is_terminal() {
        eprint!("\r\x1b[K{}", andamento(foto));
    }
    true
}

fn como_comecou(foto: &Foto) -> String {
    if !foto.retoma {
        return "o servidor não retoma; se cair, recomeça do zero".to_owned();
    }
    format!("{} trechos", foto.trechos.len())
}

fn andamento(foto: &Foto) -> String {
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / 1_048_576.0).replace('.', ",");
    match foto.total {
        Some(total) if total > 0 => {
            format!(
                "{}% de {}",
                (foto.baixados as f64 / total as f64 * 100.0) as u32,
                mib(total)
            )
        }
        _ => mib(foto.baixados),
    }
}
