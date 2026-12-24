//! O serviço: filas, agenda, categorias, estado em disco e trava de instância.

mod comum;

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::Path;
use std::time::{Duration, Instant};

use comum::{Cena, KIB, MIB, SERVIDOR, publicar, sha_igual, tempos};
use puxa_motor::diario::{Diario, Fase};
use puxa_motor::dominio::agenda::Agenda;
use puxa_motor::dominio::estado::{Ajustes, Download, Estado, FILA_PRINCIPAL, Fila, Situacao, Tema, Tempos};
use puxa_motor::{Categoria, Erro, NaiveDate, NaiveDateTime, NaiveTime, Novo, Servico, Url};
use tokio::time::sleep;

fn abrir(cena: &Cena) -> Servico {
    abrir_com(cena, tempos())
}

fn abrir_com(cena: &Cena, tempos: Tempos) -> Servico {
    let servico = Servico::abrir(&cena.raiz.path().join("dados"), tempos).unwrap();
    // Sem isto o padrão seria a pasta de downloads de verdade.
    let ajustes = Ajustes { pasta_padrao: Some(cena.destino()), ..servico.foto().ajustes };
    servico.mudar_ajustes(ajustes).unwrap();
    servico
}

fn hora(dia: u32, hora: u32, minuto: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, dia).unwrap().and_hms_opt(hora, minuto, 0).unwrap()
}

fn meio_dia() -> NaiveDateTime {
    hora(23, 12, 0)
}

/// Dá passos no relógio parado em `agora` até a condição valer.
async fn ate(servico: &Servico, agora: NaiveDateTime, condicao: impl Fn(&Estado) -> bool) -> Estado {
    let comeco = Instant::now();
    loop {
        servico.passo_em(agora).unwrap();
        let foto = servico.foto();
        if condicao(&foto) {
            return foto;
        }
        assert!(comeco.elapsed() < Duration::from_secs(60), "passou do prazo do teste: {:#?}", foto.downloads);
        sleep(Duration::from_millis(5)).await;
    }
}

fn ativos(foto: &Estado) -> usize {
    let andando = |download: &&Download| matches!(download.situacao, Situacao::Conectando | Situacao::Baixando);
    foto.downloads.iter().filter(andando).count()
}

fn concluidos(foto: &Estado) -> bool {
    foto.downloads.iter().all(|download| matches!(download.situacao, Situacao::Concluido { .. }))
}

fn caminho(download: &Download) -> &Path {
    let Situacao::Concluido { caminho } = &download.situacao else { panic!("não concluiu: {download:?}") };
    caminho
}

fn endereco(rota: &str) -> Url {
    Url::parse(&SERVIDOR.url(rota)).unwrap()
}

fn na_fila(rota: &str, fila: &str) -> Novo {
    Novo { fila: Some(fila.to_owned()), ..Novo::da_url(endereco(rota)) }
}

fn fila(nome: &str, simultaneos: usize, agenda: Option<Agenda>) -> Fila {
    Fila { nome: nome.to_owned(), simultaneos, ligada: false, agenda }
}

fn agenda_da_madrugada() -> Agenda {
    let as_horas = |hora| NaiveTime::from_hms_opt(hora, 0, 0).unwrap();
    Agenda { inicio: as_horas(3), parada: Some(as_horas(6)), dia: None }
}

/// Nome, conteúdo e hora da última mudança de tudo o que há na pasta de dados.
fn retrato(pasta: &Path) -> BTreeMap<String, (Vec<u8>, std::time::SystemTime)> {
    let mut tudo = BTreeMap::new();
    for entrada in fs::read_dir(pasta).unwrap().map(Result::unwrap) {
        if entrada.path().is_dir() {
            tudo.extend(retrato(&entrada.path()));
        } else if entrada.file_name() != "trava" {
            // No Windows, um arquivo travado nem se lê.
            let mudado = entrada.metadata().unwrap().modified().unwrap();
            tudo.insert(entrada.path().display().to_string(), (fs::read(entrada.path()).unwrap(), mudado));
        }
    }
    tudo
}

