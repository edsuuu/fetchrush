//! Imagens da tela em `docs/evidencias/design`, comparadas a cada execução.
//! `UPDATE_SNAPSHOTS=1 cargo test -p puxa-app --test imagens` regrava depois de uma mudança.
//! Só no macOS: cada sistema desenha a letra um pouco diferente.
#![cfg(target_os = "macos")]

mod comum;

use comum::{Item, Janela, MIB, abrir, com_trechos, exemplos::download, mudar, muitos, no_ar, ocupada, quadro, sessao};
use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::{SnapshotOptions, SnapshotResults};
use puxa_app::ponte::{Lista, Quadro};
use puxa_motor::NaiveTime;
use puxa_motor::dominio::agenda::Agenda;
use puxa_motor::dominio::estado::{Fila, Situacao, Tema};

const TAMANHOS: [[f32; 2]; 3] = [[760.0, 560.0], [1100.0, 720.0], [1440.0, 900.0]];

fn fotografar(
    resultados: &mut SnapshotResults,
    cena: &str,
    itens: &[Item],
    tamanhos: &[[f32; 2]],
    preparar: impl Fn(&mut Janela),
) {
    for (tema, nome_do_tema) in [(Tema::Escuro, "escuro"), (Tema::Claro, "claro")] {
        for tamanho in tamanhos {
            let mut janela = abrir(quadro(itens.to_vec(), tema), *tamanho, 2.0);
            preparar(&mut janela);
            janela.run();
            gravar(resultados, &mut janela, &format!("app-{cena}-{nome_do_tema}-{}", tamanho[0]));
        }
    }
}

fn gravar(resultados: &mut SnapshotResults, janela: &mut Janela, nome: &str) {
    // Sem o ponteiro do último clique na imagem.
    janela.event(Event::PointerGone);
    janela.run();
    let pasta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/evidencias/design");
    janela.snapshot_options(nome, &SnapshotOptions::new().output_path(pasta));
    resultados.extend_harness(janela);
}

fn selecionar(janela: &mut Janela, nome: &str) {
    janela.get_all_by_label_contains(nome).next().unwrap().click();
    janela.run();
}

#[test]
fn lista_com_todos_os_estados() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "lista", &sessao(), &TAMANHOS, |janela| janela.state_mut().quadro.api = no_ar());
}

#[test]
fn vazia() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "vazia", &[], &TAMANHOS, |_| {});
}

#[test]
fn detalhe_de_cada_estado() {
    let mut resultados = SnapshotResults::new();
    let casos = [
        ("desconhecido", "acervo-de-mapas"),
        ("conectando", "big-buck-bunny"),
        ("na-fila", "tears-of-steel"),
        ("pausado", "debian-13"),
        ("erro", "atlas-ilustrado"),
        ("concluido-com-aviso", "partituras"),
        ("concluido", "inkscape"),
    ];
    for (cena, nome) in casos {
        let itens: Vec<Item> = sessao().into_iter().filter(|(uma, _)| uma.url.contains(nome)).collect();
        fotografar(&mut resultados, &format!("detalhe-{cena}"), &itens, &TAMANHOS[1..2], |janela| {
            selecionar(janela, nome)
        });
    }
}

#[test]
fn quem_espera_a_rede_diz_o_motivo_e_deixa_tentar_ja() {
    let mut resultados = SnapshotResults::new();
    let mut parado = com_trechos(download(1, "debian-13.iso", Situacao::NaFila), 900 * MIB, &[0.0, 0.5], &[0.4, 0.2]);
    parado.falha = Some("não foi possível falar com o servidor: Connection refused".to_owned());
    fotografar(&mut resultados, "detalhe-esperando-a-rede", &[(parado, None)], &TAMANHOS[1..2], |janela| {
        selecionar(janela, "debian-13");
        janela.get_by_label("Tentar agora");
        janela.get_by_label("Não foi possível falar com o servidor: Connection refused.");
        assert!(janela.query_by_label_contains("tenta de novo sozinho").is_some());
    });
}

#[test]
fn desconhecido_na_largura_minima() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "detalhe-desconhecido", &sessao(), &TAMANHOS[..1], |janela| {
        selecionar(janela, "acervo-de-mapas")
    });
}

#[test]
fn nome_de_200_caracteres_e_grafia_real() {
    let mut resultados = SnapshotResults::new();
    let mut itens: Vec<Item> = sessao().split_off(10);
    let fim = "-parte-07-de-12.tar.zst";
    let comeco: String = "gravacoes-de-campo-mata-atlantica-".repeat(6).chars().take(200 - fim.len()).collect();
    let longo = format!("{comeco}{fim}");
    let motivo = "não foi possível falar com o servidor: a conexão foi fechada antes do fim".to_owned();
    let com_erro = download(13, &longo, Situacao::Erro { motivo });
    itens.push((com_trechos(com_erro, 900 * MIB, &[0.0, 0.25, 0.5, 0.75], &[0.4, 0.2, 0.0, 0.1]), None));
    itens.push((download(14, "записи-птиц-весна.flac", Situacao::Pausado), None));
    fotografar(&mut resultados, "nome-longo", &itens, &TAMANHOS[..2], |janela| {
        selecionar(janela, "parte-07");
        janela.state_mut().quadro.queixa =
            Some("não deu para guardar a lista: disco: não há espaço livre no volume, libere espaço".to_owned());
    });
}

