//! O serviço numa thread própria. A janela manda pedidos e lê o último quadro: disco e rede nunca a
//! fazem esperar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use puxa_motor::dominio::estado::{Ajustes, Estado, FILA_PRINCIPAL};
use puxa_motor::{Erro, Novo, Servico, Tempos, Url};

use crate::ritmo::{Medidor, Ritmo};

const COM_DOWNLOAD: Duration = Duration::from_millis(100);
const SEM_DOWNLOAD: Duration = Duration::from_millis(400);

/// Tudo que a tela mostra da lista.
#[derive(Debug, Default, PartialEq)]
pub struct Retrato {
    pub estado: Estado,
    /// Só de quem está baixando há tempo bastante para medir.
    pub ritmos: HashMap<u64, Ritmo>,
}

#[derive(Debug, Clone, Default)]
pub enum Lista {
    #[default]
    Abrindo,
    Aberta(Arc<Retrato>),
    /// A pasta de dados não abriu. Nada foi escrito nela.
    Falhou(String),
}

/// O que a tela lê a cada quadro.
#[derive(Debug, Clone, Default)]
pub struct Quadro {
    pub lista: Lista,
    /// Muda junto com `lista`.
    pub serie: u64,
    /// Do último `Pedido::Adicionar`. Vazio enquanto não chega.
    pub resposta: Option<Result<u64, String>>,
    /// Um comando ou uma gravação que não deu certo.
    pub queixa: Option<String>,
}

/// O que a pessoa pediu.
#[derive(Debug, Clone, PartialEq)]
pub enum Pedido {
    Adicionar {
        url: String,
        pasta: Option<PathBuf>,
        /// Sem esperar a vez na fila.
        agora: bool,
    },
    Pausar(Vec<u64>),
    PausarTudo,
    Retomar(Vec<u64>),
    Remover {
        ids: Vec<u64>,
        apagar_parcial: bool,
    },
    Ajustar(Box<Ajustes>),
    EsquecerQueixa,
    /// Do sistema: quem atende é a janela.
    EscolherPasta,
    MostrarNaPasta(PathBuf),
}

type Aviso = Box<dyn Fn() + Send>;

pub struct Ponte {
    pedidos: Option<Sender<Pedido>>,
    quadro: Arc<Mutex<Quadro>>,
    linha: Option<JoinHandle<()>>,
}

impl Ponte {
    /// `mudou` é chamado a cada quadro novo.
    pub fn abrir(dados: PathBuf, tempos: Tempos, mudou: impl Fn() + Send + 'static) -> Self {
        let (pedidos, chegam) = channel();
        let quadro = Arc::new(Mutex::new(Quadro::default()));
        let da_linha = Arc::clone(&quadro);
        let linha = thread::spawn(move || {
            let mudou: Aviso = Box::new(mudou);
            if let Err(erro) = atender(&dados, tempos, &chegam, &da_linha, &mudou) {
                let mut quadro = travar(&da_linha);
                quadro.lista = Lista::Falhou(erro.to_string());
                quadro.serie += 1;
                drop(quadro);
                mudou();
            }
        });
        Self { pedidos: Some(pedidos), quadro, linha: Some(linha) }
    }

    pub fn quadro(&self) -> Quadro {
        travar(&self.quadro).clone()
    }

    pub fn pedir(&self, pedido: Pedido) {
        match &pedido {
            Pedido::EsquecerQueixa => {
                travar(&self.quadro).queixa = None;
                return;
            }
            Pedido::Adicionar { .. } => travar(&self.quadro).resposta = None,
            _ => {}
        }
        if let Some(pedidos) = &self.pedidos {
            // Só falha se a lista não abriu, e aí a tela não tem o que pedir.
            pedidos.send(pedido).ok();
        }
    }

    pub fn queixar(&self, queixa: String) {
        travar(&self.quadro).queixa = Some(queixa);
    }

    /// Pausa o que está andando e guarda o progresso. Chamar de novo não faz nada.
    pub fn fechar(&mut self) {
        self.pedidos = None;
        if let Some(linha) = self.linha.take() {
            linha.join().ok();
        }
    }
}

