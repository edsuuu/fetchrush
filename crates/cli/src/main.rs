//! A linha de comando do Puxa.

// `println!` derruba o processo quando quem lê fecha o cano: use `escrever` e `avisar`.
#![deny(clippy::print_stdout, clippy::print_stderr)]

mod remoto;
mod servir;

use std::error::Error as _;
use std::io::{IsTerminal, Write, stderr, stdout};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf, absolute};
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::error::{ContextKind, ErrorKind};
use clap::{Parser, Subcommand};
use puxa_motor::dominio::estado::{Download, FILA_PRINCIPAL, Situacao, Tempos};
use puxa_motor::{CONEXOES, Erro, Novo, Servico, Url};

/// A pasta de dados está com outra instância.
const OCUPADO: u8 = 3;
/// O Ctrl-C chegou antes do fim.
const INTERROMPIDO: u8 = 130;

/// Baixa arquivos da web em trechos e retoma o que caiu.
#[derive(Parser)]
#[command(name = "puxa", version)]
struct Argumentos {
    #[command(subcommand)]
    comando: Comando,
}

#[derive(Subcommand)]
enum Comando {
    /// Baixa agora e termina quando o arquivo está pronto. Rodar de novo retoma.
    Baixar {
        #[arg(required = true, value_parser = ler_url)]
        urls: Vec<Url>,
        /// Pasta onde o arquivo fica.
        #[arg(short = 'o', long, default_value = ".")]
        pasta: PathBuf,
        /// Conexões simultâneas, de 1 a 16. Sem isto, vale o dos ajustes.
        #[arg(long, value_parser = ler_conexoes)]
        conexoes: Option<usize>,
        /// Bytes por segundo. Aceita k, M e G: 500k, 1,5M.
        #[arg(long, value_parser = ler_limite)]
        limite: Option<NonZeroU64>,
        /// Arquivo PEM com uma autoridade de certificado a mais.
        #[arg(long)]
        ca: Option<PathBuf>,
        /// Mostra o andamento e os trechos em JSON, um objeto por linha.
        #[arg(long)]
        json: bool,
    },
    /// Põe na fila, sem baixar. Quem baixa é o `puxa servir` ou o aplicativo.
    Adicionar {
        #[arg(required = true, value_parser = ler_url)]
        urls: Vec<Url>,
        #[arg(long, default_value = FILA_PRINCIPAL)]
        fila: String,
        /// Pasta onde o arquivo fica. Sem isto, a pasta padrão, separada por categoria.
        #[arg(short = 'o', long)]
        pasta: Option<PathBuf>,
    },
    /// Mostra os downloads.
    Lista {
        #[arg(long)]
        json: bool,
    },
    /// Tira um download da lista. Arquivo concluído não é apagado.
    Remover {
        #[arg(value_parser = ler_id)]
        id: u64,
        /// Apaga também o arquivo pela metade.
        #[arg(long)]
        apagar_parcial: bool,
    },
    /// Baixa o que está nas filas, obedecendo à agenda, e atende a API local.
    Servir {
        /// Porta da API local. Sem isto, a dos ajustes, que nasce em 4260.
        #[arg(long, value_parser = ler_porta, conflicts_with = "sem_api")]
        porta: Option<u16>,
        /// Não abre a API local.
        #[arg(long)]
        sem_api: bool,
        /// Sai quando não houver mais o que baixar.
        #[arg(long)]
        ate_concluir: bool,
    },
}

fn ler_url(texto: &str) -> Result<Url, String> {
    Url::parse(texto).map_err(|_| "não é um endereço completo, como https://exemplo.org/arquivo".to_owned())
}

fn ler_id(texto: &str) -> Result<u64, String> {
    texto.parse().map_err(|_| "use o número que aparece no `puxa lista`".to_owned())
}

fn ler_porta(texto: &str) -> Result<u16, String> {
    texto.parse().ok().filter(|porta| *porta > 0).ok_or_else(|| "use de 1 a 65535".to_owned())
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
    let comando = match Argumentos::try_parse() {
        Ok(argumentos) => argumentos.comando,
        Err(erro) => return recusar(&erro),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let resultado = runtime.map_err(Erro::from).and_then(|runtime| runtime.block_on(executar(comando)));
    resultado.unwrap_or_else(|erro| {
        if matches!(erro, Erro::Ocupado) {
            avisar(&format!("erro: {erro}; feche a outra instância ou espere ela terminar"));
            return ExitCode::from(OCUPADO);
        }
        avisar(&format!("erro: {erro}"));
        ExitCode::FAILURE
    })
}

/// Ajuda e versão saem como o `clap` as escreve. Argumento errado vira uma linha.
fn recusar(erro: &clap::Error) -> ExitCode {
    if !erro.use_stderr() || erro.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        let _ = erro.print();
    } else {
        avisar(&format!("erro: {}; veja puxa --help", motivo(erro)));
    }
    ExitCode::from(u8::try_from(erro.exit_code()).unwrap_or(1))
}

