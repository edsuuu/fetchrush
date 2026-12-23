//! Um teste por critério de `docs/objetivo.md`, contra o servidor de falhas em `127.0.0.1`.
//! O critério 7, que mata o processo, está em `crates/cli/tests/matar.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use puxa_falhas::{ContentRange, Corpo, Modo, Rota, Servidor, Troca, gerar, sha256};
use puxa_motor::diario::{Diario, Fase};
use puxa_motor::{Aviso, Concluido, Controle, Erro, Pedido, Tempos, Url, baixar};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;

static SERVIDOR: LazyLock<Servidor> = LazyLock::new(Servidor::na_faixa);

/// Pasta de destino e pasta de dados de um teste, apagadas no fim.
struct Cena {
    raiz: TempDir,
}

impl Cena {
    fn nova() -> Self {
        let cena = Self { raiz: tempfile::Builder::new().prefix("puxa-").tempdir().unwrap() };
        fs::create_dir(cena.destino()).unwrap();
        cena
    }

    fn destino(&self) -> PathBuf {
        self.raiz.path().join("destino")
    }

    /// O diário do primeiro endereço que a cena baixou.
    fn diario(&self) -> PathBuf {
        self.raiz.path().join("dados/diarios/1.json")
    }

    fn arquivos(&self) -> Vec<String> {
        let mut nomes: Vec<_> = fs::read_dir(self.destino())
            .unwrap()
            .map(|entrada| entrada.unwrap().file_name().into_string().unwrap())
            .collect();
        nomes.sort();
        nomes
    }

    async fn baixar_com(&self, caminho: &str, tempos: &Tempos, controle: &Controle) -> Result<Concluido, Erro> {
        let url = Url::parse(&SERVIDOR.url(caminho)).unwrap();
        let diario = Diario::localizar(&self.raiz.path().join("dados"), &url, &self.destino())?;
        let pedido = Pedido { url, pasta: self.destino(), diario, conexoes: 8 };
        baixar(&pedido, tempos, controle).await
    }

    async fn baixar(&self, caminho: &str) -> Result<Concluido, Erro> {
        no_prazo(self.baixar_com(caminho, &tempos(), &Controle::default())).await
    }

    /// Baixa até passar de `bytes` e pausa, como quem fecha o programa no meio.
    async fn baixar_ate(&self, caminho: &str, bytes: usize) {
        let controle = Controle::default();
        let tempos = tempos();
        let pausa = async {
            while controle.foto().baixados < bytes as u64 {
                sleep(Duration::from_millis(2)).await;
            }
            controle.pausar();
        };
        let (resultado, ()) =
            no_prazo(async { tokio::join!(self.baixar_com(caminho, &tempos, &controle), pausa) }).await;
        assert!(matches!(resultado, Err(Erro::Pausado)), "devia pausar no meio: {resultado:?}");
    }

    /// Roda com o disco externo desligado e liga de novo.
    async fn sem_a_pasta(&self, caminho: &str) {
        let guardada = self.raiz.path().join("desligado");
        fs::rename(self.destino(), &guardada).unwrap();
        self.erro_de_disco_mantem_o_diario(caminho).await;
        assert!(!self.destino().exists(), "não é o Puxa que cria a pasta de um disco que sumiu");
        fs::rename(guardada, self.destino()).unwrap();
    }

    async fn erro_de_disco_mantem_o_diario(&self, caminho: &str) {
        let antes = fs::read(self.diario()).unwrap();
        let resultado = self.baixar(caminho).await;
        assert!(matches!(resultado, Err(Erro::Disco(_))), "{resultado:?}");
        assert_eq!(fs::read(self.diario()).unwrap(), antes);
    }
}

fn tempos() -> Tempos {
    Tempos {
        conectar: Duration::from_secs(5),
        silencio: Duration::from_secs(5),
        espera_minima: Duration::from_millis(5),
        espera_maxima: Duration::from_millis(40),
        gravar_diario: Duration::from_millis(50),
        ..Tempos::default()
    }
}

async fn no_prazo<T>(trabalho: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(60), trabalho).await.expect("passou do prazo do teste")
}

