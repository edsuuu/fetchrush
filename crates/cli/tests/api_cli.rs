//! `adicionar` e `lista` com outra instância segurando a pasta de dados: pela API dela, ou código 3.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use puxa_falhas::{Modo, Servidor, escutar_na_faixa, gerar, sha256};
use serde_json::{Value, json};
use tempfile::TempDir;

const KIB: usize = 1024;
const PRAZO: Duration = Duration::from_secs(60);

const SEM_API: &str =
    "erro: o Puxa já está aberto nesta pasta de dados; feche a outra instância ou espere ela terminar\n";
const COM_SUGESTAO: &str =
    "erro: o Puxa já está aberto nesta pasta de dados; use `puxa adicionar <URL>` ou feche a outra instância\n";

static SERVIDOR: LazyLock<Servidor> = LazyLock::new(Servidor::na_faixa);

struct Cena {
    raiz: TempDir,
}

impl Cena {
    fn nova() -> Self {
        let cena = Self { raiz: tempfile::Builder::new().prefix("puxa-").tempdir().unwrap() };
        fs::create_dir(cena.dados()).unwrap();
        cena
    }

    fn destino(&self) -> PathBuf {
        self.raiz.path().join("destino")
    }

    fn dados(&self) -> PathBuf {
        self.raiz.path().join("dados")
    }

    fn comando(&self, argumentos: &[&str]) -> Command {
        let mut comando = Command::new(env!("CARGO_BIN_EXE_puxa"));
        comando.args(argumentos).current_dir(self.raiz.path()).env("PUXA_DIR", self.dados());
        comando.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        comando
    }

    fn iniciar(&self, argumentos: &[&str]) -> Processo {
        Processo(self.comando(argumentos).spawn().unwrap())
    }

    /// Para comandos curtos: a saída cabe no cano.
    fn puxa(&self, argumentos: &[&str]) -> Output {
        terminar(self.iniciar(argumentos))
    }

    /// Com um proxy no ambiente, que não pode ficar no caminho até a API em 127.0.0.1.
    fn puxa_com_proxy(&self, argumentos: &[&str]) -> Output {
        let mut comando = self.comando(argumentos);
        comando.env("http_proxy", "http://127.0.0.1:9").env("HTTP_PROXY", "http://127.0.0.1:9");
        terminar(Processo(comando.spawn().unwrap()))
    }
    /// Sobe o `puxa servir` numa porta da faixa e só volta com a API no ar.
    fn servir(&self) -> Processo {
        // Um por vez: entre escolher a porta e o `servir` abrir, outro teste pegaria a mesma.
        static VEZ: Mutex<()> = Mutex::new(());
        let _vez = VEZ.lock().unwrap_or_else(PoisonError::into_inner);
        // Os testes que rodam ao lado também usam a faixa: quem perde a porta tenta outra.
        for _ in 0..5 {
            let porta = escutar_na_faixa().local_addr().unwrap().port().to_string();
            let processo = self.iniciar(&["servir", "--porta", &porta]);
            let comeco = Instant::now();
            while comeco.elapsed() < Duration::from_secs(5) {
                if fs::read_to_string(self.dados().join("api.porta")).is_ok_and(|aberta| aberta == porta) {
                    return processo;
                }
                sleep(Duration::from_millis(10));
            }
        }
        panic!("o puxa servir não abriu a API");
    }

    fn lista(&self) -> Vec<Value> {
        let fim = self.puxa(&["lista", "--json"]);
        assert!(fim.status.success(), "{}", texto(&fim.stderr));
        serde_json::from_slice(&fim.stdout).unwrap()
    }
}

/// Morre junto com o teste, passe ele ou não.
struct Processo(Child);

