//! O painel de um download: o arquivo inteiro como barra, e cada conexão enchendo o seu trecho.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
};
use puxa_motor::Faixa;
use puxa_motor::dominio::estado::{Download, Situacao};

use super::lista::{marca_do_estado, nome_mostrado, recebendo};
use crate::componentes::{self, Peso, botao, linha_de_texto, recado};
use crate::mapa::{self, Cortes, Lugar};
use crate::ponte::{Pedido, Retrato};
use crate::ritmo::Ritmo;
use crate::tema::{self, Tokens};
use crate::{formato, icones};

const ALTURA_DA_BARRA: f32 = 40.0;
const ALTURA_DA_CONEXAO: f32 = 20.0;

pub fn desenhar(
    ui: &mut Ui,
    tokens: &Tokens,
    cortes: &mut Cortes,
    retrato: &Retrato,
    download: &Download,
    pedidos: &mut Vec<Pedido>,
) {
    let ritmo = retrato.ritmos.get(&download.id);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            acoes(ui, tokens, download, pedidos);
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // Na grafia do disco: caixa alta faria dois arquivos diferentes parecerem o mesmo.
                linha_de_texto(ui, &nome_mostrado(download), tema::titulo(), tokens.texto);
            });
        });
    });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icone, cor) = marca_do_estado(download, tokens);
        let (area, _) = ui.allocate_exact_size(Vec2::new(16.0, 18.0), Sense::hover());
        componentes::desenhar_icone(ui, area.center(), icone, cor);
        let (estado, resto) = frase(retrato, download, ritmo);
        ui.label(RichText::new(estado).font(tema::enfase()).color(tokens.texto));
        linha_de_texto(ui, &resto, tema::corpo(), tokens.texto_2);
    });
    ui.add_space(8.0);
    let reduzir_movimento = retrato.estado.ajustes.reduzir_movimento;
    barra_do_arquivo(ui, tokens, cortes, download, ritmo, reduzir_movimento);
    ui.add_space(12.0);

    let sobra = ui.available_rect_before_wrap();
    let largura_dos_dados = (sobra.width() * 0.4).clamp(270.0, 460.0);
    let divisa = sobra.right() - largura_dos_dados;
    let esquerda = Rect::from_min_max(sobra.min, pos2(divisa - 24.0, sobra.bottom()));
    let direita = Rect::from_min_max(pos2(divisa, sobra.top()), sobra.max);
    // Filhos soltos: o que não couber é cortado, em vez de esticar o painel sobre a lista.
    let mut lado = |area: Rect| {
        let mut lado = ui.new_child(UiBuilder::new().max_rect(area));
        lado.set_clip_rect(area.intersect(ui.clip_rect()));
        lado
    };
    explicacao_e_conexoes(&mut lado(esquerda), tokens, download, ritmo);
    dados(&mut lado(direita), tokens, retrato, download);
}

/// O que a pessoa mais provavelmente quer fazer agora, e a pasta quando ela já existe.
fn acoes(ui: &mut Ui, tokens: &Tokens, download: &Download, pedidos: &mut Vec<Pedido>) {
    let id = download.id;
    let concluido = if let Situacao::Concluido { caminho } = &download.situacao { Some(caminho) } else { None };
    let voltar = match &download.situacao {
        Situacao::Erro { .. } => Some((icones::REPETIR, "Tentar de novo")),
        Situacao::Pausado => Some((icones::RETOMAR, "Retomar")),
        _ if download.falha_passageira().is_some() => Some((icones::REPETIR, "Tentar agora")),
        _ => None,
    };
    if voltar.is_some_and(|(icone, texto)| botao(ui, tokens, Peso::Principal, icone, texto).clicked()) {
        pedidos.push(Pedido::Retomar(vec![id]));
    }
    if let Some(pasta) = concluido.or(download.destino.as_ref()) {
        let peso = if concluido.is_some() { Peso::Principal } else { Peso::Comum };
        if botao(ui, tokens, peso, icones::ABRIR_PASTA, "Abrir pasta").clicked() {
            pedidos.push(Pedido::MostrarNaPasta(pasta.clone()));
        }
    }
}

