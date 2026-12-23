//! Filas, agenda, categorias, ajustes, lote e a porta da extensão, pela tela e com o motor de verdade.

#[path = "comum/real.rs"]
mod real;

use std::fs;

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use puxa_app::ponte::EstadoDaApi;
use puxa_falhas::{Modo, Servidor, escutar_na_faixa, gerar};
use puxa_motor::dominio::estado::{Download, Situacao, Tema};
use puxa_motor::{Servico, Tempos};
use real::{Aberta, abrir, abrir_com, apertar, colar, downloads, escrever, esperar, pastas, quadro, retrato, tecla};

fn anda(download: &Download) -> bool {
    matches!(download.situacao, Situacao::Conectando | Situacao::Baixando)
}

/// Se a tela diz isto em algum lugar.
fn diz(janela: &Aberta, trecho: &str) -> bool {
    janela.query_all_by_label_contains(trecho).next().is_some()
}

fn concluido(download: &Download) -> bool {
    matches!(download.situacao, Situacao::Concluido { .. })
}

/// `quantos` caminhos diferentes no servidor, em linhas, como quem copiou uma lista.
fn publicar(servidor: &Servidor, quantos: usize, tamanho: usize, taxa: Option<u64>) -> Vec<String> {
    let publicar = |numero| {
        let caminho = format!("/parte-{numero:02}.bin");
        let modo = Modo { conteudo: gerar(numero as u64, tamanho), taxa, ..Modo::default() };
        servidor.publicar(&caminho, modo);
        servidor.url(&caminho)
    };
    (0..quantos).map(publicar).collect()
}

/// Define a pasta padrão pela tela de ajustes: nada de teste vai para a pasta Downloads de verdade.
fn pasta_padrao(janela: &mut Aberta, pasta: &std::path::Path) {
    apertar(janela, "Ajustes");
    escrever(janela, "Pasta padrão", pasta.to_str().unwrap());
    apertar(janela, "Salvar");
    esperar(janela, "os ajustes fecharem", |janela| !diz(janela, "Pasta padrão"));
    assert_eq!(retrato(janela).estado.ajustes.pasta_padrao.as_deref(), Some(pasta));
}

/// Critério 19.
#[test]
fn vinte_linhas_coladas_viram_vinte_downloads_e_a_linha_invalida_segura_o_lote() {
    let servidor = Servidor::na_faixa();
    let enderecos = publicar(&servidor, 20, 32 << 10, None);
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    pasta_padrao(&mut janela, &destino);

    let mut com_erro = enderecos.clone();
    com_erro.insert(7, "isto não é um endereço".to_owned());
    colar(&mut janela, com_erro.join("\n"));
    assert!(diz(&janela, "Linha 8: endereço incompleto"));
    assert!(diz(&janela, "Nada é adicionado"));
    tecla(&mut janela, Key::Enter);
    janela.run_steps(20);
    assert!(downloads(&janela).is_empty(), "com uma linha inválida, nada entra");

    escrever(&mut janela, "Endereço", &enderecos.join("\n"));
    janela.get_by_label("Adicionar 20 downloads");
    assert!(janela.query_by_label_contains("Linha ").is_none());
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "os vinte entrarem", |janela| downloads(janela).len() == 20);
    esperar(&mut janela, "o formulário fechar", |janela| janela.query_by_label("Cancelar").is_none());
    assert!(downloads(&janela).iter().all(|download| download.fila.as_deref() == Some("Principal")));
    esperar(&mut janela, "os vinte concluírem", |janela| downloads(janela).iter().all(concluido));
}

