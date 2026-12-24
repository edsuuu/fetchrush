//! A tabela de downloads: colunas, filtro, ordem, seleção e desenho da linha.

use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;
use std::time::Duration;

use eframe::egui::accesskit::{Role, SortDirection};
use eframe::egui::{Align2, Color32, Id, Rect, Response, Sense, Ui, Vec2, WidgetInfo, pos2};
use puxa_motor::Faixa;
use puxa_motor::dominio::estado::{Categoria, Download, Situacao};
use puxa_motor::dominio::nome::categoria;

use crate::mapa::{self, Cortes, Lugar};
use crate::ponte::Retrato;
use crate::ritmo::Ritmo;
use crate::tema::{self, ALTURA, Tokens};
use crate::{componentes, formato, icones};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Filtro {
    #[default]
    Todos,
    Andando,
    NaFila,
    Pausados,
    Concluidos,
    ComErro,
    Categoria(String),
    Fila(String),
}

impl Filtro {
    pub fn aceita(&self, download: &Download, categorias: &[Categoria]) -> bool {
        match self {
            Self::Todos => true,
            Self::Andando => matches!(download.situacao, Situacao::Conectando | Situacao::Baixando),
            Self::NaFila => download.situacao == Situacao::NaFila,
            Self::Pausados => download.situacao == Situacao::Pausado,
            Self::Concluidos => matches!(download.situacao, Situacao::Concluido { .. }),
            Self::ComErro => matches!(download.situacao, Situacao::Erro { .. }),
            Self::Categoria(nome) => {
                categoria(&nome_mostrado(download), categorias).is_some_and(|dele| &dele.nome == nome)
            }
            Self::Fila(nome) => download.fila.as_ref() == Some(nome),
        }
    }
}

/// Antes de o servidor dizer o nome, o fim do endereço.
pub fn nome_mostrado(download: &Download) -> String {
    if let Some(nome) = &download.nome {
        return nome.clone();
    }
    let caminho = download.url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    caminho.rsplit('/').next().unwrap_or_default().to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coluna {
    Nome,
    Tamanho,
    Progresso,
    Estado,
    Velocidade,
    Resta,
    Fila,
}

const COLUNAS: [Coluna; 7] =
    [Coluna::Nome, Coluna::Tamanho, Coluna::Progresso, Coluna::Estado, Coluna::Velocidade, Coluna::Resta, Coluna::Fila];

impl Coluna {
    fn titulo(self) -> &'static str {
        match self {
            Self::Nome => "Nome",
            Self::Tamanho => "Tamanho",
            Self::Progresso => "Progresso",
            Self::Estado => "Estado",
            Self::Velocidade => "Velocidade",
            Self::Resta => "Resta",
            Self::Fila => "Fila",
        }
    }

    /// Número alinha à direita para as casas ficarem uma embaixo da outra.
    fn e_numero(self) -> bool {
        matches!(self, Self::Tamanho | Self::Velocidade | Self::Resta)
    }
}

/// Coluna e se é decrescente. Sem ordem escolhida, vale a de chegada, que é a da fila.
pub type Ordem = Option<(Coluna, bool)>;

const LARGURA_DA_PORCENTAGEM: f32 = 36.0;
/// Sem tamanho, os bytes baixados ficam no lugar da porcentagem.
const LARGURA_DOS_BYTES: f32 = 70.0;

/// Onde cada coluna começa e termina. O nome fica com o que sobra.
fn trilhos(area: Rect) -> [Rect; 7] {
    let (espaco, mapa, fila) = match area.width() {
        ..750.0 => (10.0, 72.0, 58.0),
        ..1050.0 => (16.0, 128.0, 76.0),
        _ => (22.0, 208.0, 96.0),
    };
    let fixas = [0.0, 68.0, mapa + LARGURA_DA_PORCENTAGEM, 92.0, 82.0, 58.0, fila];
    let margem = 12.0;
    let sobra = area.width() - fixas.iter().sum::<f32>() - espaco * 6.0 - margem * 2.0;
    let mut x = area.left() + margem;
    fixas.map(|fixa| {
        let largura = if fixa == 0.0 { sobra.max(0.0) } else { fixa };
        let trilho = Rect::from_min_size(pos2(x, area.top()), Vec2::new(largura, area.height()));
        x += largura + espaco;
        trilho
    })
}

