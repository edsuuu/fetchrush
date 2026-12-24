use std::net::TcpListener;
use std::process::ExitCode;
use std::thread;

use clap::Parser;
use fetchrush_faults::{Mode, Server, generate, sha256};

/// Servidor de exemplo: publica um arquivo gerado na hora e mostra o endereço e o SHA-256.
#[derive(Parser)]
struct Arguments {
    #[arg(long, default_value_t = 4759)]
    port: u16,
    #[arg(long, default_value = "example.bin")]
    name: String,
    /// Tamanho do arquivo, em MiB.
    #[arg(long, default_value_t = 64)]
    size: usize,
    /// KiB por segundo de cada conexão.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    rate: Option<u64>,
    /// Fecha cada conexão depois de tantos KiB.
    #[arg(long)]
    cut: Option<u64>,
    /// Responde o arquivo inteiro mesmo a quem pede um trecho.
    #[arg(long)]
    ignore_range: bool,
}

fn main() -> ExitCode {
    let Arguments { port, name, size, rate, cut, ignore_range } = Arguments::parse();
    let server = match TcpListener::bind(("127.0.0.1", port)).and_then(Server::with) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("erro: a porta {port} não abriu: {error}");
            return ExitCode::FAILURE;
        }
    };
    let content = generate(1, size * 1024 * 1024);
    let sha = sha256(&content);
    let path = format!("/{name}");
    let mode = Mode {
        content,
        rate: rate.map(|kib| kib * 1024),
        cut_at: cut.map(|kib| kib * 1024),
        ignore_range,
        ..Mode::default()
    };
    server.publish(&path, mode);
    println!("endereço  {}\nsha-256   {sha}\nCtrl-C para encerrar", server.url(&path));
    loop {
        thread::park();
    }
}
