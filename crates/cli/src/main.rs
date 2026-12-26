//! A linha de comando do Fetchrush.

// `println!` derruba o processo quando quem lê fecha o cano: use `write` e `warn`.
#![deny(clippy::print_stdout, clippy::print_stderr)]

mod remote;
mod serve;

use std::error::Error as _;
use std::io::{IsTerminal, Write, stderr, stdout};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf, absolute};
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::error::{ContextKind, ErrorKind};
use clap::{Arg, ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};
use fetchrush_engine::domain::state::{Download, MAIN_QUEUE, Status, Timings};
use fetchrush_engine::{CONNECTIONS, Error, NewDownload, Service, Url, readable_reason};

/// A pasta de dados está com outra instância.
const BUSY: u8 = 3;
/// O Ctrl-C chegou antes do fim.
const INTERRUPTED: u8 = 130;

/// O molde do `clap` traz o "Usage" em inglês. O título fica em negrito e sublinhado, como os dele.
const HELP: &str = "{about-with-newline}\n\x1b[1;4mUso:\x1b[0m {usage}\n\n{all-args}";

/// Baixa arquivos da web em trechos e retoma o que caiu.
#[derive(Parser)]
#[command(name = "fetchrush", version, override_usage = "fetchrush <COMANDO>")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Baixa agora e termina quando o arquivo está pronto. Rodar de novo retoma.
    #[command(override_usage = "fetchrush download [OPÇÕES] <URLS>...")]
    Download {
        /// Endereços dos arquivos, separados por espaço.
        #[arg(required = true, value_parser = parse_url)]
        urls: Vec<Url>,
        /// Pasta onde o arquivo fica. Sem isto, a pasta atual.
        #[arg(short = 'o', long, value_name = "PASTA", default_value = ".", hide_default_value = true)]
        folder: PathBuf,
        /// Conexões simultâneas, de 1 a 16. Sem isto, vale o dos ajustes.
        #[arg(long, value_name = "N", value_parser = parse_connections)]
        connections: Option<usize>,
        /// Bytes por segundo. Aceita k, M e G: 500k, 1,5M.
        #[arg(long, value_name = "TAXA", value_parser = parse_limit)]
        limit: Option<NonZeroU64>,
        /// Arquivo PEM com uma autoridade de certificado a mais.
        #[arg(long, value_name = "ARQUIVO")]
        ca: Option<PathBuf>,
        /// Mostra o andamento e os trechos em JSON, um objeto por linha.
        #[arg(long)]
        json: bool,
    },
    /// Põe na fila, sem baixar. Quem baixa é o `fetchrush serve` ou o aplicativo.
    #[command(override_usage = "fetchrush add [OPÇÕES] <URLS>...")]
    Add {
        /// Endereços dos arquivos, separados por espaço.
        #[arg(required = true, value_parser = parse_url)]
        urls: Vec<Url>,
        /// Fila que recebe o download. Sem isto, a Principal.
        #[arg(long, value_name = "NOME", default_value = MAIN_QUEUE, hide_default_value = true)]
        queue: String,
        /// Pasta onde o arquivo fica. Sem isto, a pasta padrão, separada por categoria.
        #[arg(short = 'o', long, value_name = "PASTA")]
        folder: Option<PathBuf>,
    },
    /// Mostra os downloads.
    #[command(override_usage = "fetchrush list [OPÇÕES]")]
    List {
        /// Mostra a lista em JSON, numa linha só.
        #[arg(long)]
        json: bool,
    },
    /// Tira um download da lista. Arquivo concluído não é apagado.
    #[command(override_usage = "fetchrush remove [OPÇÕES] <ID>")]
    Remove {
        /// Número que aparece no `fetchrush list`.
        #[arg(value_parser = parse_id)]
        id: u64,
        /// Apaga também o arquivo pela metade.
        #[arg(long)]
        delete_partial: bool,
    },
    /// Baixa o que está nas filas, obedecendo à agenda, e atende a API local.
    #[command(override_usage = "fetchrush serve [OPÇÕES]")]
    Serve {
        /// Porta da API local. Sem isto, a dos ajustes, que nasce em 4260.
        #[arg(long, value_name = "PORTA", value_parser = parse_port, conflicts_with = "no_api")]
        port: Option<u16>,
        /// Não abre a API local.
        #[arg(long)]
        no_api: bool,
        /// Sai quando não houver mais o que baixar.
        #[arg(long)]
        until_done: bool,
    },
}

