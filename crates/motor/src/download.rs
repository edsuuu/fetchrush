use std::collections::BTreeSet;
use std::fs::File;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures_util::future::try_join_all;
use reqwest::header::{HeaderMap, TRANSFER_ENCODING};
use reqwest::{Response, StatusCode, Url};
use tokio::sync::watch;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::sleep;

use crate::diario::{Diario, Fase};
use crate::dominio::estado::{Aviso, Categoria, Erro, Tempos, Tentativas};
use crate::dominio::nome;
use crate::dominio::trechos::{Faixa, Mapa};
use crate::dominio::validador::Validador;
use crate::limite::Limite;
use crate::sonda::{self, Falha, Modo, Rede, Sonda, endereco_recusado, insistir};
use crate::trecho::{Alvo, receber, trabalhar};
use crate::{escritor, travar};

/// Conexões simultâneas que um download aceita.
pub const CONEXOES: RangeInclusive<usize> = 1..=16;

/// O que baixar e onde guardar.
#[derive(Debug, Clone)]
pub struct Pedido {
    pub url: Url,
    pub pasta: PathBuf,
    /// Desviam o arquivo para a pasta da categoria. Vazio quando a pessoa escolheu a pasta.
    pub categorias: Vec<Categoria>,
    /// Arquivo que guarda o andamento deste download, e só dele.
    pub diario: PathBuf,
    /// Fora de `CONEXOES`, vale o limite mais próximo.
    pub conexoes: usize,
    /// O tamanho que o navegador viu. Resposta com outro é outra coisa, e o download para.
    pub tamanho_esperado: Option<u64>,
    /// PEM com uma autoridade de certificado a mais, além das do sistema.
    pub ca: Option<PathBuf>,
}

impl Pedido {
    pub fn novo(url: Url, pasta: PathBuf, diario: PathBuf) -> Self {
        Self { url, pasta, categorias: Vec::new(), diario, conexoes: 8, tamanho_esperado: None, ca: None }
    }