/// Desenha o cabeçalho e devolve a ordem depois do clique, se houve.
pub fn cabecalho(ui: &mut Ui, tokens: &Tokens, ordem: Ordem, largura: f32) -> Option<Ordem> {
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ALTURA), Sense::hover());
    ui.painter().rect_filled(area, 0.0, tokens.superficie_2);
    let das_linhas = Rect::from_min_size(area.min, Vec2::new(largura, ALTURA));
    let mut nova = None;
    for (coluna, trilho) in COLUNAS.into_iter().zip(trilhos(das_linhas)) {
        let titulo = coluna.titulo();
        let toque = trilho.expand2(Vec2::new(5.0, 0.0));
        let resposta = ui.interact(toque, Id::unique(("coluna", titulo)), Sense::click());
        resposta.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, titulo));
        let direcao = ordem.filter(|(atual, _)| *atual == coluna).map(|(_, decrescente)| decrescente);
        if let Some(decrescente) = direcao {
            let sentido = if decrescente { SortDirection::Descending } else { SortDirection::Ascending };
            ui.ctx().accesskit_node_builder(resposta.id, |no| no.set_sort_direction(sentido));
        }
        let destaque = direcao.is_some() || resposta.hovered();
        let cor = if destaque { tokens.texto } else { tokens.texto_2 };
        let rotulo = ui.painter().layout_no_wrap(titulo.to_owned(), tema::legenda(), cor);
        let largura_do_rotulo = rotulo.size().x;
        let x = if coluna.e_numero() { trilho.right() - largura_do_rotulo } else { trilho.left() };
        componentes::texto_centrado(ui, x, area, rotulo, cor);
        if let Some(decrescente) = direcao {
            let seta = if decrescente { icones::DECRESCENTE } else { icones::CRESCENTE };
            let x_da_seta = if coluna.e_numero() { x - 8.0 } else { x + largura_do_rotulo + 8.0 };
            let centro = pos2(x_da_seta, area.center().y);
            ui.painter().text(centro, Align2::CENTER_CENTER, seta, tema::icone(10.0), tokens.laranja_texto);
        }
        componentes::foco(ui, tokens, &resposta);
        if resposta.clicked() {
            // Terceiro clique volta para a ordem de chegada.
            nova = Some(match direcao {
                None => Some((coluna, false)),
                Some(false) => Some((coluna, true)),
                Some(true) => None,
            });
        }
        resposta.on_hover_text(match direcao {
            None => "Ordenar crescente",
            Some(false) => "Ordenar decrescente",
            Some(true) => "Voltar à ordem de chegada",
        });
    }
    ui.painter().hline(area.x_range(), area.bottom() - 0.5, (1.0, tokens.borda));
    nova
}

/// Posições dos downloads que passam no filtro, já na ordem pedida.
pub fn vista(retrato: &Retrato, filtro: &Filtro, ordem: Ordem) -> Vec<usize> {
    let downloads = &retrato.estado.downloads;
    let aceitos = (0..downloads.len()).filter(|&posicao| {
        // `Todos` não precisa olhar um a um.
        *filtro == Filtro::Todos || filtro.aceita(&downloads[posicao], &retrato.estado.categorias)
    });
    let mut vista: Vec<usize> = aceitos.collect();
    let Some((coluna, decrescente)) = ordem else { return vista };
    if coluna == Coluna::Nome {
        let nome = |posicao: &usize| nome_mostrado(&downloads[*posicao]).to_lowercase();
        if decrescente {
            vista.sort_by_cached_key(|posicao| Reverse(nome(posicao)));
        } else {
            vista.sort_by_cached_key(nome);
        }
        return vista;
    }
    vista.sort_by(|um, outro| {
        let comparado = comparar(retrato, &downloads[*um], &downloads[*outro], coluna);
        if decrescente { comparado.reverse() } else { comparado }
    });
    vista
}

