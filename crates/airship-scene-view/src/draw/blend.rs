//! How a layer mixes with the layers below it, as CSS defines the blend modes.

use airship_layout::model::{BlendMode, Rgba};

/// Red, green, blue and how solid, each from 0 to 1. The colours are not
/// multiplied by how solid they are.
pub(super) type Paint = [f32; 4];

pub(super) const CLEAR: Paint = [0.; 4];

pub(super) fn paint(color: Rgba, opacity: f32) -> Paint {
    let channel = |value: u8| f32::from(value) / 255.;
    [
        channel(color.red),
        channel(color.green),
        channel(color.blue),
        (color.alpha * opacity).clamp(0., 1.),
    ]
}

pub(super) fn color([red, green, blue, alpha]: Paint) -> Rgba {
    // The cast stops at 0 and 255.
    let channel = |value: f32| (value * 255. + 0.5) as u8;
    Rgba {
        red: channel(red),
        green: channel(green),
        blue: channel(blue),
        alpha: alpha.clamp(0., 1.),
    }
}

/// What a channel of a layer makes of the same channel below it.
type Mix = fn(f32, f32) -> f32;

fn screen(below: f32, above: f32) -> f32 {
    below + above - below * above
}

fn hard_light(below: f32, above: f32) -> f32 {
    if above <= 0.5 {
        below * 2. * above
    } else {
        screen(below, 2. * above - 1.)
    }
}

fn color_dodge(below: f32, above: f32) -> f32 {
    if below <= 0. {
        0.
    } else if above >= 1. {
        1.
    } else {
        (below / (1. - above)).min(1.)
    }
}

fn color_burn(below: f32, above: f32) -> f32 {
    if below >= 1. {
        1.
    } else if above <= 0. {
        0.
    } else {
        1. - ((1. - below) / above).min(1.)
    }
}

fn soft_light(below: f32, above: f32) -> f32 {
    if above <= 0.5 {
        return below - (1. - 2. * above) * below * (1. - below);
    }
    let lifted = if below <= 0.25 {
        ((16. * below - 12.) * below + 4.) * below
    } else {
        below.sqrt()
    };
    below + (2. * above - 1.) * (lifted - below)
}

fn mix(mode: BlendMode) -> Mix {
    match mode {
        BlendMode::Normal => |_, above| above,
        BlendMode::Multiply => |below, above| below * above,
        BlendMode::Screen => screen,
        BlendMode::Overlay => |below, above| hard_light(above, below),
        BlendMode::Darken => f32::min,
        BlendMode::Lighten => f32::max,
        BlendMode::ColorDodge => color_dodge,
        BlendMode::ColorBurn => color_burn,
        BlendMode::HardLight => hard_light,
        BlendMode::SoftLight => soft_light,
        BlendMode::Difference => |below, above| (below - above).abs(),
        BlendMode::Exclusion => |below, above| below + above - 2. * below * above,
    }
}

/// Lays one paint over another with `mode`. Where nothing is below, the layer
/// shows as it is.
pub(super) fn over(mode: BlendMode) -> impl Fn(Paint, Paint) -> Paint {
    let mix = mix(mode);
    move |below, above| {
        let (under, cover) = (below[3], above[3]);
        if under <= 0. {
            return above;
        }
        let alpha = cover + under * (1. - cover);
        let channel = |index: usize| {
            let (below, above) = (below[index], above[index]);
            let mixed = (1. - under) * above + under * mix(below, above);
            (cover * mixed + (1. - cover) * under * below) / alpha
        };
        [channel(0), channel(1), channel(2), alpha]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: Rgba = Rgba::opaque(0x33, 0x99, 0xCC);
    const RED: Rgba = Rgba::opaque(0xF0, 0x50, 0x28);

    fn hex(paint: Paint) -> String {
        let shown = color(paint);
        assert_eq!(shown.alpha, 1.);
        format!("#{:02X}{:02X}{:02X}", shown.red, shown.green, shown.blue)
    }

    #[test]
    fn every_blend_mode_mixes_as_a_browser_does() {
        // What Edge paints for the red with `mix-blend-mode` over the blue.
        let expected = [
            (BlendMode::Normal, "#F05028"),
            (BlendMode::Multiply, "#303020"),
            (BlendMode::Screen, "#F3B9D4"),
            (BlendMode::Overlay, "#6073A9"),
            (BlendMode::Darken, "#335028"),
            (BlendMode::Lighten, "#F099CC"),
            (BlendMode::ColorDodge, "#FFDFF2"),
            (BlendMode::ColorBurn, "#260000"),
            (BlendMode::HardLight, "#E76040"),
            (BlendMode::SoftLight, "#6B82B0"),
            (BlendMode::Difference, "#BD49A4"),
            (BlendMode::Exclusion, "#C389B4"),
        ];
        for (mode, shown) in expected {
            let mixed = over(mode)(paint(BLUE, 1.), paint(RED, 1.));
            assert_eq!(hex(mixed), shown, "{mode:?}");
        }
    }

    #[test]
    fn a_layer_shows_as_it_is_where_nothing_is_below() {
        let shown = over(BlendMode::Multiply)(CLEAR, paint(RED, 0.5));
        assert_eq!(shown, paint(RED, 0.5));
    }

    #[test]
    fn a_layer_that_is_partly_clear_mixes_in_part() {
        let (grey, orange) = (Rgba::opaque(128, 128, 128), Rgba::opaque(255, 128, 64));
        let shown = over(BlendMode::Multiply)(paint(grey, 1.), paint(orange, 0.5));
        assert_eq!(hex(shown), "#806050");
    }

    #[test]
    fn a_layer_over_a_partly_clear_one_mixes_only_with_what_is_there() {
        let shown = over(BlendMode::Multiply)(paint(BLUE, 0.5), paint(RED, 1.));
        assert_eq!(hex(shown), "#904024");
    }

    #[test]
    fn two_partly_clear_layers_are_more_solid_together() {
        let shown = over(BlendMode::Multiply)(paint(BLUE, 0.5), paint(RED, 0.5));
        let expected = Rgba {
            alpha: 0.75,
            ..Rgba::opaque(113, 94, 92)
        };
        assert_eq!(color(shown), expected);
    }

    #[test]
    fn two_clear_layers_make_nothing() {
        let clear = paint(RED, 0.);
        assert_eq!(over(BlendMode::Screen)(clear, clear), clear);
    }
}
