//! A API local: quem ela deixa entrar, o que aceita e quando promete assumir um download.

mod comum;

use std::fs;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use comum::{Cena, KIB, MIB, SERVIDOR, publicar, sha_igual, tempos};
use puxa_falhas::Modo;
use puxa_motor::api::{self, Api};
use puxa_motor::dominio::estado::{Ajustes, Download, FILA_PRINCIPAL, Situacao, Tempos};
use puxa_motor::{Erro, Servico};
use reqwest::header::{AUTHORIZATION, HOST, ORIGIN};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::time::sleep;

struct Casa {
    cena: Cena,
    servico: Arc<Servico>,
    api: Api,
    token: String,
}

impl Casa {
    async fn nova() -> Self {
        Self::com(tempos()).await
    }

    async fn com(tempos: Tempos) -> Self {
        // O servidor vem antes: com a porta dele garantida, cada teste espera por uma só, e quem já
        // tem a sua acaba e a devolve. Na ordem inversa, todos seguravam uma e esperavam a dele.
        LazyLock::force(&SERVIDOR);
        let cena = Cena::nova();
        let dados = cena.raiz.path().join("dados");
        let servico = Arc::new(Servico::abrir(&dados, tempos).unwrap());
        // Sem isto o padrão seria a pasta de downloads de verdade.
        let ajustes = Ajustes { pasta_padrao: Some(cena.destino()), ..servico.foto().ajustes };
        servico.mudar_ajustes(ajustes).unwrap();
        let api = na_faixa(&servico).await;
        let token = api::token(&dados).unwrap();
        Self { cena, servico, api, token }
    }

    fn url(&self, caminho: &str) -> String {
        format!("http://127.0.0.1:{}{caminho}", self.api.porta())
    }

    fn sem_token(&self, metodo: Method, caminho: &str) -> RequestBuilder {
        Client::builder().no_proxy().build().unwrap().request(metodo, self.url(caminho))
    }

    fn pedir(&self, metodo: Method, caminho: &str) -> RequestBuilder {
        self.sem_token(metodo, caminho).bearer_auth(&self.token)
    }

    async fn adicionar(&self, corpo: Value) -> (u16, Value) {
        responder(self.pedir(Method::POST, "/v1/downloads").body(corpo.to_string())).await
    }

    fn downloads(&self) -> Vec<Download> {
        self.servico.foto().downloads
    }

