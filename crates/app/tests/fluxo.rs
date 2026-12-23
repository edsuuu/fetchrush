//! A janela inteira com o motor de verdade, baixando do `puxa-falhas`.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use puxa_app::janela::Janela;
use puxa_app::ponte::{Lista, Pedido};
use puxa_falhas::{Corpo, Modo, Servidor, gerar};
use puxa_motor::Tempos;
use puxa_motor::dominio::estado::{Download, Situacao};

type Aberta = Harness<'static, Option<Janela>>;

fn abrir(dados: &Path) -> Aberta {
    let dados = dados.to_owned();
    let mut janela = Harness::builder().with_size([1100.0, 720.0]).build_ui_state(
        move |ui, janela: &mut Option<Janela>| {
            janela.get_or_insert_with(|| Janela::abrir(ui.ctx(), dados.clone(), Tempos::default())).desenhar(ui);
        },
        None,
    );
    esperar(&mut janela, "a lista abrir", |janela| !matches!(quadro(janela).lista, Lista::Abrindo));
    janela
}

fn quadro(janela: &Aberta) -> puxa_app::ponte::Quadro {
    janela.state().as_ref().unwrap().ponte().quadro()
}

fn downloads(janela: &Aberta) -> Vec<Download> {
    match quadro(janela).lista {
        Lista::Aberta(retrato) => retrato.estado.downloads.clone(),
        outra => panic!("a lista não abriu: {outra:?}"),
    }
}

fn esperar(janela: &mut Aberta, o_que: &str, pronto: impl Fn(&Aberta) -> bool) {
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

fn tecla(janela: &mut Aberta, tecla: Key) {
    janela.key_press(tecla);
    janela.run_steps(3);
}

/// Cola o endereço, escreve a pasta e confirma: só teclado.
fn adicionar(janela: &mut Aberta, url: String, pasta: &Path) {
    let quantos = downloads(janela).len();
    janela.event(Event::Paste(url));
    janela.run_steps(3);
    tecla(janela, Key::Tab);
    janela.event(Event::Text(pasta.to_str().unwrap().to_owned()));
    janela.run_steps(2);
    tecla(janela, Key::Enter);
    esperar(janela, "o download entrar", |janela| downloads(janela).len() == quantos + 1);
    esperar(janela, "o formulário fechar", |janela| janela.query_by_label("Cancelar").is_none());
}

fn situacao(janela: &Aberta, posicao: usize) -> Situacao {
    downloads(janela)[posicao].situacao.clone()
}

fn pastas() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let raiz = tempfile::tempdir().unwrap();
    let (dados, destino) = (raiz.path().join("dados"), raiz.path().join("destino"));
    fs::create_dir(&destino).unwrap();
    (raiz, dados, destino)
}

#[test]
fn baixa_pausa_fecha_reabre_retoma_e_confere_os_bytes() {
    let servidor = Servidor::na_faixa();
    let conteudo = gerar(5, 6 << 20);
    let modo = Modo { conteudo: conteudo.clone(), taxa: Some(400 << 10), ..Modo::default() };
    let rota = servidor.publicar("/Dados-v2.csv", modo);
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    adicionar(&mut janela, servidor.url("/Dados-v2.csv"), &destino);
    esperar(&mut janela, "a velocidade e os trechos", |janela| {
        janela.query_by_label_contains("Conexão 2:").is_some()
            && janela.query_all_by_label_contains("Dados-v2.csv, baixando").any(|_| true)
            && janela.query_all_by_label_contains("faltam").any(|_| true)
    });
    tecla(&mut janela, Key::Space);
    esperar(&mut janela, "pausar", |janela| situacao(janela, 0) == Situacao::Pausado);
    let baixados = downloads(&janela)[0].baixados;
    assert!(baixados > 0 && baixados < 6 << 20);
    drop(janela);

    rota.mudar(|modo| modo.taxa = None);
    let mut janela = abrir(&dados);
    assert_eq!(situacao(&janela, 0), Situacao::Pausado);
    assert!(downloads(&janela)[0].baixados >= baixados);
    tecla(&mut janela, Key::Space);
    esperar(&mut janela, "concluir", |janela| matches!(situacao(janela, 0), Situacao::Concluido { .. }));
    assert!(fs::read(destino.join("Dados-v2.csv")).unwrap() == conteudo[..], "os bytes não conferem");
    janela.get_by_label("O arquivo está inteiro na pasta.");
}

