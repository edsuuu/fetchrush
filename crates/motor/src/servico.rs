//! O que a janela, a linha de comando e a API dividem: a lista, as filas, os ajustes, o
//! `estado.json` e a trava que deixa um só processo mexer numa pasta de dados.
//!
//! Nada anda sozinho: quem usa o serviço chama `passo` a cada fração de segundo, dentro de um
//! runtime do `tokio`, e `encerrar` antes de sair.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use chrono::{Local, NaiveDateTime};
use futures_util::FutureExt;
use reqwest::Url;
use serde::Deserialize;
use tokio::task::{JoinError, JoinHandle};

use crate::api::ARQUIVO_DA_PORTA;
use crate::diario::{Diario, Fase, se_existe};
use crate::dominio::estado::{
    Ajustes, Categoria, Download, Erro, Estado, FILA_PRINCIPAL, Fila, Situacao, Tempos, Tentativas, VERSAO,
};
use crate::dominio::nome::numerado;
use crate::download::{CONEXOES, Concluido, Controle, Foto, Pedido, baixar};
use crate::limite::Limite;
use crate::sonda::endereco_recusado;
use crate::{escritor, travar};

/// Quantos endereços entram de uma vez.
const TETO_DO_LOTE: usize = 1000;

/// Um download que alguém quer.
#[derive(Debug, Clone)]
pub struct Novo {
    pub url: Url,
    /// Caminho completo. Sem ele, a pasta padrão e as categorias.
    pub pasta: Option<PathBuf>,
    /// Sem fila, começa na hora.
    pub fila: Option<String>,
    pub conexoes: Option<usize>,
    pub tamanho_esperado: Option<u64>,
    pub ca: Option<PathBuf>,
}

impl Novo {
    pub fn da_url(url: Url) -> Self {
        Self { url, pasta: None, fila: None, conexoes: None, tamanho_esperado: None, ca: None }
    }
}

pub struct Servico {
    dados: PathBuf,
    tempos: Tempos,
    limite: Arc<Limite>,
    /// Cada download em andamento leva uma cópia: a trava só abre quando ninguém mais escreve.
    trava: Arc<File>,
    interior: Mutex<Interior>,
}

struct Interior {
    estado: Estado,
    ativos: HashMap<u64, Ativo>,
    /// Removidos que ainda estavam andando, e se o parcial vai junto.
    removidos: HashMap<u64, bool>,
    /// Os que pararam por falha passageira e voltam sozinhos.
    voltas: HashMap<u64, Volta>,
    entre_voltas: Tempos,
    /// A janela de cada agenda na conferência anterior.
    janelas: HashMap<String, Option<NaiveDateTime>>,
    /// Diários de concluídos. Só saem depois que o `estado.json` guardou a conclusão.
    a_apagar: Vec<PathBuf>,
    /// Concluídos que `comecar` devolve, em vez de baixar outra cópia: os que terminaram de se
    /// concluir na abertura e os de um lote repetido.
    prontos: Vec<u64>,
    sujo: bool,
    encerrando: bool,
}

struct Ativo {
    controle: Arc<Controle>,
    tarefa: JoinHandle<Result<Concluido, Erro>>,
    /// Se uma falha passageira o devolve à fila, em vez de virar erro.
    insiste: bool,
}

struct Volta {
    tentativas: Tentativas,
    quando: Instant,
}

impl Servico {
    /// Toma a pasta de dados para este processo e lê o que ficou nela.
    ///
    /// # Errors
    ///
    /// `Erro::Ocupado` se outra instância a segura: nesse caso nada é escrito. Os outros são de
    /// disco, ou um `estado.json` gravado por um Puxa mais novo.
    pub fn abrir(dados: &Path, tempos: Tempos) -> Result<Self, Erro> {
        fs::create_dir_all(dados)?;
        let trava = tomar_a_trava(dados)?;
        // Porta deixada por quem morreu: com a trava aqui, ninguém mais tem API nesta pasta.
        se_existe(fs::remove_file(dados.join(ARQUIVO_DA_PORTA)))?;
        let estado = carregar(dados)?;
        let limite = Arc::new(Limite::novo(estado.ajustes.limite));
        let mut interior = Interior {
            estado,
            ativos: HashMap::new(),
            removidos: HashMap::new(),
            voltas: HashMap::new(),
            entre_voltas: tempos.entre_voltas(),
            janelas: HashMap::new(),
            a_apagar: Vec::new(),
            prontos: Vec::new(),
            sujo: false,
            encerrando: false,
        };
        interior.conferir_diarios(dados);
        if interior.sujo {
            interior.gravar(dados)?;
        }
        Ok(Self { dados: dados.to_owned(), tempos, limite, trava: Arc::new(trava), interior: Mutex::new(interior) })
    }