    /// Dá passos até o download acabar, com arquivo ou com erro.
    async fn acabar(&self, id: u64) -> Situacao {
        let comeco = Instant::now();
        loop {
            self.servico.passo().unwrap();
            let download = self.downloads().into_iter().find(|download| download.id == id).unwrap();
            if matches!(download.situacao, Situacao::Concluido { .. } | Situacao::Erro { .. }) {
                return download.situacao;
            }
            assert!(comeco.elapsed() < Duration::from_secs(60), "passou do prazo do teste: {download:?}");
            sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Tenta abrir em cada porta da faixa: quem abre fica com ela, sem corrida entre os testes.
async fn na_faixa(servico: &Arc<Servico>) -> Api {
    let comeco = Instant::now();
    loop {
        for porta in 4261..=4268 {
            if let Ok(api) = Api::abrir(Arc::clone(servico), porta).await {
                return api;
            }
        }
        assert!(comeco.elapsed() < Duration::from_secs(120), "nenhuma porta livre entre 4261 e 4268");
        sleep(Duration::from_millis(100)).await;
    }
}

async fn responder(pedido: RequestBuilder) -> (u16, Value) {
    let resposta = pedido.send().await.unwrap();
    let status = resposta.status().as_u16();
    let corpo = resposta.text().await.unwrap();
    (status, serde_json::from_str(&corpo).unwrap_or(Value::Null))
}

fn motivo(corpo: &Value) -> &str {
    corpo["erro"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn criterio_25_so_entra_quem_tem_o_token_o_host_certo_e_nao_e_um_site() {
    let casa = Casa::nova().await;
    let porta = casa.api.porta();
    let ping = || casa.sem_token(Method::GET, "/v1/ping");
    let status = async |pedido: RequestBuilder| responder(pedido).await.0;

    assert_eq!(status(ping()).await, 401);
    assert_eq!(status(ping().bearer_auth("0".repeat(64))).await, 401);
    assert_eq!(status(ping().header(AUTHORIZATION, &casa.token)).await, 401, "sem o Bearer");
    assert_eq!(status(ping().bearer_auth(&casa.token[..63])).await, 401);
    assert_eq!(status(casa.sem_token(Method::POST, "/v1/downloads")).await, 401);

    let com_token = || casa.pedir(Method::GET, "/v1/ping");
    assert_eq!(status(com_token()).await, 200);
    assert_eq!(status(com_token().header(ORIGIN, "chrome-extension://abcdef")).await, 200);
    for origem in ["https://exemplo.org", "http://127.0.0.1", "null", ""] {
        assert_eq!(status(com_token().header(ORIGIN, origem)).await, 403, "{origem}");
    }
    assert_eq!(status(com_token().header(HOST, format!("localhost:{porta}"))).await, 200);
    for host in [format!("atacante.exemplo:{porta}"), "127.0.0.1".to_owned(), "127.0.0.1:80".to_owned()] {
        assert_eq!(status(com_token().header(HOST, &host)).await, 403, "{host}");
    }
    assert_eq!(status(casa.pedir(Method::GET, "/outra")).await, 404);
}

#[tokio::test]
async fn criterio_25_corpo_grande_demais_url_torta_e_pedido_torto_nao_criam_download() {
    let casa = Casa::nova().await;
    let enviar = async |corpo: String| responder(casa.pedir(Method::POST, "/v1/downloads").body(corpo)).await;

    let grande = json!({ "url": format!("http://127.0.0.1/{}", "a".repeat(64 * 1024)) });
    assert_eq!(enviar(grande.to_string()).await.0, 413);
    for url in ["ftp://127.0.0.1/a", "file:///etc/hosts", "blob:http://127.0.0.1/x", "data:text/plain,a", "nada"] {
        let (status, corpo) = enviar(json!({ "url": url }).to_string()).await;
        assert_eq!(status, 400, "{url}: {corpo}");
        let (status, corpo) = enviar(json!({ "url": url, "assumir": true, "tamanho": 1 }).to_string()).await;
        assert_eq!(status, 400, "{url}: {corpo}");
    }
    let url = "http://127.0.0.1/a";
    for torto in [
        "não é json".to_owned(),
        "{}".to_owned(),
        json!({ "url": url, "asumir": true }).to_string(),
        json!({ "url": url, "fila": "Nenhuma" }).to_string(),
        json!({ "url": url, "pasta": "relativa" }).to_string(),
        json!({ "urls": [url, "ftp://127.0.0.1/a"] }).to_string(),
        json!({ "urls": [url, url], "tamanho": 3 }).to_string(),
    ] {
        assert_eq!(enviar(torto.clone()).await.0, 400, "{torto}");
    }
    assert_eq!(casa.downloads(), []);
}

#[tokio::test]
async fn escuta_so_no_127_0_0_1_e_o_token_fica_num_arquivo_so_do_dono() {
    let casa = Casa::nova().await;
    let dados = casa.cena.raiz.path().join("dados");

    assert!(tokio::net::TcpStream::connect(("::1", casa.api.porta())).await.is_err());
    assert_eq!(casa.token.len(), 64);
    assert_eq!(api::token(&dados).unwrap(), casa.token, "o mesmo nas próximas aberturas");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let modo = fs::metadata(dados.join("api.token")).unwrap().permissions().mode();
        assert_eq!(modo & 0o777, 0o600);
    }
    assert_eq!(api::acesso(&dados), Some((casa.api.porta(), casa.token.clone())));

    let Casa { api, servico, cena: _cena, .. } = casa;
    drop(api);
    assert_eq!(api::acesso(&dados), None, "sem API, o arquivo da porta sai");
    drop(servico);
}

#[tokio::test]
async fn porta_deixada_por_quem_morreu_sai_quando_outro_toma_a_pasta() {
    let cena = Cena::nova();
    let dados = cena.raiz.path().join("dados");
    fs::create_dir_all(&dados).unwrap();
    fs::write(dados.join("api.porta"), "4261").unwrap();
    api::token(&dados).unwrap();

    let _servico = Servico::abrir(&dados, tempos()).unwrap();

    assert_eq!(api::acesso(&dados), None);
}

#[tokio::test]
async fn porta_ocupada_e_erro_e_nao_apaga_o_token() {
    let casa = Casa::nova().await;
    let outra = Cena::nova();
    let servico = Arc::new(Servico::abrir(&outra.raiz.path().join("dados"), tempos()).unwrap());

    assert!(Api::abrir(servico, casa.api.porta()).await.is_err());
    assert_eq!(api::acesso(&outra.raiz.path().join("dados")), None);
}

#[tokio::test]
async fn sem_assumir_o_201_quer_dizer_que_entrou_na_fila_e_a_lista_mostra() {
    let casa = Casa::nova().await;
    let (origem, rota) = publicar("/fila/a.bin", MIB, |_| {});

    let (status, corpo) = casa.adicionar(json!({ "url": SERVIDOR.url("/fila/a.bin") })).await;

    assert_eq!((status, &corpo), (201, &json!({ "ids": [1] })));
    assert_eq!(rota.pedidos(), 0, "quem baixa é o passo do serviço");
    assert_eq!(casa.downloads()[0].fila.as_deref(), Some(FILA_PRINCIPAL));
    assert!(matches!(casa.acabar(1).await, Situacao::Concluido { .. }));
    sha_igual(&casa.cena.destino().join("a.bin"), &origem);
    let (status, lista) = responder(casa.pedir(Method::GET, "/v1/downloads")).await;
    assert_eq!(status, 200);
    let lista: Vec<Download> = serde_json::from_value(lista).unwrap();
    assert_eq!(lista, casa.downloads());
}

#[tokio::test]
async fn criterio_26_assumir_so_promete_com_o_tamanho_que_o_navegador_viu() {
    let casa = Casa::nova().await;
    let (origem, rota) = publicar("/assumir/a.bin", MIB, |_| {});
    let url = SERVIDOR.url("/assumir/a.bin");

    let (status, corpo) = casa.adicionar(json!({ "url": url, "assumir": true, "tamanho": MIB })).await;

    assert_eq!((status, &corpo), (201, &json!({ "ids": [1] })));
    assert_eq!(rota.intervalos(), [(0, 0)], "a sonda foi feita antes da resposta");
    let download = &casa.downloads()[0];
    assert_eq!((download.fila.as_deref(), download.tamanho_esperado), (None, Some(MIB as u64)));
    assert!(matches!(casa.acabar(1).await, Situacao::Concluido { .. }));
    sha_igual(&casa.cena.destino().join("a.bin"), &origem);
}

#[tokio::test]
async fn criterio_26_assumir_vale_tambem_para_servidor_sem_range() {
    let casa = Casa::nova().await;
    publicar("/assumir-unico/a.bin", KIB, |modo| modo.ignora_range = true);

    let corpo = json!({ "url": SERVIDOR.url("/assumir-unico/a.bin"), "assumir": true, "tamanho": KIB });

    assert_eq!(casa.adicionar(corpo).await.0, 201);
}

#[tokio::test]
async fn criterio_26_quando_o_puxa_nao_consegue_o_arquivo_responde_422_e_nao_cria_download() {
    let casa = Casa::nova().await;
    publicar("/422/anexo.bin", KIB, |modo| modo.exige_cookie = true);
    publicar("/422/outro.bin", KIB, |_| {});
    publicar("/422/sem-tamanho.bin", KIB, |modo| {
        modo.ignora_range = true;
        modo.corpo = puxa_falhas::Corpo::Chunked;
    });
    SERVIDOR.publicar("/422/relatorio.zip", Modo::pagina());
    let casos = [
        ("/422/anexo.bin", Some(KIB), "403"),
        ("/422/outro.bin", Some(KIB + 1), "esperado"),
        ("/422/outro.bin", None, "navegador"),
        ("/422/outro.bin", Some(0), "navegador"),
        ("/422/sem-tamanho.bin", Some(KIB), "nenhum tamanho"),
        // O tamanho bate com o da página: quem recusa é a regra da página.
        ("/422/relatorio.zip", Some(Modo::pagina().conteudo.len()), "página"),
    ];

    for (caminho, tamanho, esperado) in casos {
        let corpo = json!({ "url": SERVIDOR.url(caminho), "assumir": true, "tamanho": tamanho });
        let (status, corpo) = casa.adicionar(corpo).await;

        assert_eq!(status, 422, "{caminho}: {corpo}");
        assert!(motivo(&corpo).contains(esperado), "{caminho}: {corpo}");
    }
    assert_eq!(casa.downloads(), []);
    assert_eq!(casa.cena.arquivos(), Vec::<String>::new());
}

#[tokio::test]
async fn criterio_26_servidor_que_nao_responde_no_prazo_da_422() {
    let casa = Casa::com(Tempos { sonda_do_assumir: Duration::from_millis(300), ..tempos() }).await;
    publicar("/mudo/a.bin", KIB, |modo| modo.cala = true);
    let comeco = Instant::now();

    let corpo = json!({ "url": SERVIDOR.url("/mudo/a.bin"), "assumir": true, "tamanho": KIB });
    let (status, corpo) = casa.adicionar(corpo).await;

    assert_eq!(status, 422, "{corpo}");
    assert!(comeco.elapsed() < Duration::from_secs(4), "{:?}", comeco.elapsed());
    assert_eq!(casa.downloads(), []);
}

#[tokio::test]
async fn criterio_29a_tamanho_diferente_do_visto_pelo_navegador_termina_em_erro_sem_arquivo() {
    let casa = Casa::nova().await;
    publicar("/29a/a.bin", KIB, |_| {});

    let corpo = json!({ "url": SERVIDOR.url("/29a/a.bin"), "tamanho": KIB + 1 });
    assert_eq!(casa.adicionar(corpo).await.0, 201);

    let Situacao::Erro { motivo } = casa.acabar(1).await else { panic!("devia dar erro") };
    assert!(motivo.contains("esperado"), "{motivo}");
    assert_eq!(casa.cena.arquivos(), Vec::<String>::new());
}

#[tokio::test]
async fn criterio_29b_pagina_de_login_pelo_menu_de_contexto_termina_em_erro_sem_arquivo() {
    let casa = Casa::nova().await;
    SERVIDOR.publicar("/29b/relatorio.zip", Modo::pagina());

    assert_eq!(casa.adicionar(json!({ "url": SERVIDOR.url("/29b/relatorio.zip") })).await.0, 201);

    let motivo = Erro::Pagina.to_string();
    assert_eq!(casa.acabar(1).await, Situacao::Erro { motivo });
    assert!(!Path::new(&casa.cena.destino().join("relatorio.zip")).exists());
    assert_eq!(casa.cena.arquivos(), Vec::<String>::new());
}