fn publicar(caminho: &str, tamanho: usize, mudanca: impl FnOnce(&mut Modo)) -> (Arc<[u8]>, Arc<Rota>) {
    let conteudo = gerar(tamanho as u64 + 1, tamanho);
    let mut modo = Modo { conteudo: Arc::clone(&conteudo), ..Modo::default() };
    mudanca(&mut modo);
    (conteudo, SERVIDOR.publicar(caminho, modo))
}

fn publicar_redirecionador(caminho: &str, destinos: [&str; 2]) -> Arc<Rota> {
    let redireciona = destinos.map(str::to_owned).to_vec();
    SERVIDOR.publicar(caminho, Modo { redireciona, ..Modo::default() })
}

#[track_caller]
fn sha_igual(caminho: &Path, origem: &[u8]) {
    assert_eq!(sha256(&fs::read(caminho).unwrap()), sha256(origem));
}

fn intervalos_de_trechos(rota: &Rota) -> Vec<(u64, u64)> {
    rota.intervalos().into_iter().filter(|intervalo| *intervalo != (0, 0)).collect()
}

#[tokio::test]
async fn criterio_01_arquivo_de_64_mib_em_8_trechos() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c01/arquivo.bin", 64 * MIB, |_| {});

    let concluido = cena.baixar("/c01/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    let mut inicios: Vec<_> = intervalos_de_trechos(&rota).iter().map(|(inicio, _)| *inicio).collect();
    inicios.sort_unstable();
    let esperados: Vec<_> = (0..8).map(|trecho| trecho * 8 * MIB as u64).collect();
    assert_eq!(inicios, esperados);
    let mut if_ranges = rota.if_ranges();
    assert_eq!(if_ranges.remove(0), None, "a sonda ainda não conhece o validador");
    assert_eq!(if_ranges, vec![Some("\"v1\"".to_owned()); 8]);
}

#[tokio::test]
async fn criterio_02_servidor_que_corta_toda_resposta() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c02/arquivo.bin", 8 * MIB, |modo| modo.corta_em = Some(300 * KIB as u64));

    let concluido = cena.baixar("/c02/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert!(rota.pedidos() > 8 * MIB / (300 * KIB), "cada resposta traz no máximo 300 KiB");
}

#[tokio::test]
async fn criterio_03_servidor_que_ignora_range() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c03/arquivo.bin", 4 * MIB, |modo| modo.ignora_range = true);
    let controle = Controle::default();

    let concluido = no_prazo(cena.baixar_com("/c03/arquivo.bin", &tempos(), &controle)).await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert!(!controle.foto().retoma);
    assert_eq!(rota.pedidos(), 1, "o corpo da sonda já é o arquivo");
}

/// Devolve a versão nova e a rota de um arquivo que muda depois de 4 MiB, com cortes para haver
/// pedido depois da troca.
fn publicar_com_troca(caminho: &str, honra_if_range: bool) -> (Arc<[u8]>, Arc<Rota>) {
    let nova = gerar(99, 16 * MIB);
    let (_, rota) = publicar(caminho, 16 * MIB, |modo| {
        modo.corta_em = Some(300 * KIB as u64);
        modo.honra_if_range = honra_if_range;
        modo.troca =
            Some(Troca { depois_de: 4 * MIB as u64, conteudo: Arc::clone(&nova), etag: Some("\"v2\"".into()) });
    });
    (nova, rota)
}