/// Critérios 15 e 21: os dois de cada vez, e parar e iniciar só com o teclado.
#[test]
fn fila_de_dois_nunca_passa_de_dois_e_para_e_volta_pelo_teclado() {
    let servidor = Servidor::na_faixa();
    let enderecos = publicar(&servidor, 5, 1 << 20, Some(300 << 10));
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    pasta_padrao(&mut janela, &destino);
    apertar(&mut janela, "Filas e agenda");
    escrever(&mut janela, "Downloads ao mesmo tempo", "2");
    apertar(&mut janela, "Salvar fila");
    esperar(&mut janela, "salvar", |janela| diz(janela, "Fila salva."));
    tecla(&mut janela, Key::Escape);

    colar(&mut janela, enderecos.join("\n"));
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "dois andando", |janela| downloads(janela).iter().filter(|d| anda(d)).count() == 2);

    abrir_filas_pelo_teclado(&mut janela);
    tab_ate(&mut janela, "Parar fila");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "a fila parar", |janela| !downloads(janela).iter().any(anda));
    let guardado: u64 = downloads(&janela).iter().map(|download| download.baixados).sum();
    assert!(guardado > 0, "parar a fila guarda o progresso");
    assert!(downloads(&janela).iter().all(|download| download.situacao == Situacao::NaFila));
    assert!(janela.query_all_by_label_contains("Principal (parada)").next().is_some());

    tab_ate(&mut janela, "Iniciar fila");
    tecla(&mut janela, Key::Enter);
    tecla(&mut janela, Key::Escape);
    esperar(&mut janela, "todos concluírem", |janela| {
        assert!(downloads(janela).iter().filter(|d| anda(d)).count() <= 2, "passou de 2 ao mesmo tempo");
        downloads(janela).iter().all(concluido)
    });
}

/// Critério 16: uma janela que contém o agora liga a fila que a pessoa parou.
#[test]
fn horario_salvo_pela_tela_liga_a_fila_parada() {
    let (_raiz, dados, _) = pastas();
    let mut janela = abrir(&dados);
    apertar(&mut janela, "Filas e agenda");
    apertar(&mut janela, "Parar fila");
    esperar(&mut janela, "parar", |janela| !retrato(janela).estado.filas[0].ligada);
    apertar(&mut janela, "Ligar e desligar por horário");
    escrever(&mut janela, "Início", "00:00");
    escrever(&mut janela, "Parada", "00:00");
    apertar(&mut janela, "Salvar fila");
    assert!(diz(&janela, "iguais"));
    escrever(&mut janela, "Parada", "23:59");
    apertar(&mut janela, "Salvar fila");
    // Às 23:59 em ponto a janela está fechada: é o único minuto em que este teste não vale.
    esperar(&mut janela, "a agenda ligar", |janela| retrato(janela).estado.filas[0].ligada);
    let agenda = retrato(&janela).estado.filas[0].agenda.unwrap();
    assert_eq!(agenda.parada.unwrap().to_string(), "23:59:00");
}

/// Com o motor real, "Só num dia" no passado desligava a fila e sumia, com "Fila salva." na tela.
#[test]
fn horario_de_um_dia_que_ja_passou_e_recusado_e_a_fila_segue() {
    let (_raiz, dados, _) = pastas();
    let mut janela = abrir(&dados);
    apertar(&mut janela, "Filas e agenda");
    apertar(&mut janela, "Ligar e desligar por horário");
    escrever(&mut janela, "Início", "03:00");
    escrever(&mut janela, "Parada", "06:00");
    apertar(&mut janela, "Só num dia");
    escrever(&mut janela, "Dia", "01/01/2020");
    apertar(&mut janela, "Salvar fila");
    esperar(&mut janela, "a recusa", |janela| diz(janela, "Esse horário já passou"));
    let fila = &retrato(&janela).estado.filas[0];
    assert!(fila.ligada && fila.agenda.is_none(), "{fila:?}");
}

#[test]
fn enter_num_campo_salva_e_nunca_descarta() {
    let (_raiz, dados, _) = pastas();
    let mut janela = abrir(&dados);

    apertar(&mut janela, "Ajustes");
    escrever(&mut janela, "Conexões por download", "99");
    tecla(&mut janela, Key::Enter);
    tecla(&mut janela, Key::Enter);
    assert!(diz(&janela, "1 a 16"), "o segundo Enter não pode fechar o que não foi salvo");
    escrever(&mut janela, "Conexões por download", "4");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar e fechar", |janela| !diz(janela, "Pasta padrão"));
    assert_eq!(retrato(&janela).estado.ajustes.conexoes, 4);

    apertar(&mut janela, "Filas e agenda");
    escrever(&mut janela, "Downloads ao mesmo tempo", "5");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar a fila", |janela| diz(janela, "Fila salva."));
    assert_eq!(retrato(&janela).estado.filas[0].simultaneos, 5);
    tecla(&mut janela, Key::Escape);

    apertar(&mut janela, "Categorias");
    apertar(&mut janela, "Nova categoria");
    escrever(&mut janela, "Nome", "Mapas");
    escrever(&mut janela, "Extensões", "gpx");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar a categoria", |janela| diz(janela, "Categoria salva."));
    assert!(retrato(&janela).estado.categorias.iter().any(|categoria| categoria.nome == "Mapas"));
}

