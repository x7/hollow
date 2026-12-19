use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontFamily};
use egui::{Color32, Context, CornerRadius, FontId, Stroke, Vec2};

pub const BODY: f32 = 14.0;
pub const SMALL: f32 = 13.0;
pub const TINY: f32 = 12.0;
pub const MONO: f32 = 13.0;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub strip: Color32,
    pub bg: Color32,
    pub nav: Color32,
    pub raised: Color32,
    pub field: Color32,
    pub pick: Color32,
    pub line: Color32,
    pub rim: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_hot: Color32,
    pub solid: Color32,
    pub solid_hot: Color32,
    pub solid_down: Color32,
    pub chosen: Color32,
    pub ink: Color32,
    pub good: Color32,
    pub bad: Color32,
    pub wash_good: Color32,
    pub wash_bad: Color32,
    pub wash_warn: Color32,
}

pub const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Theme {
    pub fn light() -> Theme {
        Theme {
            dark: false,
            strip: rgb(0xd9dae0),
            bg: rgb(0xffffff),
            nav: rgb(0xeff0f3),
            raised: rgb(0xffffff),
            field: rgb(0xffffff),
            pick: rgb(0xdcdde3),
            line: rgb(0xd5d7dd),
            rim: rgb(0xb7bac3),
            text: rgb(0x1a1b1e),
            soft: rgb(0x4f535d),
            dim: rgb(0x5c606b),
            accent: rgb(0xa2470d),
            accent_hot: rgb(0x8f3d09),
            solid: rgb(0xf28a48),
            solid_hot: rgb(0xe97a34),
            solid_down: rgb(0xd96d2a),
            chosen: rgb(0xffffff),
            ink: rgb(0x22130a),
            good: rgb(0x1a7148),
            bad: rgb(0xbd3b3b),
            wash_good: rgb(0xe6f3ec),
            wash_bad: rgb(0xfae9e9),
            wash_warn: rgb(0xfbeee4),
        }
    }

    pub fn dark() -> Theme {
        Theme {
            dark: true,
            strip: rgb(0x0e0f10),
            bg: rgb(0x131416),
            nav: rgb(0x191a1d),
            raised: rgb(0x222327),
            field: rgb(0x0e0f10),
            pick: rgb(0x26272c),
            line: rgb(0x26272c),
            rim: rgb(0x303136),
            text: rgb(0xf0f0f2),
            soft: rgb(0xa8acb5),
            dim: rgb(0x8c919b),
            accent: rgb(0xf28a48),
            accent_hot: rgb(0xffa064),
            solid: rgb(0xf28a48),
            solid_hot: rgb(0xff9a5c),
            solid_down: rgb(0xe07a3a),
            chosen: rgb(0x323339),
            ink: rgb(0x22130a),
            good: rgb(0x62c995),
            bad: rgb(0xe87373),
            wash_good: rgb(0x18251f),
            wash_bad: rgb(0x2a1b1c),
            wash_warn: rgb(0x2a2019),
        }
    }

    pub fn resolve(name: &str, system: Option<egui::Theme>) -> Theme {
        let dark = match name {
            "dark" => true,
            "light" => false,
            "system" => system != Some(egui::Theme::Light),
            _ => true,
        };

        pick(dark, Theme::dark(), Theme::light())
    }

    pub fn apply(&self, ctx: &Context) {
        let mut style = (*ctx.global_style()).clone();
        let v = &mut style.visuals;
        *v = match self.dark {
            true => egui::Visuals::dark(),
            false => egui::Visuals::light(),
        };
        v.panel_fill = self.bg;
        v.window_fill = self.raised;
        v.extreme_bg_color = self.field;
        v.faint_bg_color = self.pick;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(6);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.selection.bg_fill = pick(self.dark, rgb(0x4a3324), rgb(0xf8d9c3));
        v.selection.stroke = Stroke::new(1.0, self.text);
        v.hyperlink_color = self.accent;
        v.text_cursor.stroke = Stroke::new(1.5, self.text);
        v.override_text_color = Some(self.text);
        v.text_options.subpixel_binning = false;

        let radius = CornerRadius::same(6);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.bg;
        w.noninteractive.weak_bg_fill = self.bg;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.soft);
        w.noninteractive.corner_radius = radius;
        w.inactive.bg_fill = self.field;
        w.inactive.weak_bg_fill = self.field;
        w.inactive.bg_stroke = Stroke::new(1.0, self.line);
        w.inactive.fg_stroke = Stroke::new(1.0, self.text);
        w.inactive.corner_radius = radius;
        w.hovered.bg_fill = self.pick;
        w.hovered.weak_bg_fill = self.pick;
        w.hovered.bg_stroke = Stroke::new(1.0, self.rim);
        w.hovered.fg_stroke = Stroke::new(1.0, self.text);
        w.hovered.corner_radius = radius;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = self.pick;
        w.active.weak_bg_fill = self.pick;
        w.active.bg_stroke = Stroke::new(1.0, self.rim);
        w.active.fg_stroke = Stroke::new(1.0, self.text);
        w.active.corner_radius = radius;
        w.active.expansion = 0.0;
        w.open = w.active;

        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 8.0);
        s.button_padding = Vec2::new(12.0, 6.0);
        s.interact_size = Vec2::new(24.0, 30.0);
        s.menu_margin = egui::Margin::same(6);
        s.window_margin = egui::Margin::same(22);
        s.scroll = egui::style::ScrollStyle::thin();
        s.scroll.bar_width = 6.0;
        s.scroll.floating_allocated_width = 0.0;
        s.text_edit_width = 280.0;

        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(BODY));
        style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(BODY));
        style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(SMALL));
        style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(MONO));
        style.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(20.0));
        style.interaction.selectable_labels = false;
        style.url_in_tooltip = false;
        ctx.set_global_style(style);
    }
}

