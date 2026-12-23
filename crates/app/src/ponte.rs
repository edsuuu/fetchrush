//! O serviço numa thread própria. A janela manda pedidos e lê o último quadro: disco e rede nunca a
//! fazem esperar.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::runtime::Runtime;

use puxa_motor::api::{self, Api};
use puxa_motor::dominio::estado::{Ajustes, Estado, Fila};
use puxa_motor::{Categoria, Erro, Novo, Servico, Tempos, Url, endereco_recusado};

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
    /// Outra instância segura a pasta de dados. Nada foi escrito nela.
    JaAberto,
    /// A pasta de dados não abriu. Nada foi escrito nela.
    Falhou(String),
}

/// A API local, por onde a extensão do navegador fala com a janela.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum EstadoDaApi {
    /// Esta janela não foi aberta para ter API.
    #[default]
    Desligada,
    NoAr {
        porta: u16,
        token: String,
    },
    Falhou {
        porta: u16,
        motivo: String,
    },
}

/// O que a tela lê a cada quadro.
#[derive(Debug, Clone, Default)]
pub struct Quadro {
    pub lista: Lista,
    /// Muda junto com `lista`.
    pub serie: u64,
    /// Do último pedido de formulário: o id do primeiro download que entrou, ou zero quando o
    /// pedido não cria download. Vazio enquanto não chega.
    pub resposta: Option<Result<u64, String>>,
    pub api: EstadoDaApi,
    /// Um comando ou uma gravação que não deu certo.
    pub queixa: Option<String>,
}

/// O que a pessoa pediu.
#[derive(Debug, Clone, PartialEq)]
pub enum Pedido {
    /// Entram todos ou nenhum.
    Adicionar {
        urls: Vec<String>,
        pasta: Option<PathBuf>,
        /// Sem fila, começa na hora.
        fila: Option<String>,
    },
    Pausar(Vec<u64>),
    PausarTudo,
    Retomar(Vec<u64>),
    Remover {
        ids: Vec<u64>,
        apagar_parcial: bool,
    },
    IniciarFila(String),
    PararFila(String),
    SalvarFila(Fila),
    RemoverFila(String),
    MudarCategorias(Vec<Categoria>),
    Ajustar(Box<Ajustes>),
    EsquecerQueixa,
    /// Do sistema: quem atende é a janela.
    EscolherPasta,
    MostrarNaPasta(PathBuf),
    Fechar,
}

impl Pedido {
    /// Se quem pediu está com o formulário aberto esperando o resultado.
    fn pede_resposta(&self) -> bool {
        matches!(
            self,
            Self::Adicionar { .. }
                | Self::SalvarFila(_)
                | Self::RemoverFila(_)
                | Self::MudarCategorias(_)
                | Self::Ajustar(_)
        )
    }
}

/// O endereço, ou por que o Puxa não o usa. É a mesma regra do motor.
pub fn ler_endereco(texto: &str) -> Result<Url, String> {
    let url =
        Url::parse(texto).map_err(|_| "endereço incompleto; use um como https://exemplo.org/arquivo".to_owned())?;
    match endereco_recusado(&url) {
        Some(motivo) => Err(format!("endereço inválido: {motivo}")),
        None => Ok(url),
    }
}

type Aviso = Box<dyn Fn() + Send>;

pub struct Ponte {
    pedidos: Option<Sender<Pedido>>,
    quadro: Arc<Mutex<Quadro>>,
    linha: Option<JoinHandle<()>>,
}