#[tokio::test]
async fn criterio_15_a_fila_nunca_passa_de_2_ativos_e_parar_nao_perde_progresso() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    servico.mudar_ajustes(Ajustes { conexoes: 2, ..servico.foto().ajustes }).unwrap();
    servico.salvar_fila(fila(FILA_PRINCIPAL, 2, None)).unwrap();
    let rotas: Vec<_> = (1..=5).map(|numero| format!("/s15/{numero}.bin")).collect();
    let publicados: Vec<_> =
        rotas.iter().map(|rota| publicar(rota, 2 * MIB, |modo| modo.taxa = Some(MIB as u64))).collect();
    servico.adicionar(rotas.iter().map(|rota| na_fila(rota, FILA_PRINCIPAL)).collect()).unwrap();

    servico.passo_em(meio_dia()).unwrap();
    assert_eq!(ativos(&servico.foto()), 0, "a fila parada não começa nada");

    servico.iniciar_fila(FILA_PRINCIPAL).unwrap();
    ate(&servico, meio_dia(), |foto| {
        assert!(ativos(foto) <= 2);
        foto.downloads.iter().filter(|download| download.baixados >= 256 * KIB as u64).count() == 2
    })
    .await;
    servico.parar_fila(FILA_PRINCIPAL).unwrap();
    let parada = ate(&servico, meio_dia(), |foto| ativos(foto) == 0).await;

    assert!(parada.downloads.iter().all(|download| download.situacao == Situacao::NaFila));
    assert!(parada.downloads[..2].iter().all(|download| download.baixados >= 256 * KIB as u64));
    assert!(publicados[2..].iter().all(|(_, rota)| rota.pedidos() == 0));
    let antes = publicados[0].1.intervalos().len();

    servico.iniciar_fila(FILA_PRINCIPAL).unwrap();
    let fim = ate(&servico, meio_dia(), |foto| {
        assert!(ativos(foto) <= 2);
        concluidos(foto)
    })
    .await;

    for (download, (origem, _)) in fim.downloads.iter().zip(&publicados) {
        sha_igual(caminho(download), origem);
    }
    let retomados = publicados[0].1.intervalos().split_off(antes);
    assert!(retomados.iter().all(|&(inicio, fim)| (inicio, fim) == (0, 0) || inicio > 0), "{retomados:?}");
}

#[tokio::test]
async fn criterio_16_a_agenda_liga_e_desliga_a_fila_no_horario() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    publicar("/s16/a.bin", 8 * MIB, |modo| modo.taxa = Some(256 * KIB as u64));
    servico.salvar_fila(fila("Madrugada", 1, Some(agenda_da_madrugada()))).unwrap();
    servico.adicionar(vec![na_fila("/s16/a.bin", "Madrugada")]).unwrap();
    let ligada = |foto: &Estado| foto.filas.iter().any(|fila| fila.nome == "Madrugada" && fila.ligada);

    servico.passo_em(hora(23, 2, 59)).unwrap();
    assert!(!ligada(&servico.foto()));
    assert_eq!(ativos(&servico.foto()), 0);

    let as_3 = ate(&servico, hora(23, 3, 0), |foto| foto.downloads[0].baixados > 0).await;
    assert!(ligada(&as_3));

    let as_6 = ate(&servico, hora(23, 6, 0), |foto| ativos(foto) == 0).await;
    assert!(!ligada(&as_6));
    assert_eq!(as_6.downloads[0].situacao, Situacao::NaFila);
    assert!(as_6.downloads[0].baixados > 0);

    servico.encerrar().await.unwrap();
    drop(servico);
    let aberto_as_4 = abrir(&cena);
    aberto_as_4.passo_em(hora(24, 4, 0)).unwrap();
    assert!(ligada(&aberto_as_4.foto()));
    assert_eq!(ativos(&aberto_as_4.foto()), 1);
    aberto_as_4.encerrar().await.unwrap();
}

#[tokio::test]
async fn salvar_a_fila_so_reaplica_a_agenda_se_ela_mudou() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let ligada = || servico.foto().filas.iter().any(|fila| fila.nome == "Madrugada" && fila.ligada);
    let salvar = |quantos, agenda| {
        let ligada = ligada();
        servico.salvar_fila(Fila { ligada, ..fila("Madrugada", quantos, Some(agenda)) }).unwrap();
    };
    salvar(3, agenda_da_madrugada());
    servico.passo_em(hora(23, 14, 0)).unwrap();
    assert!(!ligada(), "às 14h a agenda desliga");

    servico.iniciar_fila("Madrugada").unwrap();
    salvar(5, agenda_da_madrugada());
    servico.passo_em(hora(23, 14, 1)).unwrap();
    assert!(ligada(), "o que a pessoa ligou à mão fica");

    let outra = Agenda { parada: NaiveTime::from_hms_opt(7, 0, 0), ..agenda_da_madrugada() };
    salvar(5, outra);
    servico.passo_em(hora(23, 14, 2)).unwrap();
    assert!(!ligada(), "agenda nova vale desde já");
}

