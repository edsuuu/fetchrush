//! Tokens dos dois temas, fontes embutidas e o estilo que o egui usa.

use std::sync::Arc;

use eframe::egui::style::{ScrollAnimation, ScrollStyle, WidgetVisuals};
use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style, TextStyle,
    Theme, Vec2, Visuals,
};
use puxa_motor::dominio::estado::Tema;

/// Cores com papel. Nenhuma outra cor é escrita fora deste arquivo.
#[derive(Debug)]
pub struct Tokens {
    pub fundo: Color32,
    pub superficie: Color32,
    /// Seleção e cabeçalho: o pior caso de contraste.
    pub superficie_2: Color32,
    /// Divisória. Não carrega informação.
    pub borda: Color32,
    pub borda_controle: Color32,
    pub texto: Color32,
    pub texto_2: Color32,
    /// O que chegou da rede e o botão principal.
    pub laranja: Color32,
    pub sobre_laranja: Color32,
    /// Foco, aviso e número em destaque.
    pub laranja_texto: Color32,
    /// A barra do arquivo antes de encher. Escura nos dois temas.
    pub trilho: Color32,
    /// Trecho que chegou, num download que não está andando.
    pub trecho_parado: Color32,
    pub trecho_pronto: Color32,
    /// A ponta de um trecho que está recebendo.
    pub ponta: Color32,
    pub ok: Color32,
    pub erro: Color32,
}

const fn cor(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static ESCURO: Tokens = Tokens {
    fundo: cor(0x0E0E0E),
    superficie: cor(0x171717),
    superficie_2: cor(0x1F1F1F),
    borda: cor(0x2E2E2E),
    borda_controle: cor(0x7A7A7A),
    texto: cor(0xF2F2F2),
    texto_2: cor(0xA8A8A8),
    laranja: cor(0xFF6A00),
    sobre_laranja: cor(0x0E0E0E),
    laranja_texto: cor(0xFF6A00),
    trilho: cor(0x363636),
    trecho_parado: cor(0x9A9A9A),
    trecho_pronto: cor(0x4CC38A),
    ponta: cor(0xFFD9BF),
    ok: cor(0x4CC38A),
    erro: cor(0xFF6B5E),
};

static CLARO: Tokens = Tokens {
    fundo: cor(0xFAFAFA),
    superficie: cor(0xFFFFFF),
    superficie_2: cor(0xF0F0F0),
    borda: cor(0xDADADA),
    borda_controle: cor(0x767676),
    texto: cor(0x141414),
    texto_2: cor(0x5C5C5C),
    laranja: cor(0xFF6A00),
    sobre_laranja: cor(0x0E0E0E),
    laranja_texto: cor(0xB84700),
    trilho: cor(0x141414),
    trecho_parado: cor(0x8A8A8A),
    trecho_pronto: cor(0x4CC38A),
    ponta: cor(0xFFD9BF),
    ok: cor(0x18794E),
    erro: cor(0xC62A1F),
};

pub fn tokens(tema: Tema) -> &'static Tokens {
    match tema {
        Tema::Escuro => &ESCURO,
        Tema::Claro => &CLARO,
    }
}

/// Escurece a janela atrás de um diálogo, nos dois temas.
pub const CORTINA: Color32 = Color32::from_black_alpha(140);
pub const RAIO: CornerRadius = CornerRadius::same(4);
/// Altura da linha da lista, do cabeçalho e dos controles.
pub const ALTURA: f32 = 28.0;

const FORTE: &str = "forte";
const TITULO: &str = "titulo";
const NUMERO_FORTE: &str = "numero-forte";
const ICONE: &str = "icone";

pub fn legenda() -> FontId {
    FontId::proportional(12.0)
}

pub fn corpo() -> FontId {
    FontId::proportional(13.0)
}

pub fn enfase() -> FontId {
    FontId::new(13.0, FontFamily::Name(FORTE.into()))
}