    fn conexoes(&self) -> usize {
        self.conexoes.clamp(*CONEXOES.start(), *CONEXOES.end())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Concluido {
    pub caminho: PathBuf,
    pub tamanho: u64,
    pub avisos: Vec<Aviso>,
}

/// Quem exibe lê a foto e quem manda pausa ou muda o limite, de qualquer thread.
#[derive(Default)]
pub struct Controle {
    pausa: watch::Sender<bool>,
    limite_global: Arc<Limite>,
    limite: Arc<Limite>,
    vista: Mutex<Vista>,
}

#[derive(Default)]
struct Vista {
    nome: Option<String>,
    pasta: Option<PathBuf>,
    mapa: Option<Arc<Mutex<Mapa>>>,
    retoma: bool,
    avisos: Vec<Aviso>,
}

/// O andamento num instante. `total` fica vazio quando o servidor não informou o tamanho.
#[derive(Debug, Clone, Default)]
pub struct Foto {
    pub nome: Option<String>,
    /// Onde o arquivo está sendo escrito.
    pub pasta: Option<PathBuf>,
    pub total: Option<u64>,
    pub baixados: u64,
    pub trechos: Vec<Faixa>,
    pub retoma: bool,
    pub avisos: Vec<Aviso>,
}

impl Controle {
    /// Para um download que divide o limite de velocidade com outros.
    pub fn com_limite_global(limite_global: Arc<Limite>) -> Self {
        Self { limite_global, ..Self::default() }
    }

    /// O limite só deste download.
    pub fn limite(&self) -> &Limite {
        &self.limite
    }

    /// Pede para parar. `baixar` devolve `Erro::Pausado` com o diário e o `.puxa` em dia.
    pub fn pausar(&self) {
        self.pausa.send_replace(true);
    }

    pub fn foto(&self) -> Foto {
        let vista = travar(&self.vista);
        let foto = Foto {
            nome: vista.nome.clone(),
            pasta: vista.pasta.clone(),
            retoma: vista.retoma,
            avisos: vista.avisos.clone(),
            ..Foto::default()
        };
        let Some(mapa) = &vista.mapa else { return foto };
        let mapa = travar(mapa);
        Foto { total: mapa.total(), baixados: mapa.baixados(), trechos: mapa.faixas(), ..foto }
    }

    async fn ate_pausar<T, E: From<Erro>>(&self, trabalho: impl Future<Output = Result<T, E>>) -> Result<T, E> {
        let mut pausa = self.pausa.subscribe();
        tokio::select! {
            biased;
            _ = pausa.wait_for(|pausado| *pausado) => Err(Erro::Pausado.into()),
            resultado = trabalho => resultado,
        }
    }
}

/// Baixa ou retoma até o fim. Todo caminho termina: em arquivo inteiro ou em erro com motivo.
///
/// Ao concluir, o diário fica em `finalizando`: quem chama registra a conclusão e só então o apaga
/// com `Diario::apagar`. Chamar de novo com ele no lugar devolve o mesmo resultado sem usar a rede.
///
/// Para interromper, use `Controle::pausar`: ele espera o disco. Largar o futuro no meio deixa a
/// escrita terminando sozinha, e outro `baixar` do mesmo diário escreveria junto com ela.
///
/// # Errors
///
/// `Erro::Pausado` depois de `Controle::pausar`. Os outros também mantêm o que já foi baixado.
pub async fn baixar(pedido: &Pedido, tempos: &Tempos, controle: &Controle) -> Result<Concluido, Erro> {
    if let Some(motivo) = endereco_recusado(&pedido.url) {
        return Err(Erro::Endereco(motivo));
    }
    let rede = Rede {
        limites: [Arc::clone(&controle.limite), Arc::clone(&controle.limite_global)],
        tamanho_esperado: pedido.tamanho_esperado,
        ..Rede::nova(tempos, pedido.ca.as_deref())?
    };
    Tarefa { pedido, controle, rede, avisos: Vec::new(), recomecos: 0 }.executar().await
}

struct Tarefa<'a> {
    pedido: &'a Pedido,
    controle: &'a Controle,
    rede: Rede,
    avisos: Vec<Aviso>,
    recomecos: u32,
}

enum Inicio {
    DoZero,
    Continua(Box<Preparo>),
    Concluido(Concluido),
}

/// Tudo pronto para as conexões começarem.
struct Preparo {
    diario: Diario,
    arquivo: File,
    mapa: Mapa,
    alvo: Alvo,
}

impl Tarefa<'_> {
    async fn executar(&mut self) -> Result<Concluido, Erro> {
        let mut inicio = self.retomar().await?;
        loop {
            let preparo = match inicio {
                Inicio::Concluido(concluido) => return Ok(concluido),
                Inicio::Continua(preparo) => *preparo,
                Inicio::DoZero => {
                    let por_trechos = self.recomecos < self.rede.tempos.recomecos;
                    if !por_trechos {
                        self.avisar(Aviso::VersaoInstavel);
                    }
                    let alvo =
                        sonda::Alvo { cliente: &self.rede.segue, url: &self.pedido.url, por_trechos, nome: None };
                    let sonda = self.controle.ate_pausar(insistir(&self.rede, alvo)).await?;
                    let Sonda { url_final, nome, modo } = sonda;
                    match modo {
                        Modo::Unico(resposta) => return self.fluxo_unico(url_final, nome, resposta).await,
                        Modo::Trechos { total, validador } => self.preparar(url_final, nome, total, validador).await?,
                    }
                }
            };
            match self.em_trechos(preparo).await {
                Ok(concluido) => return Ok(concluido),
                Err(Falha::Mudou) => self.mudou(),
                Err(Falha::Definitiva(erro) | Falha::Passageira(erro, _)) => return Err(erro),
            }
            inicio = Inicio::DoZero;
        }
    }

    /// Decide pelo diário o que ainda serve. O que não serve sai do disco aqui.
    async fn retomar(&mut self) -> Result<Inicio, Erro> {
        let Some(mut diario) = Diario::ler(&self.pedido.diario)? else {
            return Ok(Inicio::DoZero);
        };
        if diario.url != self.pedido.url.as_str() {
            return Err(Erro::Interno("o diário é de outro endereço"));
        }
        self.avisos.clone_from(&diario.avisos);
        // Antes de abrir qualquer arquivo: um disco que volta no meio da conferência não pode ter o
        // `.puxa` dado como ausente e apagado em seguida.
        let guardado = diario.clone();
        em_disco(move || guardado.conferir_pasta()).await?;

        match diario.fase.clone() {
            Fase::Finalizando { nome_final, tamanho } => {
                let finalizado = diario.clone();
                let caminho = em_disco(move || escritor::retomar_finalizacao(finalizado, &nome_final, tamanho)).await?;
                if let Some(caminho) = caminho {
                    return Ok(Inicio::Concluido(Concluido { caminho, tamanho, avisos: self.avisos.clone() }));
                }
            }
            Fase::BaixandoTrechos { total, validador, trechos } => {
                let sobras = (
                    Mapa::restaurar(total, &trechos),
                    escritor::reabrir(&diario, total)?,
                    Url::parse(&diario.url_final),
                );
                if let (Some(mapa), Some(arquivo), Ok(url_final)) = sobras {
                    let (url, modo) = self.sondar_de_novo(&url_final, &diario.nome).await?;
                    if matches!(modo, Modo::Trechos { total: visto, validador: ref dele } if visto == total && *dele == validador)
                    {
                        diario.url_final = url.to_string();
                        let nome = diario.nome.clone();
                        return Ok(Inicio::Continua(Box::new(Preparo {
                            diario,
                            arquivo,
                            mapa,
                            alvo: Alvo { url, validador, total, nome },
                        })));
                    }
                    self.mudou();
                }
            }
            Fase::BaixandoFluxoUnico => {}
        }
        em_disco(move || diario.descartar()).await?;
        Ok(Inicio::DoZero)
    }