#[tokio::test]
async fn criterio_17_cada_categoria_tem_a_sua_pasta() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let legendas = Categoria { nome: "Legendas".into(), extensoes: vec!["srt".into()], pasta: "legendas".into() };
    servico.mudar_categorias(Categoria::padrao().into_iter().chain([legendas]).collect()).unwrap();
    for rota in ["/s17/dados.zip", "/s17/filme.srt", "/s17/outro.zip"] {
        publicar(rota, KIB, |_| {});
    }
    publicar("/s17/fora", KIB, |modo| {
        modo.extras = vec!["Content-Disposition: attachment; filename=\"../../x.zip\"".into()];
    });
    let escolhida = cena.destino().join("minha");
    let novo = |rota| Novo::da_url(endereco(rota));
    let pedidos = vec![novo("/s17/dados.zip"), novo("/s17/filme.srt"), novo("/s17/fora")];
    servico.adicionar(pedidos).unwrap();
    servico.adicionar(vec![Novo { pasta: Some(escolhida.clone()), ..novo("/s17/outro.zip") }]).unwrap();

    let fim = ate(&servico, meio_dia(), concluidos).await;

    let compactados = cena.destino().join("Compactados");
    assert_eq!(caminho(&fim.downloads[0]), compactados.join("dados.zip"));
    assert_eq!(caminho(&fim.downloads[1]), cena.destino().join("legendas/filme.srt"));
    assert_eq!(caminho(&fim.downloads[2]).parent(), Some(compactados.as_path()));
    assert_eq!(caminho(&fim.downloads[3]), escolhida.join("outro.zip"));
    assert_eq!(fim.downloads[0].destino.as_deref(), Some(compactados.as_path()));
}

#[tokio::test]
async fn criterio_18_fechar_e_abrir_mantem_tudo() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let ajustes = Ajustes {
        conexoes: 3,
        limite: NonZeroU64::new(50 * MIB as u64),
        tema: Tema::Claro,
        reduzir_movimento: true,
        porta: 4266,
        ..servico.foto().ajustes
    };
    servico.mudar_ajustes(ajustes).unwrap();
    let minha = Categoria { nome: "Minha".into(), extensoes: vec!["abc".into()], pasta: "minha".into() };
    servico.mudar_categorias(vec![minha]).unwrap();
    servico.salvar_fila(fila("Noite", 4, Some(agenda_da_madrugada()))).unwrap();
    let (origem, rota) = publicar("/s18/meio.bin", 4 * MIB, |modo| modo.taxa = Some(MIB as u64));
    publicar("/s18/espera.bin", KIB, |_| {});
    let ids = servico.adicionar(vec![Novo::da_url(endereco("/s18/meio.bin"))]).unwrap();
    servico.adicionar(vec![na_fila("/s18/espera.bin", "Noite")]).unwrap();
    ate(&servico, meio_dia(), |foto| foto.downloads[0].baixados >= MIB as u64).await;
    servico.pausar(ids[0]).unwrap();
    ate(&servico, meio_dia(), |foto| ativos(foto) == 0).await;
    servico.encerrar().await.unwrap();
    let antes = servico.foto();
    drop(servico);

    let servico = Servico::abrir(&cena.raiz.path().join("dados"), tempos()).unwrap();
    let depois = servico.foto();

    assert_eq!(depois, antes);
    assert_eq!(depois.downloads[0].situacao, Situacao::Pausado);
    assert!(depois.downloads[0].baixados >= MIB as u64 && !depois.downloads[0].trechos.is_empty());
    let pedidos = rota.intervalos().len();
    servico.retomar(ids[0]).unwrap();
    let fim = ate(&servico, meio_dia(), |foto| matches!(foto.downloads[0].situacao, Situacao::Concluido { .. })).await;
    sha_igual(caminho(&fim.downloads[0]), &origem);
    let retomados = rota.intervalos().split_off(pedidos);
    assert!(retomados.iter().all(|&(inicio, fim)| (inicio, fim) == (0, 0) || inicio > 0), "{retomados:?}");
}