#[test]
fn sem_tamanho_conclui_com_aviso_e_sem_porcentagem_no_caminho() {
    let servidor = Servidor::na_faixa();
    let conteudo = gerar(6, 1 << 20);
    let modo = Modo { conteudo: conteudo.clone(), corpo: Corpo::AteFechar, taxa: Some(500 << 10), ..Modo::default() };
    servidor.publicar("/mapas.zip", modo);
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    adicionar(&mut janela, servidor.url("/mapas.zip"), &destino);
    esperar(&mut janela, "andar sem tamanho", |janela| {
        janela.query_by_label_contains("O servidor não informou o tamanho").is_some()
    });
    assert!(janela.query_all_by_label_contains("%").next().is_none());
    esperar(&mut janela, "concluir", |janela| matches!(situacao(janela, 0), Situacao::Concluido { .. }));
    assert!(!downloads(&janela)[0].avisos.is_empty());
    janela.get_by_label_contains("Abra o arquivo para conferir");
}

#[test]
fn erro_mostra_o_motivo_e_tentar_de_novo_funciona() {
    let servidor = Servidor::na_faixa();
    let modo = Modo { conteudo: gerar(7, 1 << 20), status: Some(404), ..Modo::default() };
    let rota = servidor.publicar("/a.iso", modo);
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    adicionar(&mut janela, servidor.url("/a.iso"), &destino);
    esperar(&mut janela, "o erro", |janela| matches!(situacao(janela, 0), Situacao::Erro { .. }));
    assert!(janela.query_all_by_label_contains("404").next().is_some());
    rota.mudar(|modo| modo.status = None);
    janela.get_by_label("Tentar de novo").click();
    esperar(&mut janela, "concluir", |janela| matches!(situacao(janela, 0), Situacao::Concluido { .. }));
}

#[test]
fn remover_apaga_o_parcial_so_quando_pedido() {
    let servidor = Servidor::na_faixa();
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    for (nome, apagar) in [("fica.iso", false), ("sai.iso", true)] {
        let modo = Modo { conteudo: gerar(8, 4 << 20), taxa: Some(200 << 10), ..Modo::default() };
        servidor.publicar(&format!("/{nome}"), modo);
        adicionar(&mut janela, servidor.url(&format!("/{nome}")), &destino);
        let parcial = destino.join(format!("{nome}.puxa"));
        esperar(&mut janela, "o parcial nascer", |janela| parcial.exists() && downloads(janela)[0].baixados > 0);
        tecla(&mut janela, Key::Delete);
        if apagar {
            janela.get_by_label_contains("Apagar também o que já baixou").click();
            janela.run_steps(2);
        }
        janela.get_all_by_label("Remover").last().unwrap().click();
        esperar(&mut janela, "sair da lista", |janela| downloads(janela).is_empty());
        if apagar {
            esperar(&mut janela, "o parcial sair", |_| !parcial.exists());
        }
        assert_eq!(parcial.exists(), !apagar, "{nome}");
    }
}

#[test]
fn a_segunda_janela_na_mesma_pasta_diz_que_ja_esta_aberta() {
    let (_raiz, dados, _) = pastas();
    let primeira = abrir(&dados);
    let segunda = abrir(&dados);
    segunda.get_by_label("A lista não abriu");
    assert!(segunda.query_all_by_label_contains("já está aberto").next().is_some());
    drop(primeira);
}

#[test]
fn o_tema_escolhido_continua_depois_de_reabrir() {
    let (_raiz, dados, _) = pastas();
    let mut janela = abrir(&dados);
    janela.get_by_label("Usar tema claro").click();
    esperar(&mut janela, "o tema claro", |janela| janela.query_by_label("Usar tema escuro").is_some());
    drop(janela);
    abrir(&dados).get_by_label("Usar tema escuro");
}

#[test]
fn pausar_tudo_para_a_fila_e_quem_anda() {
    let servidor = Servidor::na_faixa();
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    for nome in ["/a.iso", "/b.iso"] {
        let modo = Modo { conteudo: gerar(9, 4 << 20), taxa: Some(200 << 10), ..Modo::default() };
        servidor.publicar(nome, modo);
        adicionar(&mut janela, servidor.url(nome), &destino);
    }
    janela.get_by_label("Pausar tudo").click();
    esperar(&mut janela, "parar tudo", |janela| {
        downloads(janela).iter().all(|download| download.situacao == Situacao::Pausado)
    });
    // Pedido direto, para o teste também cobrir a retomada de vários de uma vez.
    let ids = downloads(&janela).iter().map(|download| download.id).collect();
    janela.state().as_ref().unwrap().ponte().pedir(Pedido::Retomar(ids));
    esperar(&mut janela, "voltar", |janela| {
        downloads(janela).iter().all(|download| download.situacao != Situacao::Pausado)
    });
    janela.key_press_modifiers(Modifiers::COMMAND, Key::A);
    janela.run_steps(2);
    janela.get_by_label("2 downloads selecionados");
}