fn parse_url(text: &str) -> Result<Url, String> {
    Url::parse(text).map_err(|_| "não é um endereço completo, como https://exemplo.org/arquivo".to_owned())
}

fn parse_id(text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| "use o número que aparece no `fetchrush list`".to_owned())
}

fn parse_port(text: &str) -> Result<u16, String> {
    text.parse().ok().filter(|port| *port > 0).ok_or_else(|| "use de 1 a 65535".to_owned())
}

fn parse_connections(text: &str) -> Result<usize, String> {
    let connections = text.parse().ok().filter(|connections| CONNECTIONS.contains(connections));
    connections.ok_or_else(|| format!("use de {} a {}", CONNECTIONS.start(), CONNECTIONS.end()))
}

fn parse_limit(text: &str) -> Result<NonZeroU64, String> {
    let (number, unit) = match text.char_indices().last() {
        Some((end, 'k' | 'K')) => (&text[..end], 1024.0),
        Some((end, 'm' | 'M')) => (&text[..end], 1024.0 * 1024.0),
        Some((end, 'g' | 'G')) => (&text[..end], 1024.0 * 1024.0 * 1024.0),
        _ => (text, 1.0),
    };
    let bytes = number.replace(',', ".").parse::<f64>().ok().filter(|number| number.is_finite());
    let limit = bytes.and_then(|number| NonZeroU64::new((number * unit) as u64));
    limit.ok_or_else(|| "use um número maior que zero, como 500k ou 1,5M".to_owned())
}

/// Os títulos e o `-h`, que o `clap` só escreve em inglês, no comando e nos que estão dentro dele.
fn in_portuguese(command: clap::Command) -> clap::Command {
    let help = Arg::new("help").short('h').long("help").action(ArgAction::Help).help("Mostra esta ajuda");
    command
        .help_template(HELP)
        .subcommand_help_heading("Comandos")
        .disable_help_flag(true)
        .arg(help)
        .mut_args(|argument| {
            let heading = if argument.is_positional() { "Argumentos" } else { "Opções" };
            argument.help_heading(heading)
        })
        .mut_subcommands(in_portuguese)
}

fn command_line() -> clap::Command {
    let version = Arg::new("version").short('V').long("version").action(ArgAction::Version).help("Mostra a versão");
    let mut command = in_portuguese(Arguments::command().disable_version_flag(true).arg(version));
    // O `help` só existe depois de o `clap` montar tudo.
    command.build();
    command.mut_subcommand("help", |help| help.about("Mostra esta ajuda ou a de um comando").help_template("{about}\n"))
}

fn main() -> ExitCode {
    let matches = command_line().try_get_matches();
    let command = match matches.and_then(|matches| Arguments::from_arg_matches(&matches)) {
        Ok(arguments) => arguments.command,
        Err(error) => return refuse(&error),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let result = runtime.map_err(Error::from).and_then(|runtime| runtime.block_on(execute(command)));
    result.unwrap_or_else(|error| {
        if matches!(error, Error::Busy) {
            warn(&format!("erro: {error}; feche a outra instância ou espere ela terminar"));
            return ExitCode::from(BUSY);
        }
        warn(&format!("erro: {error}"));
        ExitCode::FAILURE
    })
}

/// Ajuda e versão saem na saída comum. Argumento errado vira uma linha.
fn refuse(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() || error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        let _ = error.print();
    } else {
        warn(&format!("erro: {}; veja fetchrush --help", reason(error)));
    }
    ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1))
}

fn reason(error: &clap::Error) -> String {
    // O que a pessoa digitou pode trazer quebra de linha.
    let part = |which| error.get(which).map(|part| part.to_string().replace(char::is_control, " "));
    let argument = part(ContextKind::InvalidArg).unwrap_or_default();
    let value = part(ContextKind::InvalidValue).unwrap_or_default();
    match error.kind() {
        ErrorKind::ValueValidation => {
            let because = error.source().map(ToString::to_string).unwrap_or_default();
            format!("'{value}' não serve em {argument}: {because}")
        }
        ErrorKind::InvalidValue if value.is_empty() => format!("falta o valor de {argument}"),
        ErrorKind::MissingRequiredArgument => format!("faltou {argument}"),
        ErrorKind::UnknownArgument => format!("o fetchrush não conhece {argument}"),
        ErrorKind::InvalidSubcommand => {
            format!("o fetchrush não conhece {}", part(ContextKind::InvalidSubcommand).unwrap_or_default())
        }
        _ => "não entendi o comando".to_owned(),
    }
}