fn comparar(retrato: &Retrato, um: &Download, outro: &Download, coluna: Coluna) -> Ordering {
    let ritmo = |download: &Download| retrato.ritmos.get(&download.id);
    let velocidade = |download: &Download| ritmo(download).map_or(0, |ritmo| ritmo.velocidade);
    let resta = |download: &Download| ritmo(download).and_then(|ritmo| ritmo.resta).unwrap_or(Duration::MAX);
    let fracao = |download: &Download| match download.total {
        _ if matches!(download.situacao, Situacao::Concluido { .. }) => 1.0,
        Some(total) if total > 0 => download.baixados as f64 / total as f64,
        // Sem tamanho, antes de todos: não há porcentagem para comparar.
        _ => -1.0,
    };
    match coluna {
        Coluna::Nome => um.nome.cmp(&outro.nome),
        Coluna::Tamanho => um.total.cmp(&outro.total),
        Coluna::Progresso => fracao(um).total_cmp(&fracao(outro)),
        Coluna::Estado => ordem_da_situacao(&um.situacao).cmp(&ordem_da_situacao(&outro.situacao)),
        Coluna::Velocidade => velocidade(um).cmp(&velocidade(outro)),
        Coluna::Resta => resta(um).cmp(&resta(outro)),
        Coluna::Fila => um.fila.cmp(&outro.fila),
    }
}

fn ordem_da_situacao(situacao: &Situacao) -> u8 {
    match situacao {
        Situacao::Baixando => 0,
        Situacao::Conectando => 1,
        Situacao::NaFila => 2,
        Situacao::Pausado => 3,
        Situacao::Erro { .. } => 4,
        Situacao::Concluido { .. } => 5,
    }
}

/// Downloads selecionados, onde o teclado está e de onde o Shift estende.
#[derive(Debug, Default)]
pub struct Selecao {
    pub ids: HashSet<u64>,
    pub cursor: Option<u64>,
    ancora: Option<u64>,
}

impl Selecao {
    pub fn so(&mut self, id: u64) {
        self.ids = HashSet::from([id]);
        (self.cursor, self.ancora) = (Some(id), Some(id));
    }

    pub fn alternar(&mut self, id: u64) {
        if !self.ids.remove(&id) {
            self.ids.insert(id);
        }
        (self.cursor, self.ancora) = (Some(id), Some(id));
    }

    /// Da âncora até `id`, na ordem mostrada.
    pub fn estender(&mut self, id: u64, mostrados: &[u64]) {
        let onde = |alvo: u64| mostrados.iter().position(|mostrado| *mostrado == alvo);
        let Some((inicio, fim)) = self.ancora.and_then(onde).zip(onde(id)) else {
            self.so(id);
            return;
        };
        self.ids = mostrados[inicio.min(fim)..=inicio.max(fim)].iter().copied().collect();
        self.cursor = Some(id);
    }

    pub fn tudo(&mut self, mostrados: &[u64]) {
        self.ids = mostrados.iter().copied().collect();
        self.cursor = self.cursor.or(mostrados.first().copied());
        self.ancora = self.ancora.or(self.cursor);
    }

    /// Solta quem saiu da vista: remover nunca atinge o que o filtro esconde. O cursor passa para
    /// quem ficou no lugar dele, sem selecionar: a pessoa não pediu.
    pub fn conferir(&mut self, antes: &[u64], mostrados: &[u64]) {
        let presentes: HashSet<u64> = mostrados.iter().copied().collect();
        self.ids.retain(|id| presentes.contains(id));
        self.ancora = self.ancora.filter(|id| presentes.contains(id));
        let Some(cursor) = self.cursor.filter(|id| !presentes.contains(id)) else { return };
        let lugar = antes.iter().position(|id| *id == cursor).unwrap_or(0);
        self.cursor = mostrados.get(lugar.min(mostrados.len().saturating_sub(1))).copied();
    }
}

