//! Trinta sementes que misturam as falhas do servidor. Cada uma termina no arquivo inteiro, com o
//! SHA de uma das versões que o servidor teve, ou em erro limpo dentro do prazo.

mod comum;

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use comum::*;
use futures_util::stream::{self, StreamExt};
use puxa_falhas::{Corpo, Modo, Rota, Sorteio, Troca, gerar, sha256};
use puxa_motor::{Aviso, Controle, Erro, Pedido, Tempos};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tamanho {
    Informado,
    Chunked,
    AteFechar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Falha {
    Nenhuma,
    Corte,
    Pendura,
    Cala,
}

type Conteudo = Arc<[u8]>;

/// O que uma semente sorteou.
#[derive(Debug)]
struct Caso {
    semente: u64,
    bytes: usize,
    conexoes: usize,
    tamanho: Tamanho,
    falha: Falha,
    /// A falha estraga todas as respostas, e não só as primeiras.
    permanente: bool,
    depois_de: u64,
    vezes: u64,
    /// Bytes da versão nova e se o servidor honra `If-Range`.
    troca: Option<(usize, bool)>,
    espelhos: bool,
    taxa: Option<u64>,
    teto: Option<(usize, u16)>,
}

impl Caso {
    fn sortear(semente: u64) -> Self {
        let mut sorteio = Sorteio(semente);
        let mut ate = |teto: u64| sorteio.proximo() % teto;
        let bytes = 2 * MIB + ate(2 * MIB as u64) as usize;
        // A cada cinco sementes, o caso mais perigoso sem depender do sorteio: o arquivo muda sem
        // mudar de tamanho, e o servidor ignora `If-Range`. Só o validador denuncia.
        let perigoso = semente.is_multiple_of(5);
        let tamanho = match ate(10) {
            _ if perigoso => Tamanho::Informado,
            0..=2 | 5 => Tamanho::Chunked,
            3 | 4 => Tamanho::AteFechar,
            _ => Tamanho::Informado,
        };
        let mut falha = [Falha::Nenhuma, Falha::Corte, Falha::Pendura, Falha::Cala][ate(4) as usize];
        // Sem tamanho e sem chunked, a conexão fechada é o fim do arquivo: limite declarado em
        // `docs/objetivo.md`, e não falha que o Puxa possa notar.
        if tamanho == Tamanho::AteFechar && falha == Falha::Corte {
            falha = Falha::Nenhuma;
        }
        let sorteada = (ate(3) == 0).then(|| (bytes / 2 + ate(bytes as u64) as usize, ate(2) == 0));
        let troca = if perigoso { Some((bytes, false)) } else { sorteada };
        // Sem corte, tudo é pedido antes de o arquivo mudar, e a troca não testaria nada.
        if troca.is_some() && falha == Falha::Nenhuma && tamanho != Tamanho::AteFechar {
            falha = Falha::Corte;
        }
        let mut permanente = falha != Falha::Nenhuma && ate(3) == 0 && !perigoso;
        let taxa = (ate(3) == 0).then(|| (4 + ate(5)) * MIB as u64);
        let teto = (ate(3) == 0).then(|| (1 + ate(3) as usize, [429, 503][ate(2) as usize]));
        // Com poucas conexões, cada pendura custa um silêncio em fila: a semente levaria minutos.
        permanente &= !(falha == Falha::Pendura && teto.is_some());
        Self {
            semente,
            bytes,
            conexoes: 2 + ate(7) as usize,
            tamanho,
            falha,
            permanente,
            depois_de: (bytes / 4) as u64 + ate(bytes as u64 / 4),
            vezes: 1 + ate(3),
            troca,
            espelhos: ate(3) == 0,
            taxa,
            teto,
        }
    }

    /// Nenhum servidor assim entrega o arquivo: o certo é desistir com o motivo.
    fn sem_saida(&self) -> bool {
        let fluxo_unico = self.tamanho != Tamanho::Informado;
        self.permanente && (self.falha == Falha::Cala || (fluxo_unico && self.falha != Falha::Nenhuma))
    }

    fn tempos(&self) -> Tempos {
        // Onde o erro é certo, um silêncio curto só o adianta. Nos outros, folga para a máquina cheia.
        let silencio = if self.sem_saida() { 200 } else { 1000 };
        Tempos {
            silencio: Duration::from_millis(silencio),
            espera_minima: Duration::from_millis(20),
            espera_maxima: Duration::from_millis(500),
            ..tempos()
        }
    }

    /// Publica as rotas e devolve o endereço a pedir e o conteúdo de cada versão.
    fn publicar(&self) -> (String, Conteudo, Option<Conteudo>) {
        let origem = gerar(self.semente, self.bytes);
        let nova = self.troca.map(|(bytes, _)| gerar(1000 + self.semente, bytes));
        let corte = (128 * KIB + (self.depois_de as usize % (384 * KIB))) as u64;
        let publicar = |caminho: String, etag: &str| -> Arc<Rota> {
            let modo = Modo {
                conteudo: Arc::clone(&origem),
                etag: Some(format!("\"{etag}\"")),
                corpo: match self.tamanho {
                    Tamanho::Informado => Corpo::ComTamanho,
                    Tamanho::Chunked => Corpo::Chunked,
                    Tamanho::AteFechar => Corpo::AteFechar,
                },
                corta_em: (self.falha == Falha::Corte).then_some(corte),
                pendura_em: (self.falha == Falha::Pendura).then_some(corte),
                cala: self.falha == Falha::Cala,
                falhas: (!self.permanente).then_some(self.vezes),
                honra_if_range: self.troca.is_none_or(|(_, honra)| honra),
                troca: nova.as_ref().map(|conteudo| Troca {
                    depois_de: self.depois_de,
                    conteudo: Arc::clone(conteudo),
                    etag: Some(format!("\"{etag}-nova\"")),
                }),
                taxa: self.taxa,
                teto: self.teto,
                ..Modo::default()
            };
            SERVIDOR.publicar(&caminho, modo)
        };
        let raiz = format!("/caos/{}", self.semente);
        let caminho = format!("{raiz}/arquivo.bin");
        if self.espelhos {
            let destinos = ["a", "b"].map(|espelho| format!("{raiz}/{espelho}/arquivo.bin"));
            publicar(destinos[0].clone(), "a");
            publicar(destinos[1].clone(), "b");
            SERVIDOR.publicar(&caminho, Modo { redireciona: destinos.into(), ..Modo::default() });
        } else {
            publicar(caminho.clone(), "v1");
        }
        (caminho, origem, nova)
    }

    /// Roda a semente e diz se o que chegou foi a versão nova.
    async fn rodar(&self) -> bool {
        let cena = Cena::nova();
        let (caminho, origem, nova) = self.publicar();
        let pedido = Pedido { conexoes: self.conexoes, ..cena.pedido(&SERVIDOR.url(&caminho)) };

        let resultado = no_prazo(puxa_motor::baixar(&pedido, &self.tempos(), &Controle::default())).await;

        if self.sem_saida() {
            let erro = resultado.expect_err(&format!("devia desistir: {self:?}"));
            assert!(matches!(erro, Erro::Silencio(_) | Erro::Interrompido), "{erro:?} em {self:?}");
            assert!(cena.arquivos().iter().all(|nome| nome.ends_with(".puxa")), "{self:?}");
            return false;
        }
        let concluido = resultado.unwrap_or_else(|erro| panic!("{erro} em {self:?}"));
        assert_eq!(cena.arquivos(), ["arquivo.bin"], "{self:?}");
        let chegou = fs::read(&concluido.caminho).unwrap();
        let e_a_nova = nova.as_ref().is_some_and(|nova| sha256(&chegou) == sha256(nova));
        assert!(e_a_nova || sha256(&chegou) == sha256(&origem), "arquivo misturado ou incompleto: {self:?}");
        assert_eq!(concluido.tamanho, chegou.len() as u64, "{self:?}");

        let avisou = concluido.avisos.contains(&Aviso::ArquivoMudou);
        if self.troca.is_none() {
            assert!(!avisou, "juntou respostas de versões diferentes: {self:?}");
        } else if self.tamanho == Tamanho::Informado && !self.espelhos {
            assert_eq!(e_a_nova, avisou, "a versão entregue não bate com o aviso: {self:?}");
        }
        e_a_nova
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "lento, cerca de 13 s: a suíte rápida do projeto fica perto de 1 min sem ele"]
async fn trinta_sementes_terminam_em_arquivo_inteiro_ou_erro_limpo() {
    let casos: Vec<_> = (0..30).map(Caso::sortear).collect();
    // Sem isto, uma mudança no sorteio tiraria uma falha do teste sem ninguém notar.
    let com = |quais: fn(&Caso) -> bool| casos.iter().filter(|caso| quais(caso)).count();
    let cobertura = [
        ("corte", com(|caso| caso.falha == Falha::Corte)),
        ("conexão muda", com(|caso| matches!(caso.falha, Falha::Pendura | Falha::Cala))),
        ("troca de versão", com(|caso| caso.troca.is_some())),
        ("espelhos", com(|caso| caso.espelhos)),
        ("sem tamanho, chunked", com(|caso| caso.tamanho == Tamanho::Chunked)),
        ("sem tamanho, até fechar", com(|caso| caso.tamanho == Tamanho::AteFechar)),
        ("taxa", com(|caso| caso.taxa.is_some())),
        ("teto de conexões", com(|caso| caso.teto.is_some() && caso.tamanho == Tamanho::Informado)),
        ("sem saída", com(Caso::sem_saida)),
    ];
    assert!(cobertura.iter().all(|(_, vezes)| *vezes >= 4), "{cobertura:?}");

    let novas: Vec<bool> = stream::iter(&casos).map(Caso::rodar).buffer_unordered(12).collect().await;

    let novas = novas.into_iter().filter(|nova| *nova).count();
    assert!(novas >= 3, "só {novas} sementes chegaram à versão nova: a troca quase não foi exercida");
}