pub fn pick<T>(on: bool, a: T, b: T) -> T {
    match on {
        true => a,
        false => b,
    }
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 5] = [
        ("sans", include_bytes!("../assets/fonts/Inter-400.ttf")),
        ("sans-medium", include_bytes!("../assets/fonts/Inter-500.ttf")),
        ("sans-bold", include_bytes!("../assets/fonts/Inter-600.ttf")),
        ("mono", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
        ("mono-medium", include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf")),
    ];
    let wide: [(&str, &'static [u8]); 2] = [
        (SIMPLIFIED, include_bytes!("../assets/fonts/NotoSansCJKsc-Subset.otf")),
        (TRADITIONAL, include_bytes!("../assets/fonts/NotoSansCJKtc-Subset.otf")),
    ];
    for (name, bytes) in faces.into_iter().chain(wide) {
        fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_static(bytes)));
    }

    let mut fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.push(SIMPLIFIED.into());
    for (name, _) in faces {
        fonts.families.insert(FontFamily::Name(name.into()), [vec![name.to_string()], fallback.clone()].concat());
    }

    fonts.families.insert(FontFamily::Name(PHRASE_TC.into()), vec!["mono-medium".into(), TRADITIONAL.into(), SIMPLIFIED.into()]);
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "sans".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push(SIMPLIFIED.into());
    }

    ctx.set_fonts(fonts);
}

const SIMPLIFIED: &str = "cjk-simplified";
const TRADITIONAL: &str = "cjk-traditional";
const PHRASE_TC: &str = "phrase-traditional";

pub fn phrase_font(size: f32, words: &str) -> FontId {
    let only = include_str!("../assets/words/zh-traditional-only.txt");
    if words.chars().any(|c| only.contains(c)) {
        return FontId::new(size, FontFamily::Name(PHRASE_TC.into()));
    }

    font(size, Face::MonoMedium)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Regular,
    Medium,
    Bold,
    Mono,
    MonoMedium,
}