pub fn estado_mostrado(situacao: &Situacao) -> &'static str {
    match situacao {
        Situacao::NaFila => "na fila",
        Situacao::Conectando => "conectando",
        Situacao::Baixando => "baixando",
        Situacao::Pausado => "pausado",
        Situacao::Concluido { .. } => "concluído",
        Situacao::Erro { .. } => "erro",
    }
}

/// Ícone e cor do estado. Quem terminou com aviso não leva o mesmo visto de quem terminou sem.
pub fn marca_do_estado(download: &Download, tokens: &Tokens) -> (char, Color32) {
    match download.situacao {
        Situacao::NaFila => (icones::NA_FILA, tokens.texto_2),
        Situacao::Conectando => (icones::CONECTANDO, tokens.laranja_texto),
        Situacao::Baixando => (icones::BAIXANDO, tokens.laranja_texto),
        Situacao::Pausado => (icones::PAUSADO, tokens.texto_2),
        Situacao::Concluido { .. } if !download.avisos.is_empty() => (icones::ALERTA, tokens.laranja_texto),
        Situacao::Concluido { .. } => (icones::CONCLUIDO, tokens.ok),
        Situacao::Erro { .. } => (icones::ERRO, tokens.erro),
    }
}

/// Por que parou, e se volta sem ninguém pedir.
fn motivo_mostrado(download: &Download) -> Option<String> {
    if let Situacao::Erro { motivo } = &download.situacao {
        return Some(motivo.clone());
    }
    download.falha_passageira().map(|falha| format!("{falha}; tenta de novo sozinho"))
}

/// O que o leitor de tela diz da linha: só o que faz sentido naquele estado.
fn nome_acessivel(download: &Download, ritmo: Option<&Ritmo>) -> String {
    let mut partes = vec![nome_mostrado(download), estado_mostrado(&download.situacao).to_owned()];
    let concluido = matches!(download.situacao, Situacao::Concluido { .. });
    match download.total {
        Some(total) if concluido => partes.push(formato::bytes(total)),
        Some(total) => {
            partes.push(format!("{} de {}", formato::porcentagem(download.baixados, total), formato::bytes(total)));
        }
        None if download.baixados > 0 => {
            partes.push(format!("{} baixados, tamanho não informado", formato::bytes(download.baixados)));
        }
        None => {}
    }
    if let Some(ritmo) = ritmo {
        partes.push(formato::velocidade(ritmo.velocidade));
        partes.extend(ritmo.resta.map(|resta| format!("faltam {}", formato::por_extenso(resta))));
    }
    if download.retoma == Some(false) && !concluido {
        partes.push("não retoma".to_owned());
    }
    partes.extend(motivo_mostrado(download));
    partes.extend(download.avisos.iter().map(ToString::to_string));
    partes.join(", ")
}

pub struct Linha<'a> {
    pub download: &'a Download,
    pub ritmo: Option<&'a Ritmo>,
    pub posicao: usize,
    pub selecionada: bool,
    /// Uma linha só recebe Tab; as setas andam nas outras.
    pub focavel: bool,
}

pub fn id_da_linha(id: u64) -> Id {
    Id::unique(("linha", id))
}

pub fn recebendo(ritmo: Option<&Ritmo>) -> impl Fn(&Faixa) -> bool {
    move |faixa| ritmo.is_some_and(|ritmo| ritmo.trechos.get(&faixa.inicio).is_some_and(|taxa| *taxa > 0))
}

