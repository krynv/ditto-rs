//! QR codes: a clip's text as a picture that a phone can scan (Ditto: "View as QRCode",
//! `CCreateQRCodeImage` on top of libqrencode).
//!
//! Ditto encodes the text as UTF-8 at the highest level of error correction (H), in the
//! smallest version that holds it, and draws every module as 8 × 8 pixels, black on white
//! (`QRcode_encodeString(text, 0, QR_ECLEVEL_H, QR_MODE_8, 1)`). The same is done here, and
//! all of it on this computer: the text is sent nowhere.
//!
//! Like libqrencode, the text is split into runs of digits, of capital letters and digits,
//! and of anything else, each stored in the most compact way a QR code has for it. The split
//! chosen here is the one that takes the fewest bits, so a code is never a larger version than
//! Ditto's and now and then one smaller. Kanji mode is never used: a scanner reads it back as
//! Shift-JIS, and the text here is UTF-8.
//!
//! The picture differs from Ditto's in two ways. The blank margin that scanners need (the
//! "quiet zone") is part of it, where Ditto leaves that to its viewer window, so that the
//! picture can be scanned wherever it is pasted or saved. And it is a PNG, not a BMP.

use std::fmt;

use image::{DynamicImage, GrayImage};
use qrcodegen::{QrCodeEcc, QrSegment, Version};

use crate::i18n::{Message, mark};
use crate::model::ClipContent;
use crate::{Error, Result, imaging};

/// Pixels per module in the picture (Ditto: `OUT_FILE_PIXEL_PRESCALER`).
pub const SCALE: u32 = 8;
/// The largest scale [`QrCode::to_png`] draws at; the largest code is then 5,920 pixels wide.
pub const MAX_SCALE: u32 = 32;
/// The blank margin round a code, in modules (ISO/IEC 18004 asks for four).
pub const QUIET_ZONE: u32 = 4;

/// The most that a QR code holds at Ditto's level of error correction: bytes of any text.
pub const MAX_BYTES: usize = 1273;
/// The same for a text of capital letters, digits, spaces and `$%*+-./:` alone, in characters.
pub const MAX_ALPHANUMERIC: usize = 1852;
/// The same for a text of digits alone. No text longer than this has a QR code.
pub const MAX_DIGITS: usize = 3057;

const BLACK: u8 = 0;
const WHITE: u8 = 255;

/// Why a text has no QR code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrError {
    /// There is nothing to encode. (Ditto shows nothing for a clip without text either.)
    NoText,
    /// The text is longer than the largest QR code holds; `bytes` is its length as UTF-8.
    TooLong { bytes: usize },
}

impl QrError {
    /// What to tell the user.
    pub fn message(&self) -> Message {
        match *self {
            QrError::NoText => Message::new(mark("this clip has no text to show as a QR code")),
            QrError::TooLong { bytes } => Message::new(mark("the text is too long for a QR code: it takes {bytes} bytes and a code holds at most {max} (or {digits} digits)"))
                .with("bytes", grouped(bytes))
                .with("max", grouped(MAX_BYTES))
                .with("digits", grouped(MAX_DIGITS)),
        }
    }
}

impl fmt::Display for QrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message().fmt(f)
    }
}

impl std::error::Error for QrError {}

/// A number with its thousands marked: 1273 → "1,273".
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A QR code: a square of dark and light modules, without its quiet zone.
#[derive(Clone, PartialEq, Eq)]
pub struct QrCode {
    version: u8,
    size: u32,
    /// Row by row; `true` is a dark module.
    modules: Vec<bool>,
}

impl fmt::Debug for QrCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "QrCode(version {}, {} × {} modules)", self.version, self.size, self.size)
    }
}

impl QrCode {
    fn from_generated(code: &qrcodegen::QrCode) -> Self {
        let size = code.size();
        let modules = (0..size).flat_map(|y| (0..size).map(move |x| code.get_module(x, y))).collect();
        QrCode { version: code.version().value(), size: size as u32, modules }
    }

    /// The version, 1 to 40: the smallest that holds the text.
    pub fn version(&self) -> u8 {
        self.version
    }

    /// Modules along one side, 21 to 177, not counting the quiet zone.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Whether the module in column `x` of row `y` is dark. Outside the code everything is light.
    pub fn is_dark(&self, x: u32, y: u32) -> bool {
        x < self.size && y < self.size && self.modules[(y * self.size + x) as usize]
    }

    /// Modules along one side of the picture: the code with the quiet zone on both sides.
    pub fn picture_modules(&self) -> u32 {
        self.size + 2 * QUIET_ZONE
    }

    /// Width and height in pixels of the picture at `scale` pixels per module (1 to [`MAX_SCALE`]).
    pub fn picture_size(&self, scale: u32) -> u32 {
        self.picture_modules() * scale.clamp(1, MAX_SCALE)
    }

