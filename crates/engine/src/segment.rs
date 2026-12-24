use std::ops::RangeInclusive;
use std::pin::pin;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::{Response, StatusCode, Url};
use tokio::sync::mpsc::Sender;
use tokio::time::{Instant, sleep, timeout};

use crate::domain::segments::{Map, Owner};
use crate::domain::state::{Attempts, Error};
use crate::domain::validator::{Validator, Verdict};
use crate::limit::CHECK;
use crate::lock;
use crate::probe::{Failure, Network, headers, range_headers};
use crate::writer::Block;

/// De onde todas as conexões de um download pedem, e o arquivo que esperam encontrar lá.
pub(crate) struct Target {
    pub url: Url,
    pub validator: Validator,
    pub total: u64,
    pub name: String,
}

/// O `hyper` começa lendo 8 KiB da rede e, enquanto enche, dobra até uns 400 KiB.
const BLOCK: RangeInclusive<usize> = 8 * 1024..=408 * 1024;

/// Entre largar uma resposta e pedir o próximo trecho. Quem fecha o socket é outra tarefa do `hyper`,
/// e sem a pausa o servidor pode ver o pedido novo antes do fechamento e recusar a conexão.
// ponytail: o `reqwest` não avisa quando o socket fecha. Se o processo ficar mais que isto sem vez,
// a conexão a mais ainda aparece. A saída é abrir as conexões com `hyper::client::conn`.
const CLOSE: Duration = Duration::from_millis(50);

/// O trabalho de uma conexão: baixa trechos até não sobrar nenhum que valha a pena.
pub(crate) async fn work(
    network: &Network,
    target: &Target,
    map: &Mutex<Map>,
    blocks: &Sender<Block>,
) -> Result<(), Failure> {
    let mut pause = Duration::ZERO;
    loop {
        let next = lock(map).assign();
        let Some(index) = next else { return Ok(()) };
        sleep(pause).await;
        if !retry(network, target, map, index, blocks).await? {
            return Ok(());
        }
        pause = CLOSE;
    }
}

