use crate::theme::Palette;
use gpui_kit::{canvas, point, px, IntoElement, PathBuilder, Styled};

// Exact 64x64 architectural Niubia Monolith "N" geometry (0px corners, 180-deg symmetry).
fn paint_niubia_glyph(
    window: &mut gpui_kit::Window,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    size: f32,
    p: Palette,
) {
    let s = size / 64.0;
    let mut poly = |pts: &[(f32, f32)], color| {
        let mut path = PathBuilder::fill();
        for (i, &(x, y)) in pts.iter().enumerate() {
            let pt = origin + point(px(x * s), px(y * s));
            if i == 0 {
                path.move_to(pt);
            } else {
                path.line_to(pt);
            }
        }
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };

    let monolith = p.text_primary;
    let bridge = p.accent_brand;

    // Bottom-left worktree pillar with 45-degree chamfer
    poly(&[(10., 27.), (21., 38.), (21., 54.), (10., 54.)], monolith);
    // Top-right worktree pillar (180-degree rotational mirror)
    poly(&[(43., 10.), (54., 10.), (54., 37.), (43., 26.)], monolith);
    // Brushed-gold diagonal orchestrator bridge
    poly(
        &[
            (10., 10.),
            (21., 10.),
            (54., 43.),
            (54., 54.),
            (43., 54.),
            (10., 21.),
        ],
        bridge,
    );
}

// Compact TitleBar brand mark painted directly at crisp pixel scale.
pub fn brand_mark(p: Palette, size: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            paint_niubia_glyph(window, bounds.origin, size, p);
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

// Welcome hero emblem: architectural Niubia Monolith N framed on a drafting reticle.
pub fn workspace_mark(p: Palette) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let mut rect_fill = |x: f32, y: f32, w: f32, h: f32, color| {
                let mut path = PathBuilder::fill();
                path.move_to(bounds.origin + point(px(x), px(y)));
                path.line_to(bounds.origin + point(px(x + w), px(y)));
                path.line_to(bounds.origin + point(px(x + w), px(y + h)));
                path.line_to(bounds.origin + point(px(x), px(y + h)));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };

            let w = 88.0_f32;
            let h = 72.0_f32;
            let grid = p.text_muted.opacity(if p.is_dark { 0.10 } else { 0.12 });
            let rule = p.accent_brand.opacity(if p.is_dark { 0.22 } else { 0.20 });

            // Subtle architectural drafting reticle
            for gx in [12., 28., 44., 60., 76.] {
                rect_fill(gx, 0., 0.75, h, grid);
            }
            for gy in [8., 24., 40., 56., 64.] {
                rect_fill(0., gy, w, 0.75, grid);
            }

            // Sharp corner registration ticks
            let bx = 18.0_f32;
            let by = 10.0_f32;
            let tile = 52.0_f32;
            rect_fill(bx - 4., by, 4., 1., rule);
            rect_fill(bx, by - 4., 1., 4., rule);
            rect_fill(bx + tile, by + tile - 1., 4., 1., rule);
            rect_fill(bx + tile - 1., by + tile, 1., 4., rule);

            // Obsidian / Porcelain substrate tile with 1px hairline frame
            rect_fill(bx, by, tile, tile, p.surface);
            rect_fill(bx, by, tile, 1., p.border_strong);
            rect_fill(bx, by + tile - 1., tile, 1., p.border_subtle);
            rect_fill(bx, by, 1., tile, p.border_subtle);
            rect_fill(bx + tile - 1., by, 1., tile, p.border_subtle);

            paint_niubia_glyph(window, bounds.origin + point(px(bx), px(by)), tile, p);
        },
    )
    .w(px(88.))
    .h(px(72.))
    .flex_shrink_0()
}
