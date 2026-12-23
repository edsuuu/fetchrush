//! A tela pela árvore de acessibilidade: o que o leitor de tela e o teclado alcançam.

mod comum;

use std::path::PathBuf;

use comum::{Janela, abrir, linhas, mudar, muitos, no_ar, ocupada, pedidos, quadro, selecionadas, sessao};
use eframe::egui::accesskit::{Action, Role};
use eframe::egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{By, NodeT, Queryable};
use puxa_app::ponte::{Lista, Pedido, Quadro};
use puxa_motor::dominio::estado::{Situacao, Tema};

const TAMANHO: [f32; 2] = [1100.0, 720.0];

fn sessao_aberta() -> Janela {
    abrir(quadro(sessao(), Tema::Escuro), TAMANHO, 1.0)
}

fn tecla(janela: &mut Janela, tecla: Key) {
    janela.key_press(tecla);
    janela.run();
}

fn com(janela: &mut Janela, modificador: Modifiers, tecla: Key) {
    janela.key_press_modifiers(modificador, tecla);
    janela.run();
}

fn focado(janela: &Janela) -> String {
    let no = janela.query_all(By::new().predicate(|no| no.is_focused())).next().expect("ninguém com foco");
    no.accesskit_node().label().unwrap_or_default()
}

/// Tudo que se clica ou recebe foco e não diz o que é.
fn sem_nome<Estado>(janela: &egui_kittest::Harness<'_, Estado>) -> Vec<String> {
    let mudo = |no: &egui_kittest::kittest::AccessKitNode<'_>| {
        let dados = no.data();
        let age = dados.supports_action(Action::Click) || dados.supports_action(Action::Focus);
        age && no.label().is_none_or(|nome| nome.trim().is_empty())
    };
    let nos = janela.root().children_recursive().filter(|no| mudo(&no.accesskit_node()));
    nos.map(|no| format!("{:?} em {:?}", no.accesskit_node().role(), no.rect())).collect()
}

#[test]
fn ja_aberto_avisa_e_fecha_pelo_teclado() {
    let mut janela = abrir(Quadro { lista: Lista::JaAberto, ..Quadro::default() }, TAMANHO, 1.0);
    janela.get_by_label("O Puxa já está aberto");
    tab_ate(&mut janela, "Fechar");
    tecla(&mut janela, Key::Space);
    assert_eq!(pedidos(&mut janela), [Pedido::Fechar]);
}

/// Critério 21: o que abre pela barra também abre pelo teclado, com o foco à vista no formulário.
#[test]
fn filas_categorias_e_ajustes_abrem_so_com_tab_e_guardam_o_foco_dentro() {
    let mut janela = sessao_aberta();
    for (botao, primeiro) in [("Filas e agenda", "Fechar"), ("Categorias", "Fechar"), ("Ajustes", "Cancelar")] {
        tab_ate(&mut janela, botao);
        tecla(&mut janela, Key::Space);
        assert_eq!(focado(&janela), primeiro, "{botao}");
        tecla(&mut janela, Key::Escape);
    }
    assert!(pedidos(&mut janela).is_empty(), "abrir e desistir não pede nada");
}

/// Na menor janela o formulário não cabe: o Tab rola até o campo, e os botões continuam à vista.
#[test]
fn na_menor_janela_o_tab_rola_o_formulario_ate_o_campo() {
    let mut janela = abrir(quadro(sessao(), Tema::Escuro), [760.0, 480.0], 1.0);
    janela.get_by_label("Filas e agenda").click();
    janela.run();
    janela.get_by_label("Ligar e desligar por horário").click();
    janela.run();
    let botoes = janela.get_by_label("Salvar fila").rect();
    assert!(botoes.bottom() < 480.0, "os botões aparecem: {botoes:?}");
    tab_ate(&mut janela, "Só num dia");
    janela.run();
    let campo = janela.get_by_label("Só num dia").rect();
    assert!(campo.bottom() <= botoes.top(), "o campo com o foco ficou escondido: {campo:?} {botoes:?}");
}

/// Tab até o controle com esse nome. Falha se der a volta sem achar.
fn tab_ate(janela: &mut Janela, nome: &str) {
    for _ in 0..60 {
        tecla(janela, Key::Tab);
        if focado(janela) == nome {
            return;
        }
    }
    panic!("o Tab não chega em {nome}");
}

