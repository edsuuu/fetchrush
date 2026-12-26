//! Confere pelo socket, sem cliente HTTP no meio, que cada modo falha do jeito prometido.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use fetchrush_faults::{Body, ContentRange, Mode, Server, Swap, generate};

static SERVER: LazyLock<Server> = LazyLock::new(Server::in_range);

struct Reply {
    status: u16,
    headers: String,
    body: Vec<u8>,
    closed: bool,
}

impl Reply {
    fn has(&self, line: &str) -> bool {
        self.headers.lines().any(|header| header == line)
    }
}

fn ask(path: &str, headers: &[&str]) -> Reply {
    let mut connection = TcpStream::connect(("127.0.0.1", SERVER.port())).unwrap();
    connection.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let extra_headers: String = headers.iter().map(|line| format!("{line}\r\n")).collect();
    write!(connection, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra_headers}\r\n").unwrap();

    let mut everything = Vec::new();
    let closed = match connection.read_to_end(&mut everything) {
        Ok(_) => true,
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => false,
        Err(error) => panic!("{error}"),
    };
    let end = everything.windows(4).position(|window| window == b"\r\n\r\n").unwrap_or(everything.len());
    let headers = String::from_utf8(everything[..end].to_vec()).unwrap();
    let status = headers.split(' ').nth(1).map_or(0, |status| status.parse().unwrap());
    Reply { status, headers, body: everything.get(end + 4..).unwrap_or_default().to_vec(), closed }
}

fn file(size: usize) -> Mode {
    Mode { content: generate(7, size), ..Mode::default() }
}

#[test]
fn delivers_the_requested_range() {
    let mode = file(1000);
    let route = SERVER.publish("/range", mode.clone());

    let segment = ask("/range", &["Range: bytes=100-199"]);
    let whole = ask("/range", &[]);

    assert_eq!(segment.status, 206);
    assert!(segment.has("Content-Range: bytes 100-199/1000") && segment.has("Content-Length: 100"));
    assert_eq!(segment.body, &mode.content[100..200]);
    assert_eq!((whole.status, whole.body.len()), (200, 1000));
    assert_eq!(route.ranges(), [(100, 199)]);
    assert_eq!((route.requests(), route.full_restarts()), (2, 0));
}

#[test]
fn zero_byte_file_refuses_ranges_with_416() {
    SERVER.publish("/zero", file(0));

    assert_eq!(ask("/zero", &["Range: bytes=0-0"]).status, 416);
    let whole = ask("/zero", &[]);
    assert!(whole.status == 200 && whole.has("Content-Length: 0"));
}

#[test]
fn cut_and_hang_stop_at_the_same_byte_but_only_the_cut_closes() {
    let truncated = SERVER.publish("/cut", Mode { cut_at: Some(300), failures: Some(1), ..file(1000) });
    SERVER.publish("/hang", Mode { hang_at: Some(300), ..file(1000) });
    SERVER.publish("/mute", Mode { mute: true, ..file(1000) });

    let cut_points = ask("/cut", &[]);
    let later = ask("/cut", &[]);
    let silent = ask("/hang", &[]);
    let muted = ask("/mute", &[]);

    assert!(cut_points.body.len() == 300 && cut_points.closed && cut_points.has("Content-Length: 1000"));
    assert_eq!(later.body.len(), 1000, "só a primeira resposta devia falhar");
    assert_eq!(truncated.full_restarts(), 1);
    assert!(silent.body.len() == 300 && !silent.closed);
    assert!(muted.status == 0 && !muted.closed);
}

#[test]
fn combines_ignoring_range_with_overstating() {
    SERVER.publish("/lies", Mode { ignore_range: true, overstates_by: 50, ..file(1000) });
    SERVER.publish("/lies-segment", Mode { overstates_by: 50, ..file(1000) });

    let whole = ask("/lies", &["Range: bytes=0-0"]);
    let segment = ask("/lies-segment", &["Range: bytes=900-1049"]);

    assert!(whole.status == 200 && whole.has("Content-Length: 1050") && whole.body.len() == 1000);
    assert!(segment.has("Content-Range: bytes 900-1049/1050") && segment.body.len() == 100);
}