    pub(crate) fn dados(&self) -> &Path {
        &self.dados
    }

    pub(crate) fn tempos(&self) -> &Tempos {
        &self.tempos
    }

    /// Tudo como está agora, com o andamento de quem está baixando.
    pub fn foto(&self) -> Estado {
        let interior = self.travar();
        // ponytail: copia a lista inteira a cada chamada. Se pesar na janela, com dezenas de milhares de
        // itens, devolver só o que mudou.
        let mut estado = interior.estado.clone();
        for download in &mut estado.downloads {
            let Some(ativo) = interior.ativos.get(&download.id) else { continue };
            let vista = ativo.controle.foto();
            if download.situacao == Situacao::NaFila {
                let conectou = vista.nome.is_some();
                download.situacao = if conectou { Situacao::Baixando } else { Situacao::Conectando };
            }
            anotar(download, vista);
        }
        estado
    }

    /// Se este serviço ainda tem o que fazer sozinho: algo andando, ou na fila com chance de andar.
    pub fn tem_trabalho(&self) -> bool {
        let interior = self.travar();
        let vai_andar = |download: &Download| {
            let fila_anda = |nome: &String| {
                interior.estado.filas.iter().any(|fila| &fila.nome == nome && (fila.ligada || fila.agenda.is_some()))
            };
            download.situacao == Situacao::NaFila && download.fila.as_ref().is_none_or(fila_anda)
        };
        !interior.ativos.is_empty() || interior.estado.downloads.iter().any(vai_andar)
    }

    /// Entram todos ou nenhum. O que está na lista com erro, com o mesmo endereço e a mesma pasta,
    /// volta para a fila e continua de onde parou.
    ///
    /// # Errors
    ///
    /// Endereço, pasta ou fila que não servem, mais de 1.000 de uma vez, ou disco.
    pub fn adicionar(&self, novos: Vec<Novo>) -> Result<Vec<u64>, Erro> {
        if novos.len() > TETO_DO_LOTE {
            return Err(recusado("mais de 1.000 endereços de uma vez"));
        }
        let mut interior = self.travar();
        novos.iter().try_for_each(|novo| interior.conferir(novo))?;
        let antes = interior.estado.clone();
        let entrar = |novo| match interior.com_erro(&novo) {
            Some(id) => interior.continuar(id, novo),
            None => interior.incluir(&self.dados, novo),
        };
        let ids = novos.into_iter().map(entrar).collect();
        if let Err(erro) = interior.gravar(&self.dados) {
            interior.estado = antes;
            return Err(erro.into());
        }
        Ok(ids)
    }

    /// Chamado antes de começar um lote. Se ele repete um que parou no meio, o que já está inteiro
    /// na pasta não é baixado de novo por `comecar`. Sem nada pendente, é um pedido novo.
    pub fn continuar_lote(&self, novos: &[Novo]) {
        let mut interior = self.travar();
        let Interior { estado, prontos, .. } = &mut *interior;
        let do_lote = estado.downloads.iter().filter(|download| novos.iter().any(|novo| e_o_mesmo(download, novo)));
        let (concluidos, pendentes): (Vec<_>, Vec<_>) = do_lote.partition(|download| esta_concluido(download));
        // O que está numa fila não veio de um lote.
        let parou_no_meio = pendentes.iter().any(|download| download.fila.is_none())
            || concluidos.iter().any(|download| prontos.contains(&download.id));
        if parou_no_meio {
            let inteiros = concluidos.into_iter().filter(|download| esta_inteiro(download));
            prontos.extend(inteiros.map(|download| download.id));
        }
    }

