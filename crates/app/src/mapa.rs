//! O arquivo como uma barra preta cortada em trechos que enchem ao mesmo tempo.

use std::collections::HashMap;

use eframe::egui::{Color32, Id, Painter, Rect, Ui, Vec2, lerp, pos2, remap_clamp};
use puxa_motor::Faixa;
use puxa_motor::dominio::estado::{Download, Situacao};

use crate::tema::Tokens;

/// Quanto dura o corte de um trecho dividido.
const CORTE: f64 = 0.45;
/// Fração da barra que a faixa de tamanho desconhecido ocupa, e voltas por segundo.
const FAIXA: f32 = 0.22;
const VOLTAS: f64 = 0.3;

/// O que já foi visto de cada download, para saber que corte é novo.
#[derive(Debug, Default)]
pub struct Cortes {
    /// Por download, o início de cada trecho e quando ele apareceu.
    vistos: HashMap<u64, HashMap<u64, f64>>,
}

impl Cortes {
    /// Quanto do corte já aconteceu, de 0 a 1. Na primeira vez que o download aparece, tudo.
    fn andamento(&mut self, download: &Download, agora: f64) -> Vec<f32> {
        let novo = !self.vistos.contains_key(&download.id);
        let vistos = self.vistos.entry(download.id).or_default();
        // Recomeçou ou foi trocado: os cortes de antes não valem mais.
        vistos.retain(|inicio, _| download.trechos.iter().any(|faixa| faixa.inicio == *inicio));
        let sem_historia = novo || vistos.is_empty();
        let quando =
            |faixa: &Faixa| *vistos.entry(faixa.inicio).or_insert(if sem_historia { f64::NEG_INFINITY } else { agora });
        let andamento = |desde: f64| ((agora - desde) / CORTE).clamp(0.0, 1.0) as f32;
        download.trechos.iter().map(quando).map(andamento).collect()
    }
}

/// Onde a barra é desenhada e com o que por trás.
pub struct Lugar {
    pub area: Rect,
    /// A cor que aparece no corte.
    pub atras: Color32,
    pub corte: f32,
}

/// `recebendo` é o que está chegando agora, por trecho. Vazio quando nada chega.
pub fn desenhar(
    ui: &Ui,
    tokens: &Tokens,
    cortes: &mut Cortes,
    lugar: &Lugar,
    download: &Download,
    recebendo: impl Fn(&Faixa) -> bool,
    reduzir_movimento: bool,
) {
    let Lugar { area, atras, corte } = *lugar;
    let pintor = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    pintor.rect_filled(area, 2.0, tokens.trilho);
    let cor = cor_do_trecho(&download.situacao, tokens);
    if matches!(download.situacao, Situacao::Concluido { .. }) {
        // Inteiro de novo, sem corte.
        pintor.rect_filled(area, 2.0, cor);
        return;
    }
    let total = match download.total {
        Some(total) if total > 0 => total as f32,
        Some(_) => return,
        None => {
            let chegando = download.situacao == Situacao::Baixando && download.trechos.iter().any(recebendo);
            if download.baixados > 0 || download.situacao == Situacao::Baixando {
                andar(ui, &pintor, area, cor, chegando && !reduzir_movimento);
            }
            return;
        }
    };
    let x = |byte: u64| area.left() + area.width() * byte as f32 / total;
    let agora = ui.input(|entrada| entrada.time);
    let andamentos =
        if reduzir_movimento { vec![1.0; download.trechos.len()] } else { cortes.andamento(download, agora) };
    for faixa in &download.trechos {
        let cheio = Rect::from_min_max(pos2(x(faixa.inicio), area.top()), pos2(x(faixa.posicao), area.bottom()));
        if cheio.width() <= 0.0 {
            continue;
        }
        pintor.rect_filled(cheio, 0.0, cor);
        if faixa.posicao < faixa.fim && recebendo(faixa) {
            let ponta = Rect::from_min_max(pos2((cheio.right() - 2.0).max(cheio.left()), cheio.top()), cheio.max);
            pintor.rect_filled(ponta, 0.0, tokens.ponta);
        }
    }
    let mut cortando = false;
    for (faixa, andamento) in download.trechos.iter().zip(andamentos) {
        if faixa.inicio == 0 {
            continue;
        }
        let centro = pos2(x(faixa.inicio), area.center().y);
        if andamento < 1.0 {
            // A lâmina desce clara e larga, e fecha no vão que fica.
            cortando = true;
            let altura = area.height() * remap_clamp(andamento, 0.0..=0.5, 0.0..=1.0);
            let largura = lerp(corte + 4.0..=corte, remap_clamp(andamento, 0.5..=1.0, 0.0..=1.0));
            let lamina = Rect::from_min_size(pos2(centro.x - largura / 2.0, area.top()), Vec2::new(largura, altura));
            pintor.rect_filled(lamina, 0.0, tokens.ponta.lerp_to_gamma(atras, andamento));
        } else {
            pintor.rect_filled(Rect::from_center_size(centro, Vec2::new(corte, area.height())), 0.0, atras);
        }
    }
    if cortando {
        ui.ctx().request_repaint();
    }
}

/// Sem tamanho não há porcentagem: uma faixa anda enquanto chegam bytes e para quando eles param.
fn andar(ui: &Ui, pintor: &Painter, area: Rect, cor: Color32, anda: bool) {
    let id = Id::unique("faixa-sem-tamanho");
    let mut fase: f64 = ui.data(|dados| dados.get_temp(id)).unwrap_or(0.35);
    if anda {
        // Guardada para a faixa parar onde está, em vez de voltar ao começo.
        fase = (ui.input(|entrada| entrada.time) * VOLTAS).fract();
        ui.data_mut(|dados| dados.insert_temp(id, fase));
        ui.ctx().request_repaint();
    }
    let largura = area.width() * FAIXA;
    let x = lerp(area.left() - largura..=area.right(), fase as f32);
    pintor.rect_filled(Rect::from_min_size(pos2(x, area.top()), Vec2::new(largura, area.height())), 0.0, cor);
}

pub fn cor_do_trecho(situacao: &Situacao, tokens: &Tokens) -> Color32 {
    match situacao {
        Situacao::Concluido { .. } => tokens.trecho_pronto,
        Situacao::Baixando | Situacao::Conectando => tokens.laranja,
        Situacao::NaFila | Situacao::Pausado | Situacao::Erro { .. } => tokens.trecho_parado,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::exemplos::download;

    fn com_trechos(limites: &[(u64, u64)]) -> Download {
        let trechos = limites.iter().map(|&(inicio, fim)| Faixa { inicio, posicao: inicio, fim }).collect();
        Download { total: Some(100), trechos, ..download(7, "a.iso", Situacao::Baixando) }
    }

    #[test]
    fn so_o_trecho_que_nasceu_com_o_download_a_vista_e_cortado() {
        let mut cortes = Cortes::default();
        assert_eq!(cortes.andamento(&com_trechos(&[(0, 50), (50, 100)]), 10.0), [1.0, 1.0]);

        let dividido = com_trechos(&[(0, 50), (50, 75), (75, 100)]);
        assert_eq!(cortes.andamento(&dividido, 11.0), [1.0, 1.0, 0.0]);
        assert_eq!(cortes.andamento(&dividido, 11.0 + CORTE), [1.0, 1.0, 1.0]);

        assert_eq!(cortes.andamento(&com_trechos(&[(0, 100)]), 12.0), [1.0], "recomeçou com um trecho só");
    }
}
