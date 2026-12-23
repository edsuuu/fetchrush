use std::sync::Mutex;

use reqwest::{Response, StatusCode, Url};
use tokio::sync::mpsc::Sender;
use tokio::time::{sleep, timeout};

use crate::dominio::estado::{Erro, Tentativas};
use crate::dominio::trechos::Mapa;
use crate::dominio::validador::{Validador, Veredito};
use crate::escritor::Bloco;
use crate::sonda::{Falha, Rede, cabecalhos, intervalo};
use crate::travar;

/// De onde todas as conexões de um download pedem, e o arquivo que esperam encontrar lá.
pub(crate) struct Alvo {
    pub url: Url,
    pub validador: Validador,
    pub total: u64,
}

/// O trabalho de uma conexão: baixa trechos parados até não sobrar nenhum.
pub(crate) async fn trabalhar(
    rede: &Rede,
    alvo: &Alvo,
    mapa: &Mutex<Mapa>,
    blocos: &Sender<Bloco>,
) -> Result<(), Falha> {
    loop {
        let proximo = travar(mapa).proximo();
        let Some(indice) = proximo else { return Ok(()) };
        insistir(rede, alvo, mapa, indice, blocos).await?;
    }
}

/// Repete o pedido do trecho a partir do que já veio, enquanto a falha for passageira.
async fn insistir(
    rede: &Rede,
    alvo: &Alvo,
    mapa: &Mutex<Mapa>,
    indice: usize,
    blocos: &Sender<Bloco>,
) -> Result<(), Falha> {
    let falta = || travar(mapa).falta(indice);
    let Some((mut posicao, mut fim)) = falta() else {
        return Ok(());
    };
    let mut tentativas = Tentativas::desde(posicao);
    loop {
        let (erro, pedida) = match pedir(rede, alvo, posicao, fim).await {
            Ok(resposta) => match receber(rede, resposta, mapa, indice, blocos).await {
                Ok(()) => (Erro::Interrompido, None),
                Err(Falha::Passageira(erro, pedida)) => (erro, pedida),
                Err(falha) => return Err(falha),
            },
            Err(Falha::Passageira(erro, pedida)) => (erro, pedida),
            Err(falha) => return Err(falha),
        };
        let Some(restante) = falta() else {
            return Ok(());
        };
        (posicao, fim) = restante;
        let Some(espera) = tentativas.falhou(posicao, &rede.tempos) else {
            let recebidos = travar(mapa).baixados();
            return Err(Falha::Definitiva(match erro {
                Erro::Interrompido => Erro::EntregouMenos {
                    recebidos,
                    anunciados: alvo.total,
                },
                erro => erro,
            }));
        };
        sleep(pedida.unwrap_or(espera)).await;
    }
}

/// Pede `[posicao, fim)` e só devolve a resposta se ela for mesmo esse pedaço deste arquivo.
async fn pedir(rede: &Rede, alvo: &Alvo, posicao: u64, fim: u64) -> Result<Response, Falha> {
    let pedido = intervalo(posicao, fim, Some(&alvo.validador))?;
    let resposta = rede.pedir(&rede.direto, &alvo.url, pedido).await?;
    match resposta.status() {
        StatusCode::PARTIAL_CONTENT => {
            match alvo
                .validador
                .julgar(&cabecalhos(&resposta), posicao, alvo.total)
            {
                Veredito::Aceita => Ok(resposta),
                Veredito::Mudou => Err(Falha::Mudou),
                Veredito::Recusa => Err(Falha::Definitiva(Erro::IntervaloErrado)),
            }
        }
        // 200 é o `If-Range` dizendo que o arquivo é outro; 416, que ele encolheu.
        StatusCode::OK | StatusCode::RANGE_NOT_SATISFIABLE => Err(Falha::Mudou),
        _ => Err(rede.recusar(&resposta)),
    }
}

/// Passa o corpo para o escritor até o trecho encher ou o corpo acabar. O relógio de silêncio
/// corre só enquanto espera a rede: disco lento e fila cheia não contam.
pub(crate) async fn receber(
    rede: &Rede,
    mut resposta: Response,
    mapa: &Mutex<Mapa>,
    indice: usize,
    blocos: &Sender<Bloco>,
) -> Result<(), Falha> {
    let silencio = rede.tempos.silencio;
    while travar(mapa).falta(indice).is_some() {
        let mut dados = match timeout(silencio, resposta.chunk()).await {
            Err(_) => return Err(Falha::Passageira(Erro::Silencio(silencio), None)),
            Ok(Err(_)) => return Err(Falha::Passageira(Erro::Interrompido, None)),
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(dados))) => dados,
        };
        let (posicao, cabem) = travar(mapa).receber(indice, dados.len());
        dados.truncate(cabem);
        let bloco = Bloco {
            indice,
            posicao,
            dados,
        };
        // A fila só fecha antes da hora se o escritor parou, e o erro dele é o que vale.
        blocos
            .send(bloco)
            .await
            .map_err(|_| Falha::Definitiva(Erro::Interno("o escritor parou")))?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use std::time::Duration;

    use puxa_falhas::{Modo, Servidor, gerar};
    use reqwest::header::HeaderMap;

    use super::*;
    use crate::dominio::estado::Tempos;

    #[tokio::test]
    async fn segurar_a_fila_nao_conta_como_silencio_do_servidor() {
        let servidor = Servidor::na_faixa();
        let conteudo = gerar(1, 200_000);
        // O servidor entrega devagar, para sempre haver leitura depois de cada espera.
        servidor.publicar(
            "/",
            Modo {
                conteudo: conteudo.clone(),
                taxa: Some(400_000),
                ..Modo::default()
            },
        );
        let silencio = Duration::from_millis(250);
        let rede = Rede::nova(&Tempos {
            silencio,
            ..Tempos::default()
        })
        .unwrap();
        let url = Url::parse(&servidor.url("/")).unwrap();
        let resposta = rede
            .pedir(&rede.direto, &url, HeaderMap::new())
            .await
            .unwrap();
        let mapa = Mutex::new(Mapa::fluxo_unico(Some(200_000)));
        let (blocos, mut fila) = tokio::sync::mpsc::channel(1);

        let lento = async {
            let mut lido = Vec::new();
            for espera in [2 * silencio, 2 * silencio]
                .into_iter()
                .chain(std::iter::repeat(Duration::ZERO))
            {
                let Some(Bloco { dados, .. }) = fila.recv().await else {
                    break;
                };
                lido.extend_from_slice(&dados);
                sleep(espera).await;
            }
            lido
        };
        let baixar = async {
            receber(&rede, resposta, &mapa, 0, &blocos)
                .await
                .map(|()| drop(blocos))
        };
        let (resultado, lido) = tokio::join!(baixar, lento);

        assert!(resultado.is_ok(), "{resultado:?}");
        assert!(lido == conteudo[..]);
    }
}
