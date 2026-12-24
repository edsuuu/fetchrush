//! O que os testes do motor dividem: o servidor, a pasta de cada teste e os prazos curtos.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use puxa_falhas::{Modo, Rota, Servidor, gerar, sha256};
use puxa_motor::diario::Diario;
use puxa_motor::{Concluido, Controle, Erro, Pedido, Tempos, Url, baixar};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

pub const KIB: usize = 1024;
pub const MIB: usize = 1024 * KIB;

pub static SERVIDOR: LazyLock<Servidor> = LazyLock::new(Servidor::na_faixa);

/// Pasta de destino e pasta de dados de um teste, apagadas no fim.
pub struct Cena {
    pub raiz: TempDir,
}

impl Cena {
    pub fn nova() -> Self {
        let cena = Self { raiz: tempfile::Builder::new().prefix("puxa-").tempdir().unwrap() };
        fs::create_dir(cena.destino()).unwrap();
        cena
    }

    pub fn destino(&self) -> PathBuf {
        self.raiz.path().join("destino")
    }

    /// O diário do primeiro endereço que a cena baixou.
    pub fn diario(&self) -> PathBuf {
        self.raiz.path().join("dados/diarios/1.json")
    }

    pub fn arquivos(&self) -> Vec<String> {
        let mut nomes: Vec<_> = fs::read_dir(self.destino())
            .unwrap()
            .map(|entrada| entrada.unwrap().file_name().into_string().unwrap())
            .collect();
        nomes.sort();
        nomes
    }

    pub fn pedido(&self, url: &str) -> Pedido {
        self.localizar(url).unwrap()
    }

    fn localizar(&self, url: &str) -> Result<Pedido, Erro> {
        let url = Url::parse(url).unwrap();
        let diario = Diario::localizar(&self.raiz.path().join("dados"), &url, &self.destino())?;
        Ok(Pedido::novo(url, self.destino(), diario))
    }

    pub async fn baixar_com(&self, caminho: &str, tempos: &Tempos, controle: &Controle) -> Result<Concluido, Erro> {
        baixar(&self.localizar(&SERVIDOR.url(caminho))?, tempos, controle).await
    }

    pub async fn baixar(&self, caminho: &str) -> Result<Concluido, Erro> {
        no_prazo(self.baixar_com(caminho, &tempos(), &Controle::default())).await
    }

    /// Baixa até passar de `bytes` e pausa, como quem fecha o programa no meio.
    pub async fn baixar_ate(&self, caminho: &str, bytes: usize) {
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
    pub async fn sem_a_pasta(&self, caminho: &str) {
        let guardada = self.raiz.path().join("desligado");
        fs::rename(self.destino(), &guardada).unwrap();
        self.erro_de_disco_mantem_o_diario(caminho).await;
        assert!(!self.destino().exists(), "não é o Puxa que cria a pasta de um disco que sumiu");
        fs::rename(guardada, self.destino()).unwrap();
    }

    pub async fn erro_de_disco_mantem_o_diario(&self, caminho: &str) {
        let antes = fs::read(self.diario()).unwrap();
        let resultado = self.baixar(caminho).await;
        assert!(matches!(resultado, Err(Erro::Disco(_))), "{resultado:?}");
        assert_eq!(fs::read(self.diario()).unwrap(), antes);
    }
}

pub fn tempos() -> Tempos {
    Tempos {
        conectar: Duration::from_secs(5),
        silencio: Duration::from_secs(5),
        espera_minima: Duration::from_millis(5),
        espera_maxima: Duration::from_millis(40),
        gravar_diario: Duration::from_millis(50),
        volta_minima: Duration::from_millis(20),
        volta_maxima: Duration::from_millis(80),
        ..Tempos::default()
    }
}

pub async fn no_prazo<T>(trabalho: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(60), trabalho).await.expect("passou do prazo do teste")
}

pub fn publicar(caminho: &str, tamanho: usize, mudanca: impl FnOnce(&mut Modo)) -> (Arc<[u8]>, Arc<Rota>) {
    let conteudo = gerar(tamanho as u64 + 1, tamanho);
    let mut modo = Modo { conteudo: Arc::clone(&conteudo), ..Modo::default() };
    mudanca(&mut modo);
    (conteudo, SERVIDOR.publicar(caminho, modo))
}

#[track_caller]
pub fn sha_igual(caminho: &Path, origem: &[u8]) {
    assert_eq!(sha256(&fs::read(caminho).unwrap()), sha256(origem));
}
