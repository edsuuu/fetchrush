//! O processo de verdade morrendo no meio, com os prazos do produto.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, LazyLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use puxa_falhas::{Modo, Rota, Servidor, Sorteio, gerar, sha256};
use puxa_motor::diario::{Diario, Fase};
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

    fn puxa(&self, caminho: &str) -> Processo {
        let mut comando = Command::new(env!("CARGO_BIN_EXE_puxa"));
        comando.args(["baixar", &SERVIDOR.url(caminho), "-o"]).arg(self.destino());
        comando.env("PUXA_DIR", self.raiz.path().join("dados"));
        comando.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Processo(comando.spawn().unwrap())
    }

    fn arquivos(&self) -> Vec<String> {
        let nomes = fs::read_dir(self.destino()).unwrap();
        nomes.map(|entrada| entrada.unwrap().file_name().into_string().unwrap()).collect()
    }

    /// Bytes que os diários garantem, somando os trechos.
    fn no_diario(&self) -> u64 {
        let Ok(pasta) = fs::read_dir(self.raiz.path().join("dados/diarios")) else {
            return 0;
        };
        let caminhos = pasta.map(|entrada| entrada.unwrap().path());
        let diarios = caminhos.filter(|caminho| caminho.extension().is_some_and(|fim| fim == "json"));
        let garantidos = diarios.filter_map(|caminho| Diario::ler(&caminho).unwrap()).map(|diario| match diario.fase {
            Fase::BaixandoTrechos { trechos, .. } => trechos.iter().map(|trecho| trecho.posicao - trecho.inicio).sum(),
            _ => 0,
        });
        garantidos.sum()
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
        let comeco = Instant::now();
        let status = loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                break status;
            }
            assert!(comeco.elapsed() < PRAZO, "o puxa não terminou no prazo");
            sleep(Duration::from_millis(20));
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        self.0.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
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

#[test]
fn criterio_07_morto_5_vezes_em_momentos_sorteados() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c07/arquivo.bin", 64 * MIB, 3 * MIB / 2);
    let mut sorteio = Sorteio(7);
    let mut retomadas_com_progresso = 0;

    for _ in 0..5 {
        let (bytes, garantidos) = (rota.bytes(), cena.no_diario());
        let processo = cena.puxa("/c07/arquivo.bin");
        // Conta a partir do primeiro bloco: com a máquina cheia, só abrir o programa já demora.
        esperar_ate(|| rota.bytes() > bytes + 1);
        sleep(Duration::from_millis(200 + sorteio.proximo() % 1800));
        processo.matar();
        assert!(cena.no_diario() >= garantidos, "a retomada perdeu progresso");
        assert_eq!(cena.arquivos(), ["arquivo.bin.puxa"]);
        retomadas_com_progresso += usize::from(cena.no_diario() > 0);
    }
    let antes = rota.intervalos().len();
    let garantidos = cena.no_diario();
    let fim = cena.puxa("/c07/arquivo.bin").terminar();

    assert!(fim.status.success(), "{}", String::from_utf8_lossy(&fim.stderr));
    assert_eq!(sha256(&fs::read(cena.destino().join("arquivo.bin")).unwrap()), sha256(&origem));
    assert_eq!(cena.arquivos(), ["arquivo.bin"]);
    assert!(retomadas_com_progresso > 0);
    let pedidos: u64 = rota.intervalos()[antes + 1..].iter().map(|(inicio, fim)| fim - inicio + 1).sum();
    assert_eq!(pedidos, 64 * MIB as u64 - garantidos, "pediu de novo o que o diário já garantia");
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
