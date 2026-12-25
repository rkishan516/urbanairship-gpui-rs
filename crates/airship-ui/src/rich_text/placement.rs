/// How far the baseline is below the top of its row, all in device pixels. As in Chromium,
/// it is a whole number: the font's ascent and descent are rounded, and so is, down, the
/// room above them.
pub(super) fn baseline(line_height: f32, ascent: f32, descent: f32) -> f32 {
    let (ascent, descent) = (ascent.round(), descent.round());
    ((sixty_fourths(line_height) - ascent - descent) / 2.).floor() + ascent
}

/// Chromium cuts each length to this. A line height that is meant to be a whole number can be a
/// little less than that here, and must not lose a pixel.
fn sixty_fourths(length: f32) -> f32 {
    (length * 64. + 0.01).floor() / 64.
}

/// The device pixel at which a baseline is painted. A row can start at a part of a pixel.
pub(super) fn painted(baseline: f32) -> f32 {
    (baseline + 0.5).floor()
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
}
