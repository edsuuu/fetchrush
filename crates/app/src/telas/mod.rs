//! A janela por dentro: função do `Quadro` que devolve `Pedido`s. Não toca disco nem rede.

mod adicionar;
mod ajustes;
mod categorias;
mod detalhe;
mod dialogo;
mod filas;
mod lista;
mod remover;

use eframe::egui::accesskit::Role;
use eframe::egui::containers::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    Align, CentralPanel, Context, Event, FocusDirection, Frame, Key, Layout, Margin, Modifiers, Panel, RichText,
    ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2,
};
use puxa_motor::Categoria;
use puxa_motor::dominio::estado::{Ajustes, Download, Fila, Situacao, Tema};

use crate::componentes::{self, Aba, Peso, aba, botao, botao_de_icone};
use crate::mapa::Cortes;
use crate::ponte::{EstadoDaApi, Lista, Pedido, Quadro, Retrato};
use crate::tema::{self, ALTURA, Tokens};
use crate::{formato, icones};
use adicionar::Adicionar;
use categorias::Categorias;
use filas::Filas;
use lista::{Filtro, Linha, Ordem, Selecao};

/// Abaixo disto a lateral mostra só ícone e conta, para o nome do arquivo caber.
const JANELA_LARGA: f32 = 1000.0;

enum Dialogo {
    Adicionar(Adicionar),
    Remover { apagar_parcial: bool },
    Filas(Filas),
    Categorias(Categorias),
    Ajustes(ajustes::Formulario),
}

/// Só o que é da interface: seleção, ordem, filtro e diálogo aberto.
#[derive(Default)]
pub struct Tela {
    fontes_prontas: bool,
    /// Tema e "reduzir movimento" já aplicados ao egui.
    vestida: Option<(Tema, bool)>,
    filtro: Filtro,
    ordem: Ordem,
    selecao: Selecao,
    vista: Vista,
    cortes: Cortes,
    rolagem: Rolagem,
    dialogo: Option<Dialogo>,
    /// O diálogo fechou e o foco ainda não voltou para a lista.
    dialogo_fechou: bool,
    /// A lista já apareceu com algo e ganhou a primeira seleção.
    ja_selecionou: bool,
    recado: Option<String>,
}

/// Lista filtrada e ordenada. Só é refeita quando muda o que ela mostra.
#[derive(Default)]
struct Vista {
    chave: Option<(u64, Filtro, Ordem)>,
    posicoes: Vec<usize>,
    ids: Vec<u64>,
    /// Um por item da lateral, na ordem de `filtros`.
    contas: Vec<usize>,
}

#[derive(Default)]
struct Rolagem {
    atual: f32,
    altura: f32,
    /// Linha que o teclado levou para fora da vista.
    mostrar: Option<usize>,
}

fn pode_pausar(download: &Download) -> bool {
    matches!(download.situacao, Situacao::NaFila | Situacao::Conectando | Situacao::Baixando)
}

fn pode_retomar(download: &Download) -> bool {
    // Quem espera uma falha passar pode tentar já.
    matches!(download.situacao, Situacao::Pausado | Situacao::Erro { .. }) || download.falha_passageira().is_some()
}

/// Os itens da lateral, na ordem em que aparecem.
fn filtros(retrato: &Retrato) -> Vec<Filtro> {
    let estados =
        [Filtro::Todos, Filtro::Andando, Filtro::NaFila, Filtro::Pausados, Filtro::Concluidos, Filtro::ComErro];
    let categorias = retrato.estado.categorias.iter().map(|categoria| Filtro::Categoria(categoria.nome.clone()));
    let filas = retrato.estado.filas.iter().map(|fila| Filtro::Fila(fila.nome.clone()));
    estados.into_iter().chain(categorias).chain(filas).collect()
}

