//! Servidor HTTP/1.1 que falha de propósito: corta, pendura, mente o tamanho e troca o arquivo no
//! meio. Conta o que viu, para o teste afirmar o que o cliente pediu de verdade.
//!
//! Escuta só em `127.0.0.1` e atende um pedido por conexão.

mod connection;
mod content;
mod mode;
#[cfg(feature = "tls")]
mod tls;

use std::collections::HashMap;
use std::io;
use std::net::TcpListener;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tokio::net::TcpStream;

pub use content::{Lottery, generate, sha256};
pub use mode::{Body, ContentRange, Mode, Swap};

/// Portas dos testes. A 4260 é da API do Fetchrush e a 4759, da demonstração.
const PORTS: RangeInclusive<u16> = 4751..=4758;

/// Folga para outra suíte acabar. Sem prazo, dois testes que seguram uma porta e querem a segunda
/// esperariam um pelo outro para sempre.
const PORT_DEADLINE: Duration = Duration::from_secs(120);

type Routes = Arc<Mutex<HashMap<String, Arc<Route>>>>;

/// Primeira porta livre da faixa. Espera se todas estiverem ocupadas.
///
/// # Panics
///
/// Se nenhuma vagar em 2 minutos.
pub fn listen_in_range() -> TcpListener {
    first_free(PORTS, PORT_DEADLINE)
}

fn first_free(ports: RangeInclusive<u16>, deadline: Duration) -> TcpListener {
    let began = Instant::now();
    loop {
        if let Some(listener) = ports.clone().find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok()) {
            return listener;
        }
        assert!(began.elapsed() < deadline, "nenhuma porta livre em {ports:?} depois de {deadline:?}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// Atende numa thread própria até o processo acabar: um servidor serve o binário de teste inteiro.
pub struct Server {
    scheme: &'static str,
    port: u16,
    routes: Routes,
}

impl Server {
    /// # Panics
    ///
    /// Se o sistema não deixar criar o servidor. É ferramenta de teste: não há o que recuperar.
    pub fn in_range() -> Self {
        Self::with(listen_in_range()).expect("o servidor de falhas não subiu")
    }

    pub fn with(listener: TcpListener) -> io::Result<Self> {
        Self::spawn_server("http", listener, |stream, routes| async move { connection::serve(stream, &routes).await })
    }

    /// Cada conexão aceita vai para `serve`, numa tarefa própria.
    fn spawn_server<F>(
        scheme: &'static str,
        listener: TcpListener,
        serve: impl Fn(TcpStream, Routes) -> F + Send + 'static,
    ) -> io::Result<Self>
    where
        F: Future<Output = io::Result<()>> + Send + 'static,
    {
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let routes = Routes::default();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let served = Arc::clone(&routes);
        thread::spawn(move || runtime.block_on(accept(listener, served, serve)));
        Ok(Self { scheme, port, routes })
    }

    pub fn publish(&self, path: &str, mode: Mode) -> Arc<Route> {
        let route = Arc::new(Route { mode: Mutex::new(mode), counters: Mutex::default() });
        lock(&self.routes).insert(path.to_owned(), Arc::clone(&route));
        route
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}://127.0.0.1:{}{path}", self.scheme, self.port)
    }
}

async fn accept<F>(listener: TcpListener, routes: Routes, serve: impl Fn(TcpStream, Routes) -> F) -> io::Result<()>
where
    F: Future<Output = io::Result<()>> + Send + 'static,
{
    let listener = tokio::net::TcpListener::from_std(listener)?;
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        // Cliente que desiste no meio é rotina aqui: o erro da conexão não interessa a ninguém.
        tokio::spawn(serve(stream, Arc::clone(&routes)));
    }
}

/// Um caminho publicado, com o modo de falhar e o que o servidor viu nele.
pub struct Route {
    mode: Mutex<Mode>,
    counters: Mutex<Counters>,
}

#[derive(Default)]
struct Counters {
    requests: Vec<Record>,
    bytes: u64,
    failures: u64,
    simultaneous: usize,
    peak: usize,
}

struct Record {
    status: u16,
    range: Option<(u64, u64)>,
    if_range: Option<String>,
    after_the_swap: bool,
}

impl Route {
    /// Muda o modo com o servidor no ar. Respostas em andamento seguem como começaram.
    pub fn change(&self, change: impl FnOnce(&mut Mode)) {
        change(&mut lock(&self.mode));
    }

    pub fn requests(&self) -> usize {
        lock(&self.counters).requests.len()
    }

    /// Intervalos pedidos, na ordem de chegada, sem contar pedidos sem `Range`.
    pub fn ranges(&self) -> Vec<(u64, u64)> {
        lock(&self.counters).requests.iter().filter_map(|request| request.range).collect()
    }

    /// O `If-Range` de cada pedido com `Range`, na mesma ordem de `ranges`.
    pub fn if_ranges(&self) -> Vec<Option<String>> {
        let counters = lock(&self.counters);
        let with_range = counters.requests.iter().filter(|request| request.range.is_some());
        with_range.map(|request| request.if_range.clone()).collect()
    }

    pub fn requests_after_the_swap(&self) -> usize {
        lock(&self.counters).requests.iter().filter(|request| request.after_the_swap).count()
    }

    /// Quantos pedidos receberam este status.
    pub fn responses(&self, status: u16) -> usize {
        lock(&self.counters).requests.iter().filter(|request| request.status == status).count()
    }

    /// Quantas vezes o arquivo inteiro foi entregue de novo, sem contar a primeira.
    pub fn full_restarts(&self) -> usize {
        self.responses(200).saturating_sub(1)
    }

    pub fn bytes(&self) -> u64 {
        lock(&self.counters).bytes
    }

    /// Maior número de respostas em andamento ao mesmo tempo.
    pub fn peak(&self) -> usize {
        lock(&self.counters).peak
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "nenhuma porta livre")]
    fn busy_range_fails_at_the_deadline_instead_of_waiting_forever() {
        let busy = listen_in_range();
        let port = busy.local_addr().unwrap().port();

        first_free(port..=port, Duration::from_millis(300));
    }
}
