//! Os comandos do `puxa` sobre a mesma pasta de dados: fila, lista, Ctrl-C e a trava.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::{Arc, LazyLock};
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime};

use puxa_falhas::{Modo, Rota, Servidor, gerar, sha256};
use serde_json::Value;
use tempfile::TempDir;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
const PRAZO: Duration = Duration::from_secs(60);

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

    fn comando(&self, argumentos: &[&str]) -> Command {
        let mut comando = Command::new(env!("CARGO_BIN_EXE_puxa"));
        // A pasta atual é a da cena: um `-o` esquecido não escreve fora dela.
        comando.args(argumentos).current_dir(self.raiz.path()).env("PUXA_DIR", self.dados());
        comando.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        comando
    }

    fn iniciar(&self, argumentos: &[&str]) -> Processo {
        let mut filho = self.comando(argumentos).spawn().unwrap();
        // Lidos à parte: um processo com o cano cheio nunca terminaria.
        let stdout = ler(filho.stdout.take().unwrap());
        let stderr = ler(filho.stderr.take().unwrap());
        Processo { filho, stdout: Some(stdout), stderr: Some(stderr) }
    }

    fn puxa(&self, argumentos: &[&str]) -> Output {
        self.iniciar(argumentos).terminar()
    }

    /// Roda com a saída e o erro já sem leitor, como num `| head` que terminou.
    fn puxa_sem_leitor(&self, argumentos: &[&str]) -> ExitStatus {
        let mut filho = self.comando(argumentos).spawn().unwrap();
        drop((filho.stdout.take(), filho.stderr.take()));
        Processo { filho, stdout: None, stderr: None }.esperar()
    }

    fn lista(&self) -> Vec<Value> {
        let fim = self.puxa(&["lista", "--json"]);
        assert!(fim.status.success(), "{}", texto(&fim.stderr));
        serde_json::from_slice(&fim.stdout).unwrap()
    }

    fn arquivos(&self) -> Vec<String> {
        let nomes = fs::read_dir(self.destino()).unwrap();
        let mut nomes: Vec<_> = nomes.map(|entrada| entrada.unwrap().file_name().into_string().unwrap()).collect();
        nomes.sort();
        nomes
    }

    /// Bytes que o diário do download garante.
    fn garantidos(&self, id: u64) -> u64 {
        let Ok(diario) = fs::read(self.dados().join(format!("diarios/{id}.json"))) else { return 0 };
        let diario: Value = serde_json::from_slice(&diario).unwrap();
        let Some(trechos) = diario["fase"]["baixando_trechos"]["trechos"].as_array() else { return 0 };
        trechos.iter().map(|trecho| trecho["posicao"].as_u64().unwrap() - trecho["inicio"].as_u64().unwrap()).sum()
    }
}

fn ler(mut cano: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut tudo = Vec::new();
        cano.read_to_end(&mut tudo).unwrap();
        tudo
    })
}

/// Morre junto com o teste, passe ele ou não.
struct Processo {
    filho: Child,
    stdout: Option<thread::JoinHandle<Vec<u8>>>,
    stderr: Option<thread::JoinHandle<Vec<u8>>>,
}

impl Processo {
    fn vivo(&mut self) -> bool {
        self.filho.try_wait().unwrap().is_none()
    }

    fn esperar(&mut self) -> ExitStatus {
        let comeco = Instant::now();
        loop {
            if let Some(status) = self.filho.try_wait().unwrap() {
                return status;
            }
            assert!(comeco.elapsed() < PRAZO, "o puxa não terminou no prazo");
            sleep(Duration::from_millis(10));
        }
    }

    fn terminar(mut self) -> Output {
        let status = self.esperar();
        let juntar = |linha: Option<thread::JoinHandle<Vec<u8>>>| linha.unwrap().join().unwrap();
        Output { status, stdout: juntar(self.stdout.take()), stderr: juntar(self.stderr.take()) }
    }
}

