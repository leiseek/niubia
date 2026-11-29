use crate::theme::{Palette, RADIUS_LG};
use gpui_kit::{canvas, div, point, px, IntoElement, ParentElement, PathBuilder, Styled};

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
    let reticle = canvas(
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
            let grid = p.text_muted.opacity(if p.is_dark { 0.09 } else { 0.11 });
            let rule = p.accent_brand.opacity(if p.is_dark { 0.24 } else { 0.22 });

            for gx in [12., 28., 44., 60., 76.] {
                rect_fill(gx, 0., 0.75, h, grid);
            }
            for gy in [8., 24., 40., 56., 64.] {
                rect_fill(0., gy, w, 0.75, grid);
            }

            let bx = 18.0_f32;
            let by = 10.0_f32;
            let tile = 52.0_f32;
            rect_fill(bx - 5., by + 4., 3., 1., rule);
            rect_fill(bx + 4., by - 5., 1., 3., rule);
            rect_fill(bx + tile + 2., by + tile - 5., 3., 1., rule);
            rect_fill(bx + tile - 5., by + tile + 2., 1., 3., rule);
        },
    )
    .absolute()
    .inset_0();

    div()
        .relative()
        .w(px(88.))
        .h(px(72.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(reticle)
        .child(
            div()
                .relative()
                .size(px(52.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(RADIUS_LG)
                .bg(p.surface)
                .border_1()
                .border_color(p.border_strong)
                .shadow(p.card_shadow())
                .child(brand_mark(p, 46.)),
        )
}