/// Repete o pedido do trecho a partir do que já veio, enquanto a falha for passageira. Devolve
/// `false` se esta conexão deve sair, porque o trecho ficou para as outras.
async fn retry(
    network: &Network,
    target: &Target,
    map: &Mutex<Map>,
    index: usize,
    blocks: &Sender<Block>,
) -> Result<bool, Failure> {
    // O fim muda se outra conexão dividir o trecho: vale o do mapa a cada pedido.
    let missing = || lock(map).missing(index);
    let mut attempts = Attempts::since(missing().map_or(0, |(position, _)| position));
    while let Some((position, end)) = missing() {
        let result = match ask(network, target, position, end).await {
            Ok(response) => {
                lock(map).mark(index, Owner::Receiving);
                let result = receive(network, response, map, index, blocks).await;
                lock(map).mark(index, Owner::Requesting);
                result
            }
            Err(failure) => Err(failure),
        };
        let (error, requested) = match result {
            Ok(()) => (Error::Interrupted, None),
            Err(Failure::Transient(error, requested)) => (error, requested),
            Err(failure) => return Err(failure),
        };
        let Some((position, _)) = missing() else { break };
        let delay = attempts.failed(position, &network.timings);
        let too_many_connections = matches!(error, Error::Http(429 | 503));
        if (too_many_connections || delay.is_none()) && lock(map).give_up(index) {
            return Ok(false);
        }
        let Some(delay) = delay else {
            let received = lock(map).downloaded();
            return Err(Failure::Permanent(match error {
                Error::Interrupted => Error::ShortDelivery { received, announced: target.total },
                error => error,
            }));
        };
        if !wait_for(map, index, requested.unwrap_or(delay)).await {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Espera para tentar de novo. Enquanto isso uma conexão livre pode assumir o trecho: aí devolve
/// `false` sem esperar o resto.
async fn wait_for(map: &Mutex<Map>, index: usize, delay: Duration) -> bool {
    let end = Instant::now() + delay;
    lock(map).mark(index, Owner::Waiting);
    loop {
        sleep(end.duration_since(Instant::now()).min(CHECK)).await;
        let mut map = lock(map);
        if map.missing(index).is_none() {
            return false;
        }
        if Instant::now() >= end {
            map.mark(index, Owner::Requesting);
            return true;
        }
    }
}

/// Pede `[position, end)` e só devolve a resposta se ela for mesmo esse pedaço deste arquivo.
async fn ask(network: &Network, target: &Target, position: u64, end: u64) -> Result<Response, Failure> {
    let request = range_headers(position, end, Some(&target.validator))?;
    let response = network.ask(&network.direct, &target.url, request).await?;
    if response.status().is_success() {
        // Antes de comparar versões: uma página de login não quer dizer que o arquivo mudou.
        headers(&response).check_content(&target.name)?;
    }
    match response.status() {
        StatusCode::PARTIAL_CONTENT => match target.validator.judge(&headers(&response), position, target.total) {
            Verdict::Accepted => Ok(response),
            Verdict::Changed => Err(Failure::Changed),
            Verdict::Refused => Err(Failure::Permanent(Error::WrongRange)),
        },
        // 200 é o `If-Range` dizendo que o arquivo é outro; 416, que ele encolheu.
        StatusCode::OK | StatusCode::RANGE_NOT_SATISFIABLE => Err(Failure::Changed),
        _ => Err(network.refuse(&response)),
    }
}

/// Passa o corpo para o escritor até o trecho encher ou o corpo acabar. O relógio de silêncio
/// corre só enquanto espera a rede: limite de velocidade, disco lento e fila cheia não contam.
pub(crate) async fn receive(
    network: &Network,
    mut response: Response,
    map: &Mutex<Map>,
    index: usize,
    blocks: &Sender<Block>,
) -> Result<(), Failure> {
    let silence = network.timings.silence;
    let missing = || lock(map).missing(index);
    // Quanto vai chegar só se sabe depois de ler. O palpite é o maior bloco possível: reservar de
    // menos deixaria cada conexão passar do limite, e o que sobra é devolvido.
    let mut guess = *BLOCK.start();
    while let Some((position, end)) = missing() {
        let reserved = (end - position).min(guess as u64) as usize;
        let mut reservations = network.reserve(reserved).await;
        let arrived = {
            let mut chunk = pin!(response.chunk());
            match timeout(silence / 6, &mut chunk).await {
                Err(_) => {
                    // Rede que some não avisa: a lista deixa de dizer "baixando" antes de o prazo acabar.
                    lock(map).mark(index, Owner::Silent);
                    let late = timeout(silence * 5 / 6, chunk).await;
                    lock(map).mark(index, Owner::Receiving);
                    late
                }
                arrived => arrived,
            }
        };
        let size = if let Ok(Ok(Some(data))) = &arrived { data.len() } else { 0 };
        reservations.iter_mut().for_each(|reservation| reservation.received = size);
        drop(reservations);
        guess = (2 * size).clamp(*BLOCK.start(), *BLOCK.end());
        let mut data = match arrived {
            Err(_) => return Err(Failure::Transient(Error::Silence(silence), None)),
            Ok(Err(_)) => return Err(Failure::Transient(Error::Interrupted, None)),
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(data))) => data,
        };
        let (position, fitting) = lock(map).receive(index, data.len());
        data.truncate(fitting);
        let block = Block { index, position, data };
        // A fila só fecha antes da hora se o escritor parou, e o erro dele é o que vale.
        blocks.send(block).await.map_err(|_| Failure::Permanent(Error::Internal("o escritor parou")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use fetchrush_faults::{Mode, Server, generate};
    use reqwest::header::HeaderMap;

    use super::*;
    use crate::domain::state::Timings;

    #[tokio::test]
    async fn holding_the_queue_does_not_count_as_server_silence() {
        let server = Server::in_range();
        let content = generate(1, 200_000);
        // O servidor entrega devagar, para sempre haver leitura depois de cada espera.
        server.publish("/", Mode { content: content.clone(), rate: Some(400_000), ..Mode::default() });
        let silence = Duration::from_millis(250);
        let network = Network::new(&Timings { silence, ..Timings::default() }, None).unwrap();
        let url = Url::parse(&server.url("/")).unwrap();
        let response = network.ask(&network.direct, &url, HeaderMap::new()).await.unwrap();
        let map = Mutex::new(Map::single_stream(Some(200_000)));
        let (blocks, mut queue) = tokio::sync::mpsc::channel(1);

        let slow = async {
            let mut received = Vec::new();
            for delay in [2 * silence, 2 * silence].into_iter().chain(std::iter::repeat(Duration::ZERO)) {
                let Some(Block { data, .. }) = queue.recv().await else {
                    break;
                };
                received.extend_from_slice(&data);
                sleep(delay).await;
            }
            received
        };
        let download = async { receive(&network, response, &map, 0, &blocks).await.map(|()| drop(blocks)) };
        let (result, received) = tokio::join!(download, slow);

        assert!(result.is_ok(), "{result:?}");
        assert!(received == content[..]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dropping_a_response_midway_does_not_become_an_extra_connection() {
        let server = Server::in_range();
        let total = 64 * 1024 * 1024;
        let mode = Mode { content: generate(1, total), delivers_extra: 1024 * 1024, ..Mode::default() };
        let route = server.publish("/", mode);
        let network = Network::new(&Timings::default(), None).unwrap();
        let url = Url::parse(&server.url("/")).unwrap();
        let validator = Validator::Etag("\"v1\"".into());
        let target = Target { url, validator, total: total as u64, name: "x".into() };
        let map = Mutex::new(Map::in_segments(target.total, 64).unwrap());
        let (blocks, mut queue) = tokio::sync::mpsc::channel(1);

        let one_connection = async { work(&network, &target, &map, &blocks).await.map(|()| drop(blocks)) };
        let (result, ()) = tokio::join!(one_connection, async { while queue.recv().await.is_some() {} });

        assert!(result.is_ok(), "{result:?}");
        assert_eq!((route.requests(), route.peak()), (64, 1));
    }
}