/// O clique tira o foco do campo. O Enter seguinte confirma, e nunca aperta o botão que descarta.
#[test]
fn enter_depois_de_um_clique_confirma_e_nunca_descarta() {
    let servidor = Servidor::na_faixa();
    let endereco = publicar(&servidor, 1, 64 << 10, None).remove(0);
    let (_raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    pasta_padrao(&mut janela, &destino);

    colar(&mut janela, endereco);
    apertar(&mut janela, "Esperar a vez na fila Principal");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "o download entrar", |janela| downloads(janela).len() == 1);
    esperar(&mut janela, "o formulário fechar", |janela| janela.query_by_label("Cancelar").is_none());

    apertar(&mut janela, "Ajustes");
    escrever(&mut janela, "Conexões por download", "4");
    apertar(&mut janela, "Claro");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar e fechar", |janela| !diz(janela, "Pasta padrão"));
    let ajustes = retrato(&janela).estado.ajustes.clone();
    assert_eq!((ajustes.conexoes, ajustes.tema), (4, Tema::Claro));

    // Num texto, onde não há o que apertar.
    apertar(&mut janela, "Ajustes");
    escrever(&mut janela, "Conexões por download", "6");
    janela.get_by_label_contains("Vale para a soma de todos").click();
    janela.run_steps(3);
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar e fechar", |janela| !diz(janela, "Pasta padrão"));
    assert_eq!(retrato(&janela).estado.ajustes.conexoes, 6);

    apertar(&mut janela, "Filas e agenda");
    escrever(&mut janela, "Downloads ao mesmo tempo", "5");
    apertar(&mut janela, "Ligar e desligar por horário");
    tecla(&mut janela, Key::Enter);
    assert!(diz(&janela, "Início: escreva a hora"), "falta a hora, e o formulário continua aberto");
    escrever(&mut janela, "Início", "03:00");
    apertar(&mut janela, "Todo dia");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar a fila", |janela| diz(janela, "Fila salva."));
    let fila = retrato(&janela).estado.filas[0].clone();
    assert!(fila.simultaneos == 5 && fila.agenda.is_some(), "{fila:?}");

    // O botão se desliga enquanto salva e perde o foco: o segundo Enter também não fecha.
    escrever(&mut janela, "Início", "04:00");
    tab_ate(&mut janela, "Salvar fila");
    tecla(&mut janela, Key::Enter);
    esperar(&mut janela, "salvar a fila", |janela| diz(janela, "Fila salva."));
    tecla(&mut janela, Key::Enter);
    assert!(diz(&janela, "Downloads ao mesmo tempo"), "o diálogo continua aberto");
}

/// Sem foco depois do clique, o Tab entra no diálogo e não sai dele, nos dois sentidos.
#[test]
fn depois_de_um_clique_o_tab_continua_preso_no_dialogo() {
    let (_raiz, dados, _) = pastas();
    let mut janela = abrir(&dados);
    for (dialogo, controle) in [("Ajustes", "Claro"), ("Filas e agenda", "Ligar e desligar por horário")] {
        for sentido in [Modifiers::NONE, Modifiers::SHIFT] {
            apertar(&mut janela, dialogo);
            apertar(&mut janela, controle);
            let mut visitados = Vec::new();
            for _ in 0..30 {
                janela.key_press_modifiers(sentido, Key::Tab);
                janela.run_steps(3);
                visitados.push(focado(&janela));
            }
            let fora = ["Adicionar", "Filas e agenda", "Categorias", "Ajustes", ""];
            assert!(!visitados.iter().any(|nome| fora.contains(&nome.as_str())), "{dialogo}: {visitados:?}");
            assert!(visitados.iter().any(|nome| nome == controle), "{dialogo}: {visitados:?}");
            tecla(&mut janela, Key::Escape);
        }
    }
}