#[test]
fn nenhum_controle_sem_nome_em_nenhum_estado() {
    let conferir = |janela: &Janela, cena: &str| {
        let sem_nome = sem_nome(janela);
        assert!(sem_nome.is_empty(), "{cena}: {sem_nome:?}");
    };
    for tema in [Tema::Escuro, Tema::Claro] {
        for tamanho in [[760.0, 560.0], TAMANHO] {
            conferir(&abrir(quadro(Vec::new(), tema), tamanho, 1.0), "vazia");
            let mut janela = abrir(quadro(sessao(), tema), tamanho, 1.0);
            for passo in 0..sessao().len() {
                conferir(&janela, &format!("detalhe {passo}"));
                tecla(&mut janela, Key::ArrowDown);
            }
            janela.state_mut().quadro.queixa = Some("disco cheio".to_owned());
            janela.run();
            conferir(&janela, "queixa");
            com(&mut janela, Modifiers::COMMAND, Key::A);
            tecla(&mut janela, Key::Delete);
            conferir(&janela, "remover");
            tecla(&mut janela, Key::Escape);
            com(&mut janela, Modifiers::COMMAND, Key::N);
            conferir(&janela, "adicionar");
            janela.event(Event::Text("https://exemplo.org/a.iso".to_owned()));
            com(&mut janela, Modifiers::SHIFT, Key::Enter);
            janela.event(Event::Text("errado".to_owned()));
            janela.run();
            conferir(&janela, "lote com erro");
            tecla(&mut janela, Key::Escape);
            janela.get_by_label("Filas e agenda").click();
            janela.run();
            janela.get_by_label("Ligar e desligar por horário").click();
            janela.run();
            conferir(&janela, "filas");
            janela.get_by_label("Nova fila").click();
            janela.run();
            conferir(&janela, "fila nova");
            tecla(&mut janela, Key::Escape);
            janela.get_by_role_and_label(Role::Button, "Categorias").click();
            janela.run();
            conferir(&janela, "categorias");
            tecla(&mut janela, Key::Escape);
            for api in [no_ar(), ocupada()] {
                janela.state_mut().quadro.api = api;
                janela.run();
                conferir(&janela, "barra com a extensão");
                com(&mut janela, Modifiers::COMMAND, Key::Comma);
                conferir(&janela, "ajustes");
                tecla(&mut janela, Key::Escape);
                assert!(janela.query_by_label("Porta").is_none(), "o Esc fecha os ajustes");
            }
        }
    }
    let falhou = Quadro { lista: Lista::Falhou("sem permissão".to_owned()), ..Quadro::default() };
    let ja_aberto = Quadro { lista: Lista::JaAberto, ..Quadro::default() };
    for quadro in [Quadro::default(), falhou, ja_aberto] {
        conferir(&abrir(quadro, TAMANHO, 1.0), "sem lista");
    }
}

#[test]
fn a_linha_diz_estado_progresso_velocidade_tempo_e_motivo() {
    let janela = abrir(quadro(sessao(), Tema::Escuro), [1440.0, 900.0], 1.0);
    let nomes: Vec<String> = linhas(&janela).into_iter().map(|(nome, _)| nome).collect();
    let esperadas = [
        "ubuntu-26.04-desktop-arm64.iso, baixando, 73% de 4,7 GiB, 48,0 MiB/s, faltam 26 s",
        "acervo-de-mapas-1970.zip, baixando, 187,0 MiB baixados, tamanho não informado, 2,3 MiB/s, não retoma",
        "big-buck-bunny-1080p.mp4, conectando",
        "tears-of-steel-4k.webm, na fila",
        "debian-13.2.0-amd64-netinst.iso, pausado, 50% de 784,0 MiB",
        "inkscape-1.5.dmg, concluído, 143,0 MiB",
    ];
    for esperada in esperadas {
        assert!(nomes.iter().any(|nome| nome == esperada), "falta {esperada:?} em {nomes:#?}");
    }
    let com_erro = nomes.iter().find(|nome| nome.starts_with("atlas")).unwrap();
    assert!(com_erro.contains("o servidor entregou menos do que anunciou"));
    let com_aviso = nomes.iter().find(|nome| nome.starts_with("partituras")).unwrap();
    assert!(com_aviso.len() > "partituras-dominio-publico.tar.gz, concluído, 38,0 MiB".len(), "{com_aviso}");
}

#[test]
fn tamanho_desconhecido_nunca_vira_porcentagem() {
    let so_ele = sessao().into_iter().filter(|(download, _)| download.id == 3).collect();
    let janela = abrir(quadro(so_ele, Tema::Escuro), TAMANHO, 1.0);
    assert!(janela.query_all_by_label_contains("%").next().is_none());
    janela.get_by_label_contains("O servidor não informou o tamanho");
}