impl Ponte {
    /// `mudou` é chamado a cada quadro novo. Sem `com_api`, a porta da extensão não é aberta.
    pub fn abrir(dados: PathBuf, tempos: Tempos, com_api: bool, mudou: impl Fn() + Send + 'static) -> Self {
        let (pedidos, chegam) = channel();
        let quadro = Arc::new(Mutex::new(Quadro::default()));
        let da_linha = Arc::clone(&quadro);
        let linha = thread::spawn(move || {
            let mudou: Aviso = Box::new(mudou);
            if let Err(erro) = atender(&dados, tempos, com_api, &chegam, &da_linha, &mudou) {
                let mut quadro = travar(&da_linha);
                quadro.lista = match erro {
                    Erro::Ocupado => Lista::JaAberto,
                    erro => Lista::Falhou(erro.to_string()),
                };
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
        if pedido == Pedido::EsquecerQueixa {
            travar(&self.quadro).queixa = None;
            return;
        }
        if pedido.pede_resposta() {
            travar(&self.quadro).resposta = None;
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
    com_api: bool,
    chegam: &Receiver<Pedido>,
    quadro: &Mutex<Quadro>,
    mudou: &Aviso,
) -> Result<(), Erro> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let servico = Arc::new(Servico::abrir(dados, tempos)?);
    let _dentro = runtime.enter();
    let mut medidor = Medidor::default();
    let mut ultimo = Arc::new(Retrato::default());
    let mut queixa_do_passo = String::new();
    let mut resposta = None;
    let mut api = None;
    // A porta em que a API está ou tentou estar.
    let mut porta_tentada = None;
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
        let porta = estado.ajustes.porta;
        if com_api && porta_tentada != Some(porta) {
            porta_tentada = Some(porta);
            // A anterior fecha antes: na mesma porta, a nova não abriria.
            drop(api.take());
            let (nova, situacao) = abrir_api(&runtime, &servico, dados, porta);
            api = nova;
            travar(quadro).api = situacao;
            mudou();
        }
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
            // Salvar os ajustes também é o jeito de tentar de novo uma porta que estava ocupada.
            if matches!(pedido, Pedido::Ajustar(_)) && api.is_none() {
                porta_tentada = None;
            }
            let com_resposta = pedido.pede_resposta();
            let feito = obedecer(&servico, pedido).map_err(|erro| erro.to_string());
            if com_resposta {
                resposta = Some(feito);
            } else if let Err(erro) = feito {
                travar(quadro).queixa = Some(erro);
                mudou();
            }
        }
    }
    // Antes: ninguém recebe um "sim" de quem está saindo.
    drop(api);
    runtime.block_on(servico.encerrar())
}

fn abrir_api(runtime: &Runtime, servico: &Arc<Servico>, dados: &Path, porta: u16) -> (Option<Api>, EstadoDaApi) {
    let aberta = runtime.block_on(Api::abrir(Arc::clone(servico), porta)).and_then(|api| Ok((api, api::token(dados)?)));
    match aberta {
        Ok((api, token)) => (Some(api), EstadoDaApi::NoAr { porta, token }),
        Err(erro) => {
            let motivo = if erro.kind() == ErrorKind::AddrInUse {
                "outro programa já usa essa porta".to_owned()
            } else {
                erro.to_string()
            };
            (None, EstadoDaApi::Falhou { porta, motivo })
        }
    }
}

// ponytail: cada download grava o `estado.json` uma vez. Pausar ou remover milhares de uma vez leva
// minutos; se alguém precisar, o serviço ganha as versões em lote.
/// Devolve o id do primeiro download que entrou, ou zero.
fn obedecer(servico: &Servico, pedido: Pedido) -> Result<u64, Erro> {
    let feito = match pedido {
        Pedido::Adicionar { urls, pasta, fila } => return adicionar(servico, &urls, pasta, fila),
        Pedido::Pausar(ids) => ids.into_iter().try_for_each(|id| servico.pausar(id)),
        Pedido::PausarTudo => servico.pausar_tudo(),
        Pedido::Retomar(ids) => ids.into_iter().try_for_each(|id| servico.retomar(id)),
        Pedido::Remover { ids, apagar_parcial } => {
            ids.into_iter().try_for_each(|id| servico.remover(id, apagar_parcial))
        }
        Pedido::IniciarFila(nome) => servico.iniciar_fila(&nome),
        Pedido::PararFila(nome) => servico.parar_fila(&nome),
        Pedido::SalvarFila(fila) => servico.salvar_fila(fila),
        Pedido::RemoverFila(nome) => servico.remover_fila(&nome),
        Pedido::MudarCategorias(categorias) => servico.mudar_categorias(categorias),
        Pedido::Ajustar(ajustes) => servico.mudar_ajustes(*ajustes),
        Pedido::EsquecerQueixa | Pedido::EscolherPasta | Pedido::MostrarNaPasta(_) | Pedido::Fechar => Ok(()),
    };
    feito.map(|()| 0)
}

fn adicionar(servico: &Servico, urls: &[String], pasta: Option<PathBuf>, fila: Option<String>) -> Result<u64, Erro> {
    let novo = |texto: &String| {
        let url = ler_endereco(texto).map_err(Erro::Recusado)?;
        Ok(Novo { pasta: pasta.clone(), fila: fila.clone(), ..Novo::da_url(url) })
    };
    let mut novos = urls.iter().map(novo).collect::<Result<Vec<_>, Erro>>()?;
    // Um só e sem fila continua o mesmo endereço pendente, em vez de baixar outra cópia.
    if fila.is_none() && novos.len() == 1 {
        return servico.comecar(novos.remove(0));
    }
    let ids = servico.adicionar(novos)?;
    ids.first().copied().ok_or_else(|| Erro::Recusado("faltou o endereço".to_owned()))
}
