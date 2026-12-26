use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;

use crate::mode::{Body, Mode, Reply, Request};
use crate::{Record, Route, Routes, lock};

const MAX_HEADER: usize = 64 * 1024;
const BLOCK: usize = 16 * 1024;

pub(crate) async fn serve<F: AsyncRead + AsyncWrite>(stream: F, routes: &Routes) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let Some(request) = parse_request(&mut reader).await? else {
        return Ok(());
    };
    let route = lock(routes).get(&request.path).cloned();
    let Some(route) = route else {
        writer.write_all(header(&Reply::empty(404, None)).as_bytes()).await?;
        return writer.shutdown().await;
    };

    let mode = lock(&route.mode).clone();
    let (reply, slot) = route.receive(&request, &mode);
    if mode.refuses {
        return Ok(());
    }
    tokio::select! {
        result = send(&mut writer, &route, &mode, reply, slot) => result?,
        // O cliente saiu: sem isto a conexão pendurada ficaria contada como aberta para sempre.
        _ = reader.read_u8() => return Ok(()),
    }
    writer.shutdown().await
}

async fn parse_request(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Request>> {
    let mut received = Vec::new();
    while !received.ends_with(b"\r\n\r\n") {
        if received.len() > MAX_HEADER || reader.read_buf(&mut received).await? == 0 {
            return Ok(None);
        }
    }
    let text = String::from_utf8_lossy(&received);
    let mut lines = text.lines();
    let Some(target) = lines.next().and_then(|line| line.strip_prefix("GET ")?.split(' ').next()) else {
        return Ok(None);
    };
    let path = target.split('?').next().unwrap_or(target).to_owned();
    let mut request = Request { path, range: None, if_range: None, cookie: false };
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        let value = value.trim();
        if name.eq_ignore_ascii_case("range") {
            request.range = parse_range(value);
        }
        if name.eq_ignore_ascii_case("if-range") {
            request.if_range = Some(value.to_owned());
        }
        request.cookie |= name.eq_ignore_ascii_case("cookie");
    }
    Ok(Some(request))
}

fn parse_range(value: &str) -> Option<(u64, u64)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.parse().ok()?;
    let end = if end.is_empty() { u64::MAX } else { end.parse().ok()? };
    (start <= end).then_some((start, end))
}

/// Conta a resposta em andamento enquanto existir.
struct Slot(Arc<Route>);

impl Drop for Slot {
    fn drop(&mut self) {
        lock(&self.0.counters).simultaneous -= 1;
    }
}

impl Route {
    fn receive(self: &Arc<Self>, request: &Request, mode: &Mode) -> (Reply, Option<Slot>) {
        let mut counters = lock(&self.counters);
        let swap = mode.swap.as_ref().filter(|swap| counters.bytes >= swap.after);
        let refusal = mode.cap.filter(|(cap, _)| counters.simultaneous >= *cap).map(|(_, status)| status);
        let without_session = (mode.requires_cookie && !request.cookie).then_some(403);
        let reply = if let Some(status) = mode.status.or(refusal).or(without_session) {
            Reply::empty(status, mode.retry_after.map(|seconds| format!("Retry-After: {seconds}")))
        } else if mode.redirects.is_empty() {
            mode.respond(request, swap)
        } else {
            let destination = &mode.redirects[counters.requests.len() % mode.redirects.len()];
            Reply::empty(302, Some(format!("Location: {destination}")))
        };
        counters.requests.push(Record {
            status: reply.status,
            range: request.range,
            if_range: request.if_range.clone(),
            after_the_swap: swap.is_some(),
        });
        if refusal.is_some() {
            return (reply, None);
        }
        counters.simultaneous += 1;
        counters.peak = counters.peak.max(counters.simultaneous);
        (reply, Some(Slot(Arc::clone(self))))
    }

    /// Gasta uma falha do modo, se ainda houver.
    fn breaks(&self, mode: &Mode) -> bool {
        let mut counters = lock(&self.counters);
        let breaks = mode.failures.is_none_or(|limit| counters.failures < limit);
        counters.failures += u64::from(breaks);
        breaks
    }
}

fn header(reply: &Reply) -> String {
    let lines: String = reply.headers.iter().map(|line| format!("{line}\r\n")).collect();
    format!("HTTP/1.1 {} Fault\r\n{lines}Connection: close\r\n\r\n", reply.status)
}

async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    route: &Route,
    mode: &Mode,
    reply: Reply,
    mut slot: Option<Slot>,
) -> io::Result<()> {
    if mode.mute && route.breaks(mode) {
        return std::future::pending().await;
    }
    if reply.status == 206 {
        tokio::time::sleep(mode.delay).await;
    }
    let garbage = vec![0xEE; reply.garbage as usize];
    let body = [&reply.content[reply.start..reply.end], &garbage];
    let size = body.iter().map(|part| part.len()).sum::<usize>();
    let limit = mode.cut_at.or(mode.hang_at).map(|limit| limit as usize);
    let limit = limit.filter(|limit| *limit < size && route.breaks(mode));
    let held = mode.holds_from.map(|from| from.saturating_sub(reply.start as u64) as usize);
    let held = held.filter(|held| *held < limit.unwrap_or(size));
    let limit = held.or(limit);
    let chunked = mode.body == Body::Chunked && reply.status == 200;

    let began = Instant::now();
    // Blocos de até um décimo de segundo da taxa, para o ritmo ser contínuo.
    let block = mode.rate.map_or(BLOCK, |rate| (rate as usize / 10).clamp(1, BLOCK));
    let mut allowance = mode.allowance.clone();
    let mut sent = 0;
    let mut output = header(&reply).into_bytes();
    for piece in body.iter().flat_map(|part| part.chunks(block)) {
        let piece = &piece[..piece.len().min(limit.map_or(usize::MAX, |limit| limit - sent))];
        if piece.is_empty() {
            break;
        }
        if let Some(rate) = mode.rate.filter(|_| sent > 0) {
            tokio::time::sleep_until(began + Duration::from_secs_f64(sent as f64 / rate as f64)).await;
        }
        if let Some(allowance) = &mut allowance {
            // Só falha se o teste largou o outro lado, e aí não há mais o que segurar.
            let _ = allowance.wait_for(|allowed| *allowed >= (sent + piece.len()) as u64).await;
        }
        if chunked {
            output.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
        }
        output.extend_from_slice(piece);
        if chunked {
            output.extend_from_slice(b"\r\n");
        }
        sent += piece.len();
        // O cliente que recebe o último byte já pode abrir outra conexão, antes de esta tarefa
        // voltar do `write`. Soltar a vaga depois contaria duas onde há uma.
        if sent == size {
            slot = None;
        }
        writer.write_all(&output).await?;
        output.clear();
        lock(&route.counters).bytes += piece.len() as u64;
    }
    if limit.is_some() {
        writer.write_all(&output).await?;
        if held.is_some() || mode.cut_at.is_none() {
            return std::future::pending().await;
        }
        return Ok(());
    }
    drop(slot);
    if chunked {
        output.extend_from_slice(b"0\r\n\r\n");
    }
    writer.write_all(&output).await
}