    /// Começar agora, fora de qualquer fila. Se o mesmo endereço já está na lista para a mesma
    /// pasta e não terminou, continua aquele.
    ///
    /// # Errors
    ///
    /// Os de `adicionar`.
    pub fn comecar(&self, novo: Novo) -> Result<u64, Erro> {
        self.alterar(|interior| {
            interior.conferir(&novo)?;
            let prontos = &interior.prontos;
            let mesmos = interior.estado.downloads.iter().filter(|download| {
                e_o_mesmo(download, &novo) && (!esta_concluido(download) || prontos.contains(&download.id))
            });
            // O que falta vem antes do que está pronto.
            let Some(download) = mesmos.min_by_key(|download| esta_concluido(download)) else {
                return Ok(interior.incluir(&self.dados, Novo { fila: None, ..novo }));
            };
            let id = download.id;
            if esta_concluido(download) {
                return Ok(id);
            }
            Ok(interior.continuar(id, Novo { fila: None, ..novo }))
        })
    }

    pub fn pausar(&self, id: u64) -> Result<(), Erro> {
        self.alterar(|interior| {
            let download = interior.download(id)?;
            if !matches!(download.situacao, Situacao::Concluido { .. }) {
                download.situacao = Situacao::Pausado;
            }
            Ok(())
        })
    }

    pub fn pausar_tudo(&self) -> Result<(), Erro> {
        self.alterar(|interior| {
            for download in &mut interior.estado.downloads {
                if download.situacao == Situacao::NaFila {
                    download.situacao = Situacao::Pausado;
                }
            }
            Ok(())
        })
    }

    /// Volta para a fila o que está pausado ou com erro. Quem espera uma falha passar tenta já.
    pub fn retomar(&self, id: u64) -> Result<(), Erro> {
        self.alterar(|interior| {
            interior.voltas.remove(&id);
            let download = interior.download(id)?;
            if matches!(download.situacao, Situacao::Pausado | Situacao::Erro { .. }) {
                download.situacao = Situacao::NaFila;
            }
            Ok(())
        })
    }

    /// Tira da lista. O arquivo concluído nunca é apagado.
    ///
    /// # Errors
    ///
    /// Download que não existe, ou disco: com a pasta fora do ar, o download continua na lista.
    pub fn remover(&self, id: u64, apagar_parcial: bool) -> Result<(), Erro> {
        self.alterar(|interior| {
            interior.download(id)?;
            match interior.ativos.get(&id) {
                // Os arquivos saem quando ele parar de escrever.
                Some(ativo) => {
                    ativo.controle.pausar();
                    interior.removidos.insert(id, apagar_parcial);
                }
                None => descartar(&diario_de(&self.dados, id), apagar_parcial)?,
            }
            interior.voltas.remove(&id);
            interior.estado.downloads.retain(|download| download.id != id);
            Ok(())
        })
    }

    pub fn iniciar_fila(&self, nome: &str) -> Result<(), Erro> {
        self.alterar(|interior| {
            interior.fila(nome)?.ligada = true;
            Ok(())
        })
    }

    /// Os que estão andando voltam para "na fila", com o progresso guardado.
    pub fn parar_fila(&self, nome: &str) -> Result<(), Erro> {
        self.alterar(|interior| {
            interior.fila(nome)?.ligada = false;
            Ok(())
        })
    }

    /// Cria a fila, ou troca a de mesmo nome.
    pub fn salvar_fila(&self, fila: Fila) -> Result<(), Erro> {
        if fila.nome.trim().is_empty() {
            return Err(recusado("a fila precisa de um nome"));
        }
        if fila.simultaneos == 0 {
            return Err(recusado("a fila precisa de pelo menos um download por vez"));
        }
        if fila.agenda.is_some_and(|agenda| agenda.parada == Some(agenda.inicio)) {
            return Err(recusado("o início e a parada da agenda são iguais"));
        }
        // Aceita, ela desligaria a fila e sumiria no passo seguinte.
        if fila.agenda.is_some_and(|agenda| agenda.acabou(Local::now().naive_local())) {
            return Err(recusado("esse horário já passou; escolha outro dia"));
        }
        self.alterar(|interior| {
            // Só agenda mudada volta a valer do começo: salvar o resto não desfaz o que a pessoa ligou à mão.
            if interior.fila(&fila.nome).is_ok_and(|atual| atual.agenda != fila.agenda) {
                interior.janelas.remove(&fila.nome);
            }
            match interior.fila(&fila.nome) {
                Ok(atual) => *atual = fila,
                Err(_) => interior.estado.filas.push(fila),
            }
            Ok(())
        })
    }