impl Tela {
    pub fn desenhar(&mut self, ui: &mut Ui, quadro: &Quadro) -> Vec<Pedido> {
        let padrao = Ajustes::default();
        let ajustes = match &quadro.lista {
            Lista::Aberta(retrato) => &retrato.estado.ajustes,
            Lista::Abrindo | Lista::JaAberto | Lista::Falhou(_) => &padrao,
        };
        if !self.vestir(ui, ajustes) {
            return Vec::new();
        }
        let tokens = tema::tokens(ajustes.tema);
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, tokens.fundo);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut pedidos = Vec::new();
        match &quadro.lista {
            Lista::Abrindo => meio(ui, 40.0, |ui| {
                let resposta = ui.label(RichText::new("Abrindo a sua lista…").color(tokens.texto_2));
                componentes::anunciar(ui, &resposta, "Abrindo a sua lista");
            }),
            Lista::JaAberto => ja_aberto(ui, tokens, &mut pedidos),
            Lista::Falhou(motivo) => nao_abriu(ui, tokens, &formato::frase(motivo)),
            Lista::Aberta(retrato) => self.aberta(ui, tokens, quadro, retrato, &mut pedidos),
        }
        pedidos
    }

    /// Falso quando este quadro ainda não tem as fontes para escrever.
    fn vestir(&mut self, ui: &Ui, ajustes: &Ajustes) -> bool {
        let vestida = (ajustes.tema, ajustes.reduzir_movimento);
        if self.vestida != Some(vestida) {
            tema::aplicar(ui.ctx(), vestida.0, vestida.1);
            self.vestida = Some(vestida);
            ui.ctx().request_discard("tema novo");
        }
        if !self.fontes_prontas {
            // As famílias só existem no próximo passo; texto com elas agora seria pânico.
            tema::instalar_fontes(ui.ctx());
            self.fontes_prontas = true;
            ui.ctx().request_discard("fontes novas");
            return false;
        }
        true
    }

    fn aberta(&mut self, ui: &mut Ui, tokens: &Tokens, quadro: &Quadro, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        self.atualizar_vista(quadro.serie, retrato);
        // O egui só libera o foco atrás do diálogo um quadro depois de ele sumir.
        if self.dialogo_fechou && ui.ctx().memory(|memoria| memoria.top_modal_layer().is_none()) {
            self.dialogo_fechou = false;
            // Com a seleção vazia, focar selecionaria o vizinho de quem acabou de ser removido.
            if !self.selecao.ids.is_empty() {
                self.voltar_ao_cursor(ui.ctx());
            }
        }
        if self.dialogo.is_none() {
            self.teclado(ui, retrato, pedidos);
        }
        let vazia = retrato.estado.downloads.is_empty();
        let area = ui.max_rect();
        let moldura = |vertical| Frame::new().fill(tokens.fundo).inner_margin(Margin::symmetric(12, vertical));
        Panel::top("acoes")
            .exact_size(48.0)
            .resizable(false)
            .frame(moldura(10))
            .show(ui, |ui| self.acoes(ui, tokens, retrato, pedidos));
        Panel::bottom("rodape")
            .exact_size(32.0)
            .resizable(false)
            .frame(moldura(0))
            .show(ui, |ui| self.rodape(ui, tokens, quadro, retrato, pedidos));
        if !vazia {
            let larga = area.width() >= JANELA_LARGA;
            Panel::left("filtros")
                .exact_size(if larga { 184.0 } else { 68.0 })
                .resizable(false)
                .frame(Frame::new().fill(tokens.fundo).inner_margin(8))
                .show(ui, |ui| self.lateral(ui, tokens, retrato, !larga));
            // Sempre presente, para a lista não pular de tamanho a cada seleção.
            Panel::bottom("detalhe")
                .exact_size((area.height() * 0.42).clamp(256.0, 320.0))
                .resizable(false)
                .frame(moldura(12))
                .show(ui, |ui| self.painel(ui, tokens, retrato, pedidos));
        }
        CentralPanel::default().frame(Frame::new().fill(tokens.superficie)).show(ui, |ui| {
            if vazia {
                self.vazia(ui, tokens);
            } else {
                self.centro(ui, tokens, retrato);
            }
        });
        self.dialogos(ui, tokens, quadro, retrato, pedidos);
    }

    fn atualizar_vista(&mut self, serie: u64, retrato: &Retrato) {
        let chave = Some((serie, self.filtro.clone(), self.ordem));
        if self.vista.chave == chave {
            return;
        }
        let downloads = &retrato.estado.downloads;
        let posicoes = lista::vista(retrato, &self.filtro, self.ordem);
        let ids: Vec<u64> = posicoes.iter().map(|posicao| downloads[*posicao].id).collect();
        if ids != self.vista.ids {
            self.selecao.conferir(&self.vista.ids, &ids);
        }
        let conta = |filtro: &Filtro| {
            downloads.iter().filter(|download| filtro.aceita(download, &retrato.estado.categorias)).count()
        };
        let contas = filtros(retrato).iter().map(conta).collect();
        self.vista = Vista { chave, posicoes, ids, contas };
        // Ao abrir, o detalhe já mostra alguém. Depois disso, quem escolhe é a pessoa.
        if !self.ja_selecionou && !self.vista.ids.is_empty() {
            self.ja_selecionou = true;
            let andando = downloads.iter().find(|download| pode_pausar(download)).map(|download| download.id);
            self.selecao.so(andando.unwrap_or(self.vista.ids[0]));
        }
    }

    fn teclado(&mut self, ui: &Ui, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        let contexto = ui.ctx();
        let comando = |tecla| contexto.input_mut(|entrada| entrada.consume_key(Modifiers::COMMAND, tecla));
        if comando(Key::N) {
            self.abrir_adicionar(contexto, String::new());
            return;
        }
        if comando(Key::Comma) {
            self.abrir_ajustes(contexto, retrato);
            return;
        }
        let colado = contexto.input(|entrada| {
            entrada.events.iter().find_map(|evento| match evento {
                Event::Paste(texto) => Some(texto.trim().to_owned()),
                _ => None,
            })
        });
        if let Some(texto) = colado {
            self.colar(contexto, texto);
            return;
        }
        if comando(Key::A) {
            self.selecao.tudo(&self.vista.ids);
        }
        let apagar = contexto.input_mut(|entrada| {
            entrada.consume_key(Modifiers::NONE, Key::Delete) || entrada.consume_key(Modifiers::NONE, Key::Backspace)
        });
        if apagar && !self.selecao.ids.is_empty() {
            self.dialogo = Some(Dialogo::Remover { apagar_parcial: false });
            return;
        }
        // Com o foco num botão, espaço e setas são dele.
        let foco = contexto.memory(|memoria| memoria.focused());
        let na_lista = foco.is_none_or(|foco| {
            let na_linha = |id: &u64| lista::id_da_linha(*id) == foco;
            self.selecao.cursor.as_ref().is_some_and(na_linha) || self.vista.ids.iter().any(na_linha)
        });
        if na_lista {
            if contexto.input_mut(|entrada| entrada.consume_key(Modifiers::NONE, Key::Space)) {
                self.pausar_ou_retomar(retrato, pedidos);
            }
            self.andar(contexto);
        }
    }

    /// O que foi colado na lista abre o diálogo já preenchido. Num lote, basta uma linha ser
    /// endereço: o diálogo aponta as outras.
    fn colar(&mut self, contexto: &Context, texto: String) {
        let e_endereco = |linha: &str| {
            let linha = linha.trim().to_lowercase();
            linha.starts_with("http://") || linha.starts_with("https://")
        };
        let um_so = texto.lines().count() == 1;
        if texto.lines().any(e_endereco) && !(um_so && texto.contains(char::is_whitespace)) {
            self.abrir_adicionar(contexto, texto);
        } else {
            self.recado = Some("O que está copiado não é um endereço de arquivo.".to_owned());
        }
    }

    fn abrir_adicionar(&mut self, contexto: &Context, endereco: String) {
        self.abrir(contexto, Dialogo::Adicionar(Adicionar::novo(endereco)));
    }

    fn abrir_ajustes(&mut self, contexto: &Context, retrato: &Retrato) {
        self.abrir(contexto, Dialogo::Ajustes(ajustes::Formulario::de(&retrato.estado.ajustes)));
    }

    /// Na fila que o filtro mostra, ou na primeira.
    fn abrir_filas(&mut self, contexto: &Context, retrato: &Retrato) {
        let filas = &retrato.estado.filas;
        let do_filtro = |fila: &&Fila| self.filtro == Filtro::Fila(fila.nome.clone());
        let fila = filas.iter().find(do_filtro).or_else(|| filas.first());
        let tela = fila.map(Filas::de).unwrap_or_default();
        self.abrir(contexto, Dialogo::Filas(tela));
    }

    /// Na categoria que o filtro mostra, ou na primeira.
    fn abrir_categorias(&mut self, contexto: &Context, retrato: &Retrato) {
        let categorias = &retrato.estado.categorias;
        let do_filtro = |categoria: &Categoria| self.filtro == Filtro::Categoria(categoria.nome.clone());
        let posicao = categorias.iter().position(do_filtro).unwrap_or(0);
        self.abrir(contexto, Dialogo::Categorias(Categorias::de(categorias, posicao)));
    }

    fn abrir(&mut self, contexto: &Context, dialogo: Dialogo) {
        self.recado = None;
        self.dialogo = Some(dialogo);
        contexto.request_repaint();
    }

    fn andar(&mut self, contexto: &Context) {
        let Some(ultima) = self.vista.ids.len().checked_sub(1) else { return };
        let pagina = ((self.rolagem.altura / ALTURA) as usize).saturating_sub(1).max(1);
        let cursor = self.selecao.cursor;
        let parado = cursor.and_then(|cursor| self.vista.ids.iter().position(|id| *id == cursor)).unwrap_or(0);
        let mut alvo = None;
        let estender = contexto.input_mut(|entrada| {
            let mut vezes = |tecla| entrada.count_and_consume_key(Modifiers::NONE, tecla);
            // Sem nada selecionado, a primeira seta seleciona onde o cursor já está.
            let (abaixo, acima) = (vezes(Key::ArrowDown), vezes(Key::ArrowUp));
            if abaixo + acima > 0 {
                let vazia = self.selecao.ids.is_empty();
                alvo = Some(if vazia { parado } else { (parado + abaixo).saturating_sub(acima) });
            }
            for (tecla, destino) in [
                (Key::PageDown, parado + pagina),
                (Key::PageUp, parado.saturating_sub(pagina)),
                (Key::Home, 0),
                (Key::End, ultima),
            ] {
                if vezes(tecla) > 0 {
                    alvo = Some(destino);
                }
            }
            entrada.modifiers.shift
        });
        let Some(alvo) = alvo.map(|alvo| alvo.min(ultima)) else { return };
        let id = self.vista.ids[alvo];
        if estender {
            self.selecao.estender(id, &self.vista.ids);
        } else {
            self.selecao.so(id);
        }
        self.voltar_ao_cursor(contexto);
    }

    /// Linha fora da vista não é desenhada, e o egui tira o foco de quem não foi desenhado.
    fn voltar_ao_cursor(&mut self, contexto: &Context) {
        let cursor = self.selecao.cursor;
        self.rolagem.mostrar = self.vista.ids.iter().position(|id| Some(*id) == cursor);
        contexto.memory_mut(|memoria| {
            // A seta já foi usada aqui: sem isto o egui também moveria o foco por ela.
            memoria.move_focus(FocusDirection::None);
            if let Some(cursor) = cursor {
                memoria.request_focus(lista::id_da_linha(cursor));
            }
        });
    }

    fn selecionados<'a>(&'a self, retrato: &'a Retrato) -> impl Iterator<Item = &'a Download> {
        // Pela vista, para os pedidos saírem na ordem que a pessoa vê.
        let na_vista = self.vista.posicoes.iter().filter_map(|posicao| retrato.estado.downloads.get(*posicao));
        na_vista.filter(|download| self.selecao.ids.contains(&download.id))
    }

    fn escolhidos(&self, retrato: &Retrato, serve: fn(&Download) -> bool) -> Vec<u64> {
        self.selecionados(retrato).filter(|download| serve(download)).map(|download| download.id).collect()
    }

    /// Espaço: se algum anda, para todos; se nenhum anda, retoma todos.
    fn pausar_ou_retomar(&mut self, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        let andando = self.escolhidos(retrato, pode_pausar);
        let parados = self.escolhidos(retrato, pode_retomar);
        if !andando.is_empty() {
            pedidos.push(Pedido::Pausar(andando));
        } else if !parados.is_empty() {
            pedidos.push(Pedido::Retomar(parados));
        }
    }

    fn acoes(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.horizontal(|ui| {
            // A lista vazia já traz o botão no meio da tela.
            if !retrato.estado.downloads.is_empty() {
                if botao(ui, tokens, Peso::Principal, icones::ADICIONAR, "Adicionar").clicked() {
                    self.abrir_adicionar(ui.ctx(), String::new());
                }
                divisa(ui, tokens);
                self.acoes_da_selecao(ui, tokens, retrato, pedidos);
                divisa(ui, tokens);
                let algum_anda = retrato.estado.downloads.iter().any(pode_pausar);
                let pausar_tudo = ui
                    .add_enabled_ui(algum_anda, |ui| botao(ui, tokens, Peso::Discreto, icones::PAUSADO, "Pausar tudo"))
                    .inner;
                if pausar_tudo.clicked() {
                    pedidos.push(Pedido::PausarTudo);
                }
                divisa(ui, tokens);
            }
            self.acoes_de_configurar(ui, tokens, retrato);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ajustes = &retrato.estado.ajustes;
                let (icone, texto, tema) = match ajustes.tema {
                    Tema::Escuro => (icones::TEMA_CLARO, "Usar tema claro", Tema::Claro),
                    Tema::Claro => (icones::TEMA_ESCURO, "Usar tema escuro", Tema::Escuro),
                };
                if botao_de_icone(ui, tokens, icone, texto).clicked() {
                    pedidos.push(Pedido::Ajustar(Box::new(Ajustes { tema, ..ajustes.clone() })));
                }
            });
        });
    }

    fn acoes_da_selecao(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        let parados = self.escolhidos(retrato, pode_retomar);
        let andando = self.escolhidos(retrato, pode_pausar);
        let discreto = |ui: &mut Ui, ativo, icone, texto| {
            ui.add_enabled_ui(ativo, |ui| botao(ui, tokens, Peso::Discreto, icone, texto)).inner.clicked()
        };
        if discreto(ui, !parados.is_empty(), icones::RETOMAR, "Retomar") {
            pedidos.push(Pedido::Retomar(parados));
        }
        if discreto(ui, !andando.is_empty(), icones::PAUSAR, "Pausar") {
            pedidos.push(Pedido::Pausar(andando));
        }
        if discreto(ui, !self.selecao.ids.is_empty(), icones::REMOVER, "Remover") {
            self.dialogo = Some(Dialogo::Remover { apagar_parcial: false });
        }
    }

    fn acoes_de_configurar(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato) {
        let larga = ui.ctx().content_rect().width() >= JANELA_LARGA;
        let acao = |ui: &mut Ui, icone, texto| {
            let resposta = if larga {
                botao(ui, tokens, Peso::Discreto, icone, texto)
            } else {
                botao_de_icone(ui, tokens, icone, texto)
            };
            resposta.clicked()
        };
        if acao(ui, icones::AGENDA, "Filas e agenda") {
            self.abrir_filas(ui.ctx(), retrato);
        }
        if acao(ui, icones::CATEGORIAS, "Categorias") {
            self.abrir_categorias(ui.ctx(), retrato);
        }
        if acao(ui, icones::AJUSTES, "Ajustes") {
            self.abrir_ajustes(ui.ctx(), retrato);
        }
    }

    fn lateral(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, so_icone: bool) {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |no| {
            no.set_role(Role::TabList);
            no.set_label("Filtros");
        });
        ui.spacing_mut().item_spacing.y = 2.0;
        // Com muitas categorias, a coluna rola por dentro sem mostrar a barra.
        let rolavel =
            ScrollArea::vertical().id_salt("filtros").scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
        rolavel.show(ui, |ui| {
            let mut secao = None;
            for (filtro, quantos) in filtros(retrato).into_iter().zip(self.vista.contas.clone()) {
                let da_secao = match filtro {
                    Filtro::Categoria(_) => Some("Categorias"),
                    Filtro::Fila(_) => Some("Filas"),
                    _ => None,
                };
                if da_secao != secao {
                    secao = da_secao;
                    titulo_da_secao(ui, tokens, da_secao.unwrap_or_default(), so_icone);
                }
                let parada = |nome: &String| retrato.estado.filas.iter().any(|fila| &fila.nome == nome && !fila.ligada);
                let com_parada;
                let (icone, cor, texto) = match &filtro {
                    Filtro::Todos => (icones::TODOS, tokens.texto, "Todos"),
                    Filtro::Andando => (icones::BAIXANDO, tokens.laranja_texto, "Ativos"),
                    Filtro::NaFila => (icones::NA_FILA, tokens.texto, "Na fila"),
                    Filtro::Pausados => (icones::PAUSADO, tokens.texto, "Pausados"),
                    Filtro::Concluidos => (icones::CONCLUIDO, tokens.ok, "Concluídos"),
                    Filtro::ComErro => (icones::ERRO, tokens.erro, "Com erro"),
                    Filtro::Categoria(nome) => (componentes::icone_da_categoria(nome), tokens.texto_2, nome.as_str()),
                    Filtro::Fila(nome) if parada(nome) => {
                        com_parada = format!("{nome} (parada)");
                        (icones::PAUSADO, tokens.texto_2, com_parada.as_str())
                    }
                    Filtro::Fila(nome) => (icones::FILA, tokens.texto_2, nome.as_str()),
                };
                let escolhida = self.filtro == filtro;
                if aba(ui, tokens, &Aba { icone, cor, texto, quantos, escolhida, so_icone }).clicked() {
                    self.filtro = filtro;
                }
            }
        });
    }

    fn centro(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato) {
        // A barra de rolagem ocupa lugar: cabeçalho e linhas usam a mesma largura.
        let largura = ui.available_width() - ui.spacing().scroll.bar_width;
        if let Some(ordem) = lista::cabecalho(ui, tokens, self.ordem, largura) {
            self.ordem = ordem;
        }
        if self.vista.posicoes.is_empty() {
            meio(ui, 90.0, |ui| {
                titulo(ui, tokens, "Nada neste filtro");
                ui.add_space(16.0);
                if botao(ui, tokens, Peso::Comum, icones::TODOS, "Mostrar todos").clicked() {
                    self.filtro = Filtro::Todos;
                }
            });
            return;
        }
        self.linhas(ui, tokens, retrato);
    }

    fn linhas(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato) {
        let total = self.vista.posicoes.len();
        let mut rolavel = ScrollArea::vertical()
            .id_salt("lista")
            .auto_shrink(false)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible);
        if let Some(indice) = self.rolagem.mostrar.take() {
            let topo = indice as f32 * ALTURA;
            let atual = self.rolagem.atual;
            let novo = atual.clamp((topo + ALTURA - ui.available_height()).max(0.0), topo);
            if novo != atual {
                rolavel = rolavel.vertical_scroll_offset(novo);
            }
        }
        let reduzir_movimento = retrato.estado.ajustes.reduzir_movimento;
        let (ids, posicoes) = (&self.vista.ids, &self.vista.posicoes);
        let (selecao, cortes) = (&mut self.selecao, &mut self.cortes);
        let mut voltar_ao_cursor = false;
        let saida = ui
            .scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |no| {
                    no.set_role(Role::Grid);
                    no.set_label("Downloads");
                    no.set_row_count(total);
                    no.set_multiselectable();
                });
                rolavel.show_rows(ui, ALTURA, total, |ui, visiveis| {
                    // O Tab entra pela linha do cursor ou, se ela não está à vista, pela primeira,
                    // que devolve o foco ao cursor: as teclas agem nele.
                    let cursor = selecao.cursor.and_then(|cursor| {
                        ids[visiveis.clone()]
                            .iter()
                            .position(|id| *id == cursor)
                            .map(|posicao| visiveis.start + posicao)
                    });
                    let focavel = cursor.unwrap_or(visiveis.start);
                    for indice in visiveis {
                        let Some(download) = retrato.estado.downloads.get(posicoes[indice]) else { continue };
                        let id = download.id;
                        let dados = Linha {
                            download,
                            ritmo: retrato.ritmos.get(&id),
                            posicao: indice,
                            selecionada: selecao.ids.contains(&id),
                            focavel: indice == focavel,
                        };
                        let resposta = lista::linha(ui, tokens, cortes, &dados, reduzir_movimento);
                        if resposta.clicked() {
                            let teclas = ui.input(|entrada| entrada.modifiers);
                            if teclas.shift {
                                selecao.estender(id, ids);
                            } else if teclas.command {
                                selecao.alternar(id);
                            } else {
                                selecao.so(id);
                            }
                            resposta.request_focus();
                        } else if resposta.gained_focus() {
                            // Sem direção, foi o leitor de tela que escolheu esta linha.
                            let por_tab = resposta.focused_via() != Some(FocusDirection::None);
                            let alvo = selecao.cursor.filter(|_| por_tab).unwrap_or(id);
                            if selecao.ids.is_empty() || selecao.cursor != Some(alvo) {
                                selecao.so(alvo);
                            }
                            voltar_ao_cursor = alvo != id;
                        }
                    }
                })
            })
            .inner;
        componentes::nomear_rolagem(ui, saida.id, "Rolar os downloads");
        self.rolagem.atual = saida.state.clamped_offset().y;
        self.rolagem.altura = saida.inner_rect.height();
        if voltar_ao_cursor {
            self.voltar_ao_cursor(ui.ctx());
            // Sem mostrar nem anunciar o foco na linha de passagem.
            ui.ctx().request_discard("foco de volta ao cursor");
        }
    }

    fn vazia(&mut self, ui: &mut Ui, tokens: &Tokens) {
        meio(ui, 190.0, |ui| {
            barra_por_encher(ui, tokens);
            ui.add_space(24.0);
            titulo(ui, tokens, "Nenhum download ainda");
            ui.add_space(6.0);
            let instrucao = "Cole aqui o endereço de um arquivo. Ele baixa em vários trechos ao mesmo tempo.";
            ui.label(RichText::new(instrucao).color(tokens.texto_2));
            ui.add_space(20.0);
            if botao(ui, tokens, Peso::Principal, icones::ADICIONAR, "Adicionar download").clicked() {
                self.abrir_adicionar(ui.ctx(), String::new());
            }
        });
    }

    fn rodape(&mut self, ui: &mut Ui, tokens: &Tokens, quadro: &Quadro, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        let velocidade = retrato.ritmos.values().map(|ritmo| ritmo.velocidade).sum();
        let andando = |download: &&Download| matches!(download.situacao, Situacao::Conectando | Situacao::Baixando);
        let ativos = retrato.estado.downloads.iter().filter(andando).count();
        let limite = retrato.estado.ajustes.limite.map_or_else(
            || "sem limite de velocidade".to_owned(),
            |limite| format!("limite de {}", formato::velocidade(limite.get())),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            // Largura fixa: o número muda o tempo todo e o resto não pode andar.
            let (area, resposta) = ui.allocate_exact_size(Vec2::new(104.0, ALTURA), Sense::hover());
            let texto = formato::velocidade(velocidade);
            resposta.widget_info(|| WidgetInfo::labeled(Role::Status, true, format!("Velocidade total: {texto}")));
            let centro = pos2(area.left() + 8.0, area.center().y);
            componentes::desenhar_icone(ui, centro, icones::BAIXANDO, tokens.laranja_texto);
            let numero = ui.painter().layout_no_wrap(texto.clone(), tema::numero_forte(), tokens.texto);
            componentes::texto_centrado(ui, area.left() + 22.0, area, numero, tokens.texto);
            let legenda = |texto: String| RichText::new(texto).font(tema::legenda()).color(tokens.texto_2);
            ui.label(legenda(match ativos {
                0 => "nenhum ativo".to_owned(),
                1 => "1 ativo".to_owned(),
                _ => format!("{ativos} ativos"),
            }));
            let recado = quadro.queixa.as_deref().map(formato::frase).or_else(|| self.recado.clone());
            if recado.is_none() {
                ui.label(legenda(limite));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                self.estado_da_api(ui, tokens, &quadro.api, retrato);
                let Some(recado) = recado else { return };
                if botao_de_icone(ui, tokens, icones::FECHAR, "Dispensar aviso").clicked() {
                    self.recado = None;
                    pedidos.push(Pedido::EsquecerQueixa);
                }
                let cor = tokens.erro;
                // Sobra para o ícone e para uma folga até o texto da esquerda.
                let largura = (ui.available_width() - 44.0).max(0.0);
                let da_direita = Layout::right_to_left(Align::Center);
                ui.allocate_ui_with_layout(Vec2::new(largura, ALTURA), da_direita, |ui| {
                    let resposta = componentes::linha_de_texto(ui, &recado, tema::corpo(), cor);
                    componentes::anunciar(ui, &resposta, &recado);
                });
                let (area, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                componentes::desenhar_icone(ui, area.center(), icones::ALERTA, cor);
            });
        });
    }

    /// Onde a extensão acha esta janela, ou por que não acha. Leva aos ajustes.
    fn estado_da_api(&mut self, ui: &mut Ui, tokens: &Tokens, api: &EstadoDaApi, retrato: &Retrato) {
        let (icone, texto) = match api {
            EstadoDaApi::Desligada => return,
            EstadoDaApi::NoAr { porta, .. } => (icones::EXTENSAO, format!("Extensão em 127.0.0.1:{porta}")),
            EstadoDaApi::Falhou { porta, .. } => (icones::ALERTA, format!("Porta {porta} não abriu")),
        };
        if botao(ui, tokens, Peso::Discreto, icone, &texto).clicked() {
            self.abrir_ajustes(ui.ctx(), retrato);
        }
    }

    fn painel(&mut self, ui: &mut Ui, tokens: &Tokens, retrato: &Retrato, pedidos: &mut Vec<Pedido>) {
        let mut escolhidos = self.selecionados(retrato);
        let (primeiro, outros) = (escolhidos.next(), escolhidos.count());
        match (primeiro, outros) {
            (None, _) => meio(ui, 20.0, |ui| {
                ui.label(RichText::new("Selecione um download para ver os trechos.").color(tokens.texto_2));
            }),
            (Some(download), 0) => {
                let download = download.clone();
                detalhe::desenhar(ui, tokens, &mut self.cortes, retrato, &download, pedidos);
            }
            (Some(_), outros) => {
                let baixados = self.selecionados(retrato).map(|download| download.baixados).sum();
                titulo(ui, tokens, &format!("{} downloads selecionados", outros + 1));
                ui.add_space(4.0);
                let soma = format!("{} baixados no total", formato::bytes(baixados));
                ui.label(RichText::new(soma).color(tokens.texto_2));
            }
        }
    }

    fn dialogos(
        &mut self,
        ui: &mut Ui,
        tokens: &Tokens,
        quadro: &Quadro,
        retrato: &Retrato,
        pedidos: &mut Vec<Pedido>,
    ) {
        let Some(mut dialogo) = self.dialogo.take() else { return };
        let fechou = match &mut dialogo {
            Dialogo::Adicionar(adicionar) => {
                let do_estado = (&retrato.estado.ajustes, retrato.estado.filas.as_slice());
                let fim = adicionar.desenhar(ui, tokens, quadro.resposta.as_ref(), do_estado, pedidos);
                if let adicionar::Fim::Entrou(id) = fim {
                    self.mostrar(id, retrato);
                }
                fim != adicionar::Fim::Aberto
            }
            Dialogo::Remover { apagar_parcial } => {
                let escolhidos: Vec<&Download> = self.selecionados(retrato).collect();
                remover::desenhar(ui, tokens, &escolhidos, apagar_parcial, pedidos)
            }
            Dialogo::Filas(filas) => filas.desenhar(ui, tokens, quadro.resposta.as_ref(), retrato, pedidos),
            Dialogo::Categorias(categorias) => {
                categorias.desenhar(ui, tokens, quadro.resposta.as_ref(), retrato, pedidos)
            }
            Dialogo::Ajustes(formulario) => {
                formulario.desenhar(ui, tokens, quadro.resposta.as_ref(), &quadro.api, pedidos)
            }
        };
        if fechou {
            self.dialogo_fechou = true;
            ui.ctx().request_repaint();
        } else {
            self.dialogo = Some(dialogo);
        }
    }

    /// Leva a lista até um download que acabou de entrar.
    fn mostrar(&mut self, id: u64, retrato: &Retrato) {
        let entrou = retrato.estado.downloads.iter().find(|download| download.id == id);
        if entrou.is_some_and(|download| !self.filtro.aceita(download, &retrato.estado.categorias)) {
            self.filtro = Filtro::Todos;
        }
        self.ja_selecionou = true;
        self.selecao.so(id);
        self.rolagem.mostrar = self.vista.ids.iter().position(|mostrado| *mostrado == id);
    }

    /// A pasta que a pessoa escolheu no diálogo do sistema.
    pub fn escolher_pasta(&mut self, pasta: &std::path::Path) {
        let campo = match &mut self.dialogo {
            Some(Dialogo::Adicionar(adicionar)) => &mut adicionar.pasta,
            Some(Dialogo::Categorias(categorias)) => &mut categorias.pasta,
            Some(Dialogo::Ajustes(formulario)) => &mut formulario.pasta,
            _ => return,
        };
        *campo = formato::caminho_curto(pasta);
    }
}