#[test]
fn cinco_mil_itens() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "cinco-mil", &muitos(5_000), &TAMANHOS[1..2], |janela| {
        janela.key_press(Key::End);
        janela.key_press(Key::PageUp);
        janela.run();
        for _ in 0..3 {
            janela.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
        }
    });
}

#[test]
fn adicionar_vazio_e_recusado() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "adicionar", &sessao(), &TAMANHOS[..2], |janela| {
        janela.key_press_modifiers(Modifiers::COMMAND, Key::N);
    });
    fotografar(&mut resultados, "adicionar-recusado", &sessao(), &TAMANHOS[1..2], |janela| {
        janela.event(Event::Paste("https://ana:senha@exemplo.org/a.iso".to_owned()));
        janela.run();
        janela.key_press(Key::Enter);
        janela.run();
        let motivo = "endereço inválido: usuário e senha no endereço não são aceitos";
        janela.state_mut().quadro.resposta = Some(Err(motivo.to_owned()));
    });
}

#[test]
fn remover_pela_metade() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "remover", &sessao(), &TAMANHOS[1..2], |janela| {
        selecionar(janela, "debian-13");
        janela.key_press(Key::Delete);
    });
}

#[test]
fn filas_e_agenda() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "filas", &sessao(), &TAMANHOS[..2], |janela| {
        mudar(janela, |retrato| {
            let hora = |texto| NaiveTime::parse_from_str(texto, "%H:%M").unwrap();
            let agenda = Agenda { inicio: hora("03:00"), parada: Some(hora("06:00")), dia: None };
            let fila = Fila { nome: "Madrugada".to_owned(), simultaneos: 2, ligada: false, agenda: Some(agenda) };
            retrato.estado.filas.push(fila);
        });
        janela.run();
        janela.get_by_label("Filas e agenda").click();
        janela.run();
        // A lateral tem a mesma aba; a do diálogo vem depois.
        janela.get_all_by_label("Madrugada (parada), 0").last().unwrap().click();
    });
}

/// A menor janela que o produto aceita.
#[test]
fn filas_na_menor_janela() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "filas-baixa", &sessao(), &[[760.0, 480.0]], |janela| {
        janela.get_by_label("Filas e agenda").click();
        janela.run();
        janela.get_by_label("Ligar e desligar por horário").click();
    });
}

#[test]
fn categorias_e_ajustes() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "categorias", &sessao(), &TAMANHOS[..2], |janela| {
        janela.get_by_role_and_label(Role::Button, "Categorias").click();
    });
    fotografar(&mut resultados, "ajustes", &sessao(), &TAMANHOS[..2], |janela| {
        janela.state_mut().quadro.api = no_ar();
        janela.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    });
    fotografar(&mut resultados, "porta-ocupada", &sessao(), &TAMANHOS[..2], |janela| {
        janela.state_mut().quadro.api = ocupada();
        janela.run();
        janela.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    });
    fotografar(&mut resultados, "porta-ocupada-barra", &sessao(), &TAMANHOS[..1], |janela| {
        janela.state_mut().quadro.api = ocupada();
    });
}

#[test]
fn lote_com_uma_linha_invalida() {
    let mut resultados = SnapshotResults::new();
    fotografar(&mut resultados, "lote", &sessao(), &TAMANHOS[..2], |janela| {
        let mut linhas: Vec<String> = (1..=20).map(|n| format!("https://exemplo.org/fita-{n:02}.flac")).collect();
        linhas[3] = "exemplo.org/sem-protocolo.flac".to_owned();
        janela.event(Event::Paste(linhas.join("\n")));
    });
}

/// Sem a lista não há tema guardado: vale o padrão, escuro.
#[test]
fn sem_a_lista() {
    let falhou = Lista::Falhou("não deu para ler a lista: permissão negada".to_owned());
    let mut resultados = SnapshotResults::new();
    for (cena, lista) in [("nao-abriu", falhou), ("ja-aberto", Lista::JaAberto)] {
        for tamanho in &TAMANHOS[..2] {
            let quadro = Quadro { lista: lista.clone(), serie: 1, ..Quadro::default() };
            let mut janela = abrir(quadro, *tamanho, 2.0);
            gravar(&mut resultados, &mut janela, &format!("app-{cena}-escuro-{}", tamanho[0]));
        }
    }
}
