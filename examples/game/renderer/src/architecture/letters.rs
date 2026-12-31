//! What signs, labels and a black board are written with, and what stands there.

/// The strokes of a letter, between points in rows of three from its foot up.
pub(crate) fn strokes(letter: u8) -> &'static [[u8; 2]] {
    match letter {
        b' ' => &[],
        b'.' => &[[1, 1]],
        b'A' => &[[0, 9], [9, 13], [13, 11], [11, 2], [6, 8]],
        b'B' => &[
            [0, 12],
            [12, 13],
            [13, 11],
            [11, 7],
            [6, 7],
            [7, 5],
            [5, 1],
            [1, 0],
        ],
        b'C' => &[[11, 13], [13, 9], [9, 3], [3, 1], [1, 5]],
        b'D' => &[[0, 12], [12, 13], [13, 11], [11, 5], [5, 1], [1, 0]],
        b'E' => &[[0, 12], [12, 14], [6, 7], [0, 2]],
        b'F' => &[[0, 12], [12, 14], [6, 7]],
        b'G' => &[[11, 13], [13, 9], [9, 3], [3, 1], [1, 5], [5, 8], [8, 7]],
        b'H' => &[[0, 12], [2, 14], [6, 8]],
        b'I' => &[[1, 13]],
        b'J' => &[[14, 5], [5, 1], [1, 3]],
        b'K' => &[[0, 12], [6, 14], [6, 2]],
        b'L' => &[[0, 12], [0, 2]],
        b'M' => &[[0, 12], [12, 7], [7, 14], [14, 2]],
        b'N' => &[[0, 12], [12, 2], [2, 14]],
        b'O' | b'0' => &[[13, 9], [9, 3], [3, 1], [1, 5], [5, 11], [11, 13]],
        b'P' => &[[0, 12], [12, 13], [13, 11], [11, 7], [7, 6]],
        b'Q' => &[[13, 9], [9, 3], [3, 1], [1, 5], [5, 11], [11, 13], [4, 2]],
        b'R' => &[[0, 12], [12, 13], [13, 11], [11, 7], [7, 6], [7, 2]],
        b'S' => &[[11, 13], [13, 9], [9, 5], [5, 1], [1, 3]],
        b'T' => &[[1, 13], [12, 14]],
        b'U' => &[[12, 3], [3, 1], [1, 5], [5, 14]],
        b'V' => &[[12, 1], [1, 14]],
        b'W' => &[[12, 0], [0, 7], [7, 2], [2, 14]],
        b'X' => &[[0, 14], [2, 12]],
        b'Y' => &[[12, 7], [7, 14], [7, 1]],
        b'Z' => &[[12, 14], [14, 0], [0, 2]],
        b'1' => &[[9, 13], [13, 1]],
        b'2' => &[[9, 13], [13, 11], [11, 0], [0, 2]],
        b'3' => &[[9, 13], [13, 11], [11, 7], [7, 5], [5, 1], [1, 3]],
        b'4' => &[[13, 3], [3, 5], [13, 1]],
        b'5' => &[[14, 12], [12, 6], [6, 7], [7, 5], [5, 1], [1, 3]],
        b'6' => &[[11, 13], [13, 9], [9, 3], [3, 1], [1, 5], [5, 7], [7, 3]],
        b'7' => &[[12, 14], [14, 1]],
        b'8' => &[
            [13, 9],
            [9, 7],
            [7, 11],
            [11, 13],
            [7, 3],
            [3, 1],
            [1, 5],
            [5, 7],
        ],
        b'9' => &[[11, 7], [7, 9], [9, 13], [13, 11], [11, 5], [5, 1], [1, 3]],
        _ => unreachable!("nothing is written with {:?}", char::from(letter)),
    }
}

/// All that a shader writes with, in the order of its codes of six bits.
const LETTERS: &[u8] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.";
/// Codes to a word, and words to a text, after the one that holds how long it is.
const PACKED: usize = 5;
const WORDS: usize = 4;