impl Drop for Processo {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn terminar(mut processo: Processo) -> Output {
    let comeco = Instant::now();
    let status = loop {
        if let Some(status) = processo.0.try_wait().unwrap() {
            break status;
        }
        assert!(comeco.elapsed() < PRAZO, "o puxa não terminou no prazo");
        sleep(Duration::from_millis(10));
    };
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    processo.0.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    processo.0.stderr.take().unwrap().read_to_end(&mut stderr).unwrap();
    Output { status, stdout, stderr }
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn esperar_ate(condicao: impl Fn() -> bool) {
    let comeco = Instant::now();
    while !condicao() {
        assert!(comeco.elapsed() < PRAZO, "passou do prazo do teste");
        sleep(Duration::from_millis(10));
    }
}

fn publicar(caminho: &str, tamanho: usize) -> Vec<u8> {
    let conteudo = gerar(tamanho as u64 + 3, tamanho);
    SERVIDOR.publicar(caminho, Modo { conteudo: conteudo.clone(), ..Modo::default() });
    conteudo.to_vec()
}

fn recusado(fim: &Output, codigo: i32, mensagem: &str) {
    assert_eq!((fim.status.code(), texto(&fim.stderr)), (Some(codigo), mensagem.to_owned()));
    assert_eq!(texto(&fim.stdout), "");
}

#[test]
fn criterio_39_adicionar_e_lista_usam_a_api_de_quem_segura_a_pasta() {
    let cena = Cena::nova();
    let origem = publicar("/remoto/a.bin", 300 * KIB);
    publicar("/remoto/b.bin", KIB);
    let [a, b] = ["a", "b"].map(|nome| SERVIDOR.url(&format!("/remoto/{nome}.bin")));
    let _servir = cena.servir();

    let fim = cena.puxa_com_proxy(&["adicionar", &a, &b, "-o", "destino"]);

    assert!(fim.status.success(), "{}", texto(&fim.stderr));
    assert_eq!(texto(&fim.stdout), format!("1  {a}\n2  {b}\n"));
    esperar_ate(|| cena.lista().iter().all(|download| download["situacao"]["tipo"] == "concluido"));
    // O `-o` relativo vale a partir da pasta de quem pediu, não da de quem baixa.
    assert_eq!(sha256(&fs::read(cena.destino().join("a.bin")).unwrap()), sha256(&origem));
    let humana = texto(&cena.puxa_com_proxy(&["lista"]).stdout);
    assert!(humana.contains("concluído") && humana.contains("a.bin") && humana.contains("b.bin"), "{humana}");
}

#[test]
fn criterio_39_o_que_a_outra_instancia_recusa_sai_em_uma_linha_e_nada_entra() {
    let cena = Cena::nova();
    let url = SERVIDOR.url("/recusa/a.bin");
    let _servir = cena.servir();

    let fim = cena.puxa(&["adicionar", &url, "--fila", "Nenhuma"]);
    recusado(&fim, 1, "erro: não há fila chamada Nenhuma\n");
    let fim = cena.puxa(&["adicionar", &url, "ftp://127.0.0.1/a"]);
    recusado(&fim, 1, "erro: endereço inválido: só http e https\n");

    assert_eq!(cena.lista(), Vec::<Value>::new());
    let fim = cena.puxa(&["lista"]);
    assert_eq!(texto(&fim.stdout), "nenhum download\n");
}

#[test]
fn criterio_39_com_a_pasta_ocupada_os_outros_comandos_sugerem_o_adicionar() {
    let cena = Cena::nova();
    let url = SERVIDOR.url("/ocupado/a.bin");
    let _servir = cena.servir();

    let comandos: [&[&str]; 3] = [&["baixar", &url, "-o", "destino"], &["remover", "1"], &["servir", "--ate-concluir"]];
    for comando in comandos {
        recusado(&cena.puxa(comando), 3, COM_SUGESTAO);
    }
    assert!(!cena.destino().exists());
}

#[test]
fn criterio_39_sem_api_do_outro_lado_adicionar_e_lista_saem_com_codigo_3() {
    let cena = Cena::nova();
    let conteudo = gerar(9, 4 * 1024 * KIB);
    SERVIDOR.publicar("/sem-api/lento.bin", Modo { conteudo, taxa: Some(32 * KIB as u64), ..Modo::default() });
    let url = SERVIDOR.url("/sem-api/lento.bin");
    // O `baixar` segura a pasta e não abre API.
    let _baixar = cena.iniciar(&["baixar", &url, "-o", "destino"]);
    esperar_ate(|| cena.dados().join("diarios/1.json").exists());

    recusado(&cena.puxa(&["adicionar", &url]), 3, SEM_API);
    recusado(&cena.puxa(&["lista"]), 3, SEM_API);

    // Alguém na porta que aceita e não responde: desiste em 2 s.
    let mudo = escutar_na_faixa();
    fs::write(cena.dados().join("api.porta"), mudo.local_addr().unwrap().port().to_string()).unwrap();
    fs::write(cena.dados().join("api.token"), "0".repeat(64)).unwrap();
    for comando in [&["adicionar", &url][..], &["lista", "--json"]] {
        let comeco = Instant::now();

        recusado(&cena.puxa(comando), 3, SEM_API);

        let levou = comeco.elapsed();
        assert!((Duration::from_secs(2)..Duration::from_secs(5)).contains(&levou), "{comando:?}: {levou:?}");
    }
}

#[test]
fn criterio_39_api_que_nao_aceita_o_token_desta_pasta_nao_conta() {
    let cena = Cena::nova();
    let _servir = cena.servir();
    fs::write(cena.dados().join("api.token"), "0".repeat(64)).unwrap();

    recusado(&cena.puxa(&["lista"]), 3, SEM_API);
}

#[test]
fn sem_porta_no_comando_vale_a_dos_ajustes_e_a_ocupada_so_avisa() {
    let cena = Cena::nova();
    let origem = publicar("/ajustes/a.bin", KIB);
    let url = SERVIDOR.url("/ajustes/a.bin");
    let ocupada = escutar_na_faixa();
    let porta = ocupada.local_addr().unwrap().port();
    let estado = json!({
        "versao": 1, "proximo_id": 1, "downloads": [], "categorias": [],
        "filas": [{ "nome": "Principal", "simultaneos": 3, "ligada": true, "agenda": null }],
        "ajustes": { "porta": porta },
    });
    fs::write(cena.dados().join("estado.json"), estado.to_string()).unwrap();
    assert!(cena.puxa(&["adicionar", &url, "-o", "destino"]).status.success());

    let fim = cena.puxa(&["servir", "--ate-concluir"]);

    assert!(fim.status.success(), "{}", texto(&fim.stderr));
    let aviso = format!("aviso: a porta {porta} não abriu");
    assert!(texto(&fim.stderr).starts_with(&aviso), "{}", texto(&fim.stderr));
    assert_eq!(sha256(&fs::read(cena.destino().join("a.bin")).unwrap()), sha256(&origem));
}

#[test]
fn porta_que_nao_serve_sai_em_uma_linha() {
    let cena = Cena::nova();

    let fim = cena.puxa(&["servir", "--porta", "0"]);

    recusado(&fim, 2, "erro: '0' não serve em --porta <PORTA>: use de 1 a 65535; veja puxa --help\n");
}