#[test]
fn version_swap_after_the_agreed_bytes() {
    let swap = |content| Some(Swap { after: 100, content, etag: Some("\"v2\"".into()) });
    let new = generate(8, 1200);
    let honors = SERVER.publish("/swap", Mode { swap: swap(new.clone()), ..file(1000) });
    let ignores = Mode { honor_if_range: false, swap: swap(new.clone()), ..file(1000) };
    SERVER.publish("/swap-ignores", ignores);
    let request = ["Range: bytes=0-99", "If-Range: \"v1\""];

    let before = ask("/swap", &request);
    let later = ask("/swap", &request);
    ask("/swap-ignores", &request);
    let ignored = ask("/swap-ignores", &request);

    assert!(before.status == 206 && before.has("ETag: \"v1\""));
    assert!(later.status == 200 && later.has("ETag: \"v2\"") && later.body == new[..]);
    assert_eq!(honors.requests_after_the_swap(), 1);
    assert_eq!(honors.if_ranges(), vec![Some("\"v1\"".to_owned()); 2]);
    assert!(ignored.status == 206 && ignored.has("ETag: \"v2\"") && ignored.body == new[..100]);
}

#[test]
fn wrong_content_range_spares_the_probe() {
    let with = |content_range| Mode { content_range, ..file(1000) };
    SERVER.publish("/start", with(ContentRange::WrongStart));
    SERVER.publish("/total", with(ContentRange::WrongTotal));
    SERVER.publish("/asterisk", with(ContentRange::WithoutTotal));

    assert!(ask("/start", &["Range: bytes=0-0"]).has("Content-Range: bytes 0-0/1000"));
    assert!(ask("/start", &["Range: bytes=10-19"]).has("Content-Range: bytes 11-20/1000"));
    assert!(ask("/start", &["Range: bytes=990-999"]).has("Content-Range: bytes 991-999/1000"));
    assert!(ask("/total", &["Range: bytes=10-19"]).has("Content-Range: bytes 10-19/1001"));
    assert!(ask("/asterisk", &["Range: bytes=0-0"]).has("Content-Range: bytes 0-0/*"));
}

#[test]
fn delivers_garbage_past_the_segment() {
    let mode = file(1000);
    SERVER.publish("/extra", Mode { delivers_extra: 30, ..mode.clone() });

    let response = ask("/extra", &["Range: bytes=0-99"]);

    assert!(response.has("Content-Range: bytes 0-99/1000") && response.has("Content-Length: 130"));
    assert_eq!(response.body[..100], mode.content[..100]);
    assert_eq!(response.body[100..], [0xEE; 30]);
}

#[test]
fn body_without_size_ends_by_the_last_chunk_or_by_closing() {
    SERVER.publish("/chunked", Mode { body: Body::Chunked, ..file(1000) });
    SERVER.publish("/chunked-cut", Mode { body: Body::Chunked, cut_at: Some(300), ..file(1000) });
    SERVER.publish("/close", Mode { body: Body::UntilClose, ..file(1000) });

    let whole = ask("/chunked", &[]);
    let truncated = ask("/chunked-cut", &[]);
    let closed = ask("/close", &[]);

    assert!(whole.has("Transfer-Encoding: chunked") && whole.body.ends_with(b"0\r\n\r\n"));
    assert!(truncated.closed && !truncated.body.ends_with(b"0\r\n\r\n"));
    assert!(!closed.headers.contains("Content-Length") && closed.body.len() == 1000);
}

#[test]
fn redirector_alternates_the_destinations() {
    let destinations = vec!["/mirror-a".to_owned(), "/mirror-b".to_owned()];
    SERVER.publish("/mirrors", Mode { redirects: destinations, ..Mode::default() });

    let seen: Vec<bool> = (0..3).map(|_| ask("/mirrors", &[]).has("Location: /mirror-a")).collect();

    assert_eq!(seen, [true, false, true]);
}

#[test]
fn cap_refuses_the_extra_connection_and_the_rate_holds_the_sending() {
    let mode = Mode { cap: Some((1, 429)), retry_after: Some(20), rate: Some(200 * 1024), ..file(100 * 1024) };
    let route = SERVER.publish("/cap", mode);
    let start = Instant::now();

    let slow = std::thread::spawn(|| ask("/cap", &[]));
    while route.requests() == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let refused = ask("/cap", &[]);

    assert_eq!(slow.join().unwrap().body.len(), 100 * 1024);
    assert!(start.elapsed() >= Duration::from_millis(400));
    assert_eq!(refused.status, 429);
    assert!(refused.has("Retry-After: 20"));
    assert_eq!(route.peak(), 1, "a conexão recusada não conta como atendida");
}