impl Drop for Processo {
    fn drop(&mut self) {
        let _ = self.filho.kill();
        let _ = self.filho.wait();
    }
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn esperar_ate(condicao: impl Fn() -> bool) {
    let comeco = Instant::now();
    while !condicao() {
        assert!(comeco.elapsed() < PRAZO, "o download não andou no prazo");
        sleep(Duration::from_millis(5));
    }
}

fn publicar(caminho: &str, tamanho: usize, taxa: usize) -> (Arc<[u8]>, Arc<Rota>) {
    let conteudo = gerar(tamanho as u64 + 7, tamanho);
    let modo = Modo { conteudo: Arc::clone(&conteudo), taxa: Some(taxa as u64), ..Modo::default() };
    (conteudo, SERVIDOR.publicar(caminho, modo))
}

/// Conteúdo e hora da última mudança do que só quem segura a trava pode gravar, e os nomes de tudo.
fn retrato(dados: &Path) -> BTreeMap<String, Option<(Vec<u8>, SystemTime)>> {
    let mut tudo = BTreeMap::new();
    for pasta in [dados.to_owned(), dados.join("diarios")] {
        for entrada in fs::read_dir(pasta).unwrap().map(Result::unwrap) {
            let nome = entrada.file_name().into_string().unwrap();
            // O diário do download em andamento muda sozinho, e o provisório dele vai e volta.
            if nome == "1.tmp" {
                continue;
            }
            let estado = nome.starts_with("estado.json");
            let visto =
                estado.then(|| (fs::read(entrada.path()).unwrap(), entrada.metadata().unwrap().modified().unwrap()));
            tudo.insert(nome, visto);
        }
    }
    tudo
}

#[test]
fn criterio_39_com_a_trava_ocupada_todo_comando_sai_com_codigo_3() {
    let cena = Cena::nova();
    publicar("/c39/a.bin", 8 * MIB, 32 * KIB);
    let (_, rota_b) = publicar("/c39/b.bin", KIB, MIB);
    let (a, b) = (SERVIDOR.url("/c39/a.bin"), SERVIDOR.url("/c39/b.bin"));
    let mut lento = cena.iniciar(&["baixar", &a, "-o", "destino"]);
    esperar_ate(|| cena.garantidos(1) > 0);
    let antes = retrato(&cena.dados());

    let comandos: [&[&str]; 7] = [
        &["baixar", &b, "-o", "destino-b"],
        &["remover", "1", "--apagar-parcial"],
        &["servir"],
        &["servir", "--ate-concluir"],
        &["adicionar", &b],
        &["lista"],
        &["lista", "--json"],
    ];
    for comando in comandos {
        let fim = cena.puxa(comando);

        assert_eq!(fim.status.code(), Some(3), "{comando:?}");
        // Um `baixar` não tem API: `adicionar` e `lista` não têm a quem pedir.
        let saida = match comando[0] {
            "adicionar" | "lista" => "feche a outra instância ou espere ela terminar",
            _ => "use `puxa adicionar <URL>` ou feche a outra instância",
        };
        assert_eq!(
            texto(&fim.stderr),
            format!("erro: o Puxa já está aberto nesta pasta de dados; {saida}\n"),
            "{comando:?}"
        );
        assert_eq!(texto(&fim.stdout), "", "{comando:?}");
    }

    assert!(lento.vivo(), "os comandos não esperaram o primeiro acabar");
    assert_eq!(retrato(&cena.dados()), antes);
    assert_eq!(rota_b.pedidos(), 0);
    assert!(!cena.raiz.path().join("destino-b").exists());
    assert_eq!(cena.arquivos(), ["a.bin.puxa"]);

    drop(lento);
    let lista = cena.lista();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0]["situacao"]["tipo"], "na_fila");
    assert!(lista[0]["baixados"].as_u64().unwrap() > 0, "o progresso de quem morreu está na lista");
}

/// O mesmo sinal do Ctrl-C no terminal.
#[cfg(unix)]
fn interromper(processo: Processo) -> Output {
    let pid = processo.filho.id().to_string();
    assert!(Command::new("kill").args(["-INT", &pid]).status().unwrap().success());
    processo.terminar()
}

#[cfg(unix)]
#[test]
fn criterio_24_ctrl_c_no_servir_deixa_na_fila_com_o_progresso() {
    let cena = Cena::nova();
    publicar("/c24-servir/a.bin", 8 * MIB, 128 * KIB);
    assert!(cena.puxa(&["adicionar", &SERVIDOR.url("/c24-servir/a.bin"), "-o", "destino"]).status.success());
    let processo = cena.iniciar(&["servir", "--sem-api"]);
    esperar_ate(|| cena.garantidos(1) > 0);

    let interrompido = interromper(processo);

    assert_eq!(interrompido.status.code(), Some(0), "{}", texto(&interrompido.stderr));
    let lista = cena.lista();
    assert_eq!(lista[0]["situacao"]["tipo"], "na_fila");
    assert_eq!(lista[0]["baixados"].as_u64(), Some(cena.garantidos(1)));
    assert_eq!(cena.arquivos(), ["a.bin.puxa"]);
}