impl Drop for Ponte {
    fn drop(&mut self) {
        self.fechar();
    }
}

fn travar(quadro: &Mutex<Quadro>) -> MutexGuard<'_, Quadro> {
    quadro.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Até a janela fechar.
fn atender(
    dados: &Path,
    tempos: Tempos,
    chegam: &Receiver<Pedido>,
    quadro: &Mutex<Quadro>,
    mudou: &Aviso,
) -> Result<(), Erro> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let servico = Servico::abrir(dados, tempos)?;
    let _dentro = runtime.enter();
    let mut medidor = Medidor::default();
    let mut ultimo = Arc::new(Retrato::default());
    let mut queixa_do_passo = String::new();
    let mut resposta = None;
    loop {
        if let Err(erro) = servico.passo() {
            // O passo seguinte tenta de novo: dizer uma vez basta.
            let erro = erro.to_string();
            if erro != queixa_do_passo {
                travar(quadro).queixa = Some(format!("não deu para guardar a lista: {erro}"));
                queixa_do_passo = erro;
            }
        } else {
            queixa_do_passo.clear();
        }
        let estado = servico.foto();
        let ritmos = medidor.medir(&estado.downloads, Instant::now());
        let retrato = Retrato { estado, ritmos };
        let mut atual = travar(quadro);
        let novo = matches!(atual.lista, Lista::Abrindo) || *ultimo != retrato;
        if novo {
            ultimo = Arc::new(retrato);
            atual.lista = Lista::Aberta(Arc::clone(&ultimo));
            atual.serie += 1;
        }
        // Junto com a lista, para quem acabou de entrar já estar nela.
        let respondeu = resposta.is_some();
        if respondeu {
            atual.resposta = resposta.take();
        }
        drop(atual);
        if novo || respondeu {
            mudou();
        }
        let espera = if servico.tem_trabalho() { COM_DOWNLOAD } else { SEM_DOWNLOAD };
        let primeiro = chegam.recv_timeout(espera);
        if primeiro == Err(RecvTimeoutError::Disconnected) {
            break;
        }
        for pedido in primeiro.into_iter().chain(chegam.try_iter()) {
            if let Pedido::Adicionar { url, pasta, agora } = pedido {
                resposta = Some(adicionar(&servico, &url, pasta, agora));
            } else if let Err(erro) = obedecer(&servico, pedido) {
                travar(quadro).queixa = Some(erro.to_string());
                mudou();
            }
        }
    }
    runtime.block_on(servico.encerrar())
}

fn adicionar(servico: &Servico, url: &str, pasta: Option<PathBuf>, agora: bool) -> Result<u64, String> {
    let url = Url::parse(url).map_err(|_| "endereço incompleto; use um como https://exemplo.org/arquivo".to_owned())?;
    let novo = Novo { pasta, ..Novo::da_url(url) };
    let id = if agora {
        servico.comecar(novo)
    } else {
        let da_fila = Novo { fila: Some(FILA_PRINCIPAL.to_owned()), ..novo };
        servico.adicionar(vec![da_fila]).map(|ids| ids[0])
    };
    id.map_err(|erro| erro.to_string())
}

// ponytail: cada download grava o `estado.json` uma vez. Pausar ou remover milhares de uma vez leva
// minutos; se alguém precisar, o serviço ganha as versões em lote.
fn obedecer(servico: &Servico, pedido: Pedido) -> Result<(), Erro> {
    match pedido {
        Pedido::Pausar(ids) => ids.into_iter().try_for_each(|id| servico.pausar(id)),
        Pedido::PausarTudo => servico.pausar_tudo(),
        Pedido::Retomar(ids) => ids.into_iter().try_for_each(|id| servico.retomar(id)),
        Pedido::Remover { ids, apagar_parcial } => {
            ids.into_iter().try_for_each(|id| servico.remover(id, apagar_parcial))
        }
        Pedido::Ajustar(ajustes) => servico.mudar_ajustes(*ajustes),
        Pedido::Adicionar { .. } | Pedido::EsquecerQueixa | Pedido::EscolherPasta | Pedido::MostrarNaPasta(_) => Ok(()),
    }
}