    /// Volta à URL final guardada. Só se ela morreu é que vale perguntar de novo à original.
    async fn sondar_de_novo(&self, url_final: &Url, nome: &str) -> Result<(Url, Modo), Erro> {
        let na_final = sonda::Alvo { cliente: &self.rede.direto, url: url_final, por_trechos: true, nome: Some(nome) };
        let sonda = match self.controle.ate_pausar(insistir(&self.rede, na_final)).await {
            Err(erro) if !matches!(erro, Erro::Pausado) => {
                let na_original = sonda::Alvo { cliente: &self.rede.segue, url: &self.pedido.url, ..na_final };
                self.controle.ate_pausar(insistir(&self.rede, na_original)).await?
            }
            resultado => resultado?,
        };
        Ok((sonda.url_final, sonda.modo))
    }

    async fn preparar(&self, url: Url, nome: String, total: u64, validador: Validador) -> Result<Preparo, Erro> {
        let mapa =
            Mapa::em_trechos(total, self.pedido.conexoes()).ok_or(Erro::Interno("trechos de um arquivo vazio"))?;
        let fase = Fase::BaixandoTrechos { total, validador: validador.clone(), trechos: mapa.faixas() };
        let (diario, arquivo) = self.criar(&url, nome.clone(), fase, total).await?;
        Ok(Preparo { diario, arquivo, mapa, alvo: Alvo { url, validador, total, nome } })
    }

    async fn criar(&self, url_final: &Url, nome: String, fase: Fase, tamanho: u64) -> Result<(Diario, File), Erro> {
        let Pedido { url, pasta, categorias, diario, .. } = self.pedido;
        let pasta = nome::categoria(&nome, categorias).map_or(pasta.clone(), |uma| pasta.join(&uma.pasta));
        let mut diario = Diario::novo(diario.clone(), url.to_string(), url_final.to_string(), pasta, nome, fase);
        diario.avisos.clone_from(&self.avisos);
        em_disco(move || {
            let arquivo = escritor::criar(&mut diario, tamanho)?;
            Ok::<_, Erro>((diario, arquivo))
        })
        .await
    }

    async fn em_trechos(&self, preparo: Preparo) -> Result<Concluido, Falha> {
        let Preparo { diario, arquivo, mapa, alvo } = preparo;
        let mapa = Arc::new(Mutex::new(mapa));
        self.exibir(&diario, &mapa, true);

        let copia = arquivo.try_clone().map_err(Erro::from)?;
        let intervalo = self.rede.tempos.gravar_diario;
        let (blocos, escrita) = escritor::iniciar(copia, Arc::clone(&mapa), Some(diario.clone()), intervalo);
        let conexoes = (0..self.pedido.conexoes()).map(|_| trabalhar(&self.rede, &alvo, &mapa, &blocos));
        let resultado = self.controle.ate_pausar(try_join_all(conexoes)).await;
        drop(blocos);
        terminar(escrita).await?;

        match resultado {
            Ok(_) if travar(&mapa).completo() => Ok(self.concluir(arquivo, diario, alvo.total).await?),
            Ok(_) => Err(Erro::Interno("as conexões acabaram e sobrou trecho").into()),
            Err(Falha::Mudou) => {
                em_disco(move || diario.descartar()).await?;
                Err(Falha::Mudou)
            }
            Err(falha) => Err(falha),
        }
    }