#[cfg(unix)]
#[test]
fn criterio_24_ctrl_c_pausa_limpo_e_rodar_de_novo_retoma() {
    let cena = Cena::nova();
    let (origem, rota) = publicar("/c24/a.bin", 8 * MIB, 128 * KIB);
    let url = SERVIDOR.url("/c24/a.bin");
    let processo = cena.iniciar(&["baixar", &url, "-o", "destino"]);
    esperar_ate(|| cena.garantidos(1) > 0);

    let interrompido = interromper(processo);

    let mensagens = texto(&interrompido.stderr);
    assert_eq!(interrompido.status.code(), Some(130), "{mensagens}");
    assert!(mensagens.ends_with("erro: pausado; rode o mesmo comando para continuar\n"), "{mensagens}");
    let lista = cena.lista();
    assert_eq!(lista[0]["situacao"]["tipo"], "pausado");
    let guardados = cena.garantidos(1);
    assert_eq!(lista[0]["baixados"].as_u64(), Some(guardados));

    let pedidos = rota.intervalos().len();
    let fim = cena.puxa(&["baixar", &url, "-o", "destino"]);

    assert!(fim.status.success(), "{}", texto(&fim.stderr));
    assert_eq!(sha256(&fs::read(cena.destino().join("a.bin")).unwrap()), sha256(&origem));
    let pedidos: u64 = rota.intervalos()[pedidos + 1..].iter().map(|(inicio, fim)| fim - inicio + 1).sum();
    assert_eq!(pedidos, 8 * MIB as u64 - guardados);
    assert_eq!(cena.lista().len(), 1);
}

#[cfg(unix)]
#[test]
fn criterio_24_ctrl_c_no_segundo_endereco_e_rodar_de_novo_nao_repete_o_primeiro() {
    let cena = Cena::nova();
    let (_, rota_a) = publicar("/c24-lote/a.bin", MIB, 100 * MIB);
    let (origem_b, _) = publicar("/c24-lote/b.bin", 8 * MIB, 128 * KIB);
    publicar("/c24-lote/c.bin", KIB, MIB);
    let [a, b, c] = ["a", "b", "c"].map(|nome| SERVIDOR.url(&format!("/c24-lote/{nome}.bin")));
    let comando = ["baixar", &a, &b, &c, "-o", "destino"];
    let processo = cena.iniciar(&comando);
    esperar_ate(|| cena.garantidos(2) > 0);

    let interrompido = interromper(processo);

    let mensagens = texto(&interrompido.stderr);
    assert_eq!(interrompido.status.code(), Some(130), "{mensagens}");
    assert!(mensagens.ends_with("erro: pausado; rode o mesmo comando para continuar\n"), "{mensagens}");
    let pedidos = rota_a.pedidos();

    let fim = cena.puxa(&comando);

    assert!(fim.status.success(), "{}", texto(&fim.stderr));
    assert_eq!(cena.arquivos(), ["a.bin", "b.bin", "c.bin"]);
    assert_eq!(rota_a.pedidos(), pedidos, "o que já estava pronto não volta à rede");
    assert_eq!(sha256(&fs::read(cena.destino().join("b.bin")).unwrap()), sha256(&origem_b));
    let mostrados = texto(&fim.stdout);
    let nomes: Vec<_> = mostrados.lines().map(|linha| Path::new(linha).file_name().unwrap()).collect();
    assert_eq!(nomes, ["a.bin", "b.bin", "c.bin"]);
}

/// Entre o arquivo ficar pronto e o `puxa` perceber passa até um quarto de segundo.
#[cfg(unix)]
#[test]
fn criterio_24_ctrl_c_com_o_arquivo_recem_concluido_nao_o_repete() {
    publicar("/c24-pronto/a.bin", KIB, MIB);
    publicar("/c24-pronto/b.bin", KIB, MIB);
    let [a, b] = ["a", "b"].map(|nome| SERVIDOR.url(&format!("/c24-pronto/{nome}.bin")));
    let interromper_com_a_pronto = |cena: &Cena, comando: &[&str]| {
        let processo = cena.iniciar(comando);
        esperar_ate(|| cena.destino().join("a.bin").exists());
        interromper(processo)
    };

    let sozinho = Cena::nova();
    let fim = interromper_com_a_pronto(&sozinho, &["baixar", &a, "-o", "destino"]);
    assert_eq!(fim.status.code(), Some(0), "não ficou nada para continuar: {}", texto(&fim.stderr));

    let lote = Cena::nova();
    let comando = ["baixar", &a, &b, "-o", "destino"];
    let fim = interromper_com_a_pronto(&lote, &comando);
    assert_eq!(fim.status.code(), Some(130), "{}", texto(&fim.stderr));
    assert!(lote.puxa(&comando).status.success());
    assert_eq!(lote.arquivos(), ["a.bin", "b.bin"]);
}