#[tokio::test]
async fn criterio_04_arquivo_que_muda_com_if_range_honrado() {
    let cena = Cena::nova();
    let (nova, rota) = publicar_com_troca("/c04/arquivo.bin", true);

    let concluido = cena.baixar("/c04/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &nova);
    assert!(rota.pedidos_depois_da_troca() > 0);
    assert_eq!(concluido.avisos, [Aviso::ArquivoMudou]);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
}

#[tokio::test]
async fn criterio_05_arquivo_que_muda_com_if_range_ignorado() {
    let cena = Cena::nova();
    let (nova, rota) = publicar_com_troca("/c05/arquivo.bin", false);

    let concluido = cena.baixar("/c05/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &nova);
    assert!(rota.pedidos_depois_da_troca() > 0);
    assert_eq!(concluido.avisos, [Aviso::ArquivoMudou]);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
}

#[tokio::test]
async fn arquivo_que_muda_durante_a_pausa_recomeca_do_zero() {
    let cena = Cena::nova();
    let com_taxa = |modo: &mut Modo| modo.taxa = Some(MIB as u64);
    let (_, rota) = publicar("/pausa/arquivo.bin", 4 * MIB, com_taxa);
    let nova = gerar(50, 4 * MIB);

    cena.baixar_ate("/pausa/arquivo.bin", MIB).await;
    let antes = rota.pedidos();
    rota.mudar(|modo| (modo.conteudo, modo.etag) = (Arc::clone(&nova), Some("\"v2\"".into())));
    let concluido = cena.baixar("/pausa/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &nova);
    assert_eq!(concluido.avisos, [Aviso::ArquivoMudou]);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
    assert!(
        !rota.if_ranges()[antes..].contains(&Some("\"v1\"".to_owned())),
        "a sonda da retomada já mostrava que a versão é outra"
    );
}

#[tokio::test]
async fn criterio_06a_servidor_que_anuncia_mais_do_que_tem() {
    let cena = Cena::nova();
    publicar("/c06a/arquivo.bin", 2 * MIB, |modo| modo.anuncia_a_mais = 1000);

    let resultado = cena.baixar("/c06a/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::EntregouMenos { .. })), "{resultado:?}");
    assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"]);
}

#[tokio::test]
async fn criterio_06b_content_range_com_inicio_errado_nao_escreve_nada() {
    let cena = Cena::nova();
    publicar("/c06b/arquivo.bin", 4 * MIB, |modo| modo.content_range = ContentRange::InicioErrado);

    let resultado = cena.baixar("/c06b/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::IntervaloErrado)), "{resultado:?}");
    assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"]);
    let parcial = fs::read(cena.destino().join("arquivo.bin.puxa")).unwrap();
    assert!(parcial.iter().all(|byte| *byte == 0), "byte escrito fora do lugar");
}

#[tokio::test]
async fn criterio_06b_content_range_com_total_errado_nunca_conclui_com_conteudo_errado() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c06b2/arquivo.bin", 4 * MIB, |modo| modo.content_range = ContentRange::TotalErrado);

    let concluido = cena.baixar("/c06b2/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(concluido.avisos, [Aviso::ArquivoMudou, Aviso::VersaoInstavel]);
}

#[tokio::test]
async fn criterio_06c_excedente_do_trecho_e_descartado() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c06c/arquivo.bin", 4 * MIB, |modo| modo.entrega_a_mais = 5000);

    let concluido = cena.baixar("/c06c/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
}

#[tokio::test]
async fn criterio_08_sem_validador_forte_usa_uma_conexao_e_recomeca_do_zero() {
    let instante = Some("Wed, 23 Dec 2026 10:00:00 GMT".to_owned());
    let casos = [
        ("sem-validador", None, None, None),
        ("etag-fraco", Some("W/\"v1\"".to_owned()), instante.clone(), Some("Wed, 23 Dec 2026 11:00:00 GMT".to_owned())),
        ("data-igual", None, instante.clone(), instante.clone()),
        ("sem-data", None, instante, None),
    ];
    for (caso, etag, ultima_modificacao, data) in casos {
        let cena = Cena::nova();
        let caminho = format!("/c08/{caso}.bin");
        let (origem, rota) = publicar(&caminho, 2 * MIB, |modo| {
            (modo.etag, modo.ultima_modificacao, modo.data) = (etag, ultima_modificacao, data);
            modo.taxa = Some(4 * MIB as u64);
        });

        cena.baixar_ate(&caminho, 400 * KIB).await;
        let concluido = cena.baixar(&caminho).await.unwrap();

        sha_igual(&concluido.caminho, &origem);
        assert_eq!(rota.intervalos(), [(0, 0), (0, 0)], "{caso}: só as sondas pedem intervalo");
        assert_eq!((rota.pedidos(), rota.reinicios()), (4, 1), "{caso}: uma sonda e um corpo por vez");
    }
}

#[tokio::test]
async fn last_modified_com_date_posterior_baixa_em_trechos() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/lm/arquivo.bin", 4 * MIB, |modo| {
        modo.etag = None;
        modo.ultima_modificacao = Some("Wed, 23 Dec 2026 10:00:00 GMT".into());
        modo.data = Some("Wed, 23 Dec 2026 10:00:01 GMT".into());
        modo.corta_em = Some(300 * KIB as u64);
    });

    let concluido = cena.baixar("/lm/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!((rota.reinicios(), concluido.avisos), (0, vec![]));
}

#[tokio::test]
async fn criterio_09_so_existe_o_parcial_ate_o_fim() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c09/nome.ext", 4 * MIB, |modo| modo.taxa = Some(2 * MIB as u64));
    let controle = Controle::default();
    let tempos = tempos();
    let download = cena.baixar_com("/c09/nome.ext", &tempos, &controle);
    tokio::pin!(download);

    let mut vistas = 0;
    let concluido = no_prazo(async {
        loop {
            tokio::select! {
                resultado = &mut download => break resultado.unwrap(),
                () = sleep(Duration::from_millis(20)) => {
                    let foto = controle.foto();
                    if foto.baixados > 0 && Some(foto.baixados) < foto.total {
                        assert_eq!(cena.arquivos(), ["nome.ext.puxa"]);
                        vistas += 1;
                    }
                }
            }
        }
    })
    .await;

    assert!(vistas > 3, "o teste precisa olhar a pasta durante o download");
    assert_eq!(cena.arquivos(), ["nome.ext"]);
    sha_igual(&concluido.caminho, &origem);
}

#[tokio::test]
async fn criterio_10_nome_ocupado_vira_nome_1() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c10/nome.ext", 2 * MIB, |_| {});
    fs::write(cena.destino().join("nome.ext"), "do usuário").unwrap();

    let concluido = cena.baixar("/c10/nome.ext").await.unwrap();

    assert_eq!(concluido.caminho, cena.destino().join("nome (1).ext"));
    sha_igual(&concluido.caminho, &origem);
    assert_eq!(fs::read(cena.destino().join("nome.ext")).unwrap(), "do usuário".as_bytes());
    assert_eq!(cena.arquivos(), ["nome (1).ext", "nome.ext"]);
}

#[tokio::test]
async fn criterio_10_nome_ocupado_no_meio_do_download_nao_e_sobrescrito() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c10b/nome.ext", 2 * MIB, |modo| modo.taxa = Some(4 * MIB as u64));
    let controle = Controle::default();
    let tempos = tempos();
    let intruso = async {
        while controle.foto().baixados == 0 {
            sleep(Duration::from_millis(2)).await;
        }
        fs::write(cena.destino().join("nome.ext"), "chegou depois").unwrap();
    };

    let download = cena.baixar_com("/c10b/nome.ext", &tempos, &controle);
    let (concluido, ()) = no_prazo(async { tokio::join!(download, intruso) }).await;

    sha_igual(&concluido.unwrap().caminho, &origem);
    assert_eq!(fs::read(cena.destino().join("nome.ext")).unwrap(), b"chegou depois");
    assert_eq!(cena.arquivos(), ["nome (1).ext", "nome.ext"]);
}