/// A trava vem antes de tudo: com outra instância aberta, nenhum comando mexe na pasta de dados.
async fn execute(command: Command) -> Result<ExitCode, Error> {
    let data = fetchrush_engine::data_folder().ok_or_else(|| std::io::Error::other("defina FETCHRUSH_DIR"))?;
    let service = match Service::open(&data, Timings::default()) {
        Err(Error::Busy) => return when_busy(command, &data).await,
        open => open?,
    };
    match command {
        Command::Download { urls, folder, connections, limit, ca, json } => {
            if limit.is_some() {
                service.throttle(limit);
            }
            let (folder, ca) = (absolute(folder)?, ca.map(absolute).transpose()?);
            let requests = urls.into_iter().map(|url| NewDownload {
                folder: Some(folder.clone()),
                connections,
                ca: ca.clone(),
                ..NewDownload::from_url(url)
            });
            download(&service, requests.collect(), json).await
        }
        Command::Add { urls, queue, folder } => {
            let folder = folder.map(absolute).transpose()?;
            let new = |url: &Url| NewDownload {
                folder: folder.clone(),
                queue: Some(queue.clone()),
                ..NewDownload::from_url(url.clone())
            };
            let ids = service.add(urls.iter().map(new).collect())?;
            for (id, url) in ids.into_iter().zip(urls) {
                write(&format!("{id}  {url}"));
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::List { json } => show_list(&service.snapshot().downloads, json),
        Command::Remove { id, delete_partial } => {
            service.remove(id, delete_partial)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Serve { port, no_api, until_done } => {
            let port = (!no_api).then(|| port.unwrap_or(service.snapshot().settings.port));
            serve::serve(Arc::new(service), port, until_done).await
        }
    }
}

/// Ninguém espera e ninguém escreve: `add`, `list` e `remove` pedem a quem está com a pasta.
async fn when_busy(command: Command, data: &Path) -> Result<ExitCode, Error> {
    match command {
        Command::Add { urls, queue, folder } => remote::add(data, &urls, &queue, folder).await,
        Command::List { json } => remote::list(data, json).await,
        Command::Remove { id, delete_partial } => remote::remove(data, id, delete_partial).await,
        Command::Download { .. } | Command::Serve { .. } => {
            let reason = Error::Busy;
            warn(&format!("erro: {reason}; use `fetchrush add <URL>` ou feche a outra instância"));
            Ok(ExitCode::from(BUSY))
        }
    }
}

fn show_list(downloads: &[Download], json: bool) -> Result<ExitCode, Error> {
    if json {
        write(&serde_json::to_string(downloads).map_err(std::io::Error::from)?);
    } else if downloads.is_empty() {
        write("nenhum download");
    } else {
        downloads.iter().for_each(|download| write(&line(download)));
    }
    Ok(ExitCode::SUCCESS)
}

/// Um endereço por vez. O que falha não impede os seguintes.
async fn download(service: &Service, requests: Vec<NewDownload>, json: bool) -> Result<ExitCode, Error> {
    let mut signal = pin!(tokio::signal::ctrl_c());
    let mut code = ExitCode::SUCCESS;
    let mut interrupted = false;
    service.continue_batch(&requests);
    for request in requests {
        let id = match service.begin(request) {
            Ok(id) => id,
            Err(error) => {
                warn(&format!("erro: {error}"));
                code = ExitCode::FAILURE;
                continue;
            }
        };
        if interrupted {
            // Entra na lista para a repetição do comando saber que o lote parou aqui.
            service.pause(id)?;
        }
        let mut announced = false;
        loop {
            service.step_for(id)?;
            let download = service.snapshot().downloads.into_iter().find(|download| download.id == id);
            let download = download.ok_or(Error::Internal("o download sumiu da lista"))?;
            if json {
                write(&serde_json::to_string(&download).map_err(std::io::Error::from)?);
            } else {
                announced = show(&download, announced);
            }
            let finished = matches!(download.status, Status::Completed { .. } | Status::Error { .. });
            if finished && announced && stderr().is_terminal() {
                warn("");
            }
            match download.status {
                Status::Completed { path } => {
                    if !json {
                        download.warnings.iter().for_each(|warning| warn(&format!("aviso: {warning}")));
                        write(&path.display().to_string());
                    }
                    break;
                }
                Status::Error { reason } => {
                    warn(&format!("erro: {}", readable_reason(&reason)));
                    code = ExitCode::FAILURE;
                    break;
                }
                _ if interrupted => {
                    if announced && stderr().is_terminal() {
                        warn("");
                    }
                    warn("erro: pausado; rode o mesmo comando para continuar");
                    return Ok(ExitCode::from(INTERRUPTED));
                }
                _ => {}
            }
            tokio::select! {
                // A volta seguinte olha como ficou: ele pode ter acabado de concluir.
                _ = &mut signal => {
                    service.pause(id)?;
                    service.shut_down().await?;
                    interrupted = true;
                }
                () = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }
    }
    Ok(code)
}

/// Quem lê pode fechar o cano antes do fim (`| head`): isso não derruba o download.
fn write(line: &str) {
    let _ = writeln!(stdout(), "{line}");
}

/// O mesmo para o erro (`2>&1 | head`).
fn warn(line: &str) {
    let _ = writeln!(stderr(), "{line}");
}

/// Diz uma vez como o download começou e, no terminal, atualiza o andamento na mesma linha.
fn show(download: &Download, announced: bool) -> bool {
    let connected = matches!(download.status, Status::Downloading | Status::Completed { .. });
    let (Some(name), Some(resumes), true) = (&download.name, download.resumes, connected) else {
        return announced;
    };
    if !announced {
        warn(&format!("{name}: {}", how_it_began(resumes, download.segments.len())));
    }
    if stderr().is_terminal() {
        let _ = write!(stderr(), "\r\x1b[K{}", progress(download));
    }
    true
}

fn how_it_began(resumes: bool, segments: usize) -> String {
    if !resumes {
        return "o servidor não retoma; se cair, recomeça do zero".to_owned();
    }
    format!("{segments} trechos")
}

/// A porcentagem e o tamanho ou, sem tamanho informado, o que já veio.
fn progress(download: &Download) -> String {
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / 1_048_576.0).replace('.', ",");
    match download.total {
        Some(total) if total > 0 => {
            format!("{}% de {}", (download.downloaded as f64 / total as f64 * 100.0) as u32, mib(total))
        }
        _ => mib(download.downloaded),
    }
}

/// Uma linha da `list`.
fn line(download: &Download) -> String {
    let status = match &download.status {
        Status::Queued => "na fila",
        Status::Connecting => "conectando",
        Status::Downloading => "baixando",
        Status::Paused => "pausado",
        Status::Completed { .. } => "concluído",
        Status::Error { .. } => "erro",
    };
    let name = download.name.as_deref().unwrap_or(&download.url);
    let mut line = format!("{:>3}  {status:<10}  {:<18}  {name}", download.id, progress(download));
    if download.resumes == Some(false) {
        line.push_str("  (não retoma)");
    }
    if let Status::Error { reason } = &download.status {
        line.push_str(&format!("  ({})", readable_reason(reason)));
    }
    if let Some(failure) = download.transient_failure() {
        line.push_str(&format!("  ({}; o Fetchrush tenta de novo sozinho)", readable_reason(failure)));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_accepts_unit_and_comma_and_refuses_what_is_not_a_speed() {
        let bytes = |text| parse_limit(text).ok().map(NonZeroU64::get);

        assert_eq!(
            [bytes("500k"), bytes("1,5M"), bytes("2G"), bytes("900")],
            [Some(512_000), Some(1_572_864), Some(2 << 30), Some(900)]
        );
        for malformed in ["", "0", "0,1", "-1M", "k", "rápido", "inf", "NaN", "1 M"] {
            assert_eq!(bytes(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn connections_range_from_1_to_16() {
        assert_eq!((parse_connections("1"), parse_connections("16")), (Ok(1), Ok(16)));
        assert!(["0", "17", "-1", "x"].iter().all(|text| parse_connections(text).is_err()));
    }
    #[test]
    fn list_line_is_in_portuguese_and_the_technical_reason_stays_in_json() {
        let stored = "não foi possível falar com o servidor: Connection refused (os error 61)";
        let download = |status: serde_json::Value, failure: Option<&str>| -> Download {
            let json = serde_json::json!({
                "id": 1, "url": "http://127.0.0.1:9/a.bin", "status": status, "failure": failure,
                "downloaded": 0, "segments": [], "warnings": [],
            });
            serde_json::from_value(json).unwrap()
        };
        let stopped = download(serde_json::json!({ "type": "error", "reason": stored }), None);
        let waiting = download(serde_json::json!({ "type": "queued" }), Some(stored));
        for shown in [line(&stopped), line(&waiting)] {
            assert!(shown.contains("o servidor recusou a conexão") && !shown.contains("refused"), "{shown}");
        }
        assert!(serde_json::to_string(&waiting).unwrap().contains(stored));
    }
}
