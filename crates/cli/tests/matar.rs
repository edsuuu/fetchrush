//! O processo de verdade morrendo no meio, com os prazos do produto.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, LazyLock};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use puxa_falhas::{Modo, Rota, Servidor, Sorteio, gerar, sha256};
use puxa_motor::Faixa;
use puxa_motor::diario::{Diario, Fase};
use puxa_motor::dominio::estado::{Download, Situacao};
use tempfile::TempDir;

const MIB: usize = 1024 * 1024;
const PRAZO: Duration = Duration::from_secs(120);

static SERVIDOR: LazyLock<Servidor> = LazyLock::new(Servidor::na_faixa);

struct Cena {
    raiz: TempDir,
}

impl Cena {
    fn nova() -> Self {
        Self { raiz: tempfile::Builder::new().prefix("puxa-").tempdir().unwrap() }
    }

    fn destino(&self) -> PathBuf {
        self.raiz.path().join("destino")
    }

    fn dados(&self) -> PathBuf {
        self.raiz.path().join("dados")
    }

    /// `puxa baixar` deste caminho para a pasta da cena.
    fn puxa(&self, caminho: &str) -> Processo {
        let destino = self.destino();
        self.rodar(&["baixar", &SERVIDOR.url(caminho), "-o", destino.to_str().unwrap()])
    }

    fn rodar(&self, argumentos: &[&str]) -> Processo {
        let mut comando = Command::new(env!("CARGO_BIN_EXE_puxa"));
        comando.args(argumentos).env("PUXA_DIR", self.dados());
        comando.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Processo(comando.spawn().unwrap())
    }

    fn arquivos(&self) -> Vec<String> {
        let nomes = fs::read_dir(self.destino()).unwrap();
        nomes.map(|entrada| entrada.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Os pedaços que os diários garantem estar no disco.
    fn garantidos(&self) -> Vec<Faixa> {
        let Ok(pasta) = fs::read_dir(self.dados().join("diarios")) else {
            return Vec::new();
        };
        let caminhos = pasta.map(|entrada| entrada.unwrap().path());
        let diarios = caminhos.filter(|caminho| caminho.extension().is_some_and(|fim| fim == "json"));
        let trechos =
            diarios.filter_map(|caminho| Diario::ler(&caminho).unwrap()).flat_map(|diario| match diario.fase {
                Fase::BaixandoTrechos { trechos, .. } => trechos,
                _ => Vec::new(),
            });
        trechos.collect()
    }

    /// Bytes que os diários garantem.
    fn no_diario(&self) -> u64 {
        self.garantidos().iter().map(|trecho| trecho.posicao - trecho.inicio).sum()
    }

    fn lista(&self) -> Vec<Download> {
        let fim = self.rodar(&["lista", "--json"]).terminar();
        assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
        serde_json::from_slice(&fim.stdout).unwrap()
    }
}

/// Nenhum pedido feito a partir de `antes` toca no que o diário já garantia. A sonda, de um byte,
/// não conta.
fn nao_pediu_de_novo(rota: &Rota, antes: usize, guardados: &[Faixa]) {
    for (inicio, fim) in rota.intervalos().split_off(antes).into_iter().filter(|pedido| *pedido != (0, 0)) {
        let repetido = guardados.iter().any(|trecho| inicio < trecho.posicao && fim >= trecho.inicio);
        assert!(!repetido, "pediu {inicio}-{fim} de novo, com {guardados:?} no disco");
    }
}

/// Morre junto com o teste, passe ele ou não.
struct Processo(Child);

impl Processo {
    fn matar(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }

    fn terminar(mut self) -> Output {
        // Lê enquanto espera: com o cano cheio, quem escreve para e o teste esperaria para sempre.
        let mut saida = self.0.stdout.take().unwrap();
        let leitor = thread::spawn(move || {
            let mut lido = Vec::new();
            saida.read_to_end(&mut lido).map(|_| lido)
        });
        let comeco = Instant::now();
        let status = loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                break status;
            }
            assert!(comeco.elapsed() < PRAZO, "o puxa não terminou no prazo");
            sleep(Duration::from_millis(20));
        };
        let stdout = leitor.join().unwrap().unwrap();
        let mut stderr = Vec::new();
        self.0.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
        Output { status, stdout, stderr }
    }
}

