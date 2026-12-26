//! A tela rodando sem janela, com listas montadas à mão.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

pub mod samples;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::UiBuilder;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fetchrush_app::bridge::{ApiStatus, Board, List, Listing, Request};
use fetchrush_app::pace::Pace;
use fetchrush_app::screens::Screen;
use fetchrush_engine::domain::state::{Download, Settings, State, Status, Theme, Warning};
use fetchrush_engine::{NaiveDate, Span};
use samples::download;

pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

pub struct Case {
    pub screen: Screen,
    pub board: Board,
    /// Tudo que a tela pediu desde a última leitura.
    pub requests: Vec<Request>,
}

pub type Window = Harness<'static, Case>;

/// Um download e o ritmo dele, se está andando.
pub type Item = (Download, Option<Pace>);

pub fn board(items: Vec<Item>, theme: Theme) -> Board {
    let paces: HashMap<u64, Pace> =
        items.iter().filter_map(|(download, pace)| Some((download.id, pace.clone()?))).collect();
    let downloads = items.into_iter().map(|(download, _)| download).collect();
    // Sem movimento, a imagem é a mesma a cada execução.
    let settings = Settings { theme, reduce_motion: true, ..Settings::default() };
    let state = State { downloads, settings, ..State::default() };
    let now = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap().and_hms_opt(21, 40, 0).unwrap();
    Board { list: List::Open(Arc::new(Listing { state, paces })), revision: 1, now, ..Board::default() }
}

pub fn open(board: Board, size: [f32; 2], scale: f32) -> Window {
    let case = Case { screen: Screen::default(), board, requests: Vec::new() };
    let mut window = Harness::builder().with_size(size).with_pixels_per_point(scale).build_ui_state(
        |ui, case: &mut Case| {
            // O egui_kittest deixa 8 px em volta. Aqui a tela ocupa a janela toda, como no aplicativo.
            let whole = ui.ctx().content_rect();
            let mut inside = ui.new_child(UiBuilder::new().max_rect(whole));
            inside.set_clip_rect(whole);
            let requests = case.screen.draw(&mut inside, &case.board);
            case.requests.extend(requests);
        },
        case,
    );
    window.run();
    window
}

pub fn listening() -> ApiStatus {
    ApiStatus::Listening { port: 4260, token: "0123456789abcdef".repeat(4) }
}

pub fn busy() -> ApiStatus {
    ApiStatus::Failed { port: 4260, reason: "outro programa já usa essa porta".to_owned() }
}

/// Troca a lista, como a ponte faz.
pub fn change(window: &mut Window, change: impl FnOnce(&mut Listing)) {
    let board = &mut window.state_mut().board;
    let List::Open(listing) = &board.list else { panic!("a lista não está aberta") };
    let mut new = Listing { state: listing.state.clone(), paces: listing.paces.clone() };
    change(&mut new);
    board.list = List::Open(Arc::new(new));
    board.revision += 1;
}

pub fn requests(window: &mut Window) -> Vec<Request> {
    std::mem::take(&mut window.state_mut().requests)
}

/// Nome acessível das linhas desenhadas e se cada uma está selecionada.
pub fn lines(window: &Window) -> Vec<(String, bool)> {
    let lines = window.query_all_by_role(Role::Row);
    let data = |line: egui_kittest::Node| {
        let node = line.accesskit_node();
        (node.label().unwrap_or_default(), node.is_selected() == Some(true))
    };
    lines.map(data).collect()
}

pub fn selected(window: &Window) -> Vec<String> {
    let chosen = lines(window).into_iter().filter(|(_, selected)| *selected);
    chosen.map(|(name, _)| name.split(',').next().unwrap_or_default().to_owned()).collect()
}

/// `parts` diz, de cada trecho, até onde ele chegou, de 0 a 1. Um limite repartido vira um trecho.
pub fn with_segments(mut download: Download, total: u64, limits: &[f64], parts: &[f64]) -> Download {
    let byte = |fraction: f64| (total as f64 * fraction) as u64;
    let ends = limits.iter().skip(1).copied().chain([1.0]);
    download.segments = limits
        .iter()
        .zip(ends)
        .zip(parts)
        .map(|((start, end), part)| {
            let (start, end) = (byte(*start), byte(end));
            Span { start, position: start + ((end - start) as f64 * part) as u64, end }
        })
        .collect();
    download.total = Some(total);
    download.downloaded = download.segments.iter().map(|span| span.position - span.start).sum();
    download.resumes = Some(true);
    download.destination = Some(PathBuf::from("Downloads/Programas"));
    download
}

const EIGHTHS: [f64; 8] = [0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875];

