//! A prova de que os testes defendem as regras I1 a I9 de `docs/architecture.md`: sem a regra, o
//! teste dela falha. Tudo acontece numa cópia.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use tokio::process::Command;
use tokio::time::timeout;

use crate::{Outcome, cargo, temporary_folder};

const TEST: Duration = Duration::from_secs(15 * 60);

struct Removal {
    rule: &'static str,
    what: &'static str,
    /// Arquivo do motor, o que sai e o que entra no lugar.
    swaps: &'static [(&'static str, &'static str, &'static str)],
    /// O alvo do `cargo test` e o filtro.
    target: [&'static str; 2],
}

const REMOVALS: &[Removal] = &[
    Removal {
        rule: "I1",
        what: "o diário passa a anotar o que a rede entregou, e não o que foi escrito",
        swaps: &[(
            "domain/segments.rs",
            "|&Segment { start, position, end, .. }| Span { start, position, end }",
            "|&Segment { start, received, end, .. }| Span { start, position: received, end }",
        )],
        target: ["--lib", "journal_guarantees_only_what_was_written"],
    },
    Removal {
        rule: "I2",
        what: "os pedidos de trecho deixam de levar If-Range",
        swaps: &[(
            "probe.rs",
            "if let Some(validator) = validator {",
            "if let Some(validator) = validator.filter(|_| false) {",
        )],
        target: ["--test=properties", "rule_i2"],
    },
    Removal {
        rule: "I2",
        what: "ETag fraco passa a valer para trechos",
        swaps: &[("domain/validator.rs", "etag.starts_with('\"') && ", "")],
        target: ["--test=properties", "rule_i2"],
    },
    Removal {
        rule: "I3",
        what: "o início do 206 deixa de ser conferido",
        swaps: &[("domain/validator.rs", "if range.start != start {", "if range.start != start && false {")],
        target: ["--test=integrity", "criterion_06b_content_range_with_wrong_start"],
    },
    Removal {
        rule: "I3",
        what: "o que passa do fim do trecho deixa de ser descartado",
        swaps: &[("segment.rs", "data.truncate(fitting);", "let _ = fitting;")],
        target: ["--test=integrity", "criterion_06c"],
    },
    Removal {
        rule: "I4",
        what: "o nome final é dado por rename, que sobrescreve",
        swaps: &[RENAME],
        target: ["--lib", "final_name_taken_at_the_last_moment"],
    },
    Removal {
        rule: "I4",
        what: "o nome é dado por rename e sem olhar o que já está na pasta",
        swaps: &[RENAME, ("writer.rs", "!exists(&folder.join(name)) && ", "")],
        target: ["--test=properties", "rule_i4"],
    },
    Removal {
        rule: "I5",
        what: "o validador do 206 deixa de ser comparado",
        swaps: &[UNCOMPARED],
        target: ["--test=integrity", "criterion_05"],
    },
    Removal {
        rule: "I5",
        what: "nem o 206 nem a retomada comparam o validador",
        swaps: &[
            UNCOMPARED,
            ("download.rs", "seen == total && *other == validator", "seen > 0 || total == 0 || *other == validator"),
        ],
        target: ["--test=properties", "rule_i5"],
    },
    Removal {
        rule: "I6",
        what: "a trava ocupada deixa de barrar a segunda instância",
        swaps: &[(
            "service.rs",
            "Err(TryLockError::WouldBlock) => Err(Error::Busy),",
            "Err(TryLockError::WouldBlock) => Ok(file),",
        )],
        target: ["--test=properties", "rule_i6"],
    },
    Removal {
        rule: "I7",
        what: "o corte de um trecho deixa um byte em dois trechos",
        swaps: &[(
            "domain/segments.rs",
            "std::mem::replace(&mut self.segments[index].end, start);",
            "std::mem::replace(&mut self.segments[index].end, start + 1);",
        )],
        target: ["--lib", "rule_i7"],
    },
    Removal {
        rule: "I8",
        what: "cada trecho pede o endereço original e segue o redirecionamento",
        swaps: &[
            (
                "download.rs",
                "self.prepare(final_url, name, total, validator)",
                "self.prepare(self.request.url.clone(), name, total, validator)",
            ),
            (
                "segment.rs",
                "network.ask(&network.direct, &target.url, request)",
                "network.ask(&network.follows, &target.url, request)",
            ),
        ],
        target: ["--test=properties", "rule_i8"],
    },
    Removal {
        rule: "I9",
        what: "a espera por um bloco perde o prazo de silêncio",
        swaps: &[("segment.rs", "timeout(silence * 5 / 6, chunk)", "timeout(silence * 1000, chunk)")],
        target: ["--test=properties", "rule_i9_dead_end_server"],
    },
    Removal {
        rule: "I9",
        what: "falhas seguidas sem progresso deixam de ter teto",
        swaps: &[(
            "domain/state.rs",
            "(self.without_progress < timings.failures_without_progress).then_some(",
            "Some(",
        )],
        target: ["--test=properties", "rule_i9_dead_end_server"],
    },
    Removal {
        rule: "I9",
        what: "o fluxo único perde o teto de reinícios",
        swaps: &[(
            "download.rs",
            "delay.filter(|_| full_restarts < self.network.timings.full_restarts) else",
            "delay else",
        )],
        target: ["--test=properties", "rule_i9_single_stream"],
    },
];