    /// The code as a PNG: black on white whatever the theme of the app, because that is what
    /// scanners expect, every module a square of `scale` whole pixels (1 to [`MAX_SCALE`]), with
    /// the quiet zone round it. The same code and scale always give the same bytes.
    pub fn to_png(&self, scale: u32) -> Result<Vec<u8>> {
        let scale = scale.clamp(1, MAX_SCALE) as usize;
        let side = self.picture_size(scale as u32);
        let margin = QUIET_ZONE as usize * scale;
        let blank_row = vec![WHITE; side as usize];
        let mut pixels = Vec::with_capacity(blank_row.len() * blank_row.len());
        let blank_rows = |pixels: &mut Vec<u8>| (0..margin).for_each(|_| pixels.extend_from_slice(&blank_row));

        blank_rows(&mut pixels);
        let mut row = Vec::with_capacity(blank_row.len());
        for y in 0..self.size {
            row.clear();
            row.resize(margin, WHITE);
            for x in 0..self.size {
                let shade = if self.is_dark(x, y) { BLACK } else { WHITE };
                row.resize(row.len() + scale, shade);
            }
            row.resize(row.len() + margin, WHITE);
            for _ in 0..scale {
                pixels.extend_from_slice(&row);
            }
        }
        blank_rows(&mut pixels);

        let picture = GrayImage::from_raw(side, side, pixels).ok_or_else(|| Error::Invalid("the QR code could not be drawn".into()))?;
        imaging::encode_png(&DynamicImage::ImageLuma8(picture))
    }
}

/// The text of a clip that is shown as a QR code: its plain text and nothing else, as in Ditto
/// (`CClip::GetUnicodeTextFormat`). A picture, a list of files or a clip that is only HTML has none.
pub fn clip_text(content: &ClipContent) -> std::result::Result<&str, QrError> {
    content.text().filter(|text| !text.is_empty()).ok_or(QrError::NoText)
}

/// The QR code of `text`: its UTF-8 bytes at error-correction level H, in the smallest version
/// that holds them. An empty text has no code, and nor has one that is too long for version 40.
pub fn encode(text: &str) -> std::result::Result<QrCode, QrError> {
    if text.is_empty() {
        return Err(QrError::NoText);
    }
    let too_long = QrError::TooLong { bytes: text.len() };
    // Longer than the largest code's fill of digits, the most compact text there is: no way of
    // splitting it can fit. This also bounds the work done for a clip of any size.
    if text.len() > MAX_DIGITS {
        return Err(too_long);
    }
    for (range, &(first, last)) in VERSION_RANGES.iter().enumerate() {
        let segments = segments(text, range);
        let made = qrcodegen::QrCode::encode_segments_advanced(&segments, QrCodeEcc::High, Version::new(first), Version::new(last), None, false);
        if let Ok(code) = made {
            return Ok(QrCode::from_generated(&code));
        }
    }
    Err(too_long)
}

// ---- splitting the text ---------------------------------------------------------------------

/// Versions that share the widths of their length fields. The best way to split a text depends
/// on those widths, so it is worked out once for each range, smallest versions first.
const VERSION_RANGES: [(u8, u8); 3] = [(1, 9), (10, 26), (27, 40)];

/// The ways of storing text used here, most compact first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Digits: 10 bits for every three.
    Numeric,
    /// Capital letters, digits, the space and `$%*+-./:`: 11 bits for every two.
    Alphanumeric,
    /// Anything: 8 bits for every byte of its UTF-8 form.
    Byte,
}

const MODES: [Mode; 3] = [Mode::Numeric, Mode::Alphanumeric, Mode::Byte];
const ALPHANUMERIC: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

impl Mode {
    /// Bits of the length field of a run in this mode, for a range of versions.
    fn length_bits(self, range: usize) -> u32 {
        match self {
            Mode::Numeric => [10, 12, 14][range],
            Mode::Alphanumeric => [9, 11, 13][range],
            Mode::Byte => [8, 16, 16][range],
        }
    }

    /// What `c` costs in this mode in sixths of a bit, or `None` when the mode cannot hold it.
    fn cost(self, c: char) -> Option<u32> {
        match self {
            Mode::Numeric => c.is_ascii_digit().then_some(20),
            Mode::Alphanumeric => ALPHANUMERIC.contains(c).then_some(33),
            Mode::Byte => Some(48 * c.len_utf8() as u32),
        }
    }
}

