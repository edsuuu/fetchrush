//! Tokens dos dois temas, fontes embutidas e o estilo que o egui usa.

use std::sync::Arc;

use eframe::egui::style::{ScrollAnimation, ScrollStyle, WidgetVisuals};
use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style,
    TextStyle, Vec2, Visuals,
};
use fetchrush_engine::domain::state::Theme;

/// Cores com papel. Nenhuma outra cor é escrita fora deste arquivo.
#[derive(Debug)]
pub struct Tokens {
    pub background: Color32,
    pub surface: Color32,
    /// Seleção e cabeçalho: o pior caso de contraste.
    pub surface_2: Color32,
    /// Divisória. Não carrega informação.
    pub border: Color32,
    pub control_border: Color32,
    pub text: Color32,
    pub text_2: Color32,
    /// O que chegou da rede e o botão principal.
    pub orange: Color32,
    pub on_orange: Color32,
    /// Foco, aviso e número em destaque.
    pub orange_text: Color32,
    /// A barra do arquivo antes de encher. Escura nos dois temas.
    pub track: Color32,
    /// Trecho que chegou, num download que não está andando.
    pub idle_segment: Color32,
    pub ready_segment: Color32,
    /// A ponta de um trecho que está recebendo.
    pub tip: Color32,
    pub ok: Color32,
    pub error: Color32,
}

const fn color(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static DARK: Tokens = Tokens {
    background: color(0x0E0E0E),
    surface: color(0x171717),
    surface_2: color(0x1F1F1F),
    border: color(0x2E2E2E),
    control_border: color(0x7A7A7A),
    text: color(0xF2F2F2),
    text_2: color(0xA8A8A8),
    orange: color(0xFF6A00),
    on_orange: color(0x0E0E0E),
    orange_text: color(0xFF6A00),
    track: color(0x363636),
    idle_segment: color(0x9A9A9A),
    ready_segment: color(0x4CC38A),
    tip: color(0xFFD9BF),
    ok: color(0x4CC38A),
    error: color(0xFF6B5E),
};

static LIGHT: Tokens = Tokens {
    background: color(0xFAFAFA),
    surface: color(0xFFFFFF),
    surface_2: color(0xF0F0F0),
    border: color(0xDADADA),
    control_border: color(0x767676),
    text: color(0x141414),
    text_2: color(0x5C5C5C),
    orange: color(0xFF6A00),
    on_orange: color(0x0E0E0E),
    orange_text: color(0xB84700),
    track: color(0x141414),
    idle_segment: color(0x8A8A8A),
    ready_segment: color(0x4CC38A),
    tip: color(0xFFD9BF),
    ok: color(0x18794E),
    error: color(0xC62A1F),
};

pub fn tokens(theme: Theme) -> &'static Tokens {
    match theme {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

/// Escurece a janela atrás de um diálogo, nos dois temas.
pub const BACKDROP: Color32 = Color32::from_black_alpha(140);
pub const RADIUS: CornerRadius = CornerRadius::same(4);
/// Altura da linha da lista, do cabeçalho e dos controles.
pub const HEIGHT: f32 = 28.0;

const STRONG: &str = "strong";
const TITLE: &str = "title";
const STRONG_NUMBER: &str = "strong-number";
const ICON: &str = "icon";

pub fn caption() -> FontId {
    FontId::proportional(12.0)
}

pub fn body() -> FontId {
    FontId::proportional(13.0)
}

pub fn emphasis() -> FontId {
    FontId::new(13.0, FontFamily::Name(STRONG.into()))
}

pub fn title() -> FontId {
    FontId::new(22.0, FontFamily::Name(TITLE.into()))
}

pub fn number() -> FontId {
    FontId::monospace(12.0)
}

pub fn strong_number() -> FontId {
    FontId::new(12.0, FontFamily::Name(STRONG_NUMBER.into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICON.into()))
}

/// Registra as fontes. Valem a partir do próximo passo do egui.
pub fn install_fonts(context: &Context) {
    macro_rules! font {
        ($name:literal) => {
            ($name, include_bytes!(concat!("../../../assets/", $name, ".ttf")).as_slice())
        };
    }
    let text = font!("fonts/IBMPlexSans-Regular");
    let families = [
        (FontFamily::Proportional, vec![text]),
        (FontFamily::Name(STRONG.into()), vec![font!("fonts/IBMPlexSans-SemiBold")]),
        (
            FontFamily::Name(TITLE.into()),
            vec![font!("fonts/BigShouldersDisplay-ExtraBold"), font!("fonts/BigShouldersDisplay-ExtraBold-ext")],
        ),
        (FontFamily::Monospace, vec![font!("fonts/IBMPlexMono-Regular"), font!("fonts/IBMPlexMono-Regular-ext"), text]),
        (
            FontFamily::Name(STRONG_NUMBER.into()),
            vec![font!("fonts/IBMPlexMono-Medium"), font!("fonts/IBMPlexMono-Medium-ext")],
        ),
        (FontFamily::Name(ICON.into()), vec![font!("icons/Phosphor")]),
    ];
    let mut fonts = FontDefinitions::empty();
    for (family, mut files) in families {
        // O Plex Sans tem grego e cirílico, que as outras não têm.
        if !files.contains(&text) {
            files.push(text);
        }
        let names = files.iter().map(|(name, _)| (*name).to_owned()).collect();
        fonts.families.insert(family, names);
        for (name, data) in files {
            fonts.font_data.entry(name.to_owned()).or_insert_with(|| Arc::new(FontData::from_static(data)));
        }
    }
    context.set_fonts(fonts);
}

/// Aplica o tema ao egui. A `Screen` só chama quando a escolha muda.
pub fn apply(context: &Context, theme: Theme, reduce_motion: bool) {
    let (egui_theme, mut visuals) = match theme {
        Theme::Dark => (egui::Theme::Dark, Visuals::dark()),
        Theme::Light => (egui::Theme::Light, Visuals::light()),
    };
    dress(&mut visuals, tokens(theme));
    visuals.text_cursor.stroke = Stroke::new(2.0, tokens(theme).orange_text);
    visuals.text_cursor.blink = !reduce_motion;
    context.set_theme(egui_theme);
    context.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        metrics(style);
        let defaults = Style::default();
        (style.animation_time, style.scroll_animation) = if reduce_motion {
            (0.0, ScrollAnimation::none())
        } else {
            (defaults.animation_time, defaults.scroll_animation)
        };
    });
}