/// What a shader finds under each name. Goods take one of theirs by chance.
const TEXTS: [(&str, &[&str]); 7] = [
    (
        "TEAS",
        &[
            "ASSAM",
            "EARL GREY",
            "JASMINE",
            "OOLONG",
            "DARJEELING",
            "KEEMUN",
            "CEYLON",
            "MINT",
        ],
    ),
    ("BOARD", &["TEAS TODAY"]),
    (
        "MENU",
        &["EARL GREY", "DARJEELING", "JASMINE", "FRESH MINT", "SCONES"],
    ),
    ("PRICES", &["2.40", "2.80", "2.60", "2.20", "3.50"]),
    ("NEWS", &["MORNING NEWS", "CASTLE GATE REPAIRED"]),
    (
        "TITLES",
        &[
            "OLD STONES",
            "THE SEA",
            "WINTER",
            "TEMPLES",
            "BREAD",
            "ATLAS",
            "BIRDS",
            "OAK AND ASH",
            "TIDES",
            "THE LONG ROAD",
            "POEMS",
            "MASONRY",
            "HARBOR LIGHTS",
            "STARS",
            "ROSES",
            "A HOUSE OF PINE",
        ],
    ),
    ("ERRANDS", &["MILK", "EGGS", "12 NAILS", "TEA"]),
];

/// How long a text is, and the codes of its letters.
fn packed(text: &str) -> [u32; 1 + WORDS] {
    let mut words = [0; 1 + WORDS];
    words[0] = text.len() as u32;
    for (i, letter) in text.bytes().enumerate() {
        let code = LETTERS.iter().position(|&l| l == letter);
        let code = code.expect("a letter that is drawn") as u32;
        words[1 + i / PACKED] |= code << (6 * (i % PACKED));
    }
    words
}

/// The strokes of a letter, a byte each. None is 0.
fn drawn(letter: u8) -> [u32; 2] {
    let mut words = [0; 2];
    for (i, [from, to]) in strokes(letter).iter().enumerate() {
        words[i / 4] |= u32::from(from << 4 | to) << (8 * (i % 4));
    }
    words
}

/// The tables for `written` in goods.wgsl. Each name holds its first text and how many
/// there are.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn shader() -> String {
    let list = |words: &[u32]| words.iter().map(|w| format!("{w}u,")).collect::<String>();
    let glyphs = LETTERS.iter().map(|&l| list(&drawn(l)));
    let mut source = format!(
        "const GLYPHS=array<vec2<u32>,{}>({});\n",
        LETTERS.len(),
        glyphs.map(|g| format!("vec2({g}),")).collect::<String>()
    );
    let mut all = Vec::new();
    for (name, texts) in TEXTS {
        source += &format!(
            "const {name}:vec2<i32>=vec2<i32>({},{});\n",
            all.len(),
            texts.len()
        );
        all.extend(texts.iter().map(|text| packed(text)));
    }
    let kind = format!("array<u32,{}>", 1 + WORDS);
    let texts = all.iter().map(|text| format!("{kind}({}),", list(text)));
    source
        + &format!(
            "const TEXTS=array<{kind},{}>({});\n",
            all.len(),
            texts.collect::<String>()
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_is_drawn_with_strokes_that_a_shader_can_hold() {
        let mut seen = std::collections::HashSet::new();
        for &letter in LETTERS {
            let strokes = strokes(letter);
            assert!(strokes.len() <= 8);
            assert!(strokes.iter().flatten().all(|&p| p < 15));
            // A stroke from the first point to itself would end the letter.
            assert!(strokes.iter().all(|s| *s != [0, 0]));
            assert!(
                seen.insert(strokes) || letter == b'0',
                "{:?} looks like another",
                char::from(letter)
            );
        }
        assert!(LETTERS.len() <= 64);
    }

    #[test]
    fn a_text_is_the_same_once_it_is_unpacked() {
        for text in TEXTS.iter().flat_map(|(_, texts)| *texts) {
            let words = packed(text);
            let read: Vec<u8> = (0..words[0] as usize)
                .map(|i| words[1 + i / PACKED] >> (6 * (i % PACKED)) & 63)
                .map(|code| LETTERS[code as usize])
                .collect();
            assert_eq!(read, text.as_bytes());
        }
        // A line of the board has its price.
        let count = |name| TEXTS.iter().find(|t| t.0 == name).unwrap().1.len();
        assert_eq!(count("MENU"), count("PRICES"));
    }
}