/// O estado e o que ele quer dizer, em uma linha.
fn frase(retrato: &Retrato, download: &Download, ritmo: Option<&Ritmo>) -> (&'static str, String) {
    let baixados = formato::bytes(download.baixados);
    let andamento = match download.total {
        Some(total) => format!("{baixados} de {}", formato::bytes(total)),
        None if download.baixados > 0 => format!("{baixados} baixados"),
        None => String::new(),
    };
    match &download.situacao {
        Situacao::NaFila => {
            let fila = download.fila.as_deref().unwrap_or_default();
            let parada = retrato.estado.filas.iter().any(|uma| uma.nome == fila && !uma.ligada);
            let espera = if parada {
                format!("a fila {fila} está parada")
            } else if download.falha_passageira().is_some() {
                "espera para tentar de novo".to_owned()
            } else {
                "espera a vez".to_owned()
            };
            let partes = [andamento, espera].into_iter().filter(|parte| !parte.is_empty());
            ("Na fila", partes.collect::<Vec<_>>().join(", "))
        }
        Situacao::Conectando => ("Conectando", "perguntando ao servidor o nome e o tamanho".to_owned()),
        Situacao::Baixando => {
            let Some(ritmo) = ritmo else { return ("Baixando", andamento) };
            let mut partes = vec![andamento, formato::velocidade(ritmo.velocidade)];
            partes.extend(ritmo.resta.map(|resta| format!("faltam {}", formato::por_extenso(resta))));
            ("Baixando", partes.join(", "))
        }
        Situacao::Pausado => ("Pausado", andamento),
        Situacao::Erro { .. } if download.baixados > 0 => ("Erro", format!("{andamento} antes de parar")),
        Situacao::Erro { .. } => ("Erro", "nada foi baixado".to_owned()),
        Situacao::Concluido { .. } => ("Concluído", formato::bytes(download.baixados)),
    }
}

/// O arquivo inteiro, com o número de cada trecho em cima do ponto onde ele começa.
fn barra_do_arquivo(
    ui: &mut Ui,
    tokens: &Tokens,
    cortes: &mut Cortes,
    download: &Download,
    ritmo: Option<&Ritmo>,
    reduzir_movimento: bool,
) {
    let numerada = download.trechos.len() > 1 && !matches!(download.situacao, Situacao::Concluido { .. });
    let (area, resposta) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0 + ALTURA_DA_BARRA), Sense::hover());
    resposta.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, nome_da_barra(download)));
    if let Some(total) = download.total.filter(|total| *total > 0) {
        let fracao = download.baixados as f64 / total as f64;
        ui.ctx().accesskit_node_builder(resposta.id, |no| no.set_numeric_value((fracao * 100.0).floor()));
    }
    let barra = Rect::from_min_max(pos2(area.left(), area.top() + 16.0), area.max);
    let lugar = Lugar { area: barra, atras: tokens.fundo, corte: 3.0 };
    mapa::desenhar(ui, tokens, cortes, &lugar, download, recebendo(ritmo), reduzir_movimento);
    let Some(total) = download.total.filter(|total| numerada && *total > 0) else { return };
    let mut por_inicio: Vec<(usize, &Faixa)> = download.trechos.iter().enumerate().collect();
    por_inicio.sort_by_key(|(_, faixa)| faixa.inicio);
    let mut livre = area.left();
    for (indice, faixa) in por_inicio {
        let x = area.left() + area.width() * (faixa.inicio as f32 / total as f32);
        let cor = if recebendo(ritmo)(faixa) { tokens.texto } else { tokens.texto_2 };
        let numero = ui.painter().layout_no_wrap((indice + 1).to_string(), tema::numero(), cor);
        // Trecho estreito demais para o número fica sem ele: a lista embaixo tem todos.
        if x + 2.0 < livre || x + numero.size().x > area.right() {
            continue;
        }
        livre = x + numero.size().x + 6.0;
        ui.painter().galley(pos2(x + 1.0, area.top() - 1.0), numero, cor);
    }
}

fn nome_da_barra(download: &Download) -> String {
    let trechos = match download.trechos.len() {
        0 | 1 => "1 trecho".to_owned(),
        quantos => format!("{quantos} trechos"),
    };
    match download.total {
        _ if matches!(download.situacao, Situacao::Concluido { .. }) => "Arquivo inteiro".to_owned(),
        Some(total) => format!("{trechos}, {} baixado", formato::porcentagem(download.baixados, total)),
        None => format!("{} baixados, tamanho desconhecido", formato::bytes(download.baixados)),
    }
}