#[test]
fn nomes_que_so_mudam_na_caixa_continuam_diferentes_na_lista_e_no_detalhe() {
    let mut janela = abrir(quadro(sessao().split_off(10), Tema::Escuro), TAMANHO, 1.0);
    for nome in ["Dados-v2.csv", "dados-V2.csv"] {
        let linha = janela
            .get_all_by_role(Role::Row)
            .find(|linha| linha.accesskit_node().label().is_some_and(|rotulo| rotulo.starts_with(nome)));
        linha.expect(nome).click();
        janela.run();
        assert_eq!(selecionadas(&janela), [nome]);
        // O título do detalhe é o único texto com o nome e mais nada.
        janela.get_by_label(nome);
    }
    assert!(janela.query_all_by_label_contains("DADOS").next().is_none());
}

#[test]
fn cinco_mil_itens_desenham_so_as_linhas_a_vista() {
    let mut janela = abrir(quadro(muitos(5_000), Tema::Escuro), TAMANHO, 1.0);
    let desenhadas = linhas(&janela).len();
    assert!((5..=20).contains(&desenhadas), "{desenhadas} linhas");
    tecla(&mut janela, Key::End);
    let nomes = linhas(&janela);
    assert!(nomes.len() <= 20);
    assert!(nomes.last().unwrap().0.starts_with("gravacao-de-campo-04999"), "{nomes:?}");
    assert_eq!(selecionadas(&janela), ["gravacao-de-campo-04999.flac"]);
    assert!(focado(&janela).starts_with("gravacao-de-campo-04999"));
}