    /// Os downloads dela vão para a principal. Os de uma fila parada chegam pausados, para não
    /// começarem sozinhos.
    pub fn remover_fila(&self, nome: &str) -> Result<(), Erro> {
        if nome == FILA_PRINCIPAL {
            return Err(recusado("a fila principal não pode ser removida"));
        }
        self.alterar(|interior| {
            let ligada = interior.fila(nome)?.ligada;
            interior.estado.filas.retain(|fila| fila.nome != nome);
            interior.janelas.remove(nome);
            for download in &mut interior.estado.downloads {
                if download.fila.as_deref() == Some(nome) {
                    download.fila = Some(FILA_PRINCIPAL.to_owned());
                    if !ligada && download.situacao == Situacao::NaFila {
                        download.situacao = Situacao::Pausado;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn mudar_categorias(&self, categorias: Vec<Categoria>) -> Result<(), Erro> {
        for (posicao, categoria) in categorias.iter().enumerate() {
            if categoria.nome.trim().is_empty() || categorias[..posicao].iter().any(|uma| uma.nome == categoria.nome) {
                return Err(recusado("cada categoria precisa de um nome só dela"));
            }
            let sai = !categoria.pasta.is_absolute() && categoria.pasta.components().any(|c| c == Component::ParentDir);
            if categoria.pasta.as_os_str().is_empty() || sai {
                return Err(recusado("a pasta da categoria é um nome dentro da pasta padrão ou um caminho completo"));
            }
        }
        self.alterar(|interior| {
            interior.estado.categorias = categorias;
            Ok(())
        })
    }

    pub fn mudar_ajustes(&self, ajustes: Ajustes) -> Result<(), Erro> {
        if !CONEXOES.contains(&ajustes.conexoes) {
            return Err(recusado("use de 1 a 16 conexões"));
        }
        if ajustes.pasta_padrao.as_ref().is_some_and(|pasta| !pasta.is_absolute()) {
            return Err(recusado("a pasta padrão precisa do caminho completo"));
        }
        if ajustes.porta == 0 {
            return Err(recusado("a porta 0 não serve"));
        }
        self.alterar(|interior| {
            self.limite.mudar(ajustes.limite);
            interior.estado.ajustes = ajustes;
            Ok(())
        })
    }

    /// Muda o limite de velocidade só enquanto este serviço estiver aberto.
    pub fn limitar(&self, taxa: Option<NonZeroU64>) {
        self.limite.mudar(taxa);
    }

    /// `passo_em` com o relógio do computador.
    pub fn passo(&self) -> Result<(), Erro> {
        self.passo_em(Local::now().naive_local())
    }

    /// Recolhe quem terminou, obedece à agenda e começa o que couber.
    ///
    /// # Errors
    ///
    /// Disco, ao guardar o estado ou apagar o que foi removido. O próximo passo tenta de novo.
    pub fn passo_em(&self, agora: NaiveDateTime) -> Result<(), Erro> {
        let mut interior = self.travar();
        let recolhidos = interior.recolher(&self.dados);
        interior.agendar(agora);
        interior.frear();
        for id in interior.proximos() {
            self.lancar(&mut interior, id, true);
        }
        if interior.sujo {
            interior.gravar(&self.dados)?;
        }
        recolhidos
    }

    /// Cuida de um download só, sem filas nem agenda: é o `puxa baixar`. Quem o chamou espera na
    /// linha de comando, então a falha que não passou nas tentativas do download vira erro.
    ///
    /// # Errors
    ///
    /// Os de `passo_em`.
    pub fn passo_de(&self, id: u64) -> Result<(), Erro> {
        let mut interior = self.travar();
        let recolhidos = interior.recolher(&self.dados);
        let espera = !interior.ativos.contains_key(&id)
            && interior
                .estado
                .downloads
                .iter()
                .any(|download| download.id == id && download.situacao == Situacao::NaFila);
        if espera {
            self.lancar(&mut interior, id, false);
        }
        if interior.sujo {
            interior.gravar(&self.dados)?;
        }
        recolhidos
    }

    /// Para os downloads e guarda o progresso. O que estava andando volta a andar na próxima
    /// abertura. Depois disto o serviço não começa mais nada.
    ///
    /// # Errors
    ///
    /// Disco.
    pub async fn encerrar(&self) -> Result<(), Erro> {
        let ativos = {
            let mut interior = self.travar();
            interior.encerrando = true;
            std::mem::take(&mut interior.ativos)
        };
        ativos.values().for_each(|ativo| ativo.controle.pausar());
        let mut falha = Ok(());
        for (id, ativo) in ativos {
            let Ativo { controle, tarefa, insiste } = ativo;
            let resultado = tarefa.await;
            let anotado = self.travar().terminou(&self.dados, id, insiste, controle.foto(), resultado);
            falha = falha.and(anotado);
        }
        self.travar().gravar(&self.dados)?;
        falha
    }

    fn travar(&self) -> MutexGuard<'_, Interior> {
        travar(&self.interior)
    }

    fn alterar<T>(&self, mudanca: impl FnOnce(&mut Interior) -> Result<T, Erro>) -> Result<T, Erro> {
        let mut interior = self.travar();
        let feito = mudanca(&mut interior)?;
        interior.frear();
        interior.gravar(&self.dados)?;
        Ok(feito)
    }

    fn lancar(&self, interior: &mut Interior, id: u64, insiste: bool) {
        if interior.encerrando {
            return;
        }
        let Estado { downloads, ajustes, categorias, .. } = &mut interior.estado;
        let Some(download) = downloads.iter_mut().find(|download| download.id == id) else { return };
        let pasta = download.pasta.clone().or_else(|| ajustes.pasta_padrao.clone()).or_else(pasta_de_downloads);
        let (Ok(url), Some(pasta)) = (Url::parse(&download.url), pasta) else {
            download.situacao = Situacao::Erro { motivo: "defina a pasta padrão e confira o endereço".to_owned() };
            interior.sujo = true;
            return;
        };
        let pedido = Pedido {
            categorias: if download.pasta.is_none() { categorias.clone() } else { Vec::new() },
            conexoes: download.conexoes.unwrap_or(ajustes.conexoes),
            tamanho_esperado: download.tamanho_esperado,
            ca: download.ca.clone(),
            ..Pedido::novo(url, pasta, diario_de(&self.dados, id))
        };
        let controle = Arc::new(Controle::com_limite_global(Arc::clone(&self.limite)));
        let (do_download, trava, tempos) = (Arc::clone(&controle), Arc::clone(&self.trava), self.tempos.clone());
        let tarefa = tokio::spawn(async move {
            let _trava = trava;
            baixar(&pedido, &tempos, &do_download).await
        });
        interior.ativos.insert(id, Ativo { controle, tarefa, insiste });
    }
}

/// Sem `encerrar`, pelo menos ninguém continua baixando para um serviço que não existe mais.
impl Drop for Servico {
    fn drop(&mut self) {
        self.travar().ativos.values().for_each(|ativo| ativo.controle.pausar());
    }
}

impl Interior {
    fn download(&mut self, id: u64) -> Result<&mut Download, Erro> {
        let download = self.estado.downloads.iter_mut().find(|download| download.id == id);
        download.ok_or_else(|| Erro::Recusado(format!("não há download {id}")))
    }

    fn fila(&mut self, nome: &str) -> Result<&mut Fila, Erro> {
        let fila = self.estado.filas.iter_mut().find(|fila| fila.nome == nome);
        fila.ok_or_else(|| Erro::Recusado(format!("não há fila chamada {nome}")))
    }

    fn conferir(&mut self, novo: &Novo) -> Result<(), Erro> {
        if let Some(motivo) = endereco_recusado(&novo.url) {
            return Err(Erro::Endereco(motivo));
        }
        if [&novo.pasta, &novo.ca].into_iter().flatten().any(|caminho| !caminho.is_absolute()) {
            return Err(recusado("a pasta e o certificado precisam do caminho completo"));
        }
        match &novo.fila {
            Some(nome) => self.fila(nome).map(drop),
            None => Ok(()),
        }
    }

    fn incluir(&mut self, dados: &Path, novo: Novo) -> u64 {
        // Um `estado.json` perdido ou mais velho não pode dar a um download o diário de outro.
        let mut id = self.estado.proximo_id;
        while diario_de(dados, id).exists() {
            id += 1;
        }
        self.estado.proximo_id = id + 1;
        let Novo { url, pasta, fila, conexoes, tamanho_esperado, ca } = novo;
        self.estado.downloads.push(Download {
            id,
            url: url.into(),
            pasta,
            destino: None,
            nome: None,
            fila,
            situacao: Situacao::NaFila,
            falha: None,
            total: None,
            baixados: 0,
            trechos: Vec::new(),
            retoma: None,
            avisos: Vec::new(),
            conexoes,
            tamanho_esperado,
            ca,
        });
        id
    }

    /// O que parou com erro e este pedido repete.
    fn com_erro(&self, novo: &Novo) -> Option<u64> {
        let parado =
            |download: &&Download| matches!(download.situacao, Situacao::Erro { .. }) && e_o_mesmo(download, novo);
        self.estado.downloads.iter().find(parado).map(|download| download.id)
    }

    /// Volta a andar do ponto em que parou, com o que foi pedido agora.
    fn continuar(&mut self, id: u64, novo: Novo) -> u64 {
        self.voltas.remove(&id);
        if let Ok(download) = self.download(id) {
            download.situacao = Situacao::NaFila;
            download.fila = novo.fila;
            download.conexoes = novo.conexoes;
            download.tamanho_esperado = novo.tamanho_esperado;
            download.ca = novo.ca;
        }
        id
    }

    /// O diário sabe mais do que o `estado.json` de um processo que morreu. O que morreu ao
    /// finalizar termina aqui, sem rede.
    fn conferir_diarios(&mut self, dados: &Path) {
        for download in &mut self.estado.downloads {
            let caminho = diario_de(dados, download.id);
            // Diário que não abre fica como está: o próprio download dirá o motivo.
            let Ok(Some(diario)) = Diario::ler(&caminho) else { continue };
            if diario.url != download.url {
                continue;
            }
            if matches!(download.situacao, Situacao::Concluido { .. }) {
                self.a_apagar.push(caminho);
                self.sujo = true;
                continue;
            }
            download.nome = Some(numerado(&diario.nome, diario.numero));
            download.destino = Some(diario.pasta.clone());
            download.avisos.clone_from(&diario.avisos);
            match &diario.fase {
                Fase::BaixandoTrechos { total, trechos, .. } => {
                    download.total = Some(*total);
                    download.baixados = trechos.iter().map(|trecho| trecho.posicao - trecho.inicio).sum();
                    download.trechos.clone_from(trechos);
                    download.retoma = Some(true);
                }
                Fase::BaixandoFluxoUnico => {
                    download.baixados = 0;
                    download.trechos.clear();
                    download.retoma = Some(false);
                }
                Fase::Finalizando { nome_final, tamanho } => {
                    let no_ar = diario.conferir_pasta().is_ok();
                    let feito = no_ar.then(|| escritor::retomar_finalizacao(diario.clone(), nome_final, *tamanho));
                    let Some(Ok(Some(final_))) = feito else { continue };
                    concluir(download, final_, *tamanho);
                    self.prontos.push(download.id);
                    self.a_apagar.push(caminho);
                    self.sujo = true;
                }
            }
        }
        if self.estado.filas.iter().all(|fila| fila.nome != FILA_PRINCIPAL) {
            self.estado.filas.extend(Estado::default().filas);
        }
    }

    fn recolher(&mut self, dados: &Path) -> Result<(), Erro> {
        let terminados = self.ativos.iter().filter(|(_, ativo)| ativo.tarefa.is_finished());
        let terminados: Vec<u64> = terminados.map(|(id, _)| *id).collect();
        let mut falha = Ok(());
        for id in terminados {
            let Some(ativo) = self.ativos.get_mut(&id) else { continue };
            // Pode não estar pronto ainda para o `tokio`: fica para o próximo passo.
            let Some(resultado) = (&mut ativo.tarefa).now_or_never() else { continue };
            let (foto, insiste) = (ativo.controle.foto(), ativo.insiste);
            self.ativos.remove(&id);
            falha = falha.and(self.terminou(dados, id, insiste, foto, resultado));
        }
        falha
    }

    fn terminou(
        &mut self,
        dados: &Path,
        id: u64,
        insiste: bool,
        foto: Foto,
        resultado: Result<Result<Concluido, Erro>, JoinError>,
    ) -> Result<(), Erro> {
        if let Some(apagar_parcial) = self.removidos.remove(&id) {
            return Ok(descartar(&diario_de(dados, id), apagar_parcial)?);
        }
        self.sujo = true;
        let Ok(download) = self.download(id) else { return Ok(()) };
        anotar(download, foto);
        let baixados = download.baixados;
        let (motivo, passa) = match resultado {
            Ok(Ok(Concluido { caminho, tamanho, avisos })) => {
                concluir(download, caminho, tamanho);
                download.avisos = avisos;
                self.voltas.remove(&id);
                self.a_apagar.push(diario_de(dados, id));
                return Ok(());
            }
            // Quem pausou já deixou a situação certa.
            Ok(Err(Erro::Pausado)) => return Ok(()),
            Ok(Err(erro)) => (erro.to_string(), insiste && erro.passa_com_o_tempo()),
            Err(_) => ("defeito do Puxa: o download morreu".to_owned(), false),
        };
        let volta = passa && self.marcar_volta(id, baixados);
        let Ok(download) = self.download(id) else { return Ok(()) };
        if volta {
            download.falha = Some(motivo);
        } else if download.situacao == Situacao::NaFila {
            download.situacao = Situacao::Erro { motivo };
            download.falha = None;
        }
        Ok(())
    }

    /// Quando tentar de novo. `false` se já basta.
    fn marcar_volta(&mut self, id: u64, baixados: u64) -> bool {
        let nova = || Volta { tentativas: Tentativas::desde(0), quando: Instant::now() };
        let volta = self.voltas.entry(id).or_insert_with(nova);
        let Some(espera) = volta.tentativas.falhou(baixados, &self.entre_voltas) else {
            self.voltas.remove(&id);
            return false;
        };
        volta.quando = Instant::now() + espera;
        true
    }

    fn agendar(&mut self, agora: NaiveDateTime) {
        for fila in &mut self.estado.filas {
            let Some(agenda) = fila.agenda else { continue };
            if let Some(ligada) = agenda.decidir(self.janelas.get(&fila.nome).copied(), agora) {
                self.sujo |= fila.ligada != ligada;
                fila.ligada = ligada;
            }
            self.janelas.insert(fila.nome.clone(), agenda.janela(agora));
            if agenda.acabou(agora) {
                fila.agenda = None;
                self.sujo = true;
            }
        }
    }

    /// Quantos downloads cada fila ligada aceita ao mesmo tempo.
    fn vagas(&self) -> HashMap<&str, usize> {
        let ligadas = self.estado.filas.iter().filter(|fila| fila.ligada);
        ligadas.map(|fila| (fila.nome.as_str(), fila.simultaneos)).collect()
    }

    /// Pausa o que não pode mais andar: pausado, de fila parada ou além do limite dela.
    fn frear(&self) {
        let mut vagas = self.vagas();
        for download in &self.estado.downloads {
            let Some(ativo) = self.ativos.get(&download.id) else { continue };
            let cabe = download.situacao == Situacao::NaFila && ocupar(&mut vagas, download.fila.as_deref());
            if !cabe {
                ativo.controle.pausar();
            }
        }
    }

    /// Os que podem começar agora, na ordem da lista.
    fn proximos(&self) -> Vec<u64> {
        let mut vagas = self.vagas();
        // Quem está andando já ocupa a vaga, mesmo que ainda esteja parando.
        for download in &self.estado.downloads {
            if self.ativos.contains_key(&download.id) {
                ocupar(&mut vagas, download.fila.as_deref());
            }
        }
        let agora = Instant::now();
        // Quem espera uma falha passar não segura a vaga de quem pode andar.
        let parados = self.estado.downloads.iter().filter(|download| {
            download.situacao == Situacao::NaFila
                && !self.ativos.contains_key(&download.id)
                && self.voltas.get(&download.id).is_none_or(|volta| volta.quando <= agora)
        });
        let com_vaga = parados.filter(|download| ocupar(&mut vagas, download.fila.as_deref()));
        com_vaga.map(|download| download.id).collect()
    }

    fn gravar(&mut self, dados: &Path) -> io::Result<()> {
        self.sujo = true;
        gravar_estado(dados, &self.estado)?;
        self.sujo = false;
        self.a_apagar.drain(..).try_for_each(|diario| Diario::apagar(&diario))
    }
}

/// Toma uma vaga da fila, se ela tem. Sem fila, sempre tem.
fn ocupar(vagas: &mut HashMap<&str, usize>, fila: Option<&str>) -> bool {
    let Some(fila) = fila else { return true };
    let Some(sobram) = vagas.get_mut(fila).filter(|sobram| **sobram > 0) else { return false };
    *sobram -= 1;
    true
}

/// Antes de o servidor responder, a foto não tem nada: o que já se sabia continua.
fn anotar(download: &mut Download, foto: Foto) {
    if foto.nome.is_none() {
        return;
    }
    download.nome = foto.nome;
    download.destino = foto.pasta;
    download.total = foto.total;
    download.baixados = foto.baixados;
    download.trechos = foto.trechos;
    download.retoma = Some(foto.retoma);
    download.avisos = foto.avisos;
    // O servidor respondeu: o que quer que fosse, passou.
    download.falha = None;
}

fn concluir(download: &mut Download, caminho: PathBuf, tamanho: u64) {
    download.nome = caminho.file_name().map(|nome| nome.to_string_lossy().into_owned());
    download.destino = caminho.parent().map(Path::to_owned);
    download.total = Some(tamanho);
    download.baixados = tamanho;
    download.falha = None;
    download.situacao = Situacao::Concluido { caminho };
}

fn esta_concluido(download: &Download) -> bool {
    matches!(download.situacao, Situacao::Concluido { .. })
}

fn e_o_mesmo(download: &Download, novo: &Novo) -> bool {
    download.url == novo.url.as_str() && download.pasta == novo.pasta
}

/// Se o arquivo concluído ainda está onde ficou, com o tamanho que tinha.
fn esta_inteiro(download: &Download) -> bool {
    let Situacao::Concluido { caminho } = &download.situacao else { return false };
    fs::metadata(caminho).is_ok_and(|arquivo| arquivo.is_file() && Some(arquivo.len()) == download.total)
}

fn recusado(motivo: &str) -> Erro {
    Erro::Recusado(motivo.to_owned())
}

fn diario_de(dados: &Path, id: u64) -> PathBuf {
    dados.join(format!("diarios/{id}.json"))
}

fn pasta_de_downloads() -> Option<PathBuf> {
    Some(directories::UserDirs::new()?.download_dir()?.to_owned())
}

/// Sai o diário e, se pedido, o `.puxa` dele.
fn descartar(caminho: &Path, apagar_parcial: bool) -> io::Result<()> {
    match Diario::ler(caminho)? {
        Some(diario) if apagar_parcial => diario.descartar(),
        _ => Diario::apagar(caminho),
    }
}

/// Se outra instância segura a trava, o arquivo já existe e nada muda nele.
fn tomar_a_trava(dados: &Path) -> Result<File, Erro> {
    let arquivo = OpenOptions::new().write(true).create(true).truncate(false).open(dados.join("trava"))?;
    match arquivo.try_lock() {
        Ok(()) => Ok(arquivo),
        Err(TryLockError::WouldBlock) => Err(Erro::Ocupado),
        Err(TryLockError::Error(erro)) => Err(erro.into()),
    }
}

/// O `estado.json` ou, se ele não serve, o anterior. O que não dá para ler é guardado, não apagado.
fn carregar(dados: &Path) -> Result<Estado, Erro> {
    for nome in ["estado.json", "estado.json.bak"] {
        let caminho = dados.join(nome);
        let Some(texto) = se_existe(fs::read(&caminho))? else { continue };
        if let Some(estado) = entender(&texto)? {
            return Ok(estado);
        }
        guardar_corrompido(&caminho)?;
    }
    Ok(Estado::default())
}

fn entender(texto: &[u8]) -> Result<Option<Estado>, Erro> {
    #[derive(Deserialize)]
    struct Formato {
        versao: u32,
    }
    // Lido à parte: um formato novo pode não caber nos tipos de hoje, e regravá-lo perderia dados.
    if serde_json::from_slice::<Formato>(texto).is_ok_and(|formato| formato.versao > VERSAO) {
        return Err(recusado("o estado.json foi gravado por um Puxa mais novo; atualize o Puxa"));
    }
    Ok(serde_json::from_slice(texto).ok())
}

fn guardar_corrompido(caminho: &Path) -> io::Result<()> {
    let livre = |numero: u32| {
        let sufixo = if numero == 0 { String::new() } else { format!(".{numero}") };
        caminho.with_file_name(format!("estado.json.corrompido{sufixo}"))
    };
    let mut numero = 0;
    while livre(numero).try_exists()? {
        numero += 1;
    }
    fs::rename(caminho, livre(numero))
}

/// O novo entra de uma vez e o anterior fica em `.bak`.
fn gravar_estado(dados: &Path, estado: &Estado) -> io::Result<()> {
    let atual = dados.join("estado.json");
    let provisorio = dados.join("estado.json.tmp");
    let mut arquivo = File::create(&provisorio)?;
    arquivo.write_all(&serde_json::to_vec(estado)?)?;
    arquivo.sync_all()?;
    se_existe(fs::rename(&atual, dados.join("estado.json.bak")))?;
    fs::rename(provisorio, atual)
}
