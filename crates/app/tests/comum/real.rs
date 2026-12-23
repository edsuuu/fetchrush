//! A janela inteira com o motor de verdade, para os testes que baixam do `puxa-falhas`.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use puxa_app::janela::Janela;
use puxa_app::ponte::{Lista, Quadro, Retrato};
use puxa_motor::Tempos;
use puxa_motor::dominio::estado::Download;

pub type Aberta = Harness<'static, Option<Janela>>;

pub fn abrir(dados: &Path) -> Aberta {
    abrir_com(dados, false)
}

pub fn abrir_com(dados: &Path, com_api: bool) -> Aberta {
    let dados = dados.to_owned();
    let mut janela = Harness::builder().with_size([1100.0, 720.0]).build_ui_state(
        move |ui, janela: &mut Option<Janela>| {
            let nova = || Janela::abrir(ui.ctx(), dados.clone(), Tempos::default(), com_api);
            janela.get_or_insert_with(nova).desenhar(ui);
        },
        None,
    );
    esperar(&mut janela, "a lista abrir", |janela| !matches!(quadro(janela).lista, Lista::Abrindo));
    janela
}

pub fn quadro(janela: &Aberta) -> Quadro {
    janela.state().as_ref().unwrap().ponte().quadro()
}

pub fn retrato(janela: &Aberta) -> std::sync::Arc<Retrato> {
    match quadro(janela).lista {
        Lista::Aberta(retrato) => retrato,
        outra => panic!("a lista não abriu: {outra:?}"),
    }
}

pub fn downloads(janela: &Aberta) -> Vec<Download> {
    retrato(janela).estado.downloads.clone()
}

pub fn esperar(janela: &mut Aberta, o_que: &str, pronto: impl Fn(&Aberta) -> bool) {
    let limite = Instant::now() + Duration::from_secs(30);
    loop {
        janela.step();
        if pronto(janela) {
            janela.step();
            return;
        }
        assert!(Instant::now() < limite, "passou de 30 s esperando {o_que}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn tecla(janela: &mut Aberta, tecla: Key) {
    janela.key_press(tecla);
    janela.run_steps(3);
}

pub fn colar(janela: &mut Aberta, texto: String) {
    janela.event(Event::Paste(texto));
    janela.run_steps(3);
}

/// O controle com esse nome, e não o rótulo escrito em cima dele.
fn controle<'a>(janela: &'a Aberta, nome: &'a str) -> egui_kittest::Node<'a> {
    let mut todos = janela.get_all_by_label(nome);
    todos.find(|no| no.accesskit_node().role() != Role::Label).unwrap_or_else(|| panic!("sem controle {nome}"))
}

/// Escreve por cima do que o campo tiver, como quem chegou nele pelo teclado.
pub fn escrever(janela: &mut Aberta, campo: &str, texto: &str) {
    controle(janela, campo).focus();
    janela.run_steps(2);
    janela.key_press_modifiers(Modifiers::COMMAND, Key::A);
    janela.run_steps(1);
    janela.event(Event::Text(texto.to_owned()));
    janela.run_steps(2);
}

/// Aperta o controle com esse nome.
pub fn apertar(janela: &mut Aberta, nome: &str) {
    controle(janela, nome).click();
    janela.run_steps(3);
}

/// Cola o endereço, escreve a pasta e confirma: só teclado.
pub fn adicionar(janela: &mut Aberta, url: String, pasta: &Path) {
    let quantos = downloads(janela).len();
    colar(janela, url);
    tecla(janela, Key::Tab);
    janela.event(Event::Text(pasta.to_str().unwrap().to_owned()));
    janela.run_steps(2);
    tecla(janela, Key::Enter);
    esperar(janela, "o download entrar", |janela| downloads(janela).len() == quantos + 1);
    esperar(janela, "o formulário fechar", |janela| janela.query_by_label("Cancelar").is_none());
}

/// A pasta temporária, a de dados e a de destino dentro dela.
pub fn pastas() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let raiz = tempfile::tempdir().unwrap();
    let (dados, destino) = (raiz.path().join("dados"), raiz.path().join("destino"));
    fs::create_dir(&destino).unwrap();
    (raiz, dados, destino)
}
