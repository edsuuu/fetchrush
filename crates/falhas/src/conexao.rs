use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;

use crate::modo::{Corpo, Modo, Pedido, Resposta};
use crate::{Registro, Rota, Rotas, travar};

const TETO_DO_CABECALHO: usize = 64 * 1024;
const BLOCO: usize = 16 * 1024;

pub(crate) async fn atender<F: AsyncRead + AsyncWrite>(fluxo: F, rotas: &Rotas) -> io::Result<()> {
    let (mut leitura, mut escrita) = tokio::io::split(fluxo);
    let Some(pedido) = ler_pedido(&mut leitura).await? else {
        return Ok(());
    };
    let rota = travar(rotas).get(&pedido.caminho).cloned();
    let Some(rota) = rota else {
        escrita.write_all(cabecalho(&Resposta::vazia(404, None)).as_bytes()).await?;
        return escrita.shutdown().await;
    };

    let modo = travar(&rota.modo).clone();
    let (resposta, vaga) = rota.receber(&pedido, &modo);
    if modo.derruba {
        return Ok(());
    }
    tokio::select! {
        resultado = enviar(&mut escrita, &rota, &modo, resposta, vaga) => resultado?,
        // O cliente saiu: sem isto a conexão pendurada ficaria contada como aberta para sempre.
        _ = leitura.read_u8() => return Ok(()),
    }
    escrita.shutdown().await
}