pub fn font(size: f32, face: Face) -> FontId {
    let family = match face {
        Face::Regular => FontFamily::Proportional,
        Face::Medium => FontFamily::Name("sans-medium".into()),
        Face::Bold => FontFamily::Name("sans-bold".into()),
        Face::Mono => FontFamily::Monospace,
        Face::MonoMedium => FontFamily::Name("mono-medium".into()),
    };

    FontId::new(size, family)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::HashSet;

    use monero_wallet_util::seed::{Seed, SeedType, original, polyseed};
    use unicode_normalization::UnicodeNormalization;

    const LISTS: [(SeedType, usize); 23] = [
        (SeedType::Original(original::Language::English), 1626),
        (SeedType::Original(original::Language::Spanish), 1626),
        (SeedType::Original(original::Language::French), 1626),
        (SeedType::Original(original::Language::German), 1626),
        (SeedType::Original(original::Language::Italian), 1626),
        (SeedType::Original(original::Language::Portuguese), 1626),
        (SeedType::Original(original::Language::Dutch), 1626),
        (SeedType::Original(original::Language::Russian), 1626),
        (SeedType::Original(original::Language::Japanese), 1626),
        (SeedType::Original(original::Language::Chinese), 1626),
        (SeedType::Original(original::Language::Esperanto), 1626),
        (SeedType::Original(original::Language::Lojban), 1626),
        (SeedType::Original(original::Language::DeprecatedEnglish), 1626),
        (SeedType::Polyseed(polyseed::Language::English), 2048),
        (SeedType::Polyseed(polyseed::Language::Spanish), 2048),
        (SeedType::Polyseed(polyseed::Language::French), 2048),
        (SeedType::Polyseed(polyseed::Language::Italian), 2048),
        (SeedType::Polyseed(polyseed::Language::Japanese), 2048),
        (SeedType::Polyseed(polyseed::Language::Korean), 2048),
        (SeedType::Polyseed(polyseed::Language::Czech), 2048),
        (SeedType::Polyseed(polyseed::Language::Portuguese), 2048),
        (SeedType::Polyseed(polyseed::Language::ChineseSimplified), 2048),
        (SeedType::Polyseed(polyseed::Language::ChineseTraditional), 2048),
    ];

    fn every_word(kind: SeedType, size: usize) -> Vec<String> {
        let mut seen = HashSet::new();
        while seen.len() < size {
            let words = Seed::new(&mut rand_core::OsRng, kind).to_string();
            seen.extend(words.split(' ').map(String::from));
        }

        seen.into_iter().collect()
    }

    fn joined(c: char) -> bool {
        let jamo = ('\u{1100}'..='\u{11ff}').contains(&c);
        let marks = ('\u{3099}'..='\u{309a}').contains(&c);

        jamo || marks
    }

    #[test]
    fn every_recovery_word_draws_with_bundled_fonts() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        for (kind, size) in LISTS {
            let words = every_word(kind, size);
            assert_eq!(words.len(), size, "{kind:?}");
            let shown: String = words.join(" ").nfc().collect();
            let face = phrase_font(16.0, &shown);
            assert!(!shown.chars().any(joined), "{kind:?} would show loose letter parts");
            let missing: Vec<char> = shown.chars().filter(|c| !ctx.fonts_mut(|f| f.has_glyphs(&face, &c.to_string()))).collect();
            assert!(missing.is_empty(), "{kind:?} lacks {missing:?}");
            let traditional = kind == SeedType::Polyseed(polyseed::Language::ChineseTraditional);
            let uses = face.family == FontFamily::Name(PHRASE_TC.into());
            assert!(!uses || traditional, "{kind:?} picked traditional forms");
        }
    }

    #[test]
    fn traditional_phrases_pick_traditional_forms() {
        let phrase = "亂 挖 斤 柄 代 圈 枝 轄 魯 論 函 開 勘 番 榮 壁";
        assert_eq!(phrase_font(16.0, phrase).family, FontFamily::Name(PHRASE_TC.into()));
        assert_eq!(phrase_font(16.0, "啊 百 族 府 票 划 伪 仓").family, font(16.0, Face::MonoMedium).family);
    }

    fn light_of(color: Color32) -> f32 {
        let [r, g, b, _] = egui::Rgba::from(color).to_array();

        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (light_of(a) + 0.05, light_of(b) + 0.05);

        a.max(b) / a.min(b)
    }

    #[test]
    fn text_stays_readable_on_every_surface() {
        for th in [Theme::dark(), Theme::light()] {
            for back in [th.bg, th.nav, th.raised, th.field, th.pick] {
                assert!(contrast(th.soft, back) >= 5.5, "soft {}", contrast(th.soft, back));
                assert!(contrast(th.dim, back) >= 4.5, "dim {}", contrast(th.dim, back));
            }
        }
    }
}