fn motivo(erro: &clap::Error) -> String {
    // O que a pessoa digitou pode trazer quebra de linha.
    let parte = |qual| erro.get(qual).map(|parte| parte.to_string().replace(char::is_control, " "));
    let argumento = parte(ContextKind::InvalidArg).unwrap_or_default();
    let valor = parte(ContextKind::InvalidValue).unwrap_or_default();
    match erro.kind() {
        ErrorKind::ValueValidation => {
            let porque = erro.source().map(ToString::to_string).unwrap_or_default();
            format!("'{valor}' não serve em {argumento}: {porque}")
        }
        ErrorKind::InvalidValue if valor.is_empty() => format!("falta o valor de {argumento}"),
        ErrorKind::MissingRequiredArgument => format!("faltou {argumento}"),
        ErrorKind::UnknownArgument => format!("o puxa não conhece {argumento}"),
        ErrorKind::InvalidSubcommand => {
            format!("o puxa não conhece {}", parte(ContextKind::InvalidSubcommand).unwrap_or_default())
        }
        _ => "não entendi o comando".to_owned(),
    }
}

/// A trava vem antes de tudo: com outra instância aberta, nenhum comando mexe na pasta de dados.
async fn executar(comando: Comando) -> Result<ExitCode, Erro> {
    let dados = puxa_motor::pasta_de_dados().ok_or_else(|| std::io::Error::other("defina PUXA_DIR"))?;
    let servico = match Servico::abrir(&dados, Tempos::default()) {
        Err(Erro::Ocupado) => return com_a_pasta_ocupada(comando, &dados).await,
        aberto => aberto?,
    };
    match comando {
        Comando::Baixar { urls, pasta, conexoes, limite, ca, json } => {
            if limite.is_some() {
                servico.limitar(limite);
            }
            let (pasta, ca) = (absolute(pasta)?, ca.map(absolute).transpose()?);
            let pedidos = urls.into_iter().map(|url| Novo {
                pasta: Some(pasta.clone()),
                conexoes,
                ca: ca.clone(),
                ..Novo::da_url(url)
            });
            baixar(&servico, pedidos.collect(), json).await
        }
        Comando::Adicionar { urls, fila, pasta } => {
            let pasta = pasta.map(absolute).transpose()?;
            let novo = |url: &Url| Novo { pasta: pasta.clone(), fila: Some(fila.clone()), ..Novo::da_url(url.clone()) };
            let ids = servico.adicionar(urls.iter().map(novo).collect())?;
            for (id, url) in ids.into_iter().zip(urls) {
                escrever(&format!("{id}  {url}"));
            }
            Ok(ExitCode::SUCCESS)
        }
        Comando::Lista { json } => mostrar_lista(&servico.foto().downloads, json),
        Comando::Remover { id, apagar_parcial } => {
            servico.remover(id, apagar_parcial)?;
            Ok(ExitCode::SUCCESS)
        }
        Comando::Servir { porta, sem_api, ate_concluir } => {
            let porta = (!sem_api).then(|| porta.unwrap_or(servico.foto().ajustes.porta));
            servir::servir(Arc::new(servico), porta, ate_concluir).await
        }
    }
}

/// Ninguém espera e ninguém escreve: `adicionar` e `lista` pedem a quem está com a pasta.
async fn com_a_pasta_ocupada(comando: Comando, dados: &Path) -> Result<ExitCode, Erro> {
    match comando {
        Comando::Adicionar { urls, fila, pasta } => remoto::adicionar(dados, &urls, &fila, pasta).await,
        Comando::Lista { json } => remoto::lista(dados, json).await,
        Comando::Baixar { .. } | Comando::Remover { .. } | Comando::Servir { .. } => {
            let motivo = Erro::Ocupado;
            avisar(&format!("erro: {motivo}; use `puxa adicionar <URL>` ou feche a outra instância"));
            Ok(ExitCode::from(OCUPADO))
        }
    }
}

fn mostrar_lista(downloads: &[Download], json: bool) -> Result<ExitCode, Erro> {
    if json {
        escrever(&serde_json::to_string(downloads).map_err(std::io::Error::from)?);
    } else if downloads.is_empty() {
        escrever("nenhum download");
    } else {
        downloads.iter().for_each(|download| escrever(&linha(download)));
    }
    Ok(ExitCode::SUCCESS)
}

