use std::io::{IsTerminal, stderr};
use std::num::NonZeroU64;
use std::path::{PathBuf, absolute};
use std::pin::pin;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use puxa_motor::diario::Diario;
use puxa_motor::{CONEXOES, Controle, Erro, Foto, Pedido, Tempos, Url, baixar};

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
        /// Conexões simultâneas, de 1 a 16.
        #[arg(long, default_value_t = 8, value_parser = ler_conexoes)]
        conexoes: usize,
        /// Bytes por segundo. Aceita k, M e G: 500k, 1,5M.
        #[arg(long, value_parser = ler_limite)]
        limite: Option<NonZeroU64>,
        /// Arquivo PEM com uma autoridade de certificado a mais.
        #[arg(long)]
        ca: Option<PathBuf>,
    },
}

fn ler_conexoes(texto: &str) -> Result<usize, String> {
    let conexoes = texto.parse().ok().filter(|conexoes| CONEXOES.contains(conexoes));
    conexoes.ok_or_else(|| format!("use de {} a {}", CONEXOES.start(), CONEXOES.end()))
}

fn ler_limite(texto: &str) -> Result<NonZeroU64, String> {
    let (numero, unidade) = match texto.char_indices().last() {
        Some((fim, 'k' | 'K')) => (&texto[..fim], 1024.0),
        Some((fim, 'm' | 'M')) => (&texto[..fim], 1024.0 * 1024.0),
        Some((fim, 'g' | 'G')) => (&texto[..fim], 1024.0 * 1024.0 * 1024.0),
        _ => (texto, 1.0),
    };
    let bytes = numero.replace(',', ".").parse::<f64>().ok().filter(|numero| numero.is_finite());
    let limite = bytes.and_then(|numero| NonZeroU64::new((numero * unidade) as u64));
    limite.ok_or_else(|| "use um número maior que zero, como 500k ou 1,5M".to_owned())
}

fn main() -> ExitCode {
    let comando = Argumentos::parse().comando;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let resultado = runtime.map_err(Erro::from).and_then(|runtime| runtime.block_on(comando_baixar(comando)));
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

async fn comando_baixar(comando: Comando) -> Result<PathBuf, Erro> {
    let Comando::Baixar { url, pasta, conexoes, limite, ca } = comando;
    let dados = puxa_motor::pasta_de_dados().ok_or_else(|| std::io::Error::other("defina PUXA_DIR"))?;
    let pasta = absolute(pasta)?;
    let diario = Diario::localizar(&dados, &url, &pasta)?;
    let pedido = Pedido { conexoes, ca, ..Pedido::novo(url, pasta, diario) };
    let (tempos, controle) = (Tempos::default(), Controle::default());
    controle.limite().mudar(limite);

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
            format!("{}% de {}", (foto.baixados as f64 / total as f64 * 100.0) as u32, mib(total))
        }
        _ => mib(foto.baixados),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn limite_aceita_unidade_e_virgula_e_recusa_o_que_nao_e_velocidade() {
        let lido = |texto| ler_limite(texto).ok().map(NonZeroU64::get);

        assert_eq!(
            [lido("500k"), lido("1,5M"), lido("2G"), lido("900")],
            [Some(512_000), Some(1_572_864), Some(2 << 30), Some(900)]
        );
        for torto in ["", "0", "0,1", "-1M", "k", "rápido", "inf", "NaN", "1 M"] {
            assert_eq!(lido(torto), None, "{torto}");
        }
    }

    #[test]
    fn conexoes_vao_de_1_a_16() {
        assert_eq!((ler_conexoes("1"), ler_conexoes("16")), (Ok(1), Ok(16)));
        assert!(["0", "17", "-1", "x"].iter().all(|texto| ler_conexoes(texto).is_err()));
    }
}
