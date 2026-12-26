//! A API local: quem ela deixa entrar, o que aceita e quando promete assumir um download.

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use common::{KIB, MIB, SERVER, Scene, publish, same_sha, timings};
use fetchrush_engine::api::{self, Api};
use fetchrush_engine::domain::state::{Download, MAIN_QUEUE, Settings, Status, Timings};
use fetchrush_engine::{Error, Service};
use fetchrush_faults::Mode;
use reqwest::header::{AUTHORIZATION, HOST, ORIGIN};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::time::sleep;

struct Fixture {
    scene: Scene,
    service: Arc<Service>,
    api: Api,
    token: String,
}

impl Fixture {
    async fn new() -> Self {
        Self::with(timings()).await
    }

    async fn with(timings: Timings) -> Self {
        // O servidor vem antes: com a porta dele garantida, cada teste espera por uma só, e quem já
        // tem a sua acaba e a devolve. Na ordem inversa, todos seguravam uma e esperavam a dele.
        LazyLock::force(&SERVER);
        let scene = Scene::new();
        let data = scene.root.path().join("data");
        let service = Arc::new(Service::open(&data, timings).unwrap());
        // Sem isto o padrão seria a pasta de downloads de verdade.
        let settings = Settings { default_folder: Some(scene.destination()), ..service.snapshot().settings };
        service.set_settings(settings).unwrap();
        let api = in_range(&service).await;
        let token = api::token(&data).unwrap();
        Self { scene, service, api, token }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.api.port())
    }

    fn without_token(&self, method: Method, path: &str) -> RequestBuilder {
        Client::builder().no_proxy().build().unwrap().request(method, self.url(path))
    }

    fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        self.without_token(method, path).bearer_auth(&self.token)
    }

    async fn add(&self, body: Value) -> (u16, Value) {
        respond(self.ask(Method::POST, "/v1/downloads").body(body.to_string())).await
    }

    fn downloads(&self) -> Vec<Download> {
        self.service.snapshot().downloads
    }

    /// Dá passos até o download acabar, com arquivo ou com erro.
    async fn finish(&self, id: u64) -> Status {
        let began = Instant::now();
        loop {
            self.service.step().unwrap();
            let download = self.downloads().into_iter().find(|download| download.id == id).unwrap();
            if matches!(download.status, Status::Completed { .. } | Status::Error { .. }) {
                return download.status;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "passou do prazo do teste: {download:?}");
            sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Tenta abrir em cada porta da faixa: quem abre fica com ela, sem corrida entre os testes.
async fn in_range(service: &Arc<Service>) -> Api {
    let began = Instant::now();
    loop {
        for port in 4751..=4758 {
            if let Ok(api) = Api::open(Arc::clone(service), port).await {
                return api;
            }
        }
        assert!(began.elapsed() < Duration::from_secs(120), "nenhuma porta livre entre 4751 e 4758");
        sleep(Duration::from_millis(100)).await;
    }
}

async fn respond(request: RequestBuilder) -> (u16, Value) {
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let body = response.text().await.unwrap();
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

fn reason(body: &Value) -> &str {
    body["error"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn criterion_25_only_the_token_holder_with_the_right_host_and_no_site_gets_in() {
    let fixture = Fixture::new().await;
    let port = fixture.api.port();
    let ping = || fixture.without_token(Method::GET, "/v1/ping");
    let status = async |request: RequestBuilder| respond(request).await.0;

    assert_eq!(status(ping()).await, 401);
    assert_eq!(status(ping().bearer_auth("0".repeat(64))).await, 401);
    assert_eq!(status(ping().header(AUTHORIZATION, &fixture.token)).await, 401, "sem o Bearer");
    assert_eq!(status(ping().bearer_auth(&fixture.token[..63])).await, 401);
    assert_eq!(status(fixture.without_token(Method::POST, "/v1/downloads")).await, 401);

    let with_token = || fixture.ask(Method::GET, "/v1/ping");
    assert_eq!(status(with_token()).await, 200);
    assert_eq!(status(with_token().header(ORIGIN, "chrome-extension://abcdef")).await, 200);
    for source in ["https://example.org", "http://127.0.0.1", "null", ""] {
        assert_eq!(status(with_token().header(ORIGIN, source)).await, 403, "{source}");
    }
    assert_eq!(status(with_token().header(HOST, format!("localhost:{port}"))).await, 200);
    for host in [format!("attacker.example:{port}"), "127.0.0.1".to_owned(), "127.0.0.1:80".to_owned()] {
        assert_eq!(status(with_token().header(HOST, &host)).await, 403, "{host}");
    }
    assert_eq!(status(fixture.ask(Method::GET, "/other")).await, 404);
}

#[tokio::test]
async fn criterion_25_oversized_body_bad_url_and_bad_request_create_no_download() {
    let fixture = Fixture::new().await;
    let send = async |body: String| respond(fixture.ask(Method::POST, "/v1/downloads").body(body)).await;

    let large = json!({ "url": format!("http://127.0.0.1/{}", "a".repeat(64 * 1024)) });
    assert_eq!(send(large.to_string()).await.0, 413);
    for url in ["ftp://127.0.0.1/a", "file:///etc/hosts", "blob:http://127.0.0.1/x", "data:text/plain,a", "nothing"] {
        let (status, body) = send(json!({ "url": url }).to_string()).await;
        assert_eq!(status, 400, "{url}: {body}");
        let (status, body) = send(json!({ "url": url, "take_over": true, "size": 1 }).to_string()).await;
        assert_eq!(status, 400, "{url}: {body}");
    }
    let url = "http://127.0.0.1/a";
    for malformed in [
        "não é json".to_owned(),
        "{}".to_owned(),
        json!({ "url": url, "take_ove": true }).to_string(),
        json!({ "url": url, "queue": "Nenhuma" }).to_string(),
        json!({ "url": url, "folder": "relative" }).to_string(),
        json!({ "urls": [url, "ftp://127.0.0.1/a"] }).to_string(),
        json!({ "urls": [url, url], "size": 3 }).to_string(),
    ] {
        assert_eq!(send(malformed.clone()).await.0, 400, "{malformed}");
    }
    assert_eq!(fixture.downloads(), []);
}

#[tokio::test]
async fn listens_only_on_127_0_0_1_and_the_token_file_belongs_to_the_owner() {
    let fixture = Fixture::new().await;
    let data = fixture.scene.root.path().join("data");

    assert!(tokio::net::TcpStream::connect(("::1", fixture.api.port())).await.is_err());
    assert_eq!(fixture.token.len(), 64);
    assert_eq!(api::token(&data).unwrap(), fixture.token, "o mesmo nas próximas aberturas");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(data.join("api.token")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(api::access(&data), Some((fixture.api.port(), fixture.token.clone())));

    let Fixture { api, service, scene: _scene, .. } = fixture;
    drop(api);
    assert_eq!(api::access(&data), None, "sem API, o arquivo da porta sai");
    drop(service);
}

#[tokio::test]
async fn port_left_by_the_dead_goes_away_when_another_takes_the_folder() {
    let scene = Scene::new();
    let data = scene.root.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("api.port"), "4751").unwrap();
    api::token(&data).unwrap();

    let _service = Service::open(&data, timings()).unwrap();

    assert_eq!(api::access(&data), None);
}

#[tokio::test]
async fn busy_port_is_an_error_and_keeps_the_token() {
    let fixture = Fixture::new().await;
    let other = Scene::new();
    let service = Arc::new(Service::open(&other.root.path().join("data"), timings()).unwrap());

    assert!(Api::open(service, fixture.api.port()).await.is_err());
    assert_eq!(api::access(&other.root.path().join("data")), None);
}

#[tokio::test]
async fn without_take_over_201_means_it_was_queued_and_the_list_shows_it() {
    let fixture = Fixture::new().await;
    let (source, route) = publish("/queue/a.bin", MIB, |_| {});

    let (status, body) = fixture.add(json!({ "url": SERVER.url("/queue/a.bin") })).await;

    assert_eq!((status, &body), (201, &json!({ "ids": [1] })));
    assert_eq!(route.requests(), 0, "quem baixa é o passo do serviço");
    assert_eq!(fixture.downloads()[0].queue.as_deref(), Some(MAIN_QUEUE));
    assert!(matches!(fixture.finish(1).await, Status::Completed { .. }));
    same_sha(&fixture.scene.destination().join("a.bin"), &source);
    let (status, list) = respond(fixture.ask(Method::GET, "/v1/downloads")).await;
    assert_eq!(status, 200);
    let list: Vec<Download> = serde_json::from_value(list).unwrap();
    assert_eq!(list, fixture.downloads());
}

#[tokio::test]
async fn criterion_26_take_over_only_promises_with_the_size_the_browser_saw() {
    let fixture = Fixture::new().await;
    let (source, route) = publish("/take_over/a.bin", MIB, |_| {});
    let url = SERVER.url("/take_over/a.bin");

    let (status, body) = fixture.add(json!({ "url": url, "take_over": true, "size": MIB })).await;

    assert_eq!((status, &body), (201, &json!({ "ids": [1] })));
    assert_eq!(route.ranges(), [(0, 0)], "a sonda foi feita antes da resposta");
    let download = &fixture.downloads()[0];
    assert_eq!((download.queue.as_deref(), download.expected_size), (None, Some(MIB as u64)));
    assert!(matches!(fixture.finish(1).await, Status::Completed { .. }));
    same_sha(&fixture.scene.destination().join("a.bin"), &source);
}

#[tokio::test]
async fn criterion_26_take_over_also_works_for_a_server_without_range() {
    let fixture = Fixture::new().await;
    publish("/take_over-single/a.bin", KIB, |mode| mode.ignore_range = true);

    let body = json!({ "url": SERVER.url("/take_over-single/a.bin"), "take_over": true, "size": KIB });

    assert_eq!(fixture.add(body).await.0, 201);
}

#[tokio::test]
async fn criterion_26_when_the_file_is_unreachable_replies_422_and_creates_no_download() {
    let fixture = Fixture::new().await;
    publish("/422/attachment.bin", KIB, |mode| mode.requires_cookie = true);
    publish("/422/other.bin", KIB, |_| {});
    publish("/422/without-size.bin", KIB, |mode| {
        mode.ignore_range = true;
        mode.body = fetchrush_faults::Body::Chunked;
    });
    SERVER.publish("/422/report.zip", Mode::page());
    let cases = [
        ("/422/attachment.bin", Some(KIB), "403"),
        ("/422/other.bin", Some(KIB + 1), "esperado"),
        ("/422/other.bin", None, "navegador"),
        ("/422/other.bin", Some(0), "navegador"),
        ("/422/without-size.bin", Some(KIB), "nenhum tamanho"),
        // O tamanho bate com o da página: quem recusa é a regra da página.
        ("/422/report.zip", Some(Mode::page().content.len()), "página"),
    ];

    for (path, size, expected) in cases {
        let body = json!({ "url": SERVER.url(path), "take_over": true, "size": size });
        let (status, body) = fixture.add(body).await;

        assert_eq!(status, 422, "{path}: {body}");
        assert!(reason(&body).contains(expected), "{path}: {body}");
    }
    assert_eq!(fixture.downloads(), []);
    assert_eq!(fixture.scene.files(), Vec::<String>::new());
}

/// A extensão mostra este texto como veio.
#[cfg(feature = "tls")]
#[tokio::test]
async fn criterion_26_unknown_certificate_is_told_in_portuguese() {
    LazyLock::force(&SERVER);
    let (https, _) = fetchrush_faults::Server::https_in_range();
    let fixture = Fixture::new().await;

    let body = json!({ "url": https.url("/422/secure.bin"), "take_over": true, "size": KIB });
    let (status, body) = fixture.add(body).await;

    let expected = "a conexão segura foi recusada: o certificado do servidor não é de confiança";
    assert_eq!((status, reason(&body)), (422, expected));
    assert_eq!(fixture.downloads(), []);
}

#[tokio::test]
async fn unreadable_request_and_taken_port_are_told_in_portuguese() {
    let fixture = Fixture::new().await;
    let (_, body) = fixture.add(json!({ "url": "http://127.0.0.1/a", "take_ove": true })).await;
    assert_eq!(reason(&body), "pedido inválido: o corpo não é o que a API espera");

    let other = Scene::new();
    let service = Arc::new(Service::open(&other.root.path().join("data"), timings()).unwrap());
    let error = Api::open(service, fixture.api.port()).await.err().unwrap();
    assert_eq!(error.to_string(), "outro programa já usa essa porta");
}

#[tokio::test]
async fn criterion_26_server_that_misses_the_deadline_gives_422() {
    let fixture = Fixture::with(Timings { take_over_probe: Duration::from_millis(300), ..timings() }).await;
    publish("/mute/a.bin", KIB, |mode| mode.mute = true);
    let began = Instant::now();

    let body = json!({ "url": SERVER.url("/mute/a.bin"), "take_over": true, "size": KIB });
    let (status, body) = fixture.add(body).await;

    assert_eq!(status, 422, "{body}");
    assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    assert_eq!(fixture.downloads(), []);
}

#[tokio::test]
async fn criterion_29a_size_different_from_the_browser_ends_in_error_without_file() {
    let fixture = Fixture::new().await;
    publish("/29a/a.bin", KIB, |_| {});

    let body = json!({ "url": SERVER.url("/29a/a.bin"), "size": KIB + 1 });
    assert_eq!(fixture.add(body).await.0, 201);

    let Status::Error { reason } = fixture.finish(1).await else { panic!("devia dar erro") };
    assert!(reason.contains("esperado"), "{reason}");
    assert_eq!(fixture.scene.files(), Vec::<String>::new());
}

#[tokio::test]
async fn criterion_29b_login_page_from_the_context_menu_ends_in_error_without_file() {
    let fixture = Fixture::new().await;
    SERVER.publish("/29b/report.zip", Mode::page());

    assert_eq!(fixture.add(json!({ "url": SERVER.url("/29b/report.zip") })).await.0, 201);

    let reason = Error::Page.to_string();
    assert_eq!(fixture.finish(1).await, Status::Error { reason });
    assert!(!Path::new(&fixture.scene.destination().join("report.zip")).exists());
    assert_eq!(fixture.scene.files(), Vec::<String>::new());
}

#[tokio::test]
async fn remove_takes_out_of_the_list_and_refuses_what_it_does_not_understand() {
    let fixture = Fixture::new().await;
    publish("/remove/a.bin", KIB, |_| {});
    assert_eq!(fixture.add(json!({ "url": SERVER.url("/remove/a.bin") })).await.0, 201);
    let remove = async |path: &str| respond(fixture.ask(Method::DELETE, &format!("/v1/downloads/{path}"))).await;

    for (path, expected) in [("9", 404), ("x", 400), ("", 400), ("1?delete_partal=true", 400), ("1?", 400)] {
        assert_eq!(remove(path).await.0, expected, "{path}");
    }
    assert_eq!(respond(fixture.without_token(Method::DELETE, "/v1/downloads/1")).await.0, 401);
    assert_eq!(fixture.downloads().len(), 1);

    assert_eq!(remove("1").await.0, 200);
    assert_eq!(fixture.downloads(), []);
}
