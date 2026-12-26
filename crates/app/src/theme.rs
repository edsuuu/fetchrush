//! Tokens dos dois temas, fontes embutidas e o estilo que o egui usa.

use std::sync::Arc;

use eframe::egui::style::{ScrollAnimation, ScrollStyle, WidgetVisuals};
use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style,
    TextStyle, Vec2, Visuals,
};
use fetchrush_engine::domain::state::Theme;

/// As seis cores da folha de desenho, a mesma da página, e dois tons tirados delas. Nenhuma outra cor é
/// escrita fora deste arquivo: aviso e erro usam ícone, texto forte e hachura.
#[derive(Debug)]
pub struct Tokens {
    pub background: Color32,
    pub text: Color32,
    pub soft_text: Color32,
    /// O que chegou da rede, a ação da vez e o anel de foco.
    pub highlight: Color32,
    pub on_highlight: Color32,
    /// Divisória. Não carrega informação.
    pub line: Color32,
    /// Faixa selecionada ou sob o ponteiro: o pior caso de contraste.
    pub tint: Color32,
    /// Atrás das letras marcadas num campo.
    pub marked: Color32,
}

const fn color(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static DARK: Tokens = Tokens {
    background: color(0x0E0E0E),
    text: color(0xF4F1EC),
    soft_text: color(0xA8A39B),
    highlight: color(0xFF6A00),
    on_highlight: color(0x0E0E0E),
    line: color(0x2C2C2C),
    tint: color(0x1C1C1C),
    marked: color(0x632E09),
};

static LIGHT: Tokens = Tokens {
    background: color(0xFF6A00),
    text: color(0x0E0E0E),
    soft_text: color(0x2B1500),
    highlight: color(0x0E0E0E),
    on_highlight: color(0xFFFFFF),
    line: color(0x0E0E0E),
    tint: color(0xF06400),
    marked: color(0xFFB27F),
};

pub fn tokens(theme: Theme) -> &'static Tokens {
    match theme {
        Theme::Dark => &DARK,
        Theme::Light => &LIGHT,
    }
}

/// Escurece a janela atrás de um diálogo, nos dois temas.
pub const BACKDROP: Color32 = Color32::from_black_alpha(140);
pub const RADIUS: CornerRadius = CornerRadius::ZERO;
pub const SCROLL_BAR: f32 = 6.0;
/// Altura dos controles.
pub const HEIGHT: f32 = 32.0;

const STRONG: &str = "strong";
const TITLE: &str = "title";
const NUMBER: &str = "number";
const ICON: &str = "icon";

pub fn caption() -> FontId {
    FontId::proportional(13.0)
}

pub fn body() -> FontId {
    FontId::proportional(15.0)
}

pub fn emphasis() -> FontId {
    FontId::new(15.0, FontFamily::Name(STRONG.into()))
}

pub fn title() -> FontId {
    FontId::new(22.0, FontFamily::Name(TITLE.into()))
}

/// Números e abas. Para o número não dançar, escreva com `components::numbers`.
pub fn number(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(NUMBER.into()))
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
            vec![font!("fonts/Kanit-ExtraBoldItalic"), font!("fonts/Kanit-ExtraBoldItalic-ext")],
        ),
        (FontFamily::Name(NUMBER.into()), vec![font!("fonts/Kanit-BoldItalic"), font!("fonts/Kanit-BoldItalic-ext")]),
        (FontFamily::Monospace, vec![text]),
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
    visuals.text_cursor.stroke = Stroke::new(2.0, tokens(theme).text);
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
        (TextStyle::Monospace, body()),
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
    style.spacing.scroll.bar_width = SCROLL_BAR;
    // Tinta chapada até a borda: o esfumado do egui parece um degradê na barra do download.
    style.spacing.scroll.fade.strength = 0.0;
    // Sem isto a alça teria a cor do fundo.
    style.spacing.scroll.foreground_color = true;
    style.interaction.selectable_labels = false;
}

fn dress(visuals: &mut Visuals, tokens: &Tokens) {
    let control = |background, border| WidgetVisuals {
        bg_fill: background,
        weak_bg_fill: background,
        bg_stroke: Stroke::new(2.0, border),
        corner_radius: RADIUS,
        fg_stroke: Stroke::new(2.0, tokens.text),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = control(tokens.background, tokens.line);
    visuals.widgets.inactive = control(tokens.background, tokens.text);
    visuals.widgets.hovered = control(tokens.tint, tokens.text);
    visuals.widgets.active = control(tokens.tint, tokens.highlight);
    visuals.widgets.open = visuals.widgets.hovered;
    visuals.selection.bg_fill = tokens.marked;
    visuals.selection.stroke = Stroke::new(2.0, tokens.highlight);
    visuals.weak_text_color = Some(tokens.soft_text);
    visuals.hyperlink_color = tokens.text;
    visuals.warn_fg_color = tokens.text;
    visuals.error_fg_color = tokens.text;
    visuals.extreme_bg_color = tokens.background;
    visuals.faint_bg_color = tokens.tint;
    visuals.panel_fill = tokens.background;
    visuals.window_fill = tokens.background;
    visuals.window_stroke = Stroke::new(2.0, tokens.text);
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
    fn text_exceeds_4_5_and_focus_and_map_exceed_3() {
        for theme in [Theme::Dark, Theme::Light] {
            let colors = tokens(theme);
            let mut pairs = vec![(colors.on_highlight, colors.highlight, 4.5), (colors.text, colors.marked, 4.5)];
            for background in [colors.background, colors.tint] {
                pairs.extend([colors.text, colors.soft_text].map(|text| (text, background, 4.5)));
                // Contorno, trecho cheio, hachura e anel de foco.
                pairs.push((colors.highlight, background, 3.0));
            }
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