pub fn titulo() -> FontId {
    FontId::new(22.0, FontFamily::Name(TITULO.into()))
}

pub fn numero() -> FontId {
    FontId::monospace(12.0)
}

pub fn numero_forte() -> FontId {
    FontId::new(12.0, FontFamily::Name(NUMERO_FORTE.into()))
}

pub fn icone(tamanho: f32) -> FontId {
    FontId::new(tamanho, FontFamily::Name(ICONE.into()))
}

/// Registra as fontes. Valem a partir do próximo passo do egui.
pub fn instalar_fontes(contexto: &Context) {
    macro_rules! fonte {
        ($nome:literal) => {
            ($nome, include_bytes!(concat!("../../../assets/", $nome, ".ttf")).as_slice())
        };
    }
    let texto = fonte!("fontes/IBMPlexSans-Regular");
    let familias = [
        (FontFamily::Proportional, vec![texto]),
        (FontFamily::Name(FORTE.into()), vec![fonte!("fontes/IBMPlexSans-SemiBold")]),
        (
            FontFamily::Name(TITULO.into()),
            vec![fonte!("fontes/BigShouldersDisplay-ExtraBold"), fonte!("fontes/BigShouldersDisplay-ExtraBold-ext")],
        ),
        (
            FontFamily::Monospace,
            vec![fonte!("fontes/IBMPlexMono-Regular"), fonte!("fontes/IBMPlexMono-Regular-ext"), texto],
        ),
        (
            FontFamily::Name(NUMERO_FORTE.into()),
            vec![fonte!("fontes/IBMPlexMono-Medium"), fonte!("fontes/IBMPlexMono-Medium-ext")],
        ),
        (FontFamily::Name(ICONE.into()), vec![fonte!("icones/Phosphor")]),
    ];
    let mut fontes = FontDefinitions::empty();
    for (familia, mut arquivos) in familias {
        // O Plex Sans tem grego e cirílico, que as outras não têm.
        if !arquivos.contains(&texto) {
            arquivos.push(texto);
        }
        let nomes = arquivos.iter().map(|(nome, _)| (*nome).to_owned()).collect();
        fontes.families.insert(familia, nomes);
        for (nome, dados) in arquivos {
            fontes.font_data.entry(nome.to_owned()).or_insert_with(|| Arc::new(FontData::from_static(dados)));
        }
    }
    contexto.set_fonts(fontes);
}

/// Aplica o tema ao egui. A `Tela` só chama quando a escolha muda.
pub fn aplicar(contexto: &Context, tema: Tema, reduzir_movimento: bool) {
    let (do_egui, mut visual) = match tema {
        Tema::Escuro => (Theme::Dark, Visuals::dark()),
        Tema::Claro => (Theme::Light, Visuals::light()),
    };
    vestir(&mut visual, tokens(tema));
    visual.text_cursor.stroke = Stroke::new(2.0, tokens(tema).laranja_texto);
    visual.text_cursor.blink = !reduzir_movimento;
    contexto.set_theme(do_egui);
    contexto.all_styles_mut(|estilo| {
        estilo.visuals = visual.clone();
        medidas(estilo);
        let padrao = Style::default();
        (estilo.animation_time, estilo.scroll_animation) = if reduzir_movimento {
            (0.0, ScrollAnimation::none())
        } else {
            (padrao.animation_time, padrao.scroll_animation)
        };
    });
}

fn medidas(estilo: &mut Style) {
    estilo.text_styles = [
        (TextStyle::Small, legenda()),
        (TextStyle::Body, corpo()),
        (TextStyle::Button, corpo()),
        (TextStyle::Monospace, numero()),
        (TextStyle::Heading, titulo()),
    ]
    .into();
    estilo.spacing.item_spacing = Vec2::splat(8.0);
    estilo.spacing.interact_size.y = ALTURA;
    estilo.spacing.icon_width = 16.0;
    estilo.spacing.icon_width_inner = 10.0;
    estilo.spacing.icon_spacing = 8.0;
    estilo.spacing.scroll = ScrollStyle::solid();
    estilo.spacing.scroll.bar_inner_margin = 0.0;
    estilo.spacing.scroll.bar_width = 10.0;
    estilo.interaction.selectable_labels = false;
}