#[tokio::test]
async fn criterio_38_o_que_morreu_ao_finalizar_abre_concluido_sem_usar_a_rede() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let (origem, rota) = publicar("/s38/a.bin", KIB, |_| {});
    let novo = Novo { pasta: Some(cena.destino()), ..Novo::da_url(endereco("/s38/a.bin")) };
    let ids = servico.adicionar(vec![novo.clone()]).unwrap();
    drop(servico);
    let diario = cena.raiz.path().join(format!("dados/diarios/{}.json", ids[0]));
    let url = endereco("/s38/a.bin").to_string();
    let fase = Fase::Finalizando { nome_final: "a.bin".into(), tamanho: KIB as u64 };
    Diario::novo(diario.clone(), url.clone(), url, cena.destino(), "a.bin".into(), fase).gravar().unwrap();
    fs::write(cena.destino().join("a.bin.puxa"), &origem[..]).unwrap();

    let servico = abrir(&cena);

    sha_igual(caminho(&servico.foto().downloads[0]), &origem);
    assert_eq!(cena.arquivos(), ["a.bin"]);
    assert!(!diario.exists());
    assert_eq!(servico.comecar(novo).unwrap(), ids[0], "o `baixar` de novo entrega o mesmo arquivo");
    assert_eq!(rota.pedidos(), 0);
}

#[tokio::test]
async fn criterio_24_lote_repetido_so_poupa_o_que_ainda_esta_inteiro_na_pasta() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let rotas = ["fica", "some", "muda", "falta"].map(|nome| format!("/lote/{nome}.bin"));
    rotas.iter().for_each(|rota| drop(publicar(rota, KIB, |_| {})));
    let lote = rotas.each_ref().map(|rota| Novo { pasta: Some(cena.destino()), ..Novo::da_url(endereco(rota)) });
    let mut ids: Vec<_> = lote[..3].iter().map(|novo| servico.comecar(novo.clone()).unwrap()).collect();
    ate(&servico, meio_dia(), concluidos).await;
    fs::remove_file(cena.destino().join("some.bin")).unwrap();
    fs::write(cena.destino().join("muda.bin"), "outro").unwrap();

    // Esperar numa fila não é ter parado no meio de um lote.
    let da_fila = Novo { fila: Some(FILA_PRINCIPAL.to_owned()), ..lote[3].clone() };
    ids.extend(servico.adicionar(vec![da_fila]).unwrap());
    servico.continuar_lote(&lote);
    assert_eq!(servico.comecar(lote[0].clone()).unwrap(), 5);
    servico.remover(5, true).unwrap();

    assert_eq!(servico.comecar(lote[3].clone()).unwrap(), ids[3]);
    servico.pausar(ids[3]).unwrap();
    servico.continuar_lote(&lote);

    assert_eq!(lote.map(|novo| servico.comecar(novo).unwrap()), [ids[0], 6, 7, ids[3]]);
}

#[tokio::test]
async fn criterio_39_a_segunda_instancia_nao_abre_nem_escreve() {
    let cena = Cena::nova();
    let dados = cena.raiz.path().join("dados");
    let primeira = abrir(&cena);
    primeira.adicionar(vec![na_fila("/s39/a.bin", FILA_PRINCIPAL)]).unwrap();
    let antes = retrato(&dados);

    let segunda = Servico::abrir(&dados, tempos());

    assert!(matches!(segunda, Err(Erro::Ocupado)));
    assert_eq!(retrato(&dados), antes);
    drop(primeira);
    assert!(Servico::abrir(&dados, tempos()).is_ok());
}

