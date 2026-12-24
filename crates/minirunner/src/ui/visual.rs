//! Shared colors and vector artwork. Everything is drawn in Rune at the
//! window's current scale, with no web view or runtime asset downloads.
use super::*;
use rune::{canvas, el, Color, LineCap, Shape, ShapeGradient as Gradient};

pub fn rgb(value: u32) -> Color {
    Color::srgb(value)
}

pub fn theme(dark: bool) -> tok::Theme {
    let mut t = tok::theme(dark);
    let color = |night, day| rgb(if dark { night } else { day });
    t.bg = color(0x101218, 0xf7f8fb);
    t.card = color(0x191c24, 0xffffff);
    t.card_border = color(0x2b303c, 0xdce1ea);
    t.separator = color(0x2a2e38, 0xe1e5ec);
    t.text = color(0xf4f6fa, 0x192134);
    t.text_secondary = color(0xa0abbe, 0x5d6a81);
    t.control_track = color(0x282d39, 0xe9edf5);
    t.control_off = color(0x414858, 0xc6cddc);
    t.indicator = color(0x93aeff, 0x3359cd);
    t.hover = t.text.alpha(if dark { 0.065 } else { 0.044 });
    t.press = t.text.alpha(0.09);
    t.shadow = Color::BLACK.alpha(if dark { 0.14 } else { 0.055 });
    t
}

pub fn ink(t: tok::Theme, dark: u32, light: u32) -> Color {
    rgb(if t.bg.r < 0.3 { dark } else { light })
}

pub fn good(t: tok::Theme) -> Color {
    ink(t, 0x58dcb1, 0x0e7958)
}

pub fn warning(t: tok::Theme) -> Color {
    ink(t, 0xffc17c, 0x9a540a)
}

pub fn rule(t: tok::Theme) -> El {
    el().h(1.).fill(t.separator).a11y_hidden()
}

pub fn dot(c: Color) -> El {
    el().size(7., 7.).radius(4.).fill(c).a11y_hidden()
}

pub fn status(label: &str, c: Color) -> El {
    row()
        .center_y()
        .gap(7.)
        .child(dot(c))
        .child(text(label).font(TextStyle::new(12., 560.)).color(c))
}

pub fn hint(t: tok::Theme, mark: &str, label: &str) -> El {
    row()
        .gap(9.)
        .child(icon(mark, 16., t.text_secondary).mt(2.))
        .child(caption(t, label).min_w(0.).flex_basis(0.).grow(1.))
}

pub fn icon(d: &str, size: f32, color: Color) -> El {
    let shape = Shape::new()
        .stroke_svg(d, 1.8, LineCap::Round, color)
        .view_box(24., 24.);
    canvas(shape).size(size, size).a11y_hidden()
}

// All glyphs share a 24-point grid.
pub const OVERVIEW:&str = "M4 3h5q1 0 1 1v5q0 1-1 1H4q-1 0-1-1V4q0-1 1-1zM15 3h5q1 0 1 1v5q0 1-1 1h-5q-1 0-1-1V4q0-1 1-1zM4 14h5q1 0 1 1v5q0 1-1 1H4q-1 0-1-1v-5q0-1 1-1zM15 14h5q1 0 1 1v5q0 1-1 1h-5q-1 0-1-1v-5q0-1 1-1z";
pub const RUNNER:&str = "M5 3h14q2 0 2 2v4q0 2-2 2H5q-2 0-2-2V5q0-2 2-2z M5 14h14q2 0 2 2v3q0 2-2 2H5q-2 0-2-2v-3q0-2 2-2z M7 7h1m-1 10.5h1";
pub const CUBE: &str = "M12 2 21 7v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10M7.5 4.5l9 5";
pub const REPO: &str = "M5 19V5q0-2 2-2h12v14H7a2 2 0 0 0 0 4h12M9 7h6M9 10h4M18 17v4";
pub const FLOW: &str = "M3 3h7v6H3z M14 15h7v6h-7z M6.5 9v6q0 3 3 3H14M14 6h3.5v5M15 9l2.5 2 2.5-2";
pub const ROUTE: &str =
    "M3 6h3c5 0 7 12 12 12h3M18 15l3 3-3 3M3 18h3q1.5 0 3-2M15 8q1-2 3-2h3M18 3l3 3-3 3";
pub const CACHE: &str = "M3 6c0-5 18-5 18 0s-18 5-18 0v12c0 5 18 5 18 0V6M3 12c0 5 18 5 18 0";
pub const GLOBE: &str =
    "M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0M2 12h20M12 2C6 7 6 17 12 22c6-5 6-15 0-20";
pub const MAC: &str = "M5 4h14q2 0 2 2v9q0 2-2 2H5q-2 0-2-2V6q0-2 2-2zM12 17v3M8 21h8";
pub const PAUSE: &str = "M8 5v14M16 5v14";
pub const PLAY: &str = "M7 4v16l13-8z";
pub const CHECK: &str = "M5 12l5 5 9-10";
pub const NEXT: &str = "M5 12h14m-6-6 6 6-6 6";
pub const RIGHT: &str = "M9 6l6 6-6 6";
pub const OPEN: &str = "M6 18 18 6M8 6h10v10";
pub const BACK: &str = "M19 12H5l6-6M5 12l6 6";
pub const REFRESH: &str =
    "M4 10a8 8 0 0 1 15-2l1.5 2M20.5 4v6h-6M20 14a8 8 0 0 1-15 2l-1.5-2M3.5 20v-6h6";
