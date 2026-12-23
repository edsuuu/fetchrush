use std::ops::RangeInclusive;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::{Response, StatusCode, Url};
use tokio::sync::mpsc::Sender;
use tokio::time::{Instant, sleep, timeout};

use crate::dominio::estado::{Erro, Tentativas};
use crate::dominio::trechos::{Dono, Mapa};
use crate::dominio::validador::{Validador, Veredito};
use crate::escritor::Bloco;
use crate::limite::CONFERIR;
use crate::sonda::{Falha, Rede, cabecalhos, intervalo};
use crate::travar;

/// De onde todas as conexões de um download pedem, e o arquivo que esperam encontrar lá.
pub(crate) struct Alvo {
    pub url: Url,
    pub validador: Validador,
    pub total: u64,
    pub nome: String,
}

/// O `hyper` começa lendo 8 KiB da rede e, enquanto enche, dobra até uns 400 KiB.
const BLOCO: RangeInclusive<usize> = 8 * 1024..=408 * 1024;

/// Entre largar uma resposta e pedir o próximo trecho. Quem fecha o socket é outra tarefa do `hyper`,
/// e sem a pausa o servidor pode ver o pedido novo antes do fechamento e recusar a conexão.
// ponytail: o `reqwest` não avisa quando o socket fecha. Se o processo ficar mais que isto sem vez,
// a conexão a mais ainda aparece. A saída é abrir as conexões com `hyper::client::conn`.
const FECHAR: Duration = Duration::from_millis(50);

/// O trabalho de uma conexão: baixa trechos até não sobrar nenhum que valha a pena.
pub(crate) async fn trabalhar(
    rede: &Rede,
    alvo: &Alvo,
    mapa: &Mutex<Mapa>,
    blocos: &Sender<Bloco>,
) -> Result<(), Falha> {
    let mut pausa = Duration::ZERO;
    loop {
        let proximo = travar(mapa).proximo();
        let Some(indice) = proximo else { return Ok(()) };
        sleep(pausa).await;
        if !insistir(rede, alvo, mapa, indice, blocos).await? {
            return Ok(());
        }
        pausa = FECHAR;
    }
}