#[tokio::test]
async fn estado_ilegivel_usa_o_anterior_e_nunca_e_apagado() {
    let cena = Cena::nova();
    let dados = cena.raiz.path().join("dados");
    let servico = abrir(&cena);
    servico.adicionar(vec![na_fila("/estado/1.bin", FILA_PRINCIPAL)]).unwrap();
    servico.adicionar(vec![na_fila("/estado/2.bin", FILA_PRINCIPAL)]).unwrap();
    drop(servico);
    let ler = |nome: &str| fs::read_to_string(dados.join(nome)).unwrap();

    fs::write(dados.join("estado.json"), "{ cortado").unwrap();
    let do_anterior = Servico::abrir(&dados, tempos()).unwrap();
    assert_eq!(do_anterior.foto().downloads.len(), 1);
    assert_eq!(ler("estado.json.corrompido"), "{ cortado");
    drop(do_anterior);

    fs::write(dados.join("estado.json"), "lixo").unwrap();
    fs::write(dados.join("estado.json.bak"), "mais lixo").unwrap();
    let vazio = Servico::abrir(&dados, tempos()).unwrap();
    assert!(vazio.foto().downloads.is_empty());
    let guardados = [ler("estado.json.corrompido"), ler("estado.json.corrompido.1"), ler("estado.json.corrompido.2")];
    assert_eq!(guardados, ["{ cortado", "lixo", "mais lixo"]);
    drop(vazio);

    fs::write(dados.join("estado.json"), r#"{"versao":999}"#).unwrap();
    let do_futuro = Servico::abrir(&dados, tempos());
    assert!(matches!(do_futuro, Err(Erro::Recusado(_))));
    assert_eq!(ler("estado.json"), r#"{"versao":999}"#);
}

#[tokio::test]
async fn um_endereco_recusado_no_lote_nao_deixa_entrar_nenhum() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let ruim = Novo::da_url(Url::parse("ftp://127.0.0.1/x").unwrap());

    let resultado = servico.adicionar(vec![Novo::da_url(endereco("/lote/a.bin")), ruim]);

    assert!(matches!(resultado, Err(Erro::Endereco(_))), "{resultado:?}");
    let sem_fila = servico.adicionar(vec![na_fila("/lote/a.bin", "Nenhuma")]);
    assert!(matches!(sem_fila, Err(Erro::Recusado(_))), "{sem_fila:?}");
    assert!(servico.foto().downloads.is_empty());
}

#[tokio::test]
async fn remover_so_apaga_o_parcial_quando_pedido_e_vale_com_o_download_andando() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let comecar = |rota: &str| {
        publicar(rota, 4 * MIB, |modo| modo.taxa = Some(256 * KIB as u64));
        servico.adicionar(vec![Novo::da_url(endereco(rota))]).unwrap()[0]
    };
    let andou = |foto: &Estado| foto.downloads.iter().all(|download| download.baixados > 0);

    let fica = comecar("/remover/fica.bin");
    ate(&servico, meio_dia(), andou).await;
    servico.pausar(fica).unwrap();
    ate(&servico, meio_dia(), |foto| ativos(foto) == 0).await;
    servico.remover(fica, false).unwrap();
    let sai = comecar("/remover/sai.bin");
    ate(&servico, meio_dia(), andou).await;
    servico.remover(sai, true).unwrap();
    ate(&servico, meio_dia(), |_| !servico.tem_trabalho()).await;

    assert!(servico.foto().downloads.is_empty());
    assert_eq!(cena.arquivos(), ["fica.bin.puxa"]);
    assert_eq!(fs::read_dir(cena.raiz.path().join("dados/diarios")).unwrap().count(), 0);
}

#[tokio::test]
async fn erro_fica_na_lista_com_o_motivo_e_retomar_tenta_de_novo() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let (_, rota) = publicar("/erro/a.bin", KIB, |modo| modo.status = Some(404));
    let id = servico.adicionar(vec![Novo::da_url(endereco("/erro/a.bin"))]).unwrap()[0];
    let errou = |foto: &Estado| matches!(foto.downloads[0].situacao, Situacao::Erro { .. });

    let foto = ate(&servico, meio_dia(), errou).await;
    servico.retomar(id).unwrap();
    ate(&servico, meio_dia(), errou).await;

    let Situacao::Erro { motivo } = &foto.downloads[0].situacao else { panic!() };
    assert_eq!(motivo, "o servidor respondeu com o código 404");
    assert_eq!(rota.respostas(404), 2);
}

fn esperando(download: &Download) -> bool {
    download.situacao == Situacao::NaFila && download.falha_passageira().is_some()
}