fn explicacao_e_conexoes(ui: &mut Ui, tokens: &Tokens, download: &Download, ritmo: Option<&Ritmo>) {
    ui.spacing_mut().item_spacing.y = 6.0;
    for aviso in &download.avisos {
        recado(ui, icones::ALERTA, tokens.laranja_texto, &formato::frase(&aviso.to_string()));
    }
    if let Some(falha) = download.falha_passageira() {
        recado(ui, icones::ALERTA, tokens.laranja_texto, &formato::frase(falha));
    }
    let explicar = |ui: &mut Ui, texto: &str| {
        ui.add(eframe::egui::Label::new(RichText::new(texto).color(tokens.texto_2)).wrap());
    };
    match &download.situacao {
        Situacao::Erro { motivo } => {
            recado(ui, icones::ERRO, tokens.erro, &formato::frase(motivo));
            let depois = match (download.baixados, download.retoma) {
                (0, _) => "Tentar de novo começa do zero.",
                (_, Some(true)) => "O que já baixou está guardado. Tentar de novo continua dali.",
                _ => "Este servidor não retoma. Tentar de novo começa do zero.",
            };
            explicar(ui, depois);
            return;
        }
        Situacao::Concluido { .. } => {
            let tudo_certo = download.avisos.is_empty();
            explicar(ui, if tudo_certo { "O arquivo está inteiro na pasta." } else { conselho(download) });
            return;
        }
        Situacao::Conectando => {
            explicar(ui, "Os trechos aparecem aqui assim que o servidor responder.");
            return;
        }
        _ => {}
    }
    if download.total.is_none() {
        let sem_tamanho = download.situacao == Situacao::Baixando || download.baixados > 0;
        if sem_tamanho {
            explicar(ui, "O servidor não informou o tamanho. Não há como dizer quanto falta.");
        } else {
            explicar(ui, "Os trechos aparecem aqui quando o download começar.");
        }
        return;
    }
    conexoes(ui, tokens, download, ritmo);
}

/// O que fazer com um arquivo que terminou com aviso.
fn conselho(download: &Download) -> &'static str {
    if download.avisos.contains(&puxa_motor::Aviso::TamanhoNaoInformado) {
        return "Não há como saber se ele veio inteiro. Abra o arquivo para conferir.";
    }
    "O arquivo está inteiro na pasta."
}

/// Uma linha por trecho que ainda não terminou: cada um tem a sua conexão.
fn conexoes(ui: &mut Ui, tokens: &Tokens, download: &Download, ritmo: Option<&Ritmo>) {
    let abertos: Vec<(usize, &Faixa)> =
        download.trechos.iter().enumerate().filter(|(_, faixa)| faixa.posicao < faixa.fim).collect();
    let prontos = download.trechos.len() - abertos.len();
    let mut resumo = match abertos.len() {
        1 => "1 trecho aberto".to_owned(),
        quantos => format!("{quantos} trechos abertos"),
    };
    if prontos > 0 {
        resumo.push_str(&format!(", {prontos} {}", if prontos == 1 { "pronto" } else { "prontos" }));
    }
    ui.label(RichText::new(resumo).font(tema::legenda()).color(tokens.texto_2));
    ui.spacing_mut().item_spacing.y = 0.0;
    let rolavel = ScrollArea::vertical().id_salt(("conexoes", download.id)).auto_shrink([false, true]);
    let saida = rolavel.show_rows(ui, ALTURA_DA_CONEXAO, abertos.len(), |ui, visiveis| {
        for (indice, faixa) in &abertos[visiveis] {
            conexao(ui, tokens, download, indice + 1, faixa, ritmo);
        }
    });
    componentes::nomear_rolagem(ui, saida.id, "Rolar as conexões");
}