fn metrics(style: &mut Style) {
    style.text_styles = [
        (TextStyle::Small, caption()),
        (TextStyle::Body, body()),
        (TextStyle::Button, body()),
        (TextStyle::Monospace, number()),
        (TextStyle::Heading, title()),
    ]
    .into();
    style.spacing.item_spacing = Vec2::splat(8.0);
    style.spacing.interact_size.y = HEIGHT;
    style.spacing.icon_width = 16.0;
    style.spacing.icon_width_inner = 10.0;
    style.spacing.icon_spacing = 8.0;
    style.spacing.scroll = ScrollStyle::solid();
    style.spacing.scroll.bar_inner_margin = 0.0;
    style.spacing.scroll.bar_width = 10.0;
    style.interaction.selectable_labels = false;
}

fn dress(visuals: &mut Visuals, tokens: &Tokens) {
    let control = |background, border| WidgetVisuals {
        bg_fill: background,
        weak_bg_fill: background,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: RADIUS,
        fg_stroke: Stroke::new(1.5, tokens.text),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = control(tokens.surface, tokens.border);
    visuals.widgets.inactive = control(tokens.surface, tokens.control_border);
    visuals.widgets.hovered = control(tokens.surface_2, tokens.text_2);
    visuals.widgets.active = control(tokens.surface_2, tokens.orange_text);
    visuals.widgets.open = visuals.widgets.hovered;
    visuals.selection.bg_fill = tokens.orange.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(2.0, tokens.orange_text);
    visuals.weak_text_color = Some(tokens.text_2);
    visuals.hyperlink_color = tokens.orange_text;
    visuals.warn_fg_color = tokens.orange_text;
    visuals.error_fg_color = tokens.error;
    visuals.extreme_bg_color = tokens.surface;
    visuals.faint_bg_color = tokens.surface_2;
    visuals.panel_fill = tokens.background;
    visuals.window_fill = tokens.surface;
    visuals.window_stroke = Stroke::new(1.0, tokens.control_border);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(one: Color32, other: Color32) -> f64 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn contrast_math_matches_the_wcag_extremes() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        // #767676 sobre branco é o cinza mais claro que passa em AA.
        assert!((contrast(color(0x767676), Color32::WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn text_exceeds_4_5_and_control_focus_and_map_exceed_3() {
        for theme in [Theme::Dark, Theme::Light] {
            let colors = tokens(theme);
            let mut pairs = vec![(colors.on_orange, colors.orange, 4.5)];
            for background in [colors.background, colors.surface, colors.surface_2] {
                let texts = [colors.text, colors.text_2, colors.orange_text, colors.ok, colors.error];
                pairs.extend(texts.map(|text| (text, background, 4.5)));
                pairs.push((colors.control_border, background, 3.0));
            }
            let fills = [colors.orange, colors.idle_segment, colors.ready_segment];
            pairs.extend(fills.map(|filled| (filled, colors.track, 3.0)));
            for (foreground, background, minimum) in pairs {
                let ratio = contrast(foreground, background);
                assert!(
                    ratio >= minimum,
                    "{theme:?}: {foreground:?} sobre {background:?} dá {ratio:.2}, mínimo {minimum}"
                );
            }
        }
    }
}