impl Drop for Processo {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn esperar_ate(condicao: impl Fn() -> bool) {
    let comeco = Instant::now();
    while !condicao() {
        assert!(comeco.elapsed() < PRAZO, "o download não andou no prazo");
        sleep(Duration::from_millis(5));
    }
}

fn publicar(caminho: &str, tamanho: usize, taxa: usize) -> (Arc<[u8]>, Arc<Rota>) {
    let conteudo = gerar(tamanho as u64, tamanho);
    let modo = Modo { conteudo: Arc::clone(&conteudo), taxa: Some(taxa as u64), ..Modo::default() };
    (conteudo, SERVIDOR.publicar(caminho, modo))
}

/// Mata o `puxa` tantas vezes, em momentos sorteados com semente fixa, e deixa a última terminar.
/// `taxa` é por conexão: tem de ser baixa para o arquivo não acabar antes da última morte.
fn morrer_e_retomar(caminho: &str, mortes: usize, taxa: usize) {
    let cena = Cena::nova();
    let (origem, rota) = publicar(caminho, 64 * MIB, taxa);
    let mut sorteio = Sorteio(7);
    let mut retomadas_com_progresso = 0;

    for morte in 1..=mortes {
        let (antes, bytes, guardados) = (rota.intervalos().len(), rota.bytes(), cena.garantidos());
        let garantidos = cena.no_diario();
        let processo = cena.puxa(caminho);
        // Conta a partir do primeiro bloco: com a máquina cheia, só abrir o programa já demora.
        esperar_ate(|| rota.bytes() > bytes + 1);
        sleep(Duration::from_millis(200 + sorteio.proximo() % 1800));
        processo.matar();
        nao_pediu_de_novo(&rota, antes, &guardados);
        assert!(cena.no_diario() >= garantidos, "morte {morte}: a retomada perdeu progresso");
        assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"], "morte {morte}");
        retomadas_com_progresso += usize::from(garantidos > 0);
    }
    let (antes, guardados) = (rota.intervalos().len(), cena.garantidos());
    let fim = cena.puxa(caminho).terminar();

    assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
    assert_eq!(sha256(&fs::read(cena.destino().join("arquivo.bin")).unwrap()), sha256(&origem));
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
    assert!(retomadas_com_progresso > 0);
    nao_pediu_de_novo(&rota, antes, &guardados);
}

#[test]
fn criterio_07_morto_5_vezes_em_momentos_sorteados() {
    morrer_e_retomar("/c07/arquivo.bin", 5, 3 * MIB / 2);
}

#[test]
#[ignore = "lento, cerca de 1 min: o critério 7 inteiro"]
fn criterio_07_morto_20_vezes_em_momentos_sorteados() {
    morrer_e_retomar("/c07-inteiro/arquivo.bin", 20, 3 * MIB / 16);
}

/// Critério 38: o disco como fica quando o processo morre em cada ponto da finalização, com o
/// `estado.json` ainda em "na fila", que é como o "baixando" é guardado.
#[test]
fn criterio_38_morte_na_finalizacao_volta_como_concluido() {
    let caminho = "/c38/arquivo.bin";
    let conteudo = gerar(38, MIB);
    let modo = Modo { conteudo: Arc::clone(&conteudo), ..Modo::default() };
    let rota = SERVIDOR.publicar(caminho, modo);
    let url = SERVIDOR.url(caminho);
    let casos = [
        ("antes do nome final", &["arquivo.bin.puxa"][..]),
        ("com os dois nomes", &["arquivo.bin.puxa", "arquivo.bin"]),
        ("depois de o .puxa sumir", &["arquivo.bin"]),
    ];

    for ((ponto, no_disco), volta) in casos.iter().flat_map(|caso| ["lista", "baixar"].map(|volta| (*caso, volta))) {
        let cena = Cena::nova();
        let destino = cena.destino();
        let adicionado = cena.rodar(&["adicionar", &url, "-o", destino.to_str().unwrap()]).terminar();
        assert!(adicionado.status.success(), "{}", String::from_utf8_lossy(&adicionado.stderr));
        fs::create_dir(&destino).unwrap();
        fs::write(destino.join(no_disco[0]), &conteudo).unwrap();
        if let [primeiro, segundo] = no_disco {
            fs::hard_link(destino.join(primeiro), destino.join(segundo)).unwrap();
        }
        let fase = Fase::Finalizando { nome_final: "arquivo.bin".into(), tamanho: MIB as u64 };
        let diario = cena.dados().join("diarios/1.json");
        let novo = Diario::novo(diario.clone(), url.clone(), url.clone(), destino.clone(), "arquivo.bin".into(), fase);
        novo.gravar().unwrap();

        if volta == "baixar" {
            let fim = cena.puxa(caminho).terminar();
            assert!(fim.status.success(), "{ponto}: {}", String::from_utf8_lossy(&fim.stderr));
        }
        let lista = cena.lista();

        let esperado = Situacao::Concluido { caminho: destino.join("arquivo.bin") };
        assert_eq!(lista.len(), 1, "{ponto}, {volta}");
        assert_eq!(lista[0].situacao, esperado, "{ponto}, {volta}");
        assert_eq!(cena.arquivos(), ["arquivo.bin"], "{ponto}, {volta}");
        assert_eq!(sha256(&fs::read(destino.join("arquivo.bin")).unwrap()), sha256(&conteudo));
        assert!(!diario.exists(), "{ponto}, {volta}: o diário ficou para trás");
    }
    assert_eq!(rota.pedidos(), 0, "o arquivo já estava no disco: nada a pedir ao servidor");
}

/// Mata o `puxa adicionar` enquanto ele grava o `estado.json`. O que um comando anterior confirmou
/// não se perde, e o arquivo nunca é dado como corrompido.
#[test]
fn morte_durante_a_gravacao_do_estado_nao_perde_a_lista() {
    let cena = Cena::nova();
    // Uma lista grande, para a gravação durar o bastante para ser interrompida.
    let urls: Vec<String> = (0..1000).map(|numero| SERVIDOR.url(&format!("/estado/{numero}"))).collect();
    let lote: Vec<&str> = std::iter::once("adicionar").chain(urls.iter().map(String::as_str)).collect();
    assert!(cena.rodar(&lote).terminar().status.success());
    let [estado, provisorio] = ["estado.json", "estado.json.tmp"].map(|nome| cena.dados().join(nome));
    let tamanho = || fs::metadata(&estado).map(|dados| dados.len()).ok();
    let mut confirmados = 1000;
    let mut no_meio_da_gravacao = 0;

    for rodada in 0..12 {
        let url = SERVIDOR.url(&format!("/estado/extra-{rodada}"));
        let antes = tamanho();
        let mut processo = cena.rodar(&["adicionar", &url]);
        let comeco = Instant::now();
        // O provisório apareceu, ou alguém está mexendo direto no arquivo: é agora.
        while !provisorio.exists() && tamanho() == antes && processo.0.try_wait().unwrap().is_none() {
            assert!(comeco.elapsed() < PRAZO, "o `adicionar` não gravou nem terminou");
        }
        processo.matar();
        no_meio_da_gravacao += usize::from(provisorio.exists());

        let agora = cena.lista().len();

        assert!((confirmados..=confirmados + 1).contains(&agora), "rodada {rodada}: {agora} de {confirmados}");
        confirmados = agora;
        // Apagado para a rodada seguinte saber quando a gravação dela começou.
        let _ = fs::remove_file(&provisorio);
        let sobrou = fs::read_dir(cena.dados()).unwrap().map(|entrada| entrada.unwrap().file_name());
        assert!(sobrou.into_iter().all(|nome| !nome.to_string_lossy().contains("corrompido")), "rodada {rodada}");
    }
    assert!(no_meio_da_gravacao > 0, "nenhuma morte pegou a gravação: o teste não provou nada");
}

/// Os dois estados que o teste acima raramente acerta: metade do provisório escrita, e a janela
/// entre os dois `rename`, em que não há `estado.json`.
#[test]
fn estado_interrompido_entre_os_passos_da_gravacao_volta_inteiro() {
    let cena = Cena::nova();
    let adicionar = |nome: &str| {
        let fim = cena.rodar(&["adicionar", &SERVIDOR.url(nome)]).terminar();
        assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
    };
    let urls = || cena.lista().into_iter().map(|download| download.url).collect::<Vec<_>>();
    let [estado, anterior, provisorio] =
        ["estado.json", "estado.json.bak", "estado.json.tmp"].map(|nome| cena.dados().join(nome));
    adicionar("/dois/a");
    adicionar("/dois/b");
    let as_duas = urls();

    fs::write(&provisorio, &fs::read(&estado).unwrap()[..40]).unwrap();
    assert_eq!(urls(), as_duas);

    // Morreu depois de guardar o anterior e antes de pôr o novo no lugar: vale o anterior, e o
    // comando que gravava não tinha chegado a confirmar.
    fs::rename(&estado, &anterior).unwrap();
    assert_eq!(urls(), as_duas);
    adicionar("/dois/c");

    assert_eq!(urls().len(), 3);
    assert!(!cena.dados().join("estado.json.corrompido").exists());
}

#[test]
fn parcial_apagado_nao_vira_o_de_outro_download_de_mesmo_nome_e_tamanho() {
    let cena = Cena::nova();
    let (primeiro, _) = publicar("/v1/disco.img", 16 * MIB, MIB / 2);
    let (_, rota) = publicar("/v2/disco.img", 16 * MIB, MIB / 2);
    let segundo = gerar(2, 16 * MIB);
    rota.mudar(|modo| (modo.conteudo, modo.etag) = (Arc::clone(&segundo), Some("\"v2\"".into())));
    let morrer_no_meio = |caminho| {
        let garantidos = cena.no_diario();
        let processo = cena.puxa(caminho);
        esperar_ate(|| cena.no_diario() > garantidos);
        processo.matar();
    };

    morrer_no_meio("/v1/disco.img");
    fs::remove_file(cena.destino().join("disco.img.puxa")).unwrap();
    morrer_no_meio("/v2/disco.img");
    let antes = rota.bytes();
    let fins = ["/v1/disco.img", "/v2/disco.img"].map(|caminho| cena.puxa(caminho).terminar());

    for (fim, origem) in fins.iter().zip([primeiro, segundo]) {
        assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
        let caminho = String::from_utf8_lossy(&fim.stdout);
        assert_eq!(sha256(&fs::read(caminho.trim_end()).unwrap()), sha256(&origem), "{caminho}");
    }
    let mut arquivos = cena.arquivos();
    arquivos.sort();
    assert_eq!(arquivos, ["disco (1).img", "disco.img"]);
    assert!(rota.bytes() - antes < 16 * MIB as u64, "o segundo perdeu o progresso");
}

#[test]
fn criterio_35_depois_da_morte_pede_direto_ao_espelho_guardado() {
    let cena = Cena::nova();
    let (origem, espelho) = publicar("/c35/a/arquivo.bin", 16 * MIB, MIB);
    let (_, outro) = publicar("/c35/b/arquivo.bin", 16 * MIB, MIB);
    outro.mudar(|modo| modo.etag = Some("\"outro\"".into()));
    let redireciona = vec!["/c35/a/arquivo.bin".to_owned(), "/c35/b/arquivo.bin".to_owned()];
    let redirecionador = SERVIDOR.publicar("/c35/arquivo.bin", Modo { redireciona, ..Modo::default() });

    let processo = cena.puxa("/c35/arquivo.bin");
    esperar_ate(|| cena.no_diario() > 0);
    processo.matar();
    let fim = cena.puxa("/c35/arquivo.bin").terminar();

    assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
    assert_eq!(sha256(&fs::read(cena.destino().join("arquivo.bin")).unwrap()), sha256(&origem));
    assert_eq!((redirecionador.pedidos(), outro.pedidos(), espelho.reinicios()), (1, 0, 0));
}

#[test]
fn criterio_03_a_pessoa_fica_sabendo_que_nao_retoma() {
    let cena = Cena::nova();
    let (_, rota) = publicar("/c03/arquivo.bin", MIB, 100 * MIB);
    rota.mudar(|modo| modo.ignora_range = true);

    let fim = cena.puxa("/c03/arquivo.bin").terminar();

    assert!(fim.status.success());
    let mensagens = String::from_utf8(fim.stderr).unwrap();
    assert!(mensagens.contains("não retoma"), "{mensagens}");
    let caminho = String::from_utf8(fim.stdout).unwrap();
    assert_eq!(caminho.trim_end(), cena.destino().join("arquivo.bin").to_str().unwrap());
}

#[test]
fn erro_sai_em_uma_linha_e_com_codigo_diferente_de_zero() {
    let cena = Cena::nova();

    let fim = cena.puxa("/nao-existe").terminar();

    assert_eq!(fim.status.code(), Some(1));
    assert_eq!(String::from_utf8(fim.stderr).unwrap(), "erro: o servidor respondeu com o código 404\n");
}
