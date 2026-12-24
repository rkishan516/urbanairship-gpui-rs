//! The order of `randomize_children`.
//!
//! Every Airship platform derives the same order from the same seed, so this
//! must stay bit for bit compatible: FNV-1a over the key, mulberry32 as the
//! generator, Fisher-Yates from the end. It follows the Airship Android SDK
//! (Apache-2.0).

/// A permutation of `0..count`.
pub(crate) fn order(count: usize, seed: &str, identifier: Option<&str>) -> Vec<usize> {
    let count_text = count.to_string();
    let key = [seed, identifier.unwrap_or_default(), &count_text]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(":");
    let mut random = Mulberry32(fnv1a32(&key));
    let mut order: Vec<usize> = (0..count).collect();
    for last in (1..count).rev() {
        let scaled = (u64::from(random.next()) * (last as u64 + 1)) >> 32;
        order.swap(last, usize::try_from(scaled).unwrap_or(last));
    }
    order
}

fn fnv1a32(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

struct Mulberry32(u32);

impl Mulberry32 {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let state = self.0;
        let mixed = (state ^ (state >> 15)).wrapping_mul(1 | state);
        let mixed = mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(61 | mixed)) ^ mixed;
        mixed ^ (mixed >> 14)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vectors from the Airship Android SDK (Apache-2.0).
    #[test]
    fn matches_the_shared_vectors() {
        assert_eq!(fnv1a32(""), 0x811c_9dc5);
        assert_eq!(fnv1a32("😀"), 0x33a2_9608);
        let mut random = Mulberry32(fnv1a32("ui-test:survey_options:5"));
        let drawn = [random.next(), random.next(), random.next(), random.next()];
        assert_eq!(drawn, [0x4d47_218c, 0xaaab_5a8b, 0xabec_dff8, 0xbbd8_a688]);

        let cases: [(&str, Option<&str>, &[usize]); 6] = [
            ("ui-test", Some("survey_options"), &[0, 4, 3, 2, 1]),
            ("ui-test", Some("survey_options"), &[5, 0, 3, 4, 1, 2]),
            ("ui-test", Some("other_options"), &[1, 0, 2, 3, 4]),
            ("seed-b", Some("survey_options"), &[2, 0, 3, 4, 1]),
            ("ui-test", None, &[1, 3, 2, 0, 4]),
            ("ui-test", Some("colors"), &[6, 0, 4, 8, 3, 1, 2, 7, 5, 9]),
        ];
        for (seed, identifier, expected) in cases {
            assert_eq!(order(expected.len(), seed, identifier), expected);
        }
    }

    #[test]
    fn an_empty_or_single_list_has_one_order() {
        assert_eq!(order(0, "s", None), Vec::<usize>::new());
        assert_eq!(order(1, "s", None), [0]);
    }
}