#[tokio::test]
async fn criterio_34a_tamanhos_de_borda() {
    for tamanho in [0, 1, 300 * KIB, MIB + 1] {
        let cena = Cena::nova();
        let caminho = format!("/c34a/{tamanho}.bin");
        let (origem, _) = publicar(&caminho, tamanho, |_| {});

        let concluido = cena.baixar(&caminho).await.unwrap();

        sha_igual(&concluido.caminho, &origem);
        assert_eq!((concluido.tamanho, concluido.avisos), (tamanho as u64, vec![]));
    }
}

#[tokio::test]
async fn criterio_34b_chunked_inteiro_conclui_sem_total() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c34b/arquivo.bin", 2 * MIB, |modo| {
        modo.corpo = Corpo::Chunked;
        modo.taxa = Some(8 * MIB as u64);
    });
    let controle = Controle::default();
    let tempos = tempos();
    let olhar = async {
        while controle.foto().baixados == 0 {
            sleep(Duration::from_millis(2)).await;
        }
        controle.foto()
    };

    let download = cena.baixar_com("/c34b/arquivo.bin", &tempos, &controle);
    let (concluido, foto) = no_prazo(async { tokio::join!(download, olhar) }).await;

    let concluido = concluido.unwrap();
    sha_igual(&concluido.caminho, &origem);
    assert_eq!((foto.total, foto.retoma, concluido.avisos), (None, false, vec![]));
}

