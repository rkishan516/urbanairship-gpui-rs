/// How far the baseline is below the top of its row, all in device pixels. As in Chromium,
/// it is a whole number: the font's ascent and descent are rounded, and so is, down, the
/// room above them.
pub(super) fn baseline(line_height: f32, ascent: f32, descent: f32) -> f32 {
    let (ascent, descent) = (ascent.round(), descent.round());
    ((sixty_fourths(line_height) - ascent - descent) / 2.).floor() + ascent
}

/// Chromium cuts each length to this. A line height that is meant to be a whole number can be a
/// little less than that here, and must not lose a pixel.
pub(super) fn sixty_fourths(length: f32) -> f32 {
    (length * 64. + 0.01).floor() / 64.
}

/// The device pixel at which a baseline is painted. A row can start at a part of a pixel.
pub(super) fn painted(baseline: f32) -> f32 {
    (baseline + 0.5).floor()
}

/// The parts of a device pixel after a place at which [`off_by`] needs to know the rounding.
/// They are halfway between eighths, so a place at an eighth is found whatever its last digits.
/// The first and the last tell half a pixel from a sixty-fourth less or more.
pub(super) const PROBES: [f32; 10] = [
    1. / 128.,
    1. / 16.,
    3. / 16.,
    5. / 16.,
    7. / 16.,
    9. / 16.,
    11. / 16.,
    13. / 16.,
    15. / 16.,
    127. / 128.,
];

/// How far a place is from the device pixel `at` that it was rounded to, to an eighth of a
/// pixel. `probes` are the places after it by [`PROBES`], rounded in the same way.
pub(super) fn off_by(at: f32, probes: [f32; 10]) -> f32 {
    const OFF: [f32; 11] = [
        0.5, 0.46875, 0.375, 0.25, 0.125, 0., -0.125, -0.25, -0.375, -0.46875, -0.5,
    ];
    OFF[probes.iter().filter(|probe| **probe < at + 0.5).count()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ascent and descent in units of 2048 for each font size.
    const ARIAL: [f32; 2] = [1854., 434.];
    const SEGOE_UI: [f32; 2] = [2210., 514.];
    const GEORGIA: [f32; 2] = [1878., 449.];

    #[test]
    fn a_baseline_is_where_edge_paints_it() {
        for (font, size, multiplier, measured) in [
            (ARIAL, 12., 1.2, 11.),
            (ARIAL, 14., 1.2, 13.),
            (ARIAL, 16., 1.2, 15.),
            (ARIAL, 17., 1.2, 15.),
            (ARIAL, 20., 1.2, 19.),
            (ARIAL, 22., 1.2, 20.),
            (ARIAL, 24., 1.2, 22.),
            (ARIAL, 31., 1.2, 29.),
            (SEGOE_UI, 14., 1.2, 13.),
            (SEGOE_UI, 19., 1.2, 19.),
            (SEGOE_UI, 24., 1.2, 24.),
            (GEORGIA, 16., 1.2, 15.),
            (GEORGIA, 25., 1.2, 24.),
            (ARIAL, 24., 0.8, 18.),
            (SEGOE_UI, 20., 0.9, 17.),
            (ARIAL, 15., 1.45, 16.),
        ] {
            let [ascent, descent] = font.map(|units| units / 2048. * size);
            let found = baseline(size * multiplier, ascent, descent);
            assert_eq!(found, measured, "{size} px, {ascent} above");
        }
    }

    #[test]
    fn half_a_pixel_goes_down() {
        // The third row of 16.8 from a top of 0.25, and tops of 10 and seven or eight sixteenths.
        for (exact, measured) in [(46.85, 47.), (10.4375, 10.), (10.5, 11.), (-0.5, 0.)] {
            assert_eq!(painted(exact), measured, "{exact}");
        }
    }

    #[test]
    fn a_rounded_place_is_found_again_to_an_eighth() {
        // GPUI rounds half a pixel towards zero.
        let rounded = |at: f32| (at.abs() - 0.5).ceil().copysign(at);
        for (exact, off) in [
            (7., 0.),
            (7.00002, 0.),
            (6.99998, 0.),
            (7.125, 0.125),
            (7.25, 0.25),
            (7.5, 0.5),
            (7.50002, -0.5),
            (7.75, -0.25),
            (7.3, 0.25),
            (7.34, 0.375),
            (0.25, 0.25),
            (-3.25, -0.25),
            // Half a pixel goes down when it is painted, and a sixty-fourth less goes up.
            (447.5, 0.5),
            (447.0 + 31. / 64., 15. / 32.),
            (447.0 + 33. / 64., -15. / 32.),
        ] {
            let found = off_by(rounded(exact), PROBES.map(|it| rounded(exact + it)));
            assert_eq!(found, off, "{exact}");
        }
    }
}