async fn ler_pedido(leitura: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Pedido>> {
    let mut lido = Vec::new();
    while !lido.ends_with(b"\r\n\r\n") {
        if lido.len() > TETO_DO_CABECALHO || leitura.read_buf(&mut lido).await? == 0 {
            return Ok(None);
        }
    }
    let texto = String::from_utf8_lossy(&lido);
    let mut linhas = texto.lines();
    let Some(alvo) = linhas.next().and_then(|linha| linha.strip_prefix("GET ")?.split(' ').next()) else {
        return Ok(None);
    };
    let caminho = alvo.split('?').next().unwrap_or(alvo).to_owned();
    let mut pedido = Pedido { caminho, intervalo: None, if_range: None, cookie: false };
    for (nome, valor) in linhas.filter_map(|linha| linha.split_once(':')) {
        let valor = valor.trim();
        if nome.eq_ignore_ascii_case("range") {
            pedido.intervalo = ler_intervalo(valor);
        }
        if nome.eq_ignore_ascii_case("if-range") {
            pedido.if_range = Some(valor.to_owned());
        }
        pedido.cookie |= nome.eq_ignore_ascii_case("cookie");
    }
    Ok(Some(pedido))
}

fn ler_intervalo(valor: &str) -> Option<(u64, u64)> {
    let (inicio, fim) = valor.strip_prefix("bytes=")?.split_once('-')?;
    let inicio = inicio.parse().ok()?;
    let fim = if fim.is_empty() { u64::MAX } else { fim.parse().ok()? };
    (inicio <= fim).then_some((inicio, fim))
}

/// Conta a resposta em andamento enquanto existir.
struct Vaga(Arc<Rota>);

impl Drop for Vaga {
    fn drop(&mut self) {
        travar(&self.0.contagem).simultaneas -= 1;
    }
}

impl Rota {
    fn receber(self: &Arc<Self>, pedido: &Pedido, modo: &Modo) -> (Resposta, Option<Vaga>) {
        let mut contagem = travar(&self.contagem);
        let troca = modo.troca.as_ref().filter(|troca| contagem.bytes >= troca.depois_de);
        let recusa = modo.teto.filter(|(teto, _)| contagem.simultaneas >= *teto).map(|(_, status)| status);
        let sem_sessao = (modo.exige_cookie && !pedido.cookie).then_some(403);
        let resposta = if let Some(status) = modo.status.or(recusa).or(sem_sessao) {
            Resposta::vazia(status, modo.espere.map(|segundos| format!("Retry-After: {segundos}")))
        } else if modo.redireciona.is_empty() {
            modo.responder(pedido, troca)
        } else {
            let destino = &modo.redireciona[contagem.pedidos.len() % modo.redireciona.len()];
            Resposta::vazia(302, Some(format!("Location: {destino}")))
        };
        contagem.pedidos.push(Registro {
            status: resposta.status,
            intervalo: pedido.intervalo,
            if_range: pedido.if_range.clone(),
            depois_da_troca: troca.is_some(),
        });
        if recusa.is_some() {
            return (resposta, None);
        }
        contagem.simultaneas += 1;
        contagem.pico = contagem.pico.max(contagem.simultaneas);
        (resposta, Some(Vaga(Arc::clone(self))))
    }

    /// Gasta uma falha do modo, se ainda houver.
    fn estraga(&self, modo: &Modo) -> bool {
        let mut contagem = travar(&self.contagem);
        let estraga = modo.falhas.is_none_or(|limite| contagem.falhas < limite);
        contagem.falhas += u64::from(estraga);
        estraga
    }
}

fn cabecalho(resposta: &Resposta) -> String {
    let linhas: String = resposta.cabecalhos.iter().map(|linha| format!("{linha}\r\n")).collect();
    format!("HTTP/1.1 {} Falhas\r\n{linhas}Connection: close\r\n\r\n", resposta.status)
}

async fn enviar(
    escrita: &mut (impl AsyncWrite + Unpin),
    rota: &Rota,
    modo: &Modo,
    resposta: Resposta,
    mut vaga: Option<Vaga>,
) -> io::Result<()> {
    if modo.cala && rota.estraga(modo) {
        return std::future::pending().await;
    }
    if resposta.status == 206 {
        tokio::time::sleep(modo.atraso).await;
    }
    let lixo = vec![0xEE; resposta.lixo as usize];
    let corpo = [&resposta.conteudo[resposta.inicio..resposta.fim], &lixo];
    let tamanho = corpo.iter().map(|parte| parte.len()).sum::<usize>();
    let limite = modo.corta_em.or(modo.pendura_em).map(|limite| limite as usize);
    let limite = limite.filter(|limite| *limite < tamanho && rota.estraga(modo));
    let chunked = modo.corpo == Corpo::Chunked && resposta.status == 200;

    let comeco = Instant::now();
    // Blocos de até um décimo de segundo da taxa, para o ritmo ser contínuo.
    let bloco = modo.taxa.map_or(BLOCO, |taxa| (taxa as usize / 10).clamp(1, BLOCO));
    let mut enviados = 0;
    let mut saida = cabecalho(&resposta).into_bytes();
    for pedaco in corpo.iter().flat_map(|parte| parte.chunks(bloco)) {
        let pedaco = &pedaco[..pedaco.len().min(limite.map_or(usize::MAX, |limite| limite - enviados))];
        if pedaco.is_empty() {
            break;
        }
        if let Some(taxa) = modo.taxa.filter(|_| enviados > 0) {
            tokio::time::sleep_until(comeco + Duration::from_secs_f64(enviados as f64 / taxa as f64)).await;
        }
        if chunked {
            saida.extend_from_slice(format!("{:x}\r\n", pedaco.len()).as_bytes());
        }
        saida.extend_from_slice(pedaco);
        if chunked {
            saida.extend_from_slice(b"\r\n");
        }
        enviados += pedaco.len();
        // O cliente que recebe o último byte já pode abrir outra conexão, antes de esta tarefa
        // voltar do `write`. Soltar a vaga depois contaria duas onde há uma.
        if enviados == tamanho {
            vaga = None;
        }
        escrita.write_all(&saida).await?;
        saida.clear();
        travar(&rota.contagem).bytes += pedaco.len() as u64;
    }
    if limite.is_some() {
        escrita.write_all(&saida).await?;
        if modo.corta_em.is_none() {
            return std::future::pending().await;
        }
        return Ok(());
    }
    drop(vaga);
    if chunked {
        saida.extend_from_slice(b"0\r\n\r\n");
    }
    escrita.write_all(&saida).await
}