#[tokio::test]
async fn servidor_fora_do_ar_alem_das_tentativas_nao_para_o_download() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let (origem, rota) = publicar("/queda/a.bin", 4 * MIB, |modo| {
        modo.taxa = Some(MIB as u64);
        modo.corta_em = Some(256 * KIB as u64);
    });
    servico.adicionar(vec![na_fila("/queda/a.bin", FILA_PRINCIPAL)]).unwrap();
    ate(&servico, meio_dia(), |foto| foto.downloads[0].baixados >= MIB as u64).await;

    rota.mudar(|modo| modo.derruba = true);
    ate(&servico, meio_dia(), |foto| esperando(&foto.downloads[0])).await;
    let (na_queda, pedidos) = (rota.intervalos().len(), rota.pedidos());
    // Três voltas inteiras: 8 tentativas na URL final e 8 na original, em cada uma.
    let parado = ate(&servico, meio_dia(), |foto| {
        assert!(!matches!(foto.downloads[0].situacao, Situacao::Erro { .. }), "{:?}", foto.downloads[0]);
        rota.pedidos() >= pedidos + 48 && esperando(&foto.downloads[0])
    })
    .await;
    assert!(parado.downloads[0].baixados >= MIB as u64, "o que já baixou continua contado");
    rota.mudar(|modo| modo.derruba = false);
    let fim = ate(&servico, meio_dia(), concluidos).await;

    sha_igual(caminho(&fim.downloads[0]), &origem);
    assert_eq!((fim.downloads[0].falha.as_deref(), cena.arquivos().len()), (None, 1));
    let depois = rota.intervalos().split_off(na_queda);
    assert!(depois.iter().all(|&(inicio, fim)| (inicio, fim) == (0, 0) || inicio > 0), "{depois:?}");
}

#[tokio::test]
async fn quem_espera_a_rede_nao_segura_a_vaga_e_um_dia_desiste() {
    let cena = Cena::nova();
    let servico = abrir_com(&cena, Tempos { voltas_sem_progresso: 3, ..tempos() });
    servico.salvar_fila(Fila { ligada: true, ..fila(FILA_PRINCIPAL, 1, None) }).unwrap();
    let (_, morto) = publicar("/vaga/morto.bin", KIB, |modo| modo.derruba = true);
    publicar("/vaga/vivo.bin", KIB, |_| {});
    let da_fila = |rota| na_fila(rota, FILA_PRINCIPAL);
    servico.adicionar(vec![da_fila("/vaga/morto.bin"), da_fila("/vaga/vivo.bin")]).unwrap();

    let vivo = |foto: &Estado| matches!(foto.downloads[1].situacao, Situacao::Concluido { .. });
    let foto = ate(&servico, meio_dia(), vivo).await;
    assert!(!matches!(foto.downloads[0].situacao, Situacao::Erro { .. }), "{:?}", foto.downloads[0]);
    let errou = |foto: &Estado| matches!(foto.downloads[0].situacao, Situacao::Erro { .. });
    let foto = ate(&servico, meio_dia(), errou).await;

    assert_eq!(morto.pedidos(), 3 * 8);
    assert_eq!(foto.downloads[0].falha, None, "o motivo passou para o erro");
    assert!(!servico.tem_trabalho());
}

#[tokio::test]
async fn retomar_nao_espera_a_proxima_volta() {
    let cena = Cena::nova();
    let servico = abrir_com(&cena, Tempos { volta_minima: Duration::from_secs(3600), ..tempos() });
    let (_, rota) = publicar("/ja/a.bin", KIB, |modo| modo.status = Some(503));
    let id = servico.adicionar(vec![na_fila("/ja/a.bin", FILA_PRINCIPAL)]).unwrap()[0];
    let foto = ate(&servico, meio_dia(), |foto| esperando(&foto.downloads[0])).await;
    assert_eq!(foto.downloads[0].falha_passageira(), Some("o servidor respondeu com o código 503"));
    rota.mudar(|modo| modo.status = None);

    servico.retomar(id).unwrap();

    ate(&servico, meio_dia(), concluidos).await;
}

#[tokio::test]
async fn adicionar_de_novo_o_que_parou_com_erro_continua_o_mesmo() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    let (origem, rota) = publicar("/de-novo/a.bin", 4 * MIB, |modo| {
        modo.taxa = Some(MIB as u64);
        modo.corta_em = Some(256 * KIB as u64);
    });
    let pedido = || vec![Novo { pasta: Some(cena.destino()), ..na_fila("/de-novo/a.bin", FILA_PRINCIPAL) }];
    let ids = servico.adicionar(pedido()).unwrap();
    ate(&servico, meio_dia(), |foto| foto.downloads[0].baixados >= MIB as u64).await;
    rota.mudar(|modo| modo.status = Some(403));
    ate(&servico, meio_dia(), |foto| matches!(foto.downloads[0].situacao, Situacao::Erro { .. })).await;
    let antes = rota.intervalos().len();
    rota.mudar(|modo| modo.status = None);

    assert_eq!(servico.adicionar(pedido()).unwrap(), ids);

    let fim = ate(&servico, meio_dia(), concluidos).await;
    sha_igual(caminho(&fim.downloads[0]), &origem);
    assert_eq!(cena.arquivos(), ["a.bin"]);
    let depois = rota.intervalos().split_off(antes);
    assert!(depois.iter().all(|&(inicio, fim)| (inicio, fim) == (0, 0) || inicio > 0), "{depois:?}");
}