#[tokio::test]
async fn criterio_34c_chunked_cortado_nunca_conclui_com_o_pedaco() {
    let cena = Cena::nova();
    let cortado = |falhas| {
        move |modo: &mut Modo| {
            (modo.corpo, modo.corta_em, modo.falhas) = (Corpo::Chunked, Some(300 * KIB as u64), falhas);
        }
    };
    let (_, rota) = publicar("/c34c/sempre.bin", 2 * MIB, cortado(None));
    let (origem, _) = publicar("/c34c/uma-vez.bin", 2 * MIB, cortado(Some(1)));

    let sempre = cena.baixar("/c34c/sempre.bin").await;

    assert!(matches!(sempre, Err(Erro::Interrompido)), "{sempre:?}");
    assert_eq!(cena.arquivos(), ["sempre.bin.puxa"]);
    assert_eq!(rota.reinicios(), 5);
    let outra = Cena::nova();
    sha_igual(&outra.baixar("/c34c/uma-vez.bin").await.unwrap().caminho, &origem);
}

#[tokio::test]
async fn criterio_34d_corpo_que_acaba_no_fechamento_conclui_com_aviso() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/c34d/arquivo.bin", 2 * MIB, |modo| modo.corpo = Corpo::AteFechar);

    let concluido = cena.baixar("/c34d/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(concluido.avisos, [Aviso::TamanhoNaoInformado]);
}

#[tokio::test]
async fn criterio_35_trechos_ficam_no_espelho_da_sonda_ate_depois_da_retomada() {
    let cena = Cena::nova();
    let espelho = |etag: &str| {
        let etag = Some(etag.to_owned());
        move |modo: &mut Modo| (modo.etag, modo.taxa) = (etag, Some(MIB as u64))
    };
    let (origem, a) = publicar("/c35/a/arquivo.bin", 8 * MIB, espelho("\"a\""));
    let (_, b) = publicar("/c35/b/arquivo.bin", 8 * MIB, espelho("\"b\""));
    let redirecionador = publicar_redirecionador("/c35/arquivo.bin", ["/c35/a/arquivo.bin", "/c35/b/arquivo.bin"]);

    cena.baixar_ate("/c35/arquivo.bin", 2 * MIB).await;
    let sonda_da_retomada = a.pedidos();
    let concluido = cena.baixar("/c35/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(concluido.avisos, []);
    assert_eq!((redirecionador.pedidos(), b.pedidos(), a.reinicios()), (1, 0, 0));
    let pedidos_de_novo: u64 =
        a.intervalos()[sonda_da_retomada + 1..].iter().map(|(inicio, fim)| fim - inicio + 1).sum();
    assert!(pedidos_de_novo <= 6 * MIB as u64, "a retomada pediu {pedidos_de_novo} bytes, e 2 MiB já estavam no disco");
}

#[tokio::test]
async fn url_final_morta_volta_pela_original_sem_perder_o_progresso() {
    let cena = Cena::nova();
    let com_taxa = |modo: &mut Modo| modo.taxa = Some(MIB as u64);
    let (origem, velha) = publicar("/morta/velha.bin", 4 * MIB, com_taxa);
    let (_, nova) = publicar("/morta/nova.bin", 4 * MIB, com_taxa);
    publicar_redirecionador("/morta/arquivo.bin", ["/morta/velha.bin", "/morta/nova.bin"]);

    cena.baixar_ate("/morta/arquivo.bin", 2 * MIB).await;
    velha.mudar(|modo| modo.status = Some(403));
    let concluido = cena.baixar("/morta/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(concluido.avisos, []);
    assert!(nova.bytes() < 3 * MIB as u64, "baixou de novo o que já tinha: {} bytes", nova.bytes());
}

#[tokio::test]
async fn criterio_36_servidor_que_corta_e_nao_retoma_termina_em_erro() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/c36a/arquivo.bin", 2 * MIB, |modo| {
        (modo.ignora_range, modo.corta_em) = (true, Some(300 * KIB as u64));
    });

    let resultado = cena.baixar("/c36a/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::EntregouMenos { .. })), "{resultado:?}");
    assert_eq!(rota.reinicios(), 5);
    assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"]);
}