pub fn linha(ui: &mut Ui, tokens: &Tokens, cortes: &mut Cortes, dados: &Linha, reduzir_movimento: bool) -> Response {
    let &Linha { download, ritmo, posicao, selecionada, focavel } = dados;
    let (_, area) = ui.allocate_space(Vec2::new(ui.available_width(), ALTURA));
    let sentido = if focavel { Sense::click() } else { Sense::CLICK };
    let resposta = ui.interact(area, id_da_linha(download.id), sentido);
    resposta.widget_info(|| WidgetInfo::labeled(Role::Row, true, nome_acessivel(download, ritmo)));
    ui.ctx().accesskit_node_builder(resposta.id, |no| {
        no.set_selected(selecionada);
        no.set_row_index(posicao);
        if let Some(fila) = &download.fila {
            no.set_description(format!("fila {fila}"));
        }
    });

    let mut atras = tokens.superficie;
    if selecionada {
        atras = tokens.superficie_2;
    } else if resposta.hovered() {
        atras = tokens.superficie.lerp_to_gamma(tokens.superficie_2, 0.6);
    }
    ui.painter().rect_filled(area, 0.0, atras);
    if selecionada {
        ui.painter().rect_filled(Rect::from_min_size(area.min, Vec2::new(3.0, ALTURA)), 0.0, tokens.laranja);
    }
    let [nome, tamanho, progresso, estado, velocidade, resta, fila] = trilhos(area);

    let nome_inteiro = nome_mostrado(download);
    let texto = componentes::texto_cortado(ui, &nome_inteiro, tema::corpo(), tokens.texto, nome.width());
    let cortado = texto.job.text != nome_inteiro;
    componentes::texto_centrado(ui, nome.left(), nome, texto, tokens.texto);

    let numero = |trilho: Rect, texto: Option<String>| {
        let cor = if texto.is_some() { tokens.texto } else { tokens.texto_2 };
        let texto = texto.unwrap_or_else(|| "–".to_owned());
        ui.painter().text(trilho.right_center(), Align2::RIGHT_CENTER, texto, tema::numero(), cor);
    };
    numero(tamanho, download.total.map(formato::bytes));
    let (ao_lado, largura_ao_lado) = match download.total {
        Some(_) if matches!(download.situacao, Situacao::Concluido { .. }) => {
            (Some("100%".to_owned()), LARGURA_DA_PORCENTAGEM)
        }
        Some(total) => (Some(formato::porcentagem(download.baixados, total)), LARGURA_DA_PORCENTAGEM),
        None if download.baixados > 0 => (Some(formato::bytes(download.baixados)), LARGURA_DOS_BYTES),
        None => (None, LARGURA_DA_PORCENTAGEM),
    };
    let barra = Rect::from_min_max(
        pos2(progresso.left(), progresso.center().y - 6.0),
        pos2(progresso.right() - largura_ao_lado, progresso.center().y + 6.0),
    );
    let lugar = Lugar { area: barra, atras, corte: 1.5 };
    mapa::desenhar(ui, tokens, cortes, &lugar, download, recebendo(ritmo), reduzir_movimento);
    numero(progresso, ao_lado);

    let (icone, cor) = marca_do_estado(download, tokens);
    componentes::desenhar_icone(ui, pos2(estado.left() + 8.0, estado.center().y), icone, cor);
    let cor_do_texto = match download.situacao {
        Situacao::Erro { .. } => tokens.erro,
        Situacao::Baixando | Situacao::Conectando => tokens.texto,
        _ => tokens.texto_2,
    };
    let mostrado = estado_mostrado(&download.situacao).to_owned();
    let texto = ui.painter().layout_no_wrap(mostrado, tema::corpo(), cor_do_texto);
    componentes::texto_centrado(ui, estado.left() + 22.0, estado, texto, cor_do_texto);

    numero(velocidade, ritmo.map(|ritmo| formato::velocidade(ritmo.velocidade)));
    numero(resta, ritmo.and_then(|ritmo| ritmo.resta).map(formato::relogio));
    let nome_da_fila = download.fila.as_deref().unwrap_or("–");
    let texto = componentes::texto_cortado(ui, nome_da_fila, tema::corpo(), tokens.texto_2, fila.width());
    componentes::texto_centrado(ui, fila.left(), fila, texto, tokens.texto_2);

    componentes::foco(ui, tokens, &resposta);
    let mut dica = if cortado { nome_inteiro } else { String::new() };
    for parte in motivo_mostrado(download).into_iter().chain(download.avisos.iter().map(ToString::to_string)) {
        if !dica.is_empty() {
            dica.push('\n');
        }
        dica.push_str(&parte);
    }
    if dica.is_empty() { resposta } else { resposta.on_hover_text(dica) }
}

