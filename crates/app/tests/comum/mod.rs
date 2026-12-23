//! A tela rodando sem janela, com listas montadas à mão.
#![allow(dead_code, reason = "cada arquivo de teste compila a sua cópia e usa uma parte")]

pub mod exemplos;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use exemplos::download;
use puxa_app::ponte::{EstadoDaApi, Lista, Pedido, Quadro, Retrato};
use puxa_app::ritmo::Ritmo;
use puxa_app::telas::Tela;
use puxa_motor::Faixa;
use puxa_motor::dominio::estado::{Ajustes, Aviso, Download, Estado, Situacao, Tema};

pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

pub struct Caso {
    pub tela: Tela,
    pub quadro: Quadro,
    /// Tudo que a tela pediu desde a última leitura.
    pub pedidos: Vec<Pedido>,
}

pub type Janela = Harness<'static, Caso>;

/// Um download e o ritmo dele, se está andando.
pub type Item = (Download, Option<Ritmo>);

pub fn quadro(itens: Vec<Item>, tema: Tema) -> Quadro {
    let ritmos: HashMap<u64, Ritmo> =
        itens.iter().filter_map(|(download, ritmo)| Some((download.id, ritmo.clone()?))).collect();
    let downloads = itens.into_iter().map(|(download, _)| download).collect();
    // Sem movimento, a imagem é a mesma a cada execução.
    let ajustes = Ajustes { tema, reduzir_movimento: true, ..Ajustes::default() };
    let estado = Estado { downloads, ajustes, ..Estado::default() };
    Quadro { lista: Lista::Aberta(Arc::new(Retrato { estado, ritmos })), serie: 1, ..Quadro::default() }
}

pub fn abrir(quadro: Quadro, tamanho: [f32; 2], escala: f32) -> Janela {
    let caso = Caso { tela: Tela::default(), quadro, pedidos: Vec::new() };
    let mut janela = Harness::builder().with_size(tamanho).with_pixels_per_point(escala).build_ui_state(
        |ui, caso: &mut Caso| {
            let pedidos = caso.tela.desenhar(ui, &caso.quadro);
            caso.pedidos.extend(pedidos);
        },
        caso,
    );
    janela.run();
    janela
}

pub fn no_ar() -> EstadoDaApi {
    EstadoDaApi::NoAr { porta: 4260, token: "0123456789abcdef".repeat(4) }
}

pub fn ocupada() -> EstadoDaApi {
    EstadoDaApi::Falhou { porta: 4260, motivo: "outro programa já usa essa porta".to_owned() }
}

/// Troca a lista, como a ponte faz.
pub fn mudar(janela: &mut Janela, mudanca: impl FnOnce(&mut Retrato)) {
    let quadro = &mut janela.state_mut().quadro;
    let Lista::Aberta(retrato) = &quadro.lista else { panic!("a lista não está aberta") };
    let mut novo = Retrato { estado: retrato.estado.clone(), ritmos: retrato.ritmos.clone() };
    mudanca(&mut novo);
    quadro.lista = Lista::Aberta(Arc::new(novo));
    quadro.serie += 1;
}

pub fn pedidos(janela: &mut Janela) -> Vec<Pedido> {
    std::mem::take(&mut janela.state_mut().pedidos)
}

/// Nome acessível das linhas desenhadas e se cada uma está selecionada.
pub fn linhas(janela: &Janela) -> Vec<(String, bool)> {
    let linhas = janela.query_all_by_role(Role::Row);
    let dados = |linha: egui_kittest::Node| {
        let no = linha.accesskit_node();
        (no.label().unwrap_or_default(), no.is_selected() == Some(true))
    };
    linhas.map(dados).collect()
}

pub fn selecionadas(janela: &Janela) -> Vec<String> {
    let escolhidas = linhas(janela).into_iter().filter(|(_, selecionada)| *selecionada);
    escolhidas.map(|(nome, _)| nome.split(',').next().unwrap_or_default().to_owned()).collect()
}

/// `partes` diz, de cada trecho, até onde ele chegou, de 0 a 1. Um limite repartido vira um trecho.
pub fn com_trechos(mut download: Download, total: u64, limites: &[f64], partes: &[f64]) -> Download {
    let byte = |fracao: f64| (total as f64 * fracao) as u64;
    let fins = limites.iter().skip(1).copied().chain([1.0]);
    download.trechos = limites
        .iter()
        .zip(fins)
        .zip(partes)
        .map(|((inicio, fim), parte)| {
            let (inicio, fim) = (byte(*inicio), byte(fim));
            Faixa { inicio, posicao: inicio + ((fim - inicio) as f64 * parte) as u64, fim }
        })
        .collect();
    download.total = Some(total);
    download.baixados = download.trechos.iter().map(|faixa| faixa.posicao - faixa.inicio).sum();
    download.retoma = Some(true);
    download.destino = Some(PathBuf::from("Downloads/Programas"));
    download
}

const OITAVOS: [f64; 8] = [0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875];