#[test]
fn criterio_24_repetir_o_lote_que_falhou_so_baixa_o_que_faltou() {
    let cena = Cena::nova();
    let (_, rota_a) = publicar("/c24-falha/a.bin", KIB, MIB);
    let [a, b] = ["a", "b"].map(|nome| SERVIDOR.url(&format!("/c24-falha/{nome}.bin")));
    let comando = ["baixar", &a, &b, "-o", "destino"];
    assert_eq!(cena.puxa(&comando).status.code(), Some(1));
    publicar("/c24-falha/b.bin", KIB, MIB);
    let pedidos = rota_a.pedidos();

    assert!(cena.puxa(&comando).status.success());

    assert_eq!(cena.arquivos(), ["a.bin", "b.bin"]);
    assert_eq!(rota_a.pedidos(), pedidos);

    // Sem nada pendente é um pedido novo, como sempre foi com um endereço só.
    assert!(cena.puxa(&comando).status.success());
    assert_eq!(cena.arquivos(), ["a (1).bin", "a.bin", "b (1).bin", "b.bin"]);
}

#[test]
fn criterio_24_adicionar_remover_servir_e_lista() {
    let cena = Cena::nova();
    let (origem, _) = publicar("/fila/a.bin", MIB, 100 * MIB);
    let (_, rota_b) = publicar("/fila/b.bin", MIB, 100 * MIB);
    let (a, b) = (SERVIDOR.url("/fila/a.bin"), SERVIDOR.url("/fila/b.bin"));

    let adicionados = cena.puxa(&["adicionar", &a, &b, "-o", "destino"]);
    assert!(adicionados.status.success(), "{}", texto(&adicionados.stderr));
    assert_eq!(texto(&adicionados.stdout), format!("1  {a}\n2  {b}\n"));
    let lista = cena.lista();
    assert_eq!(lista.len(), 2);
    assert!(lista.iter().all(|download| download["situacao"]["tipo"] == "na_fila" && download["fila"] == "Principal"));
    assert!(cena.puxa(&["remover", "2"]).status.success());

    let servido = cena.puxa(&["servir", "--sem-api", "--ate-concluir"]);

    assert!(servido.status.success(), "{}", texto(&servido.stderr));
    let caminho = cena.destino().join("a.bin");
    assert!(texto(&servido.stdout).contains(caminho.to_str().unwrap()), "{}", texto(&servido.stdout));
    assert_eq!(sha256(&fs::read(caminho).unwrap()), sha256(&origem));
    assert_eq!(rota_b.pedidos(), 0);
    assert_eq!(cena.lista()[0]["situacao"]["tipo"], "concluido");
    let humana = texto(&cena.puxa(&["lista"]).stdout);
    assert!(humana.contains("concluído") && humana.contains("100%") && humana.contains("a.bin"), "{humana}");
}

#[test]
fn baixar_com_json_sai_em_linhas_com_o_andamento_e_os_trechos() {
    let cena = Cena::nova();
    publicar("/json/a.bin", 4 * MIB, MIB);

    let fim = cena.puxa(&["baixar", &SERVIDOR.url("/json/a.bin"), "-o", "destino", "--json"]);

    assert!(fim.status.success(), "{}", texto(&fim.stderr));
    let linhas: Vec<Value> = texto(&fim.stdout).lines().map(|linha| serde_json::from_str(linha).unwrap()).collect();
    let andando =
        |linha: &Value| linha["situacao"]["tipo"] == "baixando" && !linha["trechos"].as_array().unwrap().is_empty();
    assert!(linhas.iter().any(andando), "{linhas:?}");
    let ultima = linhas.last().unwrap();
    assert_eq!(ultima["situacao"]["tipo"], "concluido");
    // Os dois lados pela pasta real: no macOS, o `/var` do `TMPDIR` é um atalho para `/private/var`.
    let real = |caminho: PathBuf| fs::canonicalize(caminho).unwrap();
    let informado = PathBuf::from(ultima["situacao"]["caminho"].as_str().unwrap());
    assert_eq!(real(informado), real(cena.destino().join("a.bin")));
    assert_eq!(ultima["baixados"], ultima["total"]);
}