fn divisa(ui: &mut Ui, tokens: &Tokens) {
    let (area, _) = ui.allocate_exact_size(Vec2::new(1.0, ALTURA), Sense::hover());
    ui.painter().vline(area.center().x, area.y_range().shrink(4.0), (1.0, tokens.borda));
}

fn titulo_da_secao(ui: &mut Ui, tokens: &Tokens, texto: &str, so_icone: bool) {
    if so_icone {
        let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
        ui.painter().hline(area.x_range(), area.center().y, (1.0, tokens.borda));
        return;
    }
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(texto).font(tema::legenda()).color(tokens.texto_2));
    });
}

fn titulo(ui: &mut Ui, tokens: &Tokens, texto: &str) {
    ui.label(RichText::new(texto).font(tema::titulo()).color(tokens.texto));
}

/// Coluna centrada na área que sobra. `altura` é a do conteúdo.
fn meio(ui: &mut Ui, altura: f32, conteudo: impl FnOnce(&mut Ui)) {
    // Um pouco acima do centro exato, que aos olhos parece baixo.
    ui.add_space((ui.available_height() - altura).max(0.0) * 0.45);
    ui.vertical_centered(conteudo);
}

/// O arquivo antes do primeiro byte: a barra já cortada. Enfeite, fora da árvore de acessibilidade.
fn barra_por_encher(ui: &mut Ui, tokens: &Tokens) {
    const TRECHOS: usize = 8;
    let largura = (ui.available_width() - 64.0).min(560.0);
    let (area, _) = ui.allocate_exact_size(Vec2::new(largura, 44.0), Sense::hover());
    ui.painter().rect_filled(area, 2.0, tokens.trilho);
    for corte in 1..TRECHOS {
        let x = area.left() + largura * corte as f32 / TRECHOS as f32;
        ui.painter().vline(x, area.y_range(), (3.0, tokens.superficie));
    }
}