fn vestir(visual: &mut Visuals, tokens: &Tokens) {
    let controle = |fundo, borda| WidgetVisuals {
        bg_fill: fundo,
        weak_bg_fill: fundo,
        bg_stroke: Stroke::new(1.0, borda),
        corner_radius: RAIO,
        fg_stroke: Stroke::new(1.5, tokens.texto),
        expansion: 0.0,
    };
    visual.widgets.noninteractive = controle(tokens.superficie, tokens.borda);
    visual.widgets.inactive = controle(tokens.superficie, tokens.borda_controle);
    visual.widgets.hovered = controle(tokens.superficie_2, tokens.texto_2);
    visual.widgets.active = controle(tokens.superficie_2, tokens.laranja_texto);
    visual.widgets.open = visual.widgets.hovered;
    visual.selection.bg_fill = tokens.laranja.gamma_multiply(0.35);
    visual.selection.stroke = Stroke::new(2.0, tokens.laranja_texto);
    visual.weak_text_color = Some(tokens.texto_2);
    visual.hyperlink_color = tokens.laranja_texto;
    visual.warn_fg_color = tokens.laranja_texto;
    visual.error_fg_color = tokens.erro;
    visual.extreme_bg_color = tokens.superficie;
    visual.faint_bg_color = tokens.superficie_2;
    visual.panel_fill = tokens.fundo;
    visual.window_fill = tokens.superficie;
    visual.window_stroke = Stroke::new(1.0, tokens.borda_controle);
    visual.window_corner_radius = RAIO;
    visual.menu_corner_radius = RAIO;
    visual.window_shadow = Shadow::NONE;
    visual.popup_shadow = Shadow::NONE;
}

#[cfg(test)]
mod testes {
    use super::*;

    fn luminancia(cor: Color32) -> f64 {
        let canal = |valor: u8| {
            let valor = f64::from(valor) / 255.0;
            if valor <= 0.04045 { valor / 12.92 } else { ((valor + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * canal(cor.r()) + 0.7152 * canal(cor.g()) + 0.0722 * canal(cor.b())
    }

    fn contraste(uma: Color32, outra: Color32) -> f64 {
        let (uma, outra) = (luminancia(uma), luminancia(outra));
        (uma.max(outra) + 0.05) / (uma.min(outra) + 0.05)
    }

    #[test]
    fn a_conta_do_contraste_bate_com_os_extremos_da_wcag() {
        assert!((contraste(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        // #767676 sobre branco é o cinza mais claro que passa em AA.
        assert!((contraste(cor(0x767676), Color32::WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn texto_passa_de_4_5_e_controle_foco_e_mapa_passam_de_3() {
        for tema in [Tema::Escuro, Tema::Claro] {
            let cores = tokens(tema);
            let mut pares = vec![(cores.sobre_laranja, cores.laranja, 4.5)];
            for fundo in [cores.fundo, cores.superficie, cores.superficie_2] {
                let textos = [cores.texto, cores.texto_2, cores.laranja_texto, cores.ok, cores.erro];
                pares.extend(textos.map(|texto| (texto, fundo, 4.5)));
                pares.push((cores.borda_controle, fundo, 3.0));
            }
            let enchimentos = [cores.laranja, cores.trecho_parado, cores.trecho_pronto];
            pares.extend(enchimentos.map(|cheio| (cheio, cores.trilho, 3.0)));
            for (frente, fundo, minimo) in pares {
                let razao = contraste(frente, fundo);
                assert!(razao >= minimo, "{tema:?}: {frente:?} sobre {fundo:?} dá {razao:.2}, mínimo {minimo}");
            }
        }
    }
}