fn andando(download: Download, velocidade: u64) -> Item {
    let abertos = download.trechos.iter().filter(|faixa| faixa.posicao < faixa.fim).count().max(1) as u64;
    let taxa = |faixa: &Faixa| (faixa.inicio, if faixa.posicao < faixa.fim { velocidade / abertos } else { 0 });
    let resta = download.total.map(|total| Duration::from_secs((total - download.baixados) / velocidade));
    let trechos = download.trechos.iter().map(taxa).collect();
    (download, Some(Ritmo { velocidade, resta, trechos }))
}

fn concluido(id: u64, nome: &str, tamanho: u64, pasta: &str) -> Download {
    let caminho = PathBuf::from("Downloads").join(pasta).join(nome);
    let destino = caminho.parent().map(PathBuf::from);
    Download {
        total: Some(tamanho),
        baixados: tamanho,
        destino,
        retoma: Some(true),
        ..download(id, nome, Situacao::Concluido { caminho })
    }
}

/// Uma lista comum, com todos os estados. A ordem é usada nos testes pelo nome.
pub fn sessao() -> Vec<Item> {
    let baixando = |id, nome| download(id, nome, Situacao::Baixando);
    // O trecho 9 nasceu da divisão do 3, e os 1 e 2 já acabaram.
    let mut dividido = com_trechos(
        baixando(1, "ubuntu-26.04-desktop-arm64.iso"),
        4 * GIB + 700 * MIB,
        &OITAVOS,
        &[1.0, 1.0, 0.71, 0.83, 0.52, 0.66, 0.38, 0.74],
    );
    let fim = dividido.trechos[2].fim;
    dividido.trechos[2].fim = fim - 60 * MIB;
    dividido.trechos.push(Faixa { inicio: fim - 60 * MIB, posicao: fim - 38 * MIB, fim });
    dividido.baixados += 22 * MIB;
    let blender = com_trechos(
        baixando(2, "blender-5.0-linux-x64.tar.xz"),
        412 * MIB,
        &[0.0, 0.25, 0.5, 0.75],
        &[0.31, 0.44, 0.12, 0.28],
    );
    let sem_tamanho = Download {
        baixados: 187 * MIB,
        retoma: Some(false),
        destino: Some(PathBuf::from("Downloads/Compactados")),
        trechos: vec![Faixa { inicio: 0, posicao: 187 * MIB, fim: u64::MAX }],
        ..baixando(3, "acervo-de-mapas-1970.zip")
    };
    let conectando = Download { nome: None, ..download(4, "big-buck-bunny-1080p.mp4", Situacao::Conectando) };
    let pausado = com_trechos(
        download(6, "debian-13.2.0-amd64-netinst.iso", Situacao::Pausado),
        784 * MIB,
        &OITAVOS,
        &[0.62, 0.4, 0.55, 0.48, 0.7, 0.33, 0.51, 0.45],
    );
    let motivo = "o servidor entregou menos do que anunciou: 314572800 de 524288000 bytes".to_owned();
    let com_erro = Download {
        total: Some(500 * MIB),
        baixados: 300 * MIB,
        trechos: vec![Faixa { inicio: 0, posicao: 300 * MIB, fim: 500 * MIB }],
        retoma: Some(false),
        destino: Some(PathBuf::from("Downloads/Documentos")),
        ..download(7, "atlas-ilustrado.pdf", Situacao::Erro { motivo })
    };
    let com_aviso = Download {
        avisos: vec![Aviso::TamanhoNaoInformado],
        retoma: Some(false),
        ..concluido(8, "partituras-dominio-publico.tar.gz", 38 * MIB, "Compactados")
    };
    vec![
        andando(dividido, 48 * MIB),
        andando(blender, 11 * MIB),
        andando(sem_tamanho, 2 * MIB + 300_000),
        (conectando, None),
        (Download { nome: None, ..download(5, "tears-of-steel-4k.webm", Situacao::NaFila) }, None),
        (pausado, None),
        (com_erro, None),
        (com_aviso, None),
        (concluido(9, "inkscape-1.5.dmg", 143 * MIB, "Programas"), None),
        (concluido(10, "sons-de-chuva-48khz.flac", 612 * MIB, "Música"), None),
        (concluido(11, "Dados-v2.csv", 3 * MIB, "Documentos"), None),
        (concluido(12, "dados-V2.csv", 3 * MIB, "Documentos"), None),
    ]
}

/// Um de cada estado, repetidos com nomes diferentes.
pub fn muitos(quantos: u64) -> Vec<Item> {
    let base = sessao();
    let item = |indice: u64| {
        let (mut download, ritmo) = base[indice as usize % base.len()].clone();
        // No produto, poucos andam ao mesmo tempo.
        let anda = indice < 12;
        if !anda && matches!(download.situacao, Situacao::Baixando | Situacao::Conectando) {
            download.situacao = Situacao::NaFila;
        }
        download.id = indice + 1;
        download.nome = Some(format!("gravacao-de-campo-{indice:05}.flac"));
        (download, ritmo.filter(|_| anda))
    };
    (0..quantos).map(item).collect()
}