/// Um endereço por vez. O que falha não impede os seguintes.
async fn baixar(servico: &Servico, pedidos: Vec<Novo>, json: bool) -> Result<ExitCode, Erro> {
    let mut sinal = pin!(tokio::signal::ctrl_c());
    let mut codigo = ExitCode::SUCCESS;
    let mut interrompido = false;
    servico.continuar_lote(&pedidos);
    for pedido in pedidos {
        let id = match servico.comecar(pedido) {
            Ok(id) => id,
            Err(erro) => {
                avisar(&format!("erro: {erro}"));
                codigo = ExitCode::FAILURE;
                continue;
            }
        };
        if interrompido {
            // Entra na lista para a repetição do comando saber que o lote parou aqui.
            servico.pausar(id)?;
        }
        let mut anunciado = false;
        loop {
            servico.passo_de(id)?;
            let download = servico.foto().downloads.into_iter().find(|download| download.id == id);
            let download = download.ok_or(Erro::Interno("o download sumiu da lista"))?;
            if json {
                escrever(&serde_json::to_string(&download).map_err(std::io::Error::from)?);
            } else {
                anunciado = mostrar(&download, anunciado);
            }
            let terminou = matches!(download.situacao, Situacao::Concluido { .. } | Situacao::Erro { .. });
            if terminou && anunciado && stderr().is_terminal() {
                avisar("");
            }
            match download.situacao {
                Situacao::Concluido { caminho } => {
                    if !json {
                        download.avisos.iter().for_each(|aviso| avisar(&format!("aviso: {aviso}")));
                        escrever(&caminho.display().to_string());
                    }
                    break;
                }
                Situacao::Erro { motivo } => {
                    avisar(&format!("erro: {motivo}"));
                    codigo = ExitCode::FAILURE;
                    break;
                }
                _ if interrompido => {
                    if anunciado && stderr().is_terminal() {
                        avisar("");
                    }
                    avisar("erro: pausado; rode o mesmo comando para continuar");
                    return Ok(ExitCode::from(INTERROMPIDO));
                }
                _ => {}
            }
            tokio::select! {
                // A volta seguinte olha como ficou: ele pode ter acabado de concluir.
                _ = &mut sinal => {
                    servico.pausar(id)?;
                    servico.encerrar().await?;
                    interrompido = true;
                }
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }
    Ok(codigo)
}

/// Quem lê pode fechar o cano antes do fim (`| head`): isso não derruba o download.
fn escrever(linha: &str) {
    let _ = writeln!(stdout(), "{linha}");
}

/// O mesmo para o erro (`2>&1 | head`).
fn avisar(linha: &str) {
    let _ = writeln!(stderr(), "{linha}");
}

/// Diz uma vez como o download começou e, no terminal, atualiza o andamento na mesma linha.
fn mostrar(download: &Download, anunciado: bool) -> bool {
    let conectou = matches!(download.situacao, Situacao::Baixando | Situacao::Concluido { .. });
    let (Some(nome), Some(retoma), true) = (&download.nome, download.retoma, conectou) else {
        return anunciado;
    };
    if !anunciado {
        avisar(&format!("{nome}: {}", como_comecou(retoma, download.trechos.len())));
    }
    if stderr().is_terminal() {
        let _ = write!(stderr(), "\r\x1b[K{}", andamento(download));
    }
    true
}

fn como_comecou(retoma: bool, trechos: usize) -> String {
    if !retoma {
        return "o servidor não retoma; se cair, recomeça do zero".to_owned();
    }
    format!("{trechos} trechos")
}

/// A porcentagem e o tamanho ou, sem tamanho informado, o que já veio.
fn andamento(download: &Download) -> String {
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / 1_048_576.0).replace('.', ",");
    match download.total {
        Some(total) if total > 0 => {
            format!("{}% de {}", (download.baixados as f64 / total as f64 * 100.0) as u32, mib(total))
        }
        _ => mib(download.baixados),
    }
}

/// Uma linha da `lista`.
fn linha(download: &Download) -> String {
    let situacao = match &download.situacao {
        Situacao::NaFila => "na fila",
        Situacao::Conectando => "conectando",
        Situacao::Baixando => "baixando",
        Situacao::Pausado => "pausado",
        Situacao::Concluido { .. } => "concluído",
        Situacao::Erro { .. } => "erro",
    };
    let nome = download.nome.as_deref().unwrap_or(&download.url);
    let mut linha = format!("{:>3}  {situacao:<10}  {:<18}  {nome}", download.id, andamento(download));
    if download.retoma == Some(false) {
        linha.push_str("  (não retoma)");
    }
    if let Situacao::Erro { motivo } = &download.situacao {
        linha.push_str(&format!("  ({motivo})"));
    }
    if let Some(falha) = download.falha_passageira() {
        linha.push_str(&format!("  ({falha}; o Puxa tenta de novo sozinho)"));
    }
    linha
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
