//! Servidor HTTP/1.1 que falha de propósito: corta, pendura, mente o tamanho e troca o arquivo no
//! meio. Conta o que viu, para o teste afirmar o que o cliente pediu de verdade.
//!
//! Escuta só em `127.0.0.1` e atende um pedido por conexão.

mod conexao;
mod conteudo;
mod modo;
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

pub use conteudo::{Sorteio, gerar, sha256};
pub use modo::{ContentRange, Corpo, Modo, Troca};

/// Portas dos testes. A 4260 é da API do Puxa e a 4269, da demonstração.
const FAIXA: RangeInclusive<u16> = 4261..=4268;

/// Folga para outra suíte acabar. Sem prazo, dois testes que seguram uma porta e querem a segunda
/// esperariam um pelo outro para sempre.
const PRAZO_DA_PORTA: Duration = Duration::from_secs(120);

type Rotas = Arc<Mutex<HashMap<String, Arc<Rota>>>>;

/// Primeira porta livre da faixa. Espera se todas estiverem ocupadas.
///
/// # Panics
///
/// Se nenhuma vagar em 2 minutos.
pub fn escutar_na_faixa() -> TcpListener {
    primeira_livre(FAIXA, PRAZO_DA_PORTA)
}

fn primeira_livre(faixa: RangeInclusive<u16>, prazo: Duration) -> TcpListener {
    let comeco = Instant::now();
    loop {
        if let Some(escuta) = faixa.clone().find_map(|porta| TcpListener::bind(("127.0.0.1", porta)).ok()) {
            return escuta;
        }
        assert!(comeco.elapsed() < prazo, "nenhuma porta livre em {faixa:?} depois de {prazo:?}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// Atende numa thread própria até o processo acabar: um servidor serve o binário de teste inteiro.
pub struct Servidor {
    esquema: &'static str,
    porta: u16,
    rotas: Rotas,
}

impl Servidor {
    /// # Panics
    ///
    /// Se o sistema não deixar criar o servidor. É ferramenta de teste: não há o que recuperar.
    pub fn na_faixa() -> Self {
        Self::com(escutar_na_faixa()).expect("o servidor de falhas não subiu")
    }

    pub fn com(escuta: TcpListener) -> io::Result<Self> {
        Self::subir("http", escuta, |fluxo, rotas| async move { conexao::atender(fluxo, &rotas).await })
    }

    /// Cada conexão aceita vai para `atender`, numa tarefa própria.
    fn subir<F>(
        esquema: &'static str,
        escuta: TcpListener,
        atender: impl Fn(TcpStream, Rotas) -> F + Send + 'static,
    ) -> io::Result<Self>
    where
        F: Future<Output = io::Result<()>> + Send + 'static,
    {
        let porta = escuta.local_addr()?.port();
        escuta.set_nonblocking(true)?;
        let rotas = Rotas::default();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let atendidas = Arc::clone(&rotas);
        thread::spawn(move || runtime.block_on(aceitar(escuta, atendidas, atender)));
        Ok(Self { esquema, porta, rotas })
    }

    pub fn publicar(&self, caminho: &str, modo: Modo) -> Arc<Rota> {
        let rota = Arc::new(Rota { modo: Mutex::new(modo), contagem: Mutex::default() });
        travar(&self.rotas).insert(caminho.to_owned(), Arc::clone(&rota));
        rota
    }

    pub fn porta(&self) -> u16 {
        self.porta
    }

    pub fn url(&self, caminho: &str) -> String {
        format!("{}://127.0.0.1:{}{caminho}", self.esquema, self.porta)
    }
}

async fn aceitar<F>(escuta: TcpListener, rotas: Rotas, atender: impl Fn(TcpStream, Rotas) -> F) -> io::Result<()>
where
    F: Future<Output = io::Result<()>> + Send + 'static,
{
    let escuta = tokio::net::TcpListener::from_std(escuta)?;
    loop {
        let Ok((fluxo, _)) = escuta.accept().await else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        // Cliente que desiste no meio é rotina aqui: o erro da conexão não interessa a ninguém.
        tokio::spawn(atender(fluxo, Arc::clone(&rotas)));
    }
}

/// Um caminho publicado, com o modo de falhar e o que o servidor viu nele.
pub struct Rota {
    modo: Mutex<Modo>,
    contagem: Mutex<Contagem>,
}

#[derive(Default)]
struct Contagem {
    pedidos: Vec<Registro>,
    bytes: u64,
    falhas: u64,
    simultaneas: usize,
    pico: usize,
}

struct Registro {
    status: u16,
    intervalo: Option<(u64, u64)>,
    if_range: Option<String>,
    depois_da_troca: bool,
}

impl Rota {
    /// Muda o modo com o servidor no ar. Respostas em andamento seguem como começaram.
    pub fn mudar(&self, mudanca: impl FnOnce(&mut Modo)) {
        mudanca(&mut travar(&self.modo));
    }

    pub fn pedidos(&self) -> usize {
        travar(&self.contagem).pedidos.len()
    }

    /// Intervalos pedidos, na ordem de chegada, sem contar pedidos sem `Range`.
    pub fn intervalos(&self) -> Vec<(u64, u64)> {
        travar(&self.contagem).pedidos.iter().filter_map(|pedido| pedido.intervalo).collect()
    }

    /// O `If-Range` de cada pedido com `Range`, na mesma ordem de `intervalos`.
    pub fn if_ranges(&self) -> Vec<Option<String>> {
        let contagem = travar(&self.contagem);
        let com_intervalo = contagem.pedidos.iter().filter(|pedido| pedido.intervalo.is_some());
        com_intervalo.map(|pedido| pedido.if_range.clone()).collect()
    }

    pub fn pedidos_depois_da_troca(&self) -> usize {
        travar(&self.contagem).pedidos.iter().filter(|pedido| pedido.depois_da_troca).count()
    }

    /// Quantos pedidos receberam este status.
    pub fn respostas(&self, status: u16) -> usize {
        travar(&self.contagem).pedidos.iter().filter(|pedido| pedido.status == status).count()
    }

    /// Quantas vezes o arquivo inteiro foi entregue de novo, sem contar a primeira.
    pub fn reinicios(&self) -> usize {
        self.respostas(200).saturating_sub(1)
    }

    pub fn bytes(&self) -> u64 {
        travar(&self.contagem).bytes
    }

    /// Maior número de respostas em andamento ao mesmo tempo.
    pub fn pico(&self) -> usize {
        travar(&self.contagem).pico
    }
}

fn travar<T>(trava: &Mutex<T>) -> MutexGuard<'_, T> {
    trava.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    #[should_panic(expected = "nenhuma porta livre")]
    fn faixa_ocupada_falha_no_prazo_em_vez_de_esperar_para_sempre() {
        let ocupada = escutar_na_faixa();
        let porta = ocupada.local_addr().unwrap().port();

        primeira_livre(porta..=porta, Duration::from_millis(300));
    }
}