#[tokio::test]
async fn criterio_36_servidor_que_mente_o_tamanho_sem_range_termina_em_erro() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/c36b/arquivo.bin", 2 * MIB, |modo| {
        (modo.ignora_range, modo.anuncia_a_mais) = (true, 1000);
    });

    let resultado = cena.baixar("/c36b/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::EntregouMenos { .. })), "{resultado:?}");
    assert_eq!(rota.reinicios(), 5);
    assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"]);
}

#[tokio::test]
async fn criterio_37_conexao_muda_e_abandonada() {
    let cena = Cena::nova();
    let tempos = Tempos { silencio: Duration::from_millis(300), ..tempos() };
    let (origem, rota) = publicar("/c37/pendura.bin", 2 * MIB, |modo| modo.pendura_em = Some(700 * KIB as u64));
    let (outra, _) = publicar("/c37/cala.bin", 2 * MIB, |modo| (modo.cala, modo.falhas) = (true, Some(3)));

    let pendurado = no_prazo(cena.baixar_com("/c37/pendura.bin", &tempos, &Controle::default())).await.unwrap();
    let calado = Cena::nova();
    let calado_concluido = no_prazo(calado.baixar_com("/c37/cala.bin", &tempos, &Controle::default())).await.unwrap();

    sha_igual(&pendurado.caminho, &origem);
    assert!(rota.pedidos() > 3, "cada trecho de 1 MiB precisa de mais de uma conexão");
    sha_igual(&calado_concluido.caminho, &outra);
}

#[tokio::test]
async fn servidor_que_so_fica_mudo_termina_em_erro_de_silencio() {
    let cena = Cena::nova();
    let tempos = Tempos { silencio: Duration::from_millis(30), ..tempos() };
    publicar("/mudo/arquivo.bin", MIB, |modo| modo.cala = true);

    let resultado = no_prazo(cena.baixar_com("/mudo/arquivo.bin", &tempos, &Controle::default())).await;

    assert!(matches!(resultado, Err(Erro::Silencio(_))), "{resultado:?}");
    assert!(cena.arquivos().is_empty());
}

#[tokio::test]
async fn morte_na_finalizacao_conclui_sem_pedir_o_arquivo_de_novo() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/fim/nome.ext", 2 * MIB, |_| {});
    let esperado = cena.baixar("/fim/nome.ext").await.unwrap();
    let (parcial, fim) = (cena.destino().join("nome.ext.puxa"), cena.destino().join("nome.ext"));
    let pedidos = rota.pedidos();

    // O diário ainda diz `finalizando`: quem apaga é quem chamou. Cada passo monta no disco um
    // ponto em que o processo pode ter morrido.
    let com_o_nome_final = cena.baixar("/fim/nome.ext").await.unwrap();
    fs::hard_link(&fim, &parcial).unwrap();
    let com_os_dois_nomes = cena.baixar("/fim/nome.ext").await.unwrap();
    assert_eq!(cena.arquivos(), ["nome.ext"]);
    fs::rename(&fim, &parcial).unwrap();
    let so_com_o_parcial = cena.baixar("/fim/nome.ext").await.unwrap();

    assert_eq!([&com_o_nome_final, &com_os_dois_nomes, &so_com_o_parcial], [&esperado; 3]);
    assert_eq!(cena.arquivos(), ["nome.ext"]);
    assert_eq!(rota.pedidos(), pedidos);
    sha_igual(&fim, &origem);
}

#[tokio::test]
async fn parcial_que_sumiu_ou_encolheu_recomeca_do_zero() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/sumiu/arquivo.bin", 4 * MIB, |modo| modo.taxa = Some(MIB as u64));
    let parcial = cena.destino().join("arquivo.bin.puxa");

    cena.baixar_ate("/sumiu/arquivo.bin", MIB).await;
    fs::File::options().write(true).open(&parcial).unwrap().set_len(10).unwrap();
    cena.baixar_ate("/sumiu/arquivo.bin", MIB).await;
    fs::remove_file(&parcial).unwrap();
    let concluido = cena.baixar("/sumiu/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
}