fn conexao(ui: &mut Ui, tokens: &Tokens, download: &Download, numero: usize, faixa: &Faixa, ritmo: Option<&Ritmo>) {
    let (area, resposta) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ALTURA_DA_CONEXAO), Sense::hover());
    let taxa = ritmo.and_then(|ritmo| ritmo.trechos.get(&faixa.inicio)).copied().unwrap_or(0);
    let (feito, tamanho) = (faixa.posicao - faixa.inicio, faixa.fim - faixa.inicio);
    let situacao = match download.situacao {
        Situacao::Baixando if taxa > 0 => formato::velocidade(taxa),
        // Antes da primeira medida não dá para dizer que ela está muda.
        Situacao::Baixando if ritmo.is_none() => "–".to_owned(),
        Situacao::Baixando => "esperando".to_owned(),
        _ => "parada".to_owned(),
    };
    resposta.widget_info(|| {
        let nome = format!(
            "Conexão {numero}: {} de {}, {situacao}",
            formato::porcentagem(feito, tamanho),
            formato::bytes(tamanho)
        );
        WidgetInfo::labeled(Role::ListItem, true, nome)
    });
    let escrever = |x: f32, lado: Align2, texto: String, cor: Color32| {
        ui.painter().text(pos2(x, area.center().y), lado, texto, tema::numero(), cor);
    };
    escrever(area.left() + 16.0, Align2::RIGHT_CENTER, numero.to_string(), tokens.texto);
    let largura_da_situacao = 84.0;
    let largura_do_tamanho = if area.width() > 420.0 { 150.0 } else { 0.0 };
    let largura_da_porcentagem = 40.0;
    let fim_da_barra = area.right() - largura_da_situacao - largura_do_tamanho - largura_da_porcentagem - 8.0;
    let barra =
        Rect::from_min_max(pos2(area.left() + 26.0, area.center().y - 4.0), pos2(fim_da_barra, area.center().y + 4.0));
    ui.painter().rect_filled(barra, 1.0, tokens.trilho);
    let cheio = barra.width() * (feito as f64 / tamanho.max(1) as f64) as f32;
    let cor = mapa::cor_do_trecho(&download.situacao, tokens);
    ui.painter().rect_filled(Rect::from_min_size(barra.min, Vec2::new(cheio, barra.height())), 1.0, cor);
    let fim_da_porcentagem = fim_da_barra + largura_da_porcentagem;
    escrever(fim_da_porcentagem, Align2::RIGHT_CENTER, formato::porcentagem(feito, tamanho), tokens.texto);
    if largura_do_tamanho > 0.0 {
        let texto = format!("de {}", formato::bytes(tamanho));
        escrever(fim_da_porcentagem + 8.0, Align2::LEFT_CENTER, texto, tokens.texto_2);
    }
    let cor = if taxa > 0 { tokens.texto } else { tokens.texto_2 };
    escrever(area.right() - 4.0, Align2::RIGHT_CENTER, situacao, cor);
}

fn dados(ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, download: &Download) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let pasta = download.destino.as_ref().or(download.pasta.as_ref()).map(|pasta| formato::caminho_curto(pasta));
    let retomada = match download.retoma {
        Some(true) => "retoma de onde parou",
        Some(false) => "não retoma: se cair, recomeça",
        None => "ainda não se sabe",
    };
    let conexoes = download.conexoes.unwrap_or(retrato.estado.ajustes.conexoes);
    let linhas = [
        ("Endereço", download.url.clone(), tema::numero()),
        ("Pasta", pasta.unwrap_or_else(|| "definida ao começar".to_owned()), tema::numero()),
        ("Servidor", retomada.to_owned(), tema::corpo()),
        ("Conexões", format!("até {conexoes}"), tema::corpo()),
    ];
    for (nome, valor, fonte) in linhas {
        ui.allocate_ui(Vec2::new(ui.available_width(), 22.0), |ui| {
            ui.set_height(22.0);
            ui.horizontal_centered(|ui| {
                ui.allocate_ui(Vec2::new(76.0, 22.0), |ui| {
                    ui.set_width(76.0);
                    ui.label(RichText::new(nome).color(tokens.texto_2));
                });
                linha_de_texto(ui, &valor, fonte, tokens.texto);
            });
        });
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::exemplos::download;

    #[test]
    fn a_frase_do_detalhe_usa_o_mesmo_estado_da_lista() {
        let situacoes = [
            Situacao::NaFila,
            Situacao::Conectando,
            Situacao::Baixando,
            Situacao::Pausado,
            Situacao::Erro { motivo: "disco".to_owned() },
            Situacao::Concluido { caminho: "a.iso".into() },
        ];
        for situacao in situacoes {
            let na_lista = super::super::lista::estado_mostrado(&situacao);
            let (no_detalhe, _) = frase(&Retrato::default(), &download(1, "a.iso", situacao.clone()), None);
            assert_eq!(no_detalhe.to_lowercase(), na_lista);
        }
    }
}