#[test]
fn erro_sai_com_codigo_1_em_uma_linha_e_os_outros_enderecos_seguem() {
    let cena = Cena::nova();
    publicar("/erro/ok.bin", KIB, MIB);
    let (ruim, ok) = (SERVIDOR.url("/erro/nao-existe"), SERVIDOR.url("/erro/ok.bin"));
    let uma_linha = |argumentos: &[&str], esperado: &str| {
        let fim = cena.puxa(argumentos);
        assert_eq!(fim.status.code(), Some(1), "{argumentos:?}");
        assert_eq!(texto(&fim.stderr), format!("{esperado}\n"), "{argumentos:?}");
    };

    let fim = cena.puxa(&["baixar", "ftp://127.0.0.1/x", &ruim, &ok, "-o", "destino"]);
    assert_eq!(fim.status.code(), Some(1));
    let inicio = "erro: endereço inválido: só http e https\nerro: o servidor respondeu com o código 404\n";
    assert!(texto(&fim.stderr).starts_with(inicio), "{}", texto(&fim.stderr));
    assert_eq!(cena.arquivos(), ["ok.bin"]);

    uma_linha(&["remover", "99"], "erro: não há download 99");
    uma_linha(&["adicionar", &ok, "--fila", "Nenhuma"], "erro: não há fila chamada Nenhuma");
    assert!(cena.puxa(&["adicionar", &ruim, "-o", "destino"]).status.success());
    // É o mesmo que o `baixar` deixou com erro, e não outra cópia.
    uma_linha(&["servir", "--sem-api", "--ate-concluir"], "erro: download 1: o servidor respondeu com o código 404");
}

#[test]
fn criterio_24_argumento_errado_sai_em_uma_linha() {
    let cena = Cena::nova();
    let url = "http://127.0.0.1:9/a";
    let casos: [(&[&str], &str); 8] = [
        (
            &["baixar", "nao-e-url"],
            "'nao-e-url' não serve em <URLS>...: não é um endereço completo, como https://exemplo.org/arquivo",
        ),
        (&["baixar", "--conexoes", "99", url], "'99' não serve em --conexoes <CONEXOES>: use de 1 a 16"),
        (&["remover", "a\nb"], "'a b' não serve em <ID>: use o número que aparece no `puxa lista`"),
        (&["baixar"], "faltou <URLS>..."),
        (&["baixar", url, "--conexoes"], "falta o valor de --conexoes <CONEXOES>"),
        (&["lista", "--nada"], "o puxa não conhece --nada"),
        (&["nada"], "o puxa não conhece nada"),
        (&["lista", "--json=1"], "não entendi o comando"),
    ];
    for (argumentos, esperado) in casos {
        let fim = cena.puxa(argumentos);

        assert_eq!(fim.status.code(), Some(2), "{argumentos:?}");
        assert_eq!(texto(&fim.stderr), format!("erro: {esperado}; veja puxa --help\n"), "{argumentos:?}");
        assert_eq!(texto(&fim.stdout), "", "{argumentos:?}");
    }
    assert!(!cena.dados().exists(), "argumento errado não chega à pasta de dados");

    for argumentos in [["--help"], ["--version"]] {
        let fim = cena.puxa(&argumentos);
        assert!(fim.status.success() && !fim.stdout.is_empty(), "{argumentos:?}");
    }
    assert!(texto(&cena.puxa(&[]).stderr).contains("Usage: puxa"));
}

#[test]
fn quem_le_fechar_o_cano_nao_derruba_o_download() {
    let cena = Cena::nova();
    publicar("/cano/a.bin", KIB, MIB);
    let (origem, _) = publicar("/cano/b.bin", 2 * MIB, 4 * MIB);
    publicar("/cano/c.bin", KIB, MIB);
    let [a, b, c, ruim] = ["a.bin", "b.bin", "c.bin", "nao-existe"].map(|nome| SERVIDOR.url(&format!("/cano/{nome}")));
    assert!(cena.puxa(&["adicionar", &ruim, &a, &b, "-o", "destino"]).status.success());

    // Um conclui e outro falha enquanto o maior ainda anda: cada um tenta escrever num cano fechado.
    assert_eq!(cena.puxa_sem_leitor(&["servir", "--sem-api", "--ate-concluir"]).code(), Some(1));

    let situacoes: Vec<_> = cena.lista().iter().map(|download| download["situacao"]["tipo"].clone()).collect();
    assert_eq!(situacoes, ["erro", "concluido", "concluido"]);
    assert_eq!(sha256(&fs::read(cena.destino().join("b.bin")).unwrap()), sha256(&origem));

    assert_eq!(cena.puxa_sem_leitor(&["baixar", &ruim, &c, "-o", "destino"]).code(), Some(1));
    assert!(cena.destino().join("c.bin").exists(), "o endereço seguinte foi baixado");
}