    /// Uma resposta só, do primeiro ao último byte. Sem posição para retomar, toda falha volta ao zero.
    async fn fluxo_unico(&mut self, url: Url, nome: String, resposta: Response) -> Result<Concluido, Erro> {
        let (diario, arquivo) = self.criar(&url, nome, Fase::BaixandoFluxoUnico, 0).await?;
        let mut resposta = Some(resposta);
        let mut tentativas = Tentativas::desde(0);
        let mut paradas = BTreeSet::new();
        let mut reinicios = 0;
        loop {
            let (erro, pedida) = match self.receber_tudo(&url, resposta.take(), &diario, &arquivo).await {
                Ok(tamanho) => return self.concluir(arquivo, diario, tamanho).await,
                Err(Falha::Passageira(erro, pedida)) => (erro, pedida),
                Err(Falha::Definitiva(erro)) => return Err(erro),
                Err(Falha::Mudou) => return Err(Erro::Interno("fluxo único não compara versões")),
            };
            let foto = self.controle.foto();
            paradas.insert(foto.baixados);
            let espera = tentativas.falhou(foto.baixados, &self.rede.tempos);
            let Some(espera) = espera.filter(|_| reinicios < self.rede.tempos.reinicios) else {
                return Err(match (erro, foto.total) {
                    // Parar sempre no mesmo byte não é queda: o servidor não tem o que anunciou.
                    (Erro::Interrompido, Some(anunciados)) if paradas.len() == 1 => {
                        Erro::EntregouMenos { recebidos: foto.baixados, anunciados }
                    }
                    (erro, _) => erro,
                });
            };
            let pausa = async {
                sleep(pedida.unwrap_or(espera)).await;
                Ok::<_, Erro>(())
            };
            self.controle.ate_pausar(pausa).await?;
            reinicios += 1;
        }
    }

    async fn receber_tudo(
        &mut self,
        url: &Url,
        resposta: Option<Response>,
        diario: &Diario,
        arquivo: &File,
    ) -> Result<u64, Falha> {
        let resposta = match resposta {
            Some(resposta) => resposta,
            None => self.controle.ate_pausar(self.rede.pedir(&self.rede.direto, url, HeaderMap::new())).await?,
        };
        if resposta.status() != StatusCode::OK {
            return Err(self.rede.recusar(&resposta));
        }
        let tamanho = resposta.content_length();
        self.rede.conferir(&resposta, &diario.nome, tamanho)?;
        let codificacao = resposta.headers().get(TRANSFER_ENCODING).and_then(|valor| valor.to_str().ok());
        let ate_fechar =
            tamanho.is_none() && !codificacao.is_some_and(|valor| valor.to_ascii_lowercase().contains("chunked"));

        let mapa = Arc::new(Mutex::new(Mapa::fluxo_unico(tamanho)));
        self.exibir(diario, &mapa, false);
        let copia = arquivo.try_clone().map_err(Erro::from)?;
        let copia = em_disco(move || {
            copia.set_len(0)?;
            copia.set_len(tamanho.unwrap_or(0))?;
            Ok::<_, Erro>(copia)
        })
        .await?;
        let (blocos, escrita) = escritor::iniciar(copia, Arc::clone(&mapa), None, self.rede.tempos.gravar_diario);
        let resultado = self.controle.ate_pausar(receber(&self.rede, resposta, &mapa, 0, &blocos)).await;
        drop(blocos);
        terminar(escrita).await?;
        resultado?;

        let mut mapa = travar(&mapa);
        mapa.encerrar();
        if !mapa.completo() {
            return Err(Falha::Passageira(Erro::Interrompido, None));
        }
        let total = mapa.baixados();
        drop(mapa);
        if ate_fechar {
            self.avisar(Aviso::TamanhoNaoInformado);
        }
        Ok(total)
    }

    async fn concluir(&self, arquivo: File, mut diario: Diario, tamanho: u64) -> Result<Concluido, Erro> {
        diario.avisos.clone_from(&self.avisos);
        let caminho = em_disco(move || escritor::finalizar(arquivo, diario, tamanho)).await?;
        Ok(Concluido { caminho, tamanho, avisos: self.avisos.clone() })
    }

    fn exibir(&self, diario: &Diario, mapa: &Arc<Mutex<Mapa>>, retoma: bool) {
        *travar(&self.controle.vista) = Vista {
            nome: Some(nome::numerado(&diario.nome, diario.numero)),
            pasta: Some(diario.pasta.clone()),
            mapa: Some(Arc::clone(mapa)),
            retoma,
            avisos: self.avisos.clone(),
        };
    }

    fn mudou(&mut self) {
        self.recomecos += 1;
        self.avisar(Aviso::ArquivoMudou);
    }

    fn avisar(&mut self, aviso: Aviso) {
        if !self.avisos.contains(&aviso) {
            self.avisos.push(aviso);
            travar(&self.controle.vista).avisos.clone_from(&self.avisos);
        }
    }
}

async fn em_disco<T, E>(trabalho: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, Erro>
where
    T: Send + 'static,
    E: Into<Erro> + Send + 'static,
{
    let resultado = spawn_blocking(trabalho).await.map_err(|_| Erro::Interno("a tarefa de disco morreu"))?;
    resultado.map_err(Into::into)
}

/// Espera o escritor esvaziar a fila. O erro dele explica mais do que o das conexões que ele derrubou.
async fn terminar(escrita: JoinHandle<std::io::Result<()>>) -> Result<(), Erro> {
    Ok(escrita.await.map_err(|_| Erro::Interno("o escritor morreu"))??)
}
