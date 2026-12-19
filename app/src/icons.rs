use egui::{Color32, ColorImage, IconData, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use resvg::{tiny_skia, usvg};

use crate::theme::Theme;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const FILES: &[(&str, &str)] = &[$(($name, include_str!(concat!("../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "archive",
    "arrow-down-left",
    "arrow-up-right",
    "baby",
    "banknote",
    "bike",
    "book-open",
    "box",
    "briefcase",
    "building",
    "camera",
    "car",
    "check",
    "chevron-left",
    "chevron-right",
    "coffee",
    "copy",
    "credit-card",
    "external-link",
    "eye",
    "eye-off",
    "folder-open",
    "gamepad-2",
    "gift",
    "globe",
    "graduation-cap",
    "heart",
    "history",
    "house",
    "key-round",
    "landmark",
    "laptop",
    "layout-dashboard",
    "lock",
    "lock-open",
    "minus",
    "monitor",
    "mountain",
    "music",
    "palette",
    "paw-print",
    "piggy-bank",
    "plane",
    "plus",
    "receipt",
    "rotate-ccw",
    "search",
    "server",
    "settings-2",
    "shopping-bag",
    "sliders-horizontal",
    "smartphone",
    "snowflake",
    "sprout",
    "square",
    "star",
    "store",
    "sun-moon",
    "triangle-alert",
    "umbrella",
    "users",
    "utensils",
    "vault",
    "wallet",
    "wrench",
    "x",
];

const THRESHOLD: &str = include_str!("../assets/logo/threshold.svg");

const TILE: &str = include_str!("../assets/logo/hollow.svg");

fn source(name: &str) -> &'static str {
    let found = FILES.iter().find(|(key, _)| *key == name).or_else(|| FILES.iter().find(|(key, _)| *key == "wallet"));

    found.map(|(_, svg)| *svg).unwrap_or(THRESHOLD)
}

fn code(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

fn raster(svg: &str, px: u32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("bundled icon parses");
    let mut map = tiny_skia::Pixmap::new(px.max(1), px.max(1)).expect("icon has a size");
    let scale = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());

    map
}

fn paint(painter: &Painter, center: Pos2, size: f32, svg: String) {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (size * ppp).round() as u32;
    let id = egui::Id::unique(("icon", &svg, px));
    let cached = ctx.data(|d| d.get_temp::<TextureHandle>(id));
    let tex = cached.unwrap_or_else(|| {
        let map = raster(&svg, px);
        let image = ColorImage::from_rgba_premultiplied([px as usize, px as usize], map.data());
        let tex = ctx.load_texture("icon", image, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, tex.clone()));

        tex
    });
    let min = center - Vec2::splat(size / 2.0);
    let snapped = pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    painter.image(tex.id(), Rect::from_min_size(snapped, Vec2::splat(size)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

pub fn draw(painter: &Painter, center: Pos2, size: f32, name: &str, color: Color32) {
    let weight = format!("stroke-width=\"{:.3}\"", 1.5 * 24.0 / size);
    let svg = source(name).replace("currentColor", &code(color)).replace("stroke-width=\"2\"", &weight);
    paint(painter, center, size, svg);
}

fn threshold(ink: Color32, accent: Color32) -> String {
    THRESHOLD.replace("INK", &code(ink)).replace("ACC", &code(accent))
}

pub fn logo(painter: &Painter, th: &Theme, center: Pos2, size: f32) {
    paint(painter, center, size, threshold(th.text, th.solid));
}

pub fn window() -> IconData {
    const SIDE: u32 = 256;
    let map = raster(TILE, SIDE);
    let rgba = map.pixels().iter().map(|p| p.demultiply()).flat_map(|p| [p.red(), p.green(), p.blue(), p.alpha()]).collect();

    IconData { rgba, width: SIDE, height: SIDE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn write_window_png() {
        let out = std::env::var("HOLLOW_ICON_OUT").expect("HOLLOW_ICON_OUT");
        raster(TILE, 1024).save_png(out).expect("png");
    }

    #[test]
    fn every_bundled_icon_draws_something() {
        for (name, svg) in FILES {
            let map = raster(&svg.replace("currentColor", "#ffffff"), 18);
            assert!(map.pixels().iter().any(|p| p.alpha() > 0), "{name} is blank");
        }
    }

    #[test]
    fn unknown_icon_falls_back_to_wallet() {
        assert_eq!(source("../../etc/passwd"), source("wallet"));
    }
}
