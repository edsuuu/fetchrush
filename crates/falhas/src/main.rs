use std::net::TcpListener;
use std::process::ExitCode;
use std::thread;

use clap::Parser;
use puxa_falhas::{Modo, Servidor, gerar, sha256};

/// Servidor de exemplo: publica um arquivo gerado na hora e mostra o endereço e o SHA-256.
#[derive(Parser)]
struct Argumentos {
    #[arg(long, default_value_t = 4269)]
    porta: u16,
    #[arg(long, default_value = "exemplo.bin")]
    nome: String,
    /// Tamanho do arquivo, em MiB.
    #[arg(long, default_value_t = 64)]
    tamanho: usize,
    /// KiB por segundo de cada conexão.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    taxa: Option<u64>,
    /// Fecha cada conexão depois de tantos KiB.
    #[arg(long)]
    corta: Option<u64>,
    /// Responde o arquivo inteiro mesmo a quem pede um trecho.
    #[arg(long)]
    ignora_range: bool,
}

fn main() -> ExitCode {
    let Argumentos { porta, nome, tamanho, taxa, corta, ignora_range } = Argumentos::parse();
    let servidor = match TcpListener::bind(("127.0.0.1", porta)).and_then(Servidor::com) {
        Ok(servidor) => servidor,
        Err(erro) => {
            eprintln!("erro: a porta {porta} não abriu: {erro}");
            return ExitCode::FAILURE;
        }
    };
    let conteudo = gerar(1, tamanho * 1024 * 1024);
    let sha = sha256(&conteudo);
    let caminho = format!("/{nome}");
    let modo = Modo {
        conteudo,
        taxa: taxa.map(|kib| kib * 1024),
        corta_em: corta.map(|kib| kib * 1024),
        ignora_range,
        ..Modo::default()
    };
    servidor.publicar(&caminho, modo);
    println!("endereço  {}\nsha-256   {sha}\nCtrl-C para encerrar", servidor.url(&caminho));
    loop {
        thread::park();
    }
}