/// Repete o pedido do trecho a partir do que já veio, enquanto a falha for passageira. Devolve
/// `false` se esta conexão deve sair, porque o trecho ficou para as outras.
async fn insistir(
    rede: &Rede,
    alvo: &Alvo,
    mapa: &Mutex<Mapa>,
    indice: usize,
    blocos: &Sender<Bloco>,
) -> Result<bool, Falha> {
    // O fim muda se outra conexão dividir o trecho: vale o do mapa a cada pedido.
    let falta = || travar(mapa).falta(indice);
    let mut tentativas = Tentativas::desde(falta().map_or(0, |(posicao, _)| posicao));
    while let Some((posicao, fim)) = falta() {
        let resultado = match pedir(rede, alvo, posicao, fim).await {
            Ok(resposta) => {
                travar(mapa).marcar(indice, Dono::Recebendo);
                let resultado = receber(rede, resposta, mapa, indice, blocos).await;
                travar(mapa).marcar(indice, Dono::Pedindo);
                resultado
            }
            Err(falha) => Err(falha),
        };
        let (erro, pedida) = match resultado {
            Ok(()) => (Erro::Interrompido, None),
            Err(Falha::Passageira(erro, pedida)) => (erro, pedida),
            Err(falha) => return Err(falha),
        };
        let Some((posicao, _)) = falta() else { break };
        let espera = tentativas.falhou(posicao, &rede.tempos);
        let conexao_demais = matches!(erro, Erro::Http(429 | 503));
        if (conexao_demais || espera.is_none()) && travar(mapa).desistir(indice) {
            return Ok(false);
        }
        let Some(espera) = espera else {
            let recebidos = travar(mapa).baixados();
            return Err(Falha::Definitiva(match erro {
                Erro::Interrompido => Erro::EntregouMenos { recebidos, anunciados: alvo.total },
                erro => erro,
            }));
        };
        if !esperar(mapa, indice, pedida.unwrap_or(espera)).await {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Espera para tentar de novo. Enquanto isso uma conexão livre pode assumir o trecho: aí devolve
/// `false` sem esperar o resto.
async fn esperar(mapa: &Mutex<Mapa>, indice: usize, espera: Duration) -> bool {
    let fim = Instant::now() + espera;
    travar(mapa).marcar(indice, Dono::Esperando);
    loop {
        sleep(fim.duration_since(Instant::now()).min(CONFERIR)).await;
        let mut mapa = travar(mapa);
        if mapa.falta(indice).is_none() {
            return false;
        }
        if Instant::now() >= fim {
            mapa.marcar(indice, Dono::Pedindo);
            return true;
        }
    }
}

/// Pede `[posicao, fim)` e só devolve a resposta se ela for mesmo esse pedaço deste arquivo.
async fn pedir(rede: &Rede, alvo: &Alvo, posicao: u64, fim: u64) -> Result<Response, Falha> {
    let pedido = intervalo(posicao, fim, Some(&alvo.validador))?;
    let resposta = rede.pedir(&rede.direto, &alvo.url, pedido).await?;
    if resposta.status().is_success() {
        // Antes de comparar versões: uma página de login não quer dizer que o arquivo mudou.
        cabecalhos(&resposta).conferir_conteudo(&alvo.nome)?;
    }
    match resposta.status() {
        StatusCode::PARTIAL_CONTENT => match alvo.validador.julgar(&cabecalhos(&resposta), posicao, alvo.total) {
            Veredito::Aceita => Ok(resposta),
            Veredito::Mudou => Err(Falha::Mudou),
            Veredito::Recusa => Err(Falha::Definitiva(Erro::IntervaloErrado)),
        },
        // 200 é o `If-Range` dizendo que o arquivo é outro; 416, que ele encolheu.
        StatusCode::OK | StatusCode::RANGE_NOT_SATISFIABLE => Err(Falha::Mudou),
        _ => Err(rede.recusar(&resposta)),
    }
}

/// Passa o corpo para o escritor até o trecho encher ou o corpo acabar. O relógio de silêncio
/// corre só enquanto espera a rede: limite de velocidade, disco lento e fila cheia não contam.
pub(crate) async fn receber(
    rede: &Rede,
    mut resposta: Response,
    mapa: &Mutex<Mapa>,
    indice: usize,
    blocos: &Sender<Bloco>,
) -> Result<(), Falha> {
    let silencio = rede.tempos.silencio;
    let falta = || travar(mapa).falta(indice);
    // Quanto vai chegar só se sabe depois de ler. O palpite é o maior bloco possível: reservar de
    // menos deixaria cada conexão passar do limite, e o que sobra é devolvido.
    let mut palpite = *BLOCO.start();
    while let Some((posicao, fim)) = falta() {
        let reservados = (fim - posicao).min(palpite as u64) as usize;
        let mut reservas = rede.reservar(reservados).await;
        let chegou = timeout(silencio, resposta.chunk()).await;
        let tamanho = if let Ok(Ok(Some(dados))) = &chegou { dados.len() } else { 0 };
        reservas.iter_mut().for_each(|reserva| reserva.recebidos = tamanho);
        drop(reservas);
        palpite = (2 * tamanho).clamp(*BLOCO.start(), *BLOCO.end());
        let mut dados = match chegou {
            Err(_) => return Err(Falha::Passageira(Erro::Silencio(silencio), None)),
            Ok(Err(_)) => return Err(Falha::Passageira(Erro::Interrompido, None)),
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(dados))) => dados,
        };
        let (posicao, cabem) = travar(mapa).receber(indice, dados.len());
        dados.truncate(cabem);
        let bloco = Bloco { indice, posicao, dados };
        // A fila só fecha antes da hora se o escritor parou, e o erro dele é o que vale.
        blocos.send(bloco).await.map_err(|_| Falha::Definitiva(Erro::Interno("o escritor parou")))?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use puxa_falhas::{Modo, Servidor, gerar};
    use reqwest::header::HeaderMap;

    use super::*;
    use crate::dominio::estado::Tempos;

    #[tokio::test]
    async fn segurar_a_fila_nao_conta_como_silencio_do_servidor() {
        let servidor = Servidor::na_faixa();
        let conteudo = gerar(1, 200_000);
        // O servidor entrega devagar, para sempre haver leitura depois de cada espera.
        servidor.publicar("/", Modo { conteudo: conteudo.clone(), taxa: Some(400_000), ..Modo::default() });
        let silencio = Duration::from_millis(250);
        let rede = Rede::nova(&Tempos { silencio, ..Tempos::default() }, None).unwrap();
        let url = Url::parse(&servidor.url("/")).unwrap();
        let resposta = rede.pedir(&rede.direto, &url, HeaderMap::new()).await.unwrap();
        let mapa = Mutex::new(Mapa::fluxo_unico(Some(200_000)));
        let (blocos, mut fila) = tokio::sync::mpsc::channel(1);

        let lento = async {
            let mut lido = Vec::new();
            for espera in [2 * silencio, 2 * silencio].into_iter().chain(std::iter::repeat(Duration::ZERO)) {
                let Some(Bloco { dados, .. }) = fila.recv().await else {
                    break;
                };
                lido.extend_from_slice(&dados);
                sleep(espera).await;
            }
            lido
        };
        let baixar = async { receber(&rede, resposta, &mapa, 0, &blocos).await.map(|()| drop(blocos)) };
        let (resultado, lido) = tokio::join!(baixar, lento);

        assert!(resultado.is_ok(), "{resultado:?}");
        assert!(lido == conteudo[..]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn largar_uma_resposta_no_meio_nao_vira_uma_conexao_a_mais() {
        let servidor = Servidor::na_faixa();
        let total = 64 * 1024 * 1024;
        let modo = Modo { conteudo: gerar(1, total), entrega_a_mais: 1024 * 1024, ..Modo::default() };
        let rota = servidor.publicar("/", modo);
        let rede = Rede::nova(&Tempos::default(), None).unwrap();
        let url = Url::parse(&servidor.url("/")).unwrap();
        let validador = Validador::Etag("\"v1\"".into());
        let alvo = Alvo { url, validador, total: total as u64, nome: "x".into() };
        let mapa = Mutex::new(Mapa::em_trechos(alvo.total, 64).unwrap());
        let (blocos, mut fila) = tokio::sync::mpsc::channel(1);

        let uma_conexao = async { trabalhar(&rede, &alvo, &mapa, &blocos).await.map(|()| drop(blocos)) };
        let (resultado, ()) = tokio::join!(uma_conexao, async { while fila.recv().await.is_some() {} });

        assert!(resultado.is_ok(), "{resultado:?}");
        assert_eq!((rota.pedidos(), rota.pico()), (64, 1));
    }
}