#[tokio::test]
async fn no_puxa_baixar_a_falha_que_nao_passa_vira_erro() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    publicar("/um-so/a.bin", KIB, |modo| modo.derruba = true);
    let id = servico.comecar(Novo::da_url(endereco("/um-so/a.bin"))).unwrap();
    let comeco = Instant::now();

    while !matches!(servico.foto().downloads[0].situacao, Situacao::Erro { .. }) {
        servico.passo_de(id).unwrap();
        assert!(comeco.elapsed() < Duration::from_secs(60), "{:?}", servico.foto().downloads[0]);
        sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn o_limite_dos_ajustes_vale_para_o_que_o_servico_baixa() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    servico.mudar_ajustes(Ajustes { limite: NonZeroU64::new(512 * KIB as u64), ..servico.foto().ajustes }).unwrap();
    publicar("/limite/a.bin", MIB, |_| {});
    servico.adicionar(vec![Novo::da_url(endereco("/limite/a.bin"))]).unwrap();
    let comeco = Instant::now();

    ate(&servico, meio_dia(), concluidos).await;

    assert!(comeco.elapsed() > Duration::from_millis(1500), "1 MiB a 512 KiB/s: {:?}", comeco.elapsed());
}

#[tokio::test]
async fn id_novo_nao_toma_o_diario_que_sobrou_de_outro() {
    let cena = Cena::nova();
    let diarios = cena.raiz.path().join("dados/diarios");
    fs::create_dir_all(&diarios).unwrap();
    fs::write(diarios.join("1.json"), "sobra").unwrap();
    let servico = abrir(&cena);

    let ids = servico.adicionar(vec![na_fila("/id/a.bin", FILA_PRINCIPAL)]).unwrap();

    assert_eq!(ids, [2]);
}

#[tokio::test]
async fn pausar_tudo_remover_fila_e_o_que_os_comandos_recusam() {
    let cena = Cena::nova();
    let servico = abrir(&cena);
    servico.salvar_fila(fila("Depois", 1, None)).unwrap();
    servico.adicionar(vec![na_fila("/filas/a.bin", "Depois"), na_fila("/filas/b.bin", FILA_PRINCIPAL)]).unwrap();

    servico.remover_fila("Depois").unwrap();
    let foto = servico.foto();
    assert_eq!(foto.downloads[0].fila.as_deref(), Some(FILA_PRINCIPAL));
    assert_eq!(foto.downloads[0].situacao, Situacao::Pausado, "a fila estava parada: não começa sozinho");
    assert_eq!(foto.downloads[1].situacao, Situacao::NaFila);
    servico.pausar_tudo().unwrap();
    assert!(servico.foto().downloads.iter().all(|download| download.situacao == Situacao::Pausado));

    let antes = servico.foto();
    let sai_da_pasta = Categoria { nome: "Fora".into(), extensoes: vec!["x".into()], pasta: "../fora".into() };
    let mesma_hora = Agenda { parada: Some(agenda_da_madrugada().inicio), ..agenda_da_madrugada() };
    let recusados = [
        servico.remover_fila(FILA_PRINCIPAL),
        servico.iniciar_fila("Depois"),
        servico.salvar_fila(fila(" ", 1, None)),
        servico.salvar_fila(fila("Zero", 0, None)),
        servico.salvar_fila(fila("Iguais", 1, Some(mesma_hora))),
        servico.mudar_categorias(vec![sai_da_pasta]),
        servico.mudar_ajustes(Ajustes { conexoes: 17, ..antes.ajustes.clone() }),
        servico.mudar_ajustes(Ajustes { pasta_padrao: Some("relativa".into()), ..antes.ajustes.clone() }),
    ];
    assert!(recusados.iter().all(|resultado| matches!(resultado, Err(Erro::Recusado(_)))), "{recusados:?}");
    assert_eq!(servico.foto(), antes);
}