const RENAME: (&str, &str, &str) =
    ("writer.rs", "match fs::hard_link(partial, destination) {", "match fs::rename(partial, destination) {");
const UNCOMPARED: (&str, &str, &str) = ("domain/validator.rs", "!self.matches(headers) || ", "");

pub async fn check(root: &Path) -> Outcome {
    let folder = temporary_folder()?;
    let copy = folder.path().join("copy");
    copy_project(root, &copy).await?;

    // Sem retirar nada, todos os testes da lista passam: a falha que vier depois é da retirada.
    for target in REMOVALS.iter().map(|removal| removal.target).collect::<BTreeSet<_>>() {
        let Run { passed, failed, success } = test(&copy, target).await?;
        if !success || passed == 0 {
            return Err(format!("sem retirar nada, {target:?} não passou: {failed:?}").into());
        }
    }

    let mut record = Vec::new();
    let mut undefended = Vec::new();
    for Removal { rule, what, swaps, target } in REMOVALS {
        let mut originals: HashMap<PathBuf, String> = HashMap::new();
        for (file, from, to) in *swaps {
            let path = copy.join("crates/engine/src").join(file);
            let text = fs::read_to_string(&path)?;
            if text.matches(from).count() != 1 {
                return Err(format!("{rule}: o trecho a retirar de {file} mudou; atualize o xtask").into());
            }
            fs::write(&path, text.replacen(from, to, 1))?;
            originals.entry(path).or_insert(text);
        }
        let failed = test(&copy, *target).await?.failed;
        for (path, text) in originals {
            fs::write(path, text)?;
        }
        println!("{rule}  {}  {what}: {}", if failed.is_empty() { "PASSOU" } else { "pego  " }, failed.join(", "));
        if failed.is_empty() {
            undefended.push(*rule);
        }
        record.push(json!({ "rule": rule, "removed": what, "failing_tests": failed }));
    }
    fs::write(root.join("docs/evidence/rules.json"), format!("{:#}\n", json!(record)))?;
    if undefended.is_empty() {
        return Ok(());
    }
    Err(format!("nenhum teste reclamou da retirada de: {}", undefended.join(", ")).into())
}

/// Só o que o Git conhece ou passaria a conhecer: `target` e `node_modules` ficam de fora.
async fn copy_project(root: &Path, copy: &Path) -> Outcome {
    let mut git = Command::new("git");
    let output = git.args(["ls-files", "-z", "-co", "--exclude-standard"]).current_dir(root).output().await?;
    if !output.status.success() {
        return Err("o git não listou os arquivos do projeto".into());
    }
    let files = String::from_utf8(output.stdout)?;
    // Arquivo apagado e ainda não confirmado aparece na lista, mas não existe.
    for file in files.split_terminator('\0').filter(|file| root.join(file).is_file()) {
        let destination = copy.join(file);
        fs::create_dir_all(destination.parent().ok_or("arquivo sem pasta")?)?;
        fs::copy(root.join(file), destination)?;
    }
    Ok(())
}

struct Run {
    success: bool,
    passed: usize,
    failed: Vec<String>,
}

async fn test(copy: &Path, target: [&str; 2]) -> Outcome<Run> {
    let log = copy.join("test.log");
    let output = File::create(&log)?;
    let mut command = cargo(copy);
    // Sem incremental: o rustc 1.97.1 cai ao reaproveitar o que compilou antes de o motor mudar.
    command.args(["test", "-p", "fetchrush-engine"]).args(target).env("CARGO_INCREMENTAL", "0");
    command.env("CARGO_TARGET_DIR", copy.join("target")).stdout(output.try_clone()?).stderr(output);
    let mut child = command.spawn()?;
    let status = timeout(TEST, child.wait()).await.map_err(|_| format!("{target:?} passou de 15 min"))??;
    let output = fs::read_to_string(log)?;
    if output.contains("could not compile") {
        return Err(format!("não compilou ({target:?}):\n{output}").into());
    }
    let tests = || output.lines().filter_map(|line| line.strip_prefix("test ")?.split_once(" ... "));
    Ok(Run {
        success: status.success(),
        passed: tests().filter(|(_, result)| *result == "ok").count(),
        failed: tests().filter(|(_, result)| *result == "FAILED").map(|(name, _)| name.to_owned()).collect(),
    })
}