/// Critério 17.
#[test]
fn zip_vai_para_compactados_categoria_nova_funciona_e_nome_malicioso_fica_dentro() {
    let servidor = Servidor::na_faixa();
    let conteudo = gerar(3, 64 << 10);
    let modo = |extras: Vec<String>| Modo { conteudo: conteudo.clone(), extras, ..Modo::default() };
    servidor.publicar("/fotos.zip", modo(Vec::new()));
    servidor.publicar("/trilha.gpx", modo(Vec::new()));
    let cabecalho = r#"Content-Disposition: attachment; filename="../../fora.zip""#;
    servidor.publicar("/x", modo(vec![cabecalho.to_owned()]));
    let (raiz, dados, destino) = pastas();
    let mut janela = abrir(&dados);
    pasta_padrao(&mut janela, &destino);

    apertar(&mut janela, "Categorias");
    apertar(&mut janela, "Nova categoria");
    escrever(&mut janela, "Nome", "Mapas");
    escrever(&mut janela, "Extensões", "gpx kml");
    apertar(&mut janela, "Salvar categoria");
    esperar(&mut janela, "salvar", |janela| diz(janela, "Categoria salva."));
    tecla(&mut janela, Key::Escape);

    for (quantos, caminho) in ["/fotos.zip", "/trilha.gpx", "/x"].into_iter().enumerate() {
        colar(&mut janela, servidor.url(caminho));
        tecla(&mut janela, Key::Enter);
        esperar(&mut janela, "concluir", |janela| {
            downloads(janela).len() == quantos + 1 && downloads(janela).iter().all(concluido)
        });
        esperar(&mut janela, "o formulário fechar", |janela| janela.query_by_label("Cancelar").is_none());
    }
    assert!(destino.join("Compactados/fotos.zip").is_file());
    assert!(destino.join("Mapas/trilha.gpx").is_file());
    let malicioso = &downloads(&janela)[2];
    let Situacao::Concluido { caminho } = &malicioso.situacao else { panic!("{malicioso:?}") };
    assert!(caminho.starts_with(destino.join("Compactados")), "{}", caminho.display());
    assert!(!raiz.path().join("fora.zip").exists() && !destino.join("fora.zip").exists());
    assert!(fs::read(caminho).unwrap() == conteudo[..]);
}

#[test]
fn porta_ocupada_vira_aviso_e_trocar_a_porta_resolve() {
    let (_raiz, dados, _) = pastas();
    let ocupada = escutar_na_faixa();
    let porta = ocupada.local_addr().unwrap().port();
    {
        let servico = Servico::abrir(&dados, Tempos::default()).unwrap();
        let mut ajustes = servico.foto().ajustes;
        ajustes.porta = porta;
        servico.mudar_ajustes(ajustes).unwrap();
    }
    let mut janela = abrir_com(&dados, true);
    let aviso = format!("Porta {porta} não abriu");
    esperar(&mut janela, "o aviso", |janela| janela.query_by_label(&aviso).is_some());
    apertar(&mut janela, &aviso);
    assert!(diz(&janela, "outro programa já usa essa porta"));

    let livre = escutar_na_faixa().local_addr().unwrap().port();
    escrever(&mut janela, "Porta", &livre.to_string());
    apertar(&mut janela, "Salvar");
    let no_ar = format!("Extensão em 127.0.0.1:{livre}");
    esperar(&mut janela, "a API subir", |janela| janela.query_by_label(&no_ar).is_some());
    let EstadoDaApi::NoAr { token, .. } = quadro(&janela).api else { panic!("a API não subiu") };

    apertar(&mut janela, "Ajustes");
    assert!(janela.query_all_by_label_contains(&token).next().is_none(), "o token não aparece inteiro");
    janela.get_by_label("Copiar token").click();
    janela.step();
    let copiado = janela
        .output()
        .platform_output
        .commands
        .iter()
        .any(|comando| matches!(comando, eframe::egui::OutputCommand::CopyText(texto) if *texto == token));
    assert!(copiado);
}

fn focado(janela: &Aberta) -> String {
    use egui_kittest::kittest::{By, NodeT};
    let foco = janela.query_all(By::new().predicate(|no| no.is_focused())).next();
    foco.and_then(|no| no.accesskit_node().label()).unwrap_or_default()
}

/// Tab até o controle com esse nome. Falha se der a volta sem achar.
fn tab_ate(janela: &mut Aberta, nome: &str) {
    for _ in 0..60 {
        if focado(janela) == nome {
            return;
        }
        tecla(janela, Key::Tab);
    }
    panic!("o Tab não chega em {nome}");
}

fn abrir_filas_pelo_teclado(janela: &mut Aberta) {
    // Sem foco em lugar nenhum, o Tab começa da barra.
    janela.key_press_modifiers(Modifiers::NONE, Key::Escape);
    janela.run_steps(2);
    tab_ate(janela, "Filas e agenda");
    tecla(janela, Key::Enter);
}