#[tokio::test]
async fn parcial_apagado_nao_vira_o_de_outro_download_em_nenhuma_fase() {
    for caso in ["trechos", "fluxo-unico", "finalizando"] {
        let cena = Cena::nova();
        let caminhos = ["v1", "v2"].map(|versao| format!("/{caso}/{versao}/disco.img"));
        let com_taxa = |modo: &mut Modo| modo.taxa = Some(2 * MIB as u64);
        let (primeiro, rota) = publicar(&caminhos[0], 4 * MIB, com_taxa);
        let (_, outra) = publicar(&caminhos[1], 4 * MIB, com_taxa);
        let segundo = gerar(50, 4 * MIB);
        outra.mudar(|modo| modo.conteudo = Arc::clone(&segundo));
        rota.mudar(|modo| modo.ignora_range = caso == "fluxo-unico");

        if caso == "finalizando" {
            // O disco de quem morreu antes de dar o nome final e depois perdeu o `.puxa`.
            fs::remove_file(cena.baixar(&caminhos[0]).await.unwrap().caminho).unwrap();
        } else {
            cena.baixar_ate(&caminhos[0], MIB).await;
            fs::remove_file(cena.destino().join("disco.img.puxa")).unwrap();
        }
        cena.baixar_ate(&caminhos[1], MIB).await;
        let antes = outra.bytes();
        let fim = cena.baixar(&caminhos[0]).await.unwrap();
        let outro_fim = cena.baixar(&caminhos[1]).await.unwrap();

        sha_igual(&fim.caminho, &primeiro);
        sha_igual(&outro_fim.caminho, &segundo);
        assert_eq!(cena.arquivos(), ["disco (1).img", "disco.img"], "{caso}");
        assert!(outra.bytes() - antes < 4 * MIB as u64, "{caso}: o segundo perdeu o progresso");
    }
}

#[tokio::test]
async fn pasta_fora_do_ar_da_erro_e_a_volta_continua_de_onde_parou() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/fora/arquivo.bin", 4 * MIB, |modo| modo.taxa = Some(MIB as u64));

    cena.baixar_ate("/fora/arquivo.bin", 2 * MIB).await;
    cena.sem_a_pasta("/fora/arquivo.bin").await;
    let antes = rota.bytes();
    let concluido = cena.baixar("/fora/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
    let baixados = rota.bytes() - antes;
    assert!(baixados < 3 * MIB as u64, "baixou de novo o que já tinha: {baixados} bytes");
}

#[tokio::test]
async fn pasta_fora_do_ar_ao_finalizar_nao_perde_o_arquivo_completo() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/fora-no-fim/nome.ext", 2 * MIB, |_| {});
    let fim = cena.baixar("/fora-no-fim/nome.ext").await.unwrap().caminho;
    fs::rename(&fim, cena.destino().join("nome.ext.puxa")).unwrap();
    let pedidos = rota.pedidos();

    cena.sem_a_pasta("/fora-no-fim/nome.ext").await;
    let concluido = cena.baixar("/fora-no-fim/nome.ext").await.unwrap();

    assert_eq!((concluido.caminho, rota.pedidos()), (fim.clone(), pedidos));
    assert_eq!(cena.arquivos(), ["nome.ext"]);
    sha_igual(&fim, &origem);
}

#[tokio::test]
async fn parcial_que_nao_abre_nao_e_tratado_como_ausente() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/trancado/arquivo.bin", 4 * MIB, |modo| modo.taxa = Some(MIB as u64));
    let parcial = cena.destino().join("arquivo.bin.puxa");

    cena.baixar_ate("/trancado/arquivo.bin", 2 * MIB).await;
    let liberado = fs::metadata(&parcial).unwrap().permissions();
    let mut trancado = liberado.clone();
    trancado.set_readonly(true);
    fs::set_permissions(&parcial, trancado).unwrap();
    cena.erro_de_disco_mantem_o_diario("/trancado/arquivo.bin").await;
    fs::set_permissions(&parcial, liberado).unwrap();
    let antes = rota.bytes();
    let concluido = cena.baixar("/trancado/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
    assert!(rota.bytes() - antes < 3 * MIB as u64);
}