fn running(download: Download, speed: u64) -> Item {
    let unfinished = download.segments.iter().filter(|span| span.position < span.end).count().max(1) as u64;
    let rate = |span: &Span| (span.start, if span.position < span.end { speed / unfinished } else { 0 });
    let remaining = download.total.map(|total| Duration::from_secs((total - download.downloaded) / speed));
    let segments = download.segments.iter().map(rate).collect();
    (download, Some(Pace { speed, remaining, segments }))
}

fn completed(id: u64, name: &str, size: u64, folder: &str) -> Download {
    let path = PathBuf::from("Downloads").join(folder).join(name);
    let destination = path.parent().map(PathBuf::from);
    Download {
        total: Some(size),
        downloaded: size,
        destination,
        resumes: Some(true),
        ..download(id, name, Status::Completed { path })
    }
}

/// Uma lista comum, com todos os estados. A ordem é usada nos testes pelo nome.
pub fn session() -> Vec<Item> {
    let downloading = |id, name| download(id, name, Status::Downloading);
    // O trecho 9 nasceu da divisão do 3, e os 1 e 2 já acabaram.
    let mut split_segment = with_segments(
        downloading(1, "ubuntu-26.04-desktop-arm64.iso"),
        4 * GIB + 700 * MIB,
        &EIGHTHS,
        &[1.0, 1.0, 0.71, 0.83, 0.52, 0.66, 0.38, 0.74],
    );
    let end = split_segment.segments[2].end;
    split_segment.segments[2].end = end - 60 * MIB;
    split_segment.segments.push(Span { start: end - 60 * MIB, position: end - 38 * MIB, end });
    split_segment.downloaded += 22 * MIB;
    let blender = with_segments(
        downloading(2, "blender-5.0-linux-x64.tar.xz"),
        412 * MIB,
        &[0.0, 0.25, 0.5, 0.75],
        &[0.31, 0.44, 0.12, 0.28],
    );
    let without_size = Download {
        downloaded: 187 * MIB,
        resumes: Some(false),
        destination: Some(PathBuf::from("Downloads/Compactados")),
        segments: vec![Span { start: 0, position: 187 * MIB, end: u64::MAX }],
        ..downloading(3, "acervo-de-mapas-1970.zip")
    };
    let connecting = Download { name: None, ..download(4, "big-buck-bunny-1080p.mp4", Status::Connecting) };
    let paused = with_segments(
        download(6, "debian-13.2.0-amd64-netinst.iso", Status::Paused),
        784 * MIB,
        &EIGHTHS,
        &[0.62, 0.4, 0.55, 0.48, 0.7, 0.33, 0.51, 0.45],
    );
    let reason = "o servidor entregou menos do que anunciou: 314572800 de 524288000 bytes".to_owned();
    let with_error = Download {
        total: Some(500 * MIB),
        downloaded: 300 * MIB,
        segments: vec![Span { start: 0, position: 300 * MIB, end: 500 * MIB }],
        resumes: Some(false),
        destination: Some(PathBuf::from("Downloads/Documentos")),
        ..download(7, "atlas-ilustrado.pdf", Status::Error { reason })
    };
    let with_warning = Download {
        warnings: vec![Warning::SizeUnknown],
        resumes: Some(false),
        ..completed(8, "partituras-dominio-publico.tar.gz", 38 * MIB, "Compactados")
    };
    vec![
        running(split_segment, 48 * MIB),
        running(blender, 11 * MIB),
        running(without_size, 2 * MIB + 300_000),
        (connecting, None),
        (Download { name: None, ..download(5, "tears-of-steel-4k.webm", Status::Queued) }, None),
        (paused, None),
        (with_error, None),
        (with_warning, None),
        (completed(9, "inkscape-1.5.dmg", 143 * MIB, "Programas"), None),
        (completed(10, "sons-de-chuva-48khz.flac", 612 * MIB, "Música"), None),
        (completed(11, "Dados-v2.csv", 3 * MIB, "Documentos"), None),
        (completed(12, "dados-V2.csv", 3 * MIB, "Documentos"), None),
    ]
}

/// Um de cada estado, repetidos com nomes diferentes.
pub fn many(count: u64) -> Vec<Item> {
    let base = session();
    let item = |index: u64| {
        let (mut download, pace) = base[index as usize % base.len()].clone();
        // No produto, poucos andam ao mesmo tempo.
        let is_running = index < 12;
        if !is_running && matches!(download.status, Status::Downloading | Status::Connecting) {
            download.status = Status::Queued;
        }
        download.id = index + 1;
        download.name = Some(format!("gravacao-de-campo-{index:05}.flac"));
        (download, pace.filter(|_| is_running))
    };
    (0..count).map(item).collect()
}