#[test]
fn allowance_holds_each_response_until_the_test_raises_it() {
    let (allowed, allowance) = tokio::sync::watch::channel(0);
    SERVER.publish("/allowance", Mode { allowance: Some(allowance), ..file(1000) });

    let held = ask("/allowance", &[]);
    allowed.send_replace(500);
    let half = ask("/allowance", &["Range: bytes=500-999"]);
    allowed.send_replace(1000);
    let whole = ask("/allowance", &[]);

    assert_eq!(
        [&held, &half, &whole].map(|reply| (reply.body.len(), reply.closed)),
        [(0, false), (500, true), (1000, true)]
    );
}

#[test]
fn delay_holds_the_206_and_not_the_refusal() {
    let delay = Duration::from_millis(300);
    let route = SERVER.publish("/delay", Mode { delay, ..file(10) });
    let measure = || {
        let start = Instant::now();
        (ask("/delay", &["Range: bytes=0-4"]).status, start.elapsed() >= delay)
    };

    assert_eq!(measure(), (206, true));
    route.change(|mode| mode.status = Some(429));
    assert_eq!(measure(), (429, false));
}

#[test]
fn held_end_stays_out_of_every_response_until_the_mode_changes() {
    let route = SERVER.publish("/held", Mode { holds_from: Some(300), ..file(1000) });

    let [whole, before, across, after] =
        [vec![], vec!["Range: bytes=0-299"], vec!["Range: bytes=200-999"], vec!["Range: bytes=300-999"]]
            .map(|headers| ask("/held", &headers));
    route.change(|mode| mode.holds_from = None);
    let released = ask("/held", &["Range: bytes=300-999"]);

    let seen =
        [&whole, &before, &across, &after, &released].map(|reply| (reply.status, reply.body.len(), reply.closed));
    assert_eq!(seen, [(200, 300, false), (206, 300, true), (206, 100, false), (206, 0, false), (206, 700, true)]);
}

#[test]
fn mode_changes_while_the_server_runs() {
    let route = SERVER.publish("/changes", file(10));

    route.change(|mode| mode.status = Some(404));

    assert_eq!(ask("/changes", &[]).status, 404);
}

#[test]
fn generate_repeats_the_content_of_the_same_seed() {
    assert_eq!(generate(1, 1003), generate(1, 1003));
    assert_ne!(generate(1, 1003), generate(2, 1003));
    assert_eq!(fetchrush_faults::sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let _: Arc<[u8]> = generate(1, 0);
}

/// A sonda larga a conexão ao ler o cabeçalho e abre a próxima. Não são duas ao mesmo tempo, mas o
/// servidor contava assim quando dormia depois do último byte para manter a taxa.
#[test]
fn sequential_requests_do_not_count_as_simultaneous() {
    let in_sequence = |route: usize| {
        let path = format!("/sequence-{route}");
        let route = SERVER.publish(&path, Mode { rate: Some(1024 * 1024), ..file(1) });
        for _ in 0..200 {
            let mut connection = TcpStream::connect(("127.0.0.1", SERVER.port())).unwrap();
            write!(connection, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut response = BufReader::new(connection);
            let mut line = String::new();
            while line != "\r\n" {
                line.clear();
                response.read_line(&mut line).unwrap();
            }
        }
        route.peak()
    };

    let peaks: Vec<_> = std::thread::scope(|scope| {
        let sequences: Vec<_> = (0..16).map(|route| scope.spawn(move || in_sequence(route))).collect();
        sequences.into_iter().map(|sequence| sequence.join().unwrap()).collect()
    });

    assert_eq!(peaks, [1; 16]);
}

#[test]
fn page_instead_of_the_file_ignores_the_range() {
    SERVER.publish("/page.iso", Mode::page());

    let response = ask("/page.iso", &["Range: bytes=0-0"]);

    assert!(response.status == 200 && response.has("Content-Type: text/html; charset=utf-8"));
    assert!(response.body.starts_with(b"<!doctype html>"));
}

#[test]
fn requires_cookie_and_sends_encoding_nobody_asked_for() {
    let extra_headers = vec!["Content-Encoding: gzip".to_owned()];
    let route = SERVER.publish("/session", Mode { requires_cookie: true, extra_headers, ..file(1000) });

    let without = ask("/session", &["Accept-Encoding: identity"]);
    let with = ask("/session", &["Accept-Encoding: identity", "Cookie: sessao=1", "Range: bytes=0-9"]);

    assert!(without.status == 403 && without.body.is_empty());
    assert!(with.status == 206 && with.has("Content-Encoding: gzip") && with.body.len() == 10);
    assert_eq!((route.responses(403), route.responses(206)), (1, 1));
}