#[tokio::test]
async fn diario_que_nao_abre_nao_e_tratado_como_ausente() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/diario-trancado/arquivo.bin", MIB, |_| {});
    fs::create_dir_all(cena.diario()).unwrap();

    let resultado = cena.baixar("/diario-trancado/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::Disco(_))), "{resultado:?}");
    assert_eq!((rota.pedidos(), cena.arquivos()), (0, vec![]));
}

#[tokio::test]
async fn diario_nunca_promete_byte_que_nao_esta_no_arquivo() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/diario/arquivo.bin", 8 * MIB, |modo| modo.taxa = Some(MIB as u64 / 2));
    let controle = Controle::default();
    let tempos = tempos();
    let conferir = async {
        let mut conferidos = 0;
        while conferidos < 3 {
            sleep(Duration::from_millis(60)).await;
            let Some(diario) = Diario::ler(&cena.diario()).unwrap() else {
                continue;
            };
            let Fase::BaixandoTrechos { trechos, .. } = &diario.fase else {
                break;
            };
            let parcial = fs::read(diario.parcial()).unwrap();
            for trecho in trechos {
                let prometido = trecho.inicio as usize..trecho.posicao as usize;
                assert!(parcial[prometido.clone()] == origem[prometido]);
            }
            conferidos += usize::from(trechos.iter().any(|trecho| trecho.posicao > trecho.inicio));
        }
        conferidos
    };

    let download = cena.baixar_com("/diario/arquivo.bin", &tempos, &controle);
    let (concluido, conferidos) = no_prazo(async { tokio::join!(download, conferir) }).await;

    sha_igual(&concluido.unwrap().caminho, &origem);
    assert!(conferidos > 0, "o teste precisa olhar o diário com progresso");
}

#[tokio::test]
async fn erro_definitivo_do_servidor_para_na_hora() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/404/arquivo.bin", MIB, |modo| modo.status = Some(404));

    let resultado = cena.baixar("/404/arquivo.bin").await;

    assert!(matches!(resultado, Err(Erro::Http(404))), "{resultado:?}");
    assert_eq!(rota.pedidos(), 1);
}

#[tokio::test]
async fn endereco_com_senha_ou_de_outro_esquema_nao_chega_ao_disco() {
    for url in ["http://ana:segredo@127.0.0.1:4261/x", "ftp://127.0.0.1/x"] {
        let cena = Cena::nova();
        let pedido =
            Pedido { url: Url::parse(url).unwrap(), pasta: cena.destino(), diario: cena.diario(), conexoes: 8 };

        let resultado = no_prazo(baixar(&pedido, &tempos(), &Controle::default())).await;

        assert!(matches!(resultado, Err(Erro::Endereco(_))), "{resultado:?}");
        assert!(!cena.diario().exists() && cena.arquivos().is_empty());
    }
}

#[tokio::test]
async fn sonda_com_total_asterisco_cai_em_fluxo_unico() {
    let cena = Cena::nova();
    let (origem, rota) =
        publicar("/asterisco/arquivo.bin", 2 * MIB, |modo| modo.content_range = ContentRange::SemTotal);

    let concluido = cena.baixar("/asterisco/arquivo.bin").await.unwrap();

    sha_igual(&concluido.caminho, &origem);
    assert_eq!((rota.pedidos(), rota.intervalos()), (2, vec![(0, 0)]));
}

#[tokio::test]
async fn servidor_fora_do_ar_por_um_instante_nao_derruba_o_download() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/503/arquivo.bin", 2 * MIB, |modo| modo.status = Some(503));
    let voltar = async {
        while rota.pedidos() < 3 {
            sleep(Duration::from_millis(1)).await;
        }
        rota.mudar(|modo| modo.status = None);
    };

    let (concluido, ()) = tokio::join!(cena.baixar("/503/arquivo.bin"), voltar);

    sha_igual(&concluido.unwrap().caminho, &origem);
}