/// Duas janelas na mesma lista escreveriam uma por cima da outra: esta só avisa e sai.
fn ja_aberto(ui: &mut Ui, tokens: &Tokens, pedidos: &mut Vec<Pedido>) {
    meio(ui, 140.0, |ui| {
        titulo(ui, tokens, "O Puxa já está aberto");
        ui.add_space(6.0);
        let motivo = "Outra janela, ou um comando puxa, está usando a sua lista.";
        let resposta = ui.label(RichText::new(motivo).color(tokens.texto));
        componentes::anunciar(ui, &resposta, motivo);
        ui.add_space(6.0);
        let saida = "Use aquela, ou feche-a e abra o Puxa de novo. Nada foi alterado.";
        ui.label(RichText::new(saida).color(tokens.texto_2));
        ui.add_space(20.0);
        if botao(ui, tokens, Peso::Principal, icones::FECHAR, "Fechar").clicked() {
            pedidos.push(Pedido::Fechar);
        }
    });
}

fn nao_abriu(ui: &mut Ui, tokens: &Tokens, motivo: &str) {
    meio(ui, 120.0, |ui| {
        titulo(ui, tokens, "A lista não abriu");
        ui.add_space(6.0);
        let resposta = ui.label(RichText::new(motivo).color(tokens.erro));
        componentes::anunciar(ui, &resposta, motivo);
        ui.add_space(6.0);
        let saida = "Nada foi alterado. Feche esta janela, resolva o motivo e abra o Puxa de novo.";
        ui.label(RichText::new(saida).color(tokens.texto_2));
    });
}