/// The mode for each character of `text` that makes the whole take the fewest bits in the
/// versions of `range`.
///
/// Costs are counted in sixths of a bit, in which a digit and an alphanumeric character cost
/// whole numbers; a run is rounded up to whole bits where it ends, and a new run pays for its
/// header (4 bits and its length field).
fn modes(text: &str, range: usize) -> Vec<Mode> {
    const NEVER: u32 = u32::MAX;
    let header = |mode: Mode| (4 + mode.length_bits(range)) * 6;
    let whole_bits = |sixths: u32| sixths.div_ceil(6) * 6;

    // best[m]: the least the text so far can cost when its last character is in mode m.
    let mut best = [NEVER; 3];
    // came_from[i][m]: the mode of the character before i on the cheapest way to have i in mode m.
    let mut came_from: Vec<[usize; 3]> = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let mut next = [NEVER; 3];
        let mut from = [0; 3];
        for (m, &mode) in MODES.iter().enumerate() {
            let Some(cost) = mode.cost(c) else { continue };
            if i == 0 {
                next[m] = header(mode) + cost;
                from[m] = m;
                continue;
            }
            for (p, &so_far) in best.iter().enumerate() {
                if so_far == NEVER {
                    continue;
                }
                let total = if p == m { so_far } else { whole_bits(so_far) + header(mode) } + cost;
                if total < next[m] {
                    next[m] = total;
                    from[m] = p;
                }
            }
        }
        best = next;
        came_from.push(from);
    }

    // The cheapest end, then back along the choices that led to it. Byte mode holds anything, so
    // there is always one.
    let closed = |m: &usize| if best[*m] == NEVER { NEVER } else { whole_bits(best[*m]) };
    let mut m = (0..MODES.len()).min_by_key(closed).unwrap_or(2);
    let mut chosen = vec![Mode::Byte; came_from.len()];
    for (slot, from) in chosen.iter_mut().zip(&came_from).rev() {
        *slot = MODES[m];
        m = from[m];
    }
    chosen
}