#[cfg(test)]
mod testes {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use puxa_motor::dominio::estado::Estado;

    use super::*;
    use crate::exemplos::download;

    fn retrato() -> Retrato {
        let concluido = Situacao::Concluido { caminho: PathBuf::from("Downloads/b.zip") };
        let downloads = vec![
            Download { total: Some(300), baixados: 30, ..download(1, "Mapa.pdf", Situacao::Baixando) },
            Download { total: Some(100), baixados: 100, ..download(2, "acervo.zip", concluido) },
            Download { total: None, baixados: 9, fila: None, ..download(3, "Zebra.iso", Situacao::Pausado) },
        ];
        let ritmo = Ritmo { velocidade: 10, resta: Some(Duration::from_secs(27)), trechos: HashMap::new() };
        Retrato { estado: Estado { downloads, ..Estado::default() }, ritmos: HashMap::from([(1, ritmo)]) }
    }

    #[test]
    fn ordena_por_qualquer_coluna_nos_dois_sentidos_e_sem_ordem_segue_a_chegada() {
        let retrato = retrato();
        let ordenar = |coluna, decrescente| vista(&retrato, &Filtro::Todos, Some((coluna, decrescente)));
        assert_eq!(vista(&retrato, &Filtro::Todos, None), [0, 1, 2]);
        let casos = [
            (Coluna::Nome, [1, 0, 2]),
            (Coluna::Tamanho, [2, 1, 0]),
            (Coluna::Progresso, [2, 0, 1]),
            (Coluna::Estado, [0, 2, 1]),
            (Coluna::Velocidade, [1, 2, 0]),
            (Coluna::Resta, [0, 1, 2]),
            (Coluna::Fila, [2, 0, 1]),
        ];
        for (coluna, esperada) in casos {
            assert_eq!(ordenar(coluna, false), esperada, "{coluna:?}");
        }
        assert_eq!(ordenar(Coluna::Nome, true), [2, 0, 1]);
        assert_eq!(ordenar(Coluna::Tamanho, true), [0, 1, 2]);
    }

    #[test]
    fn filtra_por_estado_categoria_e_fila() {
        let retrato = retrato();
        let filtrar = |filtro| vista(&retrato, &filtro, None);
        assert_eq!(filtrar(Filtro::Andando), [0]);
        assert_eq!(filtrar(Filtro::Concluidos), [1]);
        assert_eq!(filtrar(Filtro::Pausados), [2]);
        assert!(filtrar(Filtro::ComErro).is_empty() && filtrar(Filtro::NaFila).is_empty());
        assert_eq!(filtrar(Filtro::Categoria("Compactados".into())), [1]);
        assert_eq!(filtrar(Filtro::Fila("Principal".into())), [0, 1]);
    }

    #[test]
    fn selecao_estende_da_ancora_e_solta_quem_o_filtro_escondeu() {
        let mut selecao = Selecao::default();
        selecao.so(2);
        selecao.estender(4, &[0, 1, 2, 3, 4]);
        assert_eq!(selecao.ids, HashSet::from([2, 3, 4]));
        selecao.estender(1, &[0, 1, 2, 3, 4]);
        assert_eq!(selecao.ids, HashSet::from([1, 2]));

        selecao.conferir(&[0, 1, 2, 3, 4], &[0, 2, 3]);
        assert_eq!((&selecao.ids, selecao.cursor), (&HashSet::from([2]), Some(2)), "o vizinho não entra na seleção");
    }

    #[test]
    fn sem_nome_ainda_mostra_o_fim_do_endereco() {
        let url = "https://exemplo.org/pasta/arquivo.iso?chave=1/2".to_owned();
        let sem_nome = Download { nome: None, url, ..download(1, "", Situacao::Conectando) };
        assert_eq!(nome_mostrado(&sem_nome), "arquivo.iso");
    }
}