pub const SHIELD: &str = "M12 2 4 5v6q0 7 8 11 8-4 8-11V5zM8.5 12l2.5 2.5 5-5";
pub const USER: &str = "M8 8a4 4 0 1 0 8 0 4 4 0 1 0-8 0M4 21c0-9 16-9 16 0";
pub const ORG: &str = "M4 21V4q0-1 1-1h9q1 0 1 1v17M15 10h5v11M2 21h20M8 7h3M8 11h3M8 15h3";
pub const TOOLS:&str = "M3 6h3m4 0h11M3 12h11m4 0h3M3 18h4m4 0h10M6 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0M14 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0M7 18a2 2 0 1 0 4 0 2 2 0 1 0-4 0";
pub const CPU: &str =
    "M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3";
pub const RAM: &str = "M2 6h20v11H2zM6 10v3m4-3v3m4-3v3m4-3v3M6 17v2m6-2v2m6-2v2";
pub const DISK: &str = "M3 14 6 5h12l3 9M3 14h18v5H3zM16 16.5h1";
pub const COPY: &str = "M9 9h12v12H9zM5 16H3V3h13v2";
pub const CODE: &str = "M7 7l-5 5 5 5m10-10 5 5-5 5M14 4l-4 16";
pub const BRANCH:&str = "M6 3v12q0 2 3 2h5M6 18a2 2 0 1 0 0 4 2 2 0 1 0 0-4M6 17v1M18 3a3 3 0 1 0 0 6 3 3 0 1 0 0-6M18 9v4q0 4-4 4";
pub const ORBIT: &str = "M20 12a8 8 0 1 1-16 0 8 8 0 1 1 16 0M4.5 10C-3 17 3 21 14 15S24 3 16 6";
pub const LAYERS: &str = "M12 3 2 8l10 5 10-5zM2 12l10 5 10-5M2 16l10 5 10-5";
pub const ALERT: &str = "M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0M12 7v6m0 4v0.1";

/// A stack of runner layers, with an isometric terminal on the upper face.
/// Drawn in local points for both the onboarding rail and the activity header.
pub fn stack(t: tok::Theme, width: f32, active: bool) -> El {
    let mut a = Shape::new();
    let blue = ink(t, 0x729dff, 0x4565d8);
    let cyan = ink(t, 0x86e6ff, 0x3386f4);
    a = a.rect_gradient(
        [0., 0., 260., 192.],
        Gradient::radial(
            [130., 110.],
            [124., 82.],
            [(0., blue.alpha(0.25)), (1., blue.alpha(0.))],
        ),
    );
    for x in -5_i32..=5 {
        for y in -5_i32..=5 {
            let px = 130. + (x - y) as f32 * 18.;
            let py = 111. + (x + y) as f32 * 9.;
            let weight = 1. - ((px - 130.) / 124.).powi(2) - ((py - 100.) / 94.).powi(2);
            if weight > 0. {
                a = a.rounded_rect([px - 1., py - 1., 2., 2.], 1., blue.alpha(0.43 * weight));
            }
        }
    }
    let wire = blue.alpha(0.5);
    for (path, x, y) in [
        ("M98 106 58 86 58 68 24 51", 24., 51.),
        ("M92 129 60 145 36 133 13 145", 13., 145.),
        ("M161 117 204 96 204 75 239 58", 239., 58.),
        ("M158 133 190 149 216 136 244 150", 244., 150.),
    ] {
        a = a
            .stroke_svg(path, 1., LineCap::Round, wire)
            .rounded_rect([x - 5., y - 5., 10., 10.], 5., blue.alpha(0.13))
            .rounded_rect([x - 2.2, y - 2.2, 4.4, 4.4], 2.2, cyan);
    }
    for (i, y) in [119., 91., 63.].into_iter().enumerate() {
        let top = i == 2;
        let (l, m, r) = if top {
            (0x66caff, 0x5380ff, 0x8a73fc)
        } else if i == 1 {
            (0x68affc, 0x446edf, 0x6450c6)
        } else {
            (0x527ac5, 0x304891, 0x4f3c94)
        };
        let edge = Gradient::linear(
            [56., y],
            [204., y],
            [
                (0., rgb(0x467edc)),
                (0.47, rgb(0x263d91)),
                (0.55, rgb(0x233379)),
                (1., rgb(0x573db6)),
            ],
        );
        let layer = format!("M57 {y}v13q0 4 7 7l58 29q8 4 16 0l58-29q7-3 7-7v-13Z");
        let surface = format!(
            "M64 {} 122 {}q8-4 16 0l58 29q14 7 0 14l-58 29q-8 4-16 0l-58-29q-14-7 0-14Z",
            y - 7.,
            y - 36.
        );
        a = a
            .fill_svg_gradient(&layer, edge)
            .stroke_svg(&layer, 1., LineCap::Round, blue.alpha(0.8))
            .fill_svg_gradient(
                &surface,
                Gradient::linear(
                    [74., y - 23.],
                    [175., y + 24.],
                    [(0., rgb(l)), (0.56, rgb(m)), (1., rgb(r))],
                ),
            )
            .stroke_svg(
                &surface,
                1.35,
                LineCap::Round,
                rgb(0xc3e5ff).alpha(if top { 0.95 } else { 0.65 }),
            )
            .line(
                [70., y + 18.],
                [87., y + 26.5],
                2.,
                LineCap::Round,
                rgb(0xaedbff),
            )
            .rounded_rect(
                [185., y + 17., 4., 4.],
                2.,
                if active { rgb(0x80ffda) } else { rgb(0x95bcff) },
            );
    }
    a = a.stroke_svg(
        "M101 61 121 60 121 50M128 72 147 62.5",
        5.,
        LineCap::Round,
        Color::WHITE,
    );
    canvas(a.view_box(260., 192.))
        .size(width, width * 192. / 260.)
        .a11y_hidden()
}