/// `text` as the runs that take the fewest bits in the versions of `range`.
fn segments(text: &str, range: usize) -> Vec<QrSegment> {
    let modes = modes(text, range);
    let mut segments = Vec::new();
    let mut start = 0;
    let mut characters = text.char_indices().zip(&modes).peekable();
    while let Some(((offset, c), &mode)) = characters.next() {
        if characters.peek().is_some_and(|&(_, &next)| next == mode) {
            continue;
        }
        let end = offset + c.len_utf8();
        let run = &text[start..end];
        segments.push(match mode {
            Mode::Numeric => QrSegment::make_numeric(run),
            Mode::Alphanumeric => QrSegment::make_alphanumeric(run),
            Mode::Byte => QrSegment::make_bytes(run.as_bytes()),
        });
        start = end;
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::formats;
    use crate::model::tests::tiny_png;

    /// Error-correction level H as the decoder reports it: the two format bits of the code.
    const LEVEL_H: u16 = 2;
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    const CAPITALS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    const DIGITS: &str = "0123456789";

    /// What a scanner makes of a picture: what it found out about the code, and the text in it.
    fn scan(png: &[u8]) -> (rqrr::MetaData, String) {
        let picture = imaging::decode(png).expect("a picture").to_luma8();
        let (width, height) = picture.dimensions();
        let mut prepared =
            rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| picture.get_pixel(x as u32, y as u32).0[0]);
        let grids = prepared.detect_grids();
        assert_eq!(grids.len(), 1, "one QR code is found in the picture");
        grids[0].decode().expect("the code in the picture can be read")
    }

    /// The text read back from the picture of `text`, drawn as the app draws it.
    fn read_back(text: &str) -> String {
        let code = encode(text).unwrap_or_else(|e| panic!("{text:?} has a code: {e}"));
        let (found, read) = scan(&code.to_png(SCALE).unwrap());
        assert_eq!(found.version.0, usize::from(code.version()), "the version of {text:?}");
        assert_eq!(found.ecc_level, LEVEL_H, "the error-correction level of {text:?}");
        read
    }

    /// The text read straight from the modules, without a picture: quick, for many texts.
    fn read_modules(code: &QrCode) -> String {
        let grid = rqrr::SimpleGrid::from_func(code.size() as usize, |x, y| code.is_dark(x as u32, y as u32));
        rqrr::Grid::new(grid).decode().expect("the modules can be read").1
    }

    /// `count` characters of `alphabet`, over and over.
    fn filled(alphabet: &str, count: usize) -> String {
        alphabet.chars().cycle().take(count).collect()
    }

    /// The version `text` needs when it is stored as it is, without looking for digits and capitals.
    fn version_as_bytes(text: &str) -> Option<u8> {
        let whole = [QrSegment::make_bytes(text.as_bytes())];
        qrcodegen::QrCode::encode_segments_advanced(&whole, QrCodeEcc::High, Version::MIN, Version::MAX, None, false).ok().map(|code| code.version().value())
    }

    // ---- reading the codes back ---------------------------------------------------------------

    #[test]
    fn plain_text_reads_back_from_the_picture() {
        let texts = [
            "Ditto",
            "a",
            "0",
            "Hello, world!",
            "HELLO WORLD",
            " leading and trailing spaces ",
            "The quick brown fox jumps over the lazy dog",
            "~!@#$%^&*()_+{}|:\"<>?`-=[]\\;',./",
            "SELECT * FROM Main WHERE bIsGroup = 0 ORDER BY clipOrder DESC;",
        ];
        for text in texts {
            assert_eq!(read_back(text), text);
        }
    }

    #[test]
    fn unicode_text_reads_back_from_the_picture() {
        let texts = [
            "Ünïcödé ✓",
            "naïve café: £5, €10 and 15 °C",
            "日本語のテキスト",
            "中文文本和한국어 텍스트",
            "Привіт, світе",
            "שלום עולם",
            "مرحبا بالعالم",
            "😀 👩‍👩‍👧‍👦 🇬🇧",
            "e\u{301} is an e and an accent, two characters",
            "Zürich 0123456789012345 ÅNGSTRÖM AND MORE CAPITALS",
        ];
        for text in texts {
            assert_eq!(read_back(text), text);
        }
    }

    #[test]
    fn a_url_reads_back_from_the_picture() {
        let urls = [
            "https://github.com/sabrogden/Ditto",
            "https://example.com/search?q=caf%C3%A9&lang=en-GB#results",
            "HTTPS://EXAMPLE.COM/A/B",
            "https://example.com/order/20261130000123456789/track",
            "mailto:alex.morgan@example.com?subject=Hello%20there",
            "tel:+442079460958",
            "WIFI:T:WPA;S:Home network;P:correct horse battery staple;;",
        ];
        for url in urls {
            assert_eq!(read_back(url), url);
        }
    }

    #[test]
    fn text_of_several_lines_reads_back_from_the_picture() {
        let texts = [
            "first line\nsecond line\n\nfourth line",
            "Windows\r\nline\r\nendings\r\n",
            "\ttabbed\n    indented\n",
            "Best regards,\nAlex Morgan\n221B Baker Street\nLondon NW1 6XE",
            "fn main() {\n    println!(\"Hello, world!\");\n}\n",
        ];
        for text in texts {
            assert_eq!(read_back(text), text);
        }
    }

    #[test]
    fn an_empty_text_has_no_code() {
        assert_eq!(encode(""), Err(QrError::NoText));
        // Only an empty one: blank characters are text like any other, as they are to Ditto.
        for blank in [" ", "\n", "\t  \r\n"] {
            assert_eq!(read_back(blank), blank);
        }
    }

    #[test]
    fn text_at_the_limit_fits_and_one_character_more_does_not() {
        for (alphabet, limit) in [(LETTERS, MAX_BYTES), (CAPITALS, MAX_ALPHANUMERIC), (DIGITS, MAX_DIGITS)] {
            let most = filled(alphabet, limit);
            assert_eq!(encode(&most).unwrap().version(), 40);
            assert_eq!(read_back(&most), most, "{limit} characters of {alphabet:?}");
            let one_more = filled(alphabet, limit + 1);
            assert_eq!(encode(&one_more), Err(QrError::TooLong { bytes: limit + 1 }), "{} characters of {alphabet:?}", limit + 1);
        }
        // The limit is in bytes, not characters: é is two of them and 😀 four.
        let accents = format!("{}a", "é".repeat(636));
        assert_eq!((accents.chars().count(), accents.len()), (637, MAX_BYTES));
        assert_eq!(read_back(&accents), accents);
        assert_eq!(encode(&format!("{accents}b")), Err(QrError::TooLong { bytes: MAX_BYTES + 1 }));
        let faces = "😀".repeat(318);
        assert_eq!(read_modules(&encode(&faces).unwrap()), faces);
        assert_eq!(encode(&"😀".repeat(319)), Err(QrError::TooLong { bytes: 1276 }));
    }

    /// Bytes of text that each version holds at level H (ISO/IEC 18004, table 7).
    const BYTES_BY_VERSION: [usize; 40] = [
        7, 14, 24, 34, 44, 58, 64, 84, 98, 119, 137, 155, 177, 194, 220, 250, 280, 310, 338, 382, 403, 439, 461, 511, 535, 593, 625, 658, 698, 742,
        790, 842, 898, 958, 983, 1051, 1093, 1139, 1219, 1273,
    ];

    #[test]
    fn the_smallest_version_that_holds_the_text_is_used() {
        for (version, &bytes) in (1u8..).zip(&BYTES_BY_VERSION) {
            let text = filled(LETTERS, bytes);
            let full = encode(&text).unwrap();
            assert_eq!((full.version(), full.size()), (version, 17 + 4 * u32::from(version)), "{bytes} bytes");
            assert_eq!(read_modules(&full), text);
            match encode(&filled(LETTERS, bytes + 1)) {
                Ok(next) => assert_eq!(next.version(), version + 1, "{} bytes", bytes + 1),
                Err(e) => assert_eq!((version, e), (40, QrError::TooLong { bytes: bytes + 1 })),
            }
        }
        // Digits and capital letters are stored more compactly, so more of them fit.
        assert_eq!(encode(&filled(DIGITS, 17)).unwrap().version(), 1);
        assert_eq!(encode(&filled(DIGITS, 18)).unwrap().version(), 2);
        assert_eq!(encode(&filled(CAPITALS, 10)).unwrap().version(), 1);
        assert_eq!(encode(&filled(CAPITALS, 11)).unwrap().version(), 2);
    }

    #[test]
    fn the_error_correction_is_the_strongest_and_copes_with_damage() {
        let text = "https://github.com/sabrogden/Ditto";
        let code = encode(text).unwrap();
        assert_eq!(scan(&code.to_png(SCALE).unwrap()).0.ecc_level, LEVEL_H);
        // A hole of 7 × 7 modules in the middle of the 33 × 33: what is left still reads.
        let hole = 13..20;
        assert!((hole.clone()).any(|i| code.is_dark(i, i)), "the hole wipes out dark modules");
        let damaged = rqrr::SimpleGrid::from_func(code.size() as usize, |x, y| {
            let wiped = hole.contains(&(x as u32)) && hole.contains(&(y as u32));
            !wiped && code.is_dark(x as u32, y as u32)
        });
        assert_eq!(rqrr::Grid::new(damaged).decode().unwrap().1, text);
    }

    // ---- the picture ----------------------------------------------------------------------------

    #[test]
    fn the_picture_is_black_on_white_with_a_quiet_zone() {
        let code = encode("https://github.com/sabrogden/Ditto").unwrap();
        assert_eq!((code.version(), code.size(), code.picture_modules()), (4, 33, 41));
        for scale in [1, 3, SCALE] {
            let png = code.to_png(scale).unwrap();
            let side = (code.size() + 2 * QUIET_ZONE) * scale;
            assert_eq!(code.picture_size(scale), side);
            assert_eq!(crate::model::png_dimensions(&png), Some((side, side)));
            // Eight-bit greyscale, with no transparency for a dark background to show through.
            assert_eq!((png[24], png[25]), (8, 0), "bit depth and colour type");
            // Every module is a square of whole pixels, pure black or pure white, and the four
            // modules round the code are white.
            let picture = imaging::decode(&png).unwrap().to_luma8();
            let margin = QUIET_ZONE * scale;
            let inside = margin..side - margin;
            for (x, y, pixel) in picture.enumerate_pixels() {
                let dark = inside.contains(&x) && inside.contains(&y) && code.is_dark((x - margin) / scale, (y - margin) / scale);
                assert_eq!(pixel.0[0], if dark { 0 } else { 255 }, "the pixel at {x}, {y} at scale {scale}");
            }
        }
        // At Ditto's scale: 8 pixels a module.
        assert_eq!(code.picture_size(SCALE), 328);
    }

    #[test]
    fn the_scale_is_kept_within_limits() {
        let code = encode("Ditto").unwrap();
        assert_eq!(code.picture_size(0), 29);
        assert_eq!(crate::model::png_dimensions(&code.to_png(0).unwrap()), Some((29, 29)));
        assert_eq!(code.picture_size(1_000_000), 29 * MAX_SCALE);
        assert_eq!(crate::model::png_dimensions(&code.to_png(u32::MAX).unwrap()), Some((29 * MAX_SCALE, 29 * MAX_SCALE)));
        // The largest picture there can be.
        let largest = encode(&filled(DIGITS, MAX_DIGITS)).unwrap();
        assert_eq!((largest.size(), largest.picture_size(SCALE), largest.picture_size(MAX_SCALE)), (177, 1480, 5920));
        // Outside the code nothing is dark.
        assert!(code.is_dark(0, 0));
        assert!(!code.is_dark(21, 0) && !code.is_dark(0, 21) && !code.is_dark(u32::MAX, u32::MAX));
    }

    #[test]
    fn the_same_text_always_gives_the_same_picture() {
        let text = "The same every time: 0123456789 ÅÄÖ";
        let first = encode(text).unwrap();
        assert_eq!(encode(text).unwrap(), first);
        assert_eq!(encode(text).unwrap().to_png(SCALE).unwrap(), first.to_png(SCALE).unwrap());
        assert_ne!(encode("The same every time: 0123456789 ÅÄO").unwrap(), first);

        // And on every computer. These are the modules that Ditto's own encoder (the libqrencode
        // in its source, called as Ditto calls it) gives for "Hello, world!", row by row: the two
        // agree module for module here, as they do for most texts.
        let dittos = [
            "#######.#....##.#.#######",
            "#.....#.##.#.#..#.#.....#",
            "#.###.#.#....#....#.###.#",
            "#.###.#..#..###...#.###.#",
            "#.###.#...##.##.#.#.###.#",
            "#.....#.#.....#.#.#.....#",
            "#######.#.#.#.#.#.#######",
            "........#...#.#.#........",
            "..###.#.###.##.#####..###",
            "#.####.##.#.###.##.#..#..",
            "#....###....#.#...####.##",
            "..#......#.#.#..#..##..##",
            "###.#.##.#..#.##.##.#####",
            "##.#.#...#.....##..#..#..",
            "#.#...#..####.#..#.###.##",
            "#.##...##..#.##.#.##....#",
            "#...#.##.###.#..#######..",
            "........#.##...##...#.#.#",
            "#######...##.####.#.#.###",
            "#.....#..###.####...##.##",
            "#.###.#.##.#############.",
            "#.###.#.#.#.#....####.#.#",
            "#.###.#.####.#.#...#.#..#",
            "#.....#..#..#..####..#..#",
            "#######..#..####..#..####",
        ];
        let code = encode("Hello, world!").unwrap();
        let rows: Vec<String> = (0..code.size()).map(|y| (0..code.size()).map(|x| if code.is_dark(x, y) { '#' } else { '.' }).collect()).collect();
        assert_eq!(rows, dittos);
        assert_eq!((code.version(), read_modules(&code)), (2, "Hello, world!".to_string()));
    }

    // ---- splitting the text ---------------------------------------------------------------------

    /// The modes chosen for `text`, a letter for each character: N, A or B.
    fn split(text: &str, range: usize) -> String {
        let letter = |mode: &Mode| match mode {
            Mode::Numeric => 'N',
            Mode::Alphanumeric => 'A',
            Mode::Byte => 'B',
        };
        modes(text, range).iter().map(letter).collect()
    }

    /// The bits `text` takes with its characters in `modes`, by the sums of the standard. `None`
    /// when a mode cannot hold its character.
    fn bits(text: &str, modes: &[Mode], range: usize) -> Option<u32> {
        let characters: Vec<char> = text.chars().collect();
        let mut total = 0;
        let mut start = 0;
        while start < characters.len() {
            let mode = modes[start];
            let mut end = start;
            let mut bytes = 0;
            while end < characters.len() && modes[end] == mode {
                mode.cost(characters[end])?;
                bytes += characters[end].len_utf8() as u32;
                end += 1;
            }
            let count = (end - start) as u32;
            total += 4 + mode.length_bits(range);
            total += match mode {
                Mode::Numeric => 10 * (count / 3) + [0, 4, 7][(count % 3) as usize],
                Mode::Alphanumeric => 11 * (count / 2) + 6 * (count % 2),
                Mode::Byte => 8 * bytes,
            };
            start = end;
        }
        Some(total)
    }

    /// The fewest bits `text` can take, worked out another way than [`modes`] does: bit by bit,
    /// keeping count of how far into a group of three digits or two letters each run is.
    fn fewest_bits(text: &str, range: usize) -> u32 {
        // States: numeric with 0, 1 or 2 digits in the open group; alphanumeric with 0 or 1; byte.
        const STATES: [(Mode, u32); 6] =
            [(Mode::Numeric, 0), (Mode::Numeric, 1), (Mode::Numeric, 2), (Mode::Alphanumeric, 0), (Mode::Alphanumeric, 1), (Mode::Byte, 0)];
        let step = |mode: Mode, phase: u32, c: char| match mode {
            Mode::Numeric => ([4, 3, 3][phase as usize], (phase + 1) % 3),
            Mode::Alphanumeric => ([6, 5][phase as usize], (phase + 1) % 2),
            Mode::Byte => (8 * c.len_utf8() as u32, 0),
        };
        let mut best: [Option<u32>; 6] = [None; 6];
        for (i, c) in text.chars().enumerate() {
            let mut next: [Option<u32>; 6] = [None; 6];
            let mut offer = |mode: Mode, phase: u32, bits: u32| {
                let slot = &mut next[STATES.iter().position(|&state| state == (mode, phase)).unwrap()];
                *slot = Some(slot.map_or(bits, |old| old.min(bits)));
            };
            for mode in MODES {
                if mode.cost(c).is_none() {
                    continue;
                }
                let header = 4 + mode.length_bits(range);
                if i == 0 {
                    let (bits, phase) = step(mode, 0, c);
                    offer(mode, phase, header + bits);
                }
                for (&(before, phase), so_far) in STATES.iter().zip(best) {
                    let Some(so_far) = so_far else { continue };
                    if before == mode {
                        let (bits, phase) = step(mode, phase, c);
                        offer(mode, phase, so_far + bits);
                    } else {
                        let (bits, phase) = step(mode, 0, c);
                        offer(mode, phase, so_far + header + bits);
                    }
                }
            }
            best = next;
        }
        best.into_iter().flatten().min().unwrap_or(0)
    }

    #[test]
    fn the_text_is_split_where_that_saves_bits() {
        assert_eq!(split("0123456789", 0), "NNNNNNNNNN");
        assert_eq!(split("HELLO WORLD", 0), "AAAAAAAAAAA");
        assert_eq!(split("Hello", 0), "BBBBB");
        // A couple of digits are not worth a run of their own; a dozen are.
        assert_eq!(split("ab12cd", 0), "BBBBBB");
        assert_eq!(split("abc012345678901def", 0), "BBBNNNNNNNNNNNNBBB");
        // The same for capitals among small letters, and for digits among capitals.
        assert_eq!(split("abcABCDEFdef", 0), "BBBBBBBBBBBB");
        assert_eq!(split("abcABCDEFGHIJKLMNOPdef", 0), "BBBAAAAAAAAAAAAAAAABBB");
        assert_eq!(split("ABC012345DEF", 0), "AAAAAAAAAAAA");
        assert_eq!(split("ABC01234567890123456789DEF", 0), "AAANNNNNNNNNNNNNNNNNNNNAAA");
        // In larger versions the length fields are wider, so a change of mode has to save more.
        assert_eq!(split("abc0123456def", 0), "BBBNNNNNNNBBB");
        assert_eq!(split("abc0123456def", 1), "BBBBBBBBBBBBB");
        assert_eq!(split("abc0123456def", 2), "BBBBBBBBBBBBB");
        // A character is never cut in two, whatever is next to it.
        assert_eq!(split("é0123456789012", 0), "BNNNNNNNNNNNNN");

        // "tel:" and 40 digits: version 5 as plain bytes, version 3 with the digits packed.
        let number = format!("tel:{}", filled(DIGITS, 40));
        assert_eq!(version_as_bytes(&number), Some(5));
        assert_eq!(encode(&number).unwrap().version(), 3);
        assert_eq!(read_back(&number), number);
        // More than 1,273 bytes can fit when enough of them are digits.
        let long = format!("{}{}", filled(LETTERS, 1000), filled(DIGITS, 600));
        assert_eq!(version_as_bytes(&long), None);
        assert_eq!(read_back(&long), long);
    }

    #[test]
    fn no_other_split_takes_fewer_bits() {
        // Every text of up to six characters made of a digit, a capital, a small letter and an
        // accented one, tried with every mode for every character.
        let alphabet = ['7', 'K', 'k', 'é'];
        let mut checked = 0;
        for length in 1..=6u32 {
            for index in 0..4usize.pow(length) {
                let text: String = (0..length).map(|i| alphabet[index / 4usize.pow(i) % 4]).collect();
                for range in 0..3 {
                    let chosen = bits(&text, &modes(&text, range), range).expect("the chosen modes hold their characters");
                    let every_way = (0..3usize.pow(length)).filter_map(|pick| {
                        let picked: Vec<Mode> = (0..length).map(|i| MODES[pick / 3usize.pow(i) % 3]).collect();
                        bits(&text, &picked, range)
                    });
                    assert_eq!(Some(chosen), every_way.min(), "{text:?} in range {range}");
                    assert_eq!(chosen, fewest_bits(&text, range), "{text:?} in range {range}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 3 * (4 + 16 + 64 + 256 + 1024 + 4096));
    }

    /// A small random number generator with a fixed start, so the tests see the same texts every time.
    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        /// A text of runs of digits, capitals, small letters and everything else, up to about `most` bytes.
        fn text(&mut self, most: usize) -> String {
            const KINDS: [&str; 6] = [DIGITS, CAPITALS, LETTERS, "éß€ ✓日本😀\u{301}", "\0\t\r\n\u{7f}\u{feff}\u{202e}", "aZ0 -/:.,;@#"];
            let mut text = String::new();
            let wanted = 1 + self.below(most);
            while text.len() < wanted {
                let kind: Vec<char> = KINDS[self.below(KINDS.len())].chars().collect();
                for _ in 0..1 + self.below(24) {
                    text.push(kind[self.below(kind.len())]);
                }
            }
            text
        }
    }

    #[test]
    fn longer_texts_are_split_as_well_as_can_be() {
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for _ in 0..1500 {
            let text = random.text(120);
            for range in 0..3 {
                let chosen = modes(&text, range);
                assert_eq!(chosen.len(), text.chars().count());
                assert_eq!(bits(&text, &chosen, range), Some(fewest_bits(&text, range)), "{text:?} in range {range}");
                // The runs handed to the encoder are those modes, and take that many bits.
                let made: u32 = segments(&text, range).iter().map(|run| 4 + mode_of(run).length_bits(range) + run.data().len() as u32).sum();
                assert_eq!(Some(made), bits(&text, &chosen, range), "{text:?} in range {range}");
            }
        }
    }

    fn mode_of(run: &QrSegment) -> Mode {
        match run.mode() {
            qrcodegen::QrSegmentMode::Numeric => Mode::Numeric,
            qrcodegen::QrSegmentMode::Alphanumeric => Mode::Alphanumeric,
            qrcodegen::QrSegmentMode::Byte => Mode::Byte,
            other => panic!("{other:?} is never used: a scanner would not read it as UTF-8"),
        }
    }

    #[test]
    fn the_bits_counted_are_the_bits_the_encoder_uses() {
        // The split is chosen by counting bits here; the code is made by the encoder, which has
        // its own tables. Asked to fit a text into a version too small for it, the encoder says
        // how many bits it needed: the same number, in each range of versions.
        let mut random = Random(0x0123_4567_89ab_cdef);
        // For each range: enough letters not to fit its first version (7, 119 and 625 bytes),
        // and then anything. In the first range a run must stay under 256 bytes to be counted.
        for (range, (&(first, _), (letters, more))) in VERSION_RANGES.iter().zip([(12, 120), (130, 600), (700, 600)]).enumerate() {
            let version = Version::new(first);
            for _ in 0..40 {
                let text = format!("{}{}", random.text(more), filled(LETTERS, letters));
                let counted = bits(&text, &modes(&text, range), range).expect("the chosen modes hold their characters");
                match qrcodegen::QrCode::encode_segments_advanced(&segments(&text, range), QrCodeEcc::High, version, version, None, false) {
                    Err(qrcodegen::DataTooLong::DataOverCapacity(used, _)) => assert_eq!(used as u32, counted, "{text:?} at version {first}"),
                    other => panic!("{} bytes do not fit version {first}, but: {:?}", text.len(), other.map(|code| code.version())),
                }
            }
        }
    }

    #[test]
    fn text_that_looks_like_shift_jis_is_stored_as_bytes() {
        // The UTF-8 bytes of these are pairs that an encoder looking for Kanji would take for
        // Shift-JIS, and a scanner would then turn into other characters.
        for text in ["日本語のテキスト", "€uro", "“quoted”", "ｶﾀｶﾅ"] {
            for range in 0..3 {
                assert!(segments(text, range).iter().all(|run| mode_of(run) == Mode::Byte), "{text:?}");
            }
            assert_eq!(read_back(text), text);
        }
    }

    // ---- anything a clip may hold -----------------------------------------------------------------

    #[test]
    fn any_text_is_encoded_whole_or_refused() {
        for odd in ["\0", "a\0b", "\u{feff}with a byte order mark", "\u{202e}right to left", "\u{1}\u{2}\u{7f}", "\u{10ffff}", "\r", "\u{301}"] {
            assert_eq!(read_modules(&encode(odd).unwrap()), odd);
        }
        // A clip can be of any size. Megabytes are refused at once, whatever they are made of,
        // without being looked through.
        for filler in ["7", "A", "x", "é", "😀", "\n"] {
            let huge = filler.repeat(5_000_000);
            let started = std::time::Instant::now();
            assert_eq!(encode(&huge), Err(QrError::TooLong { bytes: huge.len() }));
            assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?} to refuse {} bytes", started.elapsed(), huge.len());
        }
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let (mut encoded, mut refused) = (0, 0);
        for round in 0..160 {
            let text = random.text(if round % 8 == 0 { 3600 } else { 200 });
            match encode(&text) {
                Ok(code) => {
                    assert_eq!(read_modules(&code), text);
                    // Looking for digits and capitals never makes a code larger.
                    assert!(version_as_bytes(&text).is_none_or(|plain| code.version() <= plain), "{text:?}");
                    encoded += 1;
                }
                Err(e) => {
                    assert_eq!(e, QrError::TooLong { bytes: text.len() });
                    assert!(text.len() > MAX_BYTES, "{} bytes always fit", text.len());
                    refused += 1;
                }
            }
        }
        assert!(encoded >= 100 && refused >= 5, "{encoded} encoded, {refused} refused");
    }

    #[test]
    fn only_the_plain_text_of_a_clip_is_shown() {
        let rich = ClipContent::from_text("plain").with(formats::HTML, b"<b>rich</b>".to_vec()).with(formats::RTF, b"{\\rtf1 rich}".to_vec());
        assert_eq!(clip_text(&rich), Ok("plain"));
        assert_eq!(clip_text(&ClipContent::from_text(" ")), Ok(" "));
        // Ditto shows nothing for these, and nor do we: HTML, RTF and file names are not turned
        // into text for the purpose.
        let without_text = [
            ClipContent::new(),
            ClipContent::from_png(tiny_png()),
            ClipContent::from_files(&["/tmp/a.txt".into(), "/tmp/b.txt".into()]),
            ClipContent::new().with(formats::HTML, b"<p>Hi</p>".to_vec()),
            ClipContent::new().with(formats::RTF, b"{\\rtf1 Hi}".to_vec()),
            ClipContent::from_text("").with(formats::PNG, tiny_png()),
            ClipContent::new().with(formats::TEXT, vec![0xff, 0xfe, 0x00]),
        ];
        for clip in &without_text {
            assert_eq!(clip_text(clip), Err(QrError::NoText), "{:?}", clip.format_names());
        }
    }

    #[test]
    fn the_messages_say_what_is_wrong() {
        assert_eq!(QrError::NoText.to_string(), "this clip has no text to show as a QR code");
        assert_eq!(
            QrError::TooLong { bytes: 5120 }.to_string(),
            "the text is too long for a QR code: it takes 5,120 bytes and a code holds at most 1,273 (or 3,057 digits)"
        );
        assert_eq!([0, 7, 999, 1000, 12_345, 1_234_567].map(grouped), ["0", "7", "999", "1,000", "12,345", "1,234,567"]);
    }
}