#[test]
fn setas_shift_e_comando_a_selecionam() {
    let mut janela = sessao_aberta();
    assert_eq!(selecionadas(&janela), ["ubuntu-26.04-desktop-arm64.iso"]);
    tecla(&mut janela, Key::ArrowDown);
    assert_eq!(selecionadas(&janela), ["blender-5.0-linux-x64.tar.xz"]);
    com(&mut janela, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(selecionadas(&janela), ["blender-5.0-linux-x64.tar.xz", "acervo-de-mapas-1970.zip"]);
    tecla(&mut janela, Key::Home);
    assert_eq!(selecionadas(&janela), ["ubuntu-26.04-desktop-arm64.iso"]);
    com(&mut janela, Modifiers::COMMAND, Key::A);
    janela.get_by_label("12 downloads selecionados");
}

#[test]
fn espaco_pausa_quem_anda_e_retoma_quem_parou() {
    let mut janela = sessao_aberta();
    tecla(&mut janela, Key::Space);
    assert_eq!(pedidos(&mut janela), [Pedido::Pausar(vec![1])]);
    mudar(&mut janela, |retrato| {
        retrato.estado.downloads[0].situacao = Situacao::Pausado;
        retrato.ritmos.remove(&1);
    });
    janela.run();
    tecla(&mut janela, Key::Space);
    assert_eq!(pedidos(&mut janela), [Pedido::Retomar(vec![1])]);
}

#[test]
fn todas_as_acoes_saem_so_com_tab_e_espaco() {
    let mut janela = sessao_aberta();
    tab_ate(&mut janela, "Pausar");
    tecla(&mut janela, Key::Space);
    tab_ate(&mut janela, "Pausar tudo");
    tecla(&mut janela, Key::Enter);
    tab_ate(&mut janela, "Usar tema claro");
    tecla(&mut janela, Key::Space);
    tab_ate(&mut janela, "Abrir pasta");
    tecla(&mut janela, Key::Space);
    let feitos = pedidos(&mut janela);
    assert_eq!(feitos.len(), 4, "{feitos:?}");
    assert_eq!(feitos[..2], [Pedido::Pausar(vec![1]), Pedido::PausarTudo]);
    assert!(matches!(&feitos[2], Pedido::Ajustar(ajustes) if ajustes.tema == Tema::Claro));
    assert_eq!(feitos[3], Pedido::MostrarNaPasta(PathBuf::from("Downloads/Programas")));

    tab_ate(&mut janela, "Remover");
    tecla(&mut janela, Key::Space);
    assert_eq!(focado(&janela), "Cancelar", "remover começa no lado seguro");
    tab_ate(&mut janela, "Apagar também o que já baixou (3,4 GiB)");
    tecla(&mut janela, Key::Space);
    tab_ate(&mut janela, "Remover");
    tecla(&mut janela, Key::Space);
    assert_eq!(pedidos(&mut janela), [Pedido::Remover { ids: vec![1], apagar_parcial: true }]);
}

/// Nos formulários o Enter sem foco confirma. Aqui não: remover só pelo botão.
#[test]
fn enter_depois_de_um_clique_nao_remove() {
    let mut janela = sessao_aberta();
    tecla(&mut janela, Key::Delete);
    janela.get_by_label_contains("Apagar também").click();
    janela.run();
    tecla(&mut janela, Key::Enter);
    assert!(pedidos(&mut janela).is_empty());
    janela.get_by_label("Cancelar");
}

#[test]
fn delete_nao_apaga_o_parcial_sem_pedir_e_esc_desiste() {
    let mut janela = sessao_aberta();
    tecla(&mut janela, Key::Delete);
    tecla(&mut janela, Key::Escape);
    assert!(pedidos(&mut janela).is_empty());
    assert!(focado(&janela).starts_with("ubuntu"), "o foco volta para a linha");
    tecla(&mut janela, Key::Delete);
    tab_ate(&mut janela, "Remover");
    tecla(&mut janela, Key::Space);
    assert_eq!(pedidos(&mut janela), [Pedido::Remover { ids: vec![1], apagar_parcial: false }]);
}

#[test]
fn adicionar_pelo_teclado_espera_a_resposta_mostra_a_recusa_e_leva_ao_item() {
    let mut janela = sessao_aberta();
    com(&mut janela, Modifiers::COMMAND, Key::N);
    assert_eq!(focado(&janela), "Endereço");
    janela.event(Event::Text("https://exemplo.org/a.iso".to_owned()));
    janela.run();
    tecla(&mut janela, Key::Enter);
    let urls = vec!["https://exemplo.org/a.iso".to_owned()];
    let pedido = Pedido::Adicionar { urls, pasta: None, fila: None };
    assert_eq!(pedidos(&mut janela), [pedido]);
    // Enquanto espera, Enter de novo não repete o pedido nem cancela.
    tecla(&mut janela, Key::Enter);
    assert!(pedidos(&mut janela).is_empty());
    janela.get_by_label("Adicionando…");

    janela.state_mut().quadro.resposta = Some(Err("endereço inválido".to_owned()));
    janela.run();
    assert!(janela.query_all_by_label("Endereço inválido.").next().is_some());
    assert_eq!(focado(&janela), "Endereço");
    janela.state_mut().quadro.resposta = None;
    tecla(&mut janela, Key::Enter);
    assert_eq!(pedidos(&mut janela).len(), 1);
    mudar(&mut janela, |retrato| {
        retrato.estado.downloads.push(comum::exemplos::download(77, "a.iso", Situacao::Conectando));
    });
    janela.state_mut().quadro.resposta = Some(Ok(77));
    janela.run();
    assert_eq!(selecionadas(&janela), ["a.iso"]);
    assert!(focado(&janela).starts_with("a.iso"));
}

#[test]
fn colar_um_endereco_abre_o_formulario_e_outro_texto_explica() {
    let mut janela = sessao_aberta();
    janela.event(Event::Paste("uma frase qualquer".to_owned()));
    janela.run();
    assert!(janela.query_all_by_label_contains("não é um endereço").next().is_some());
    janela.event(Event::Paste(" https://exemplo.org/a.iso\n".to_owned()));
    janela.run();
    tecla(&mut janela, Key::Enter);
    assert!(
        matches!(&pedidos(&mut janela)[..], [Pedido::Adicionar { urls, .. }] if urls[..] == ["https://exemplo.org/a.iso"])
    );
}

#[test]
fn clique_na_coluna_ordena_e_o_filtro_nao_deixa_selecao_escondida() {
    let mut janela = sessao_aberta();
    let primeira = |janela: &Janela| linhas(janela)[0].0.split(',').next().unwrap().to_owned();
    let clicar = |janela: &mut Janela| {
        janela.get_by_role_and_label(Role::ColumnHeader, "Nome").click();
        janela.run();
        primeira(janela)
    };
    assert_eq!(clicar(&mut janela), "acervo-de-mapas-1970.zip");
    assert_eq!(clicar(&mut janela), "ubuntu-26.04-desktop-arm64.iso");
    assert_eq!(clicar(&mut janela), "ubuntu-26.04-desktop-arm64.iso");

    janela.get_by_label_contains("Pausados").click();
    janela.run();
    assert_eq!(linhas(&janela).len(), 1);
    assert!(selecionadas(&janela).is_empty());
    tecla(&mut janela, Key::Delete);
    assert!(janela.query_by_label("Cancelar").is_none(), "nada selecionado, nada a remover");
}

/// O `egui_kittest` não acusa uma área clicável desenhada à mão que esqueceu o nome.
#[test]
fn area_clicavel_sem_nome_seria_acusada() {
    let janela = egui_kittest::Harness::builder().with_accessibility_check(false).build_ui(|ui| {
        ui.allocate_response([40.0, 20.0].into(), eframe::egui::Sense::click());
    });
    assert_eq!(sem_nome(&janela).len(), 1);
}
