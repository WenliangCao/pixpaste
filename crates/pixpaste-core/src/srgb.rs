//! The ICC profile of sRGB, for file formats that have no shorter way to name it.
//!
//! It is written here, in some 500 bytes, by ICC.1:2022 (version 4.4): the three primaries,
//! adapted to the D50 white that profiles refer to, and the curve of IEC 61966-2-1.

/// A number as profiles write it, with 16 bits after the point.
fn fixed(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

/// The data of a tag: its type, four zeros and `numbers`.
fn numbers(kind: &[u8; 4], before: &[u8], numbers: &[f64]) -> Vec<u8> {
    let mut out = [kind, &[0; 4][..], before].concat();
    out.extend(numbers.iter().flat_map(|v| fixed(*v)));
    out
}

/// `text` in English, as the only translation.
fn text(text: &str) -> Vec<u8> {
    const HEAD: u32 = 28;
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut out = b"mluc\0\0\0\0".to_vec();
    out.extend([1, 12].into_iter().flat_map(u32::to_be_bytes));
    out.extend(b"enUS");
    out.extend(
        [utf16.len() as u32, HEAD]
            .map(u32::to_be_bytes)
            .as_flattened(),
    );
    out.extend(utf16);
    out
}

/// The whole profile. Its length is a multiple of four.
pub fn icc_profile() -> Vec<u8> {
    const WHITE_D50: [f64; 3] = [0.9642, 1.0, 0.8249];
    // From linear to the power of 2.4: (a * x + b) ^ g from d on, and c * x below.
    let curve = numbers(
        b"para",
        &[0, 3, 0, 0],
        &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045],
    );
    // D65 to D50 by the method of Bradford.
    let adaptation = [
        [1.047_88, 0.022_92, -0.050_22],
        [0.029_59, 0.990_48, -0.017_06],
        [-0.009_25, 0.015_08, 0.751_68],
    ];
    let tags = [
        (b"desc", text("sRGB IEC61966-2.1")),
        (b"cprt", text("CC0")),
        (b"wtpt", numbers(b"XYZ ", &[], &WHITE_D50)),
        (b"chad", numbers(b"sf32", &[], adaptation.as_flattened())),
        (
            b"rXYZ",
            numbers(b"XYZ ", &[], &[0.436_07, 0.222_49, 0.013_92]),
        ),
        (
            b"gXYZ",
            numbers(b"XYZ ", &[], &[0.385_15, 0.716_87, 0.097_08]),
        ),
        (
            b"bXYZ",
            numbers(b"XYZ ", &[], &[0.143_07, 0.060_61, 0.714_10]),
        ),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
    ];

    let table_end = 128 + 4 + tags.len() * 12;
    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data: Vec<u8> = Vec::new();
    let mut last: Option<(&Vec<u8>, usize)> = None;
    for (name, value) in &tags {
        // The three curves are one.
        let at = match last {
            Some((same, at)) if same == value => at,
            _ => {
                let at = table_end + data.len();
                data.extend(value);
                data.resize(data.len().next_multiple_of(4), 0);
                at
            }
        };
        last = Some((value, at));
        table.extend(*name);
        table.extend(
            [at as u32, value.len() as u32]
                .map(u32::to_be_bytes)
                .as_flattened(),
        );
    }

    let mut out = ((table_end + data.len()) as u32).to_be_bytes().to_vec();
    out.extend([0; 4]); // No preferred color engine.
    out.extend([4, 0x40, 0, 0]);
    out.extend(b"mntrRGB XYZ ");
    // Made on 2026-12-25, at midnight.
    out.extend(
        [2026_u16, 12, 25, 0, 0, 0]
            .map(u16::to_be_bytes)
            .as_flattened(),
    );
    out.extend(b"acsp");
    // No platform, flags, maker, model or attributes; perceptual intent.
    out.extend([0; 28]);
    out.extend(WHITE_D50.map(fixed).as_flattened());
    out.resize(128, 0);
    out.extend(table);
    out.extend(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_is_whole_and_its_primaries_add_up_to_white() {
        let profile = icc_profile();
        let long = |at: usize| i32::from_be_bytes(profile[at..at + 4].try_into().unwrap());
        assert_eq!(long(0) as usize, profile.len());
        assert_eq!(profile.len() % 4, 0);
        assert_eq!(&profile[36..40], b"acsp");

        let tag = |name: &[u8; 4]| {
            let mut entries = (0..long(128) as usize).map(|i| 132 + i * 12);
            let entry = entries.find(|at| profile[*at..at + 4] == *name).unwrap();
            let (at, length) = (long(entry + 4) as usize, long(entry + 8) as usize);
            assert!(at % 4 == 0 && at + length <= profile.len());
            at
        };
        for name in [b"desc", b"cprt", b"chad", b"rTRC", b"gTRC", b"bTRC"] {
            tag(name);
        }
        for axis in 0..3 {
            let at = |name| long(tag(name) + 8 + axis * 4);
            let sum = at(b"rXYZ") + at(b"gXYZ") + at(b"bXYZ");
            // Each is rounded to five places.
            assert!((sum - at(b"wtpt")).abs() <= 15, "axis {axis}: {sum}");
        }
    }
}
