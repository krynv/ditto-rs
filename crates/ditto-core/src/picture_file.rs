//! "Paste as Image": a clip whose text is the path of a picture is pasted as that picture (Ditto:
//! `COleClipSource::PasteAsImage`, which loads it with Windows' own GDI+). The kinds that GDI+ and
//! every system have in common are read: PNG, JPEG, GIF (its first picture), BMP, TIFF and ICO.

use std::path::Path;

use image::{DynamicImage, Rgba, RgbaImage};

use crate::{Error, Result, imaging};

/// The largest file that is looked at.
const MAX_FILE_BYTES: u64 = 256 << 20;
/// The largest picture, in pixels.
const MAX_PIXELS: u64 = 100_000_000;

/// The picture in the file that a text is the path of, as a PNG. Nothing when the text is no path
/// of a file here or the file is no picture.
pub fn named_by(text: &str) -> Option<Vec<u8>> {
    let path = text.trim();
    if path.is_empty() || path.contains(['\n', '\r', '\0']) {
        return None;
    }
    let path = Path::new(path);
    let file = std::fs::metadata(path).ok().filter(|file| file.is_file())?;
    if file.len() > MAX_FILE_BYTES {
        log::info!("not pasting a file of {} bytes as a picture", file.len());
        return None;
    }
    match std::fs::read(path).map_err(Error::from).and_then(|bytes| to_png(&bytes)) {
        Ok(png) => Some(png),
        Err(e) => {
            log::info!("the file cannot be pasted as a picture: {e}");
            None
        }
    }
}

/// A picture of any of those kinds as a PNG.
pub fn to_png(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.starts_with(b"GIF8") {
        return imaging::encode_png(&DynamicImage::ImageRgba8(first_of_gif(bytes)?));
    }
    let picture = imaging::decode(bytes)?;
    // A PNG stays what it is.
    if crate::model::png_dimensions(bytes).is_some() { Ok(bytes.to_vec()) } else { imaging::encode_png(&picture) }
}

// ---- GIF ----------------------------------------------------------------------------------------

fn malformed() -> Error {
    Error::Invalid("malformed GIF".into())
}

/// Reads a file from its start to its end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        if self.0.len() < count {
            return Err(malformed());
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn number(&mut self) -> Result<u32> {
        let two = self.take(2)?;
        Ok(u32::from(u16::from_le_bytes([two[0], two[1]])))
    }

    /// The colours that `packed` says come next.
    fn colours(&mut self, packed: u8) -> Result<&'a [u8]> {
        if packed & 0x80 == 0 { Ok(&[]) } else { self.take(3 << ((packed & 7) + 1)) }
    }

    /// Data in pieces with their lengths before them. A file that is cut short has as much as it has.
    fn pieces(&mut self) -> Vec<u8> {
        let mut data = Vec::new();
        while let Ok(length @ 1..) = self.byte() {
            let length = usize::from(length).min(self.0.len());
            data.extend_from_slice(self.take(length).unwrap_or_default());
        }
        data
    }
}

/// The first picture of a GIF, where it is on the animation's canvas.
fn first_of_gif(bytes: &[u8]) -> Result<RgbaImage> {
    let mut file = Bytes(bytes);
    file.take(6)?;
    let (width, height) = (file.number()?, file.number()?);
    let packed = file.byte()?;
    file.take(2)?;
    let colours = file.colours(packed)?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(malformed());
    }
    let mut transparent = None;
    loop {
        match file.byte()? {
            0x21 => {
                let kind = file.byte()?;
                let data = file.pieces();
                if let (0xF9, [packed, _, _, index, ..]) = (kind, data.as_slice()) {
                    transparent = (packed & 1 != 0).then_some(*index);
                }
            }
            0x2C => {
                let (left, top, w, h) = (file.number()?, file.number()?, file.number()?, file.number()?);
                let packed = file.byte()?;
                let own = file.colours(packed)?;
                let colours = if own.is_empty() { colours } else { own };
                let smallest = file.byte()?;
                if u64::from(w) * u64::from(h) > MAX_PIXELS {
                    return Err(malformed());
                }
                let pixels = unpack(&file.pieces(), smallest, w as usize * h as usize).ok_or_else(malformed)?;
                let mut canvas = RgbaImage::new(width, height);
                for (line, y) in pixels.chunks(w.max(1) as usize).zip(lines(h, packed & 0x40 != 0)) {
                    for (x, index) in line.iter().enumerate() {
                        let (x, y) = (left + x as u32, top + y);
                        let colour = colours.get(usize::from(*index) * 3..usize::from(*index) * 3 + 3);
                        if let (Some(&[r, g, b]), true) = (colour, transparent != Some(*index) && x < width && y < height) {
                            canvas.put_pixel(x, y, Rgba([r, g, b, 255]));
                        }
                    }
                }
                return Ok(canvas);
            }
            _ => return Err(malformed()),
        }
    }
}

/// The order in which the lines of a picture come.
fn lines(height: u32, interlaced: bool) -> Vec<u32> {
    if !interlaced {
        return (0..height).collect();
    }
    [(0, 8), (4, 8), (2, 4), (1, 2)].into_iter().flat_map(|(first, step)| (first..height).step_by(step)).collect()
}

/// The LZW of a GIF. Nothing if it cannot be one; as many pixels as there are if it is cut short.
fn unpack(data: &[u8], smallest: u8, pixels: usize) -> Option<Vec<u8>> {
    if !(1..=8).contains(&smallest) {
        return None;
    }
    let clear = 1usize << smallest;
    let (end, start) = (clear + 1, clear + 2);
    let (mut before, mut last_of) = ([0u16; 4096], [0u8; 4096]);
    let mut out = Vec::with_capacity(pixels.min(1 << 24));
    let (mut width, mut next) = (u32::from(smallest) + 1, start);
    let mut previous: Option<usize> = None;
    let mut first = 0u8;
    let mut word = Vec::new();
    let (mut bits, mut count) = (0u32, 0u32);
    for &byte in data {
        bits |= u32::from(byte) << count;
        count += 8;
        while count >= width {
            let code = (bits & ((1 << width) - 1)) as usize;
            bits >>= width;
            count -= width;
            if code == clear {
                (width, next, previous) = (u32::from(smallest) + 1, start, None);
                continue;
            }
            if code == end || out.len() >= pixels {
                out.truncate(pixels);
                return Some(out);
            }
            let Some(old) = previous else {
                if code >= clear {
                    return None;
                }
                first = code as u8;
                out.push(first);
                previous = Some(code);
                continue;
            };
            if code > next || (code == next && next == 4096) {
                return None;
            }
            // A code that is only now being made ends with what it begins with.
            let mut at = code;
            if code == next {
                word.push(first);
                at = old;
            }
            while at >= start {
                word.push(last_of[at]);
                at = usize::from(before[at]);
            }
            first = at as u8;
            word.push(first);
            out.extend(word.drain(..).rev());
            if next < 4096 {
                (before[next], last_of[next]) = (old as u16, first);
                next += 1;
                if next == 1 << width && width < 12 {
                    width += 1;
                }
            }
            previous = Some(code);
        }
    }
    out.truncate(pixels);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> RgbaImage {
        let mut picture = RgbaImage::from_pixel(5, 9, Rgba([255, 255, 255, 255]));
        for y in 0..9 {
            picture.put_pixel(y % 5, y, Rgba([200, (y * 20) as u8, 10, 255]));
        }
        picture
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(picture()).to_rgb8()).write_to(&mut std::io::Cursor::new(&mut out), format).unwrap();
        out
    }

    fn pixels(png: &[u8]) -> RgbaImage {
        imaging::decode(png).unwrap().to_rgba8()
    }

    /// The LZW of a GIF the simple way: a code for every pixel and the table emptied before it grows.
    fn packed(indexes: &[u8], smallest: u32) -> Vec<u8> {
        let (clear, end, width) = (1u32 << smallest, (1u32 << smallest) + 1, smallest + 1);
        let mut codes = vec![clear];
        for (i, index) in indexes.iter().enumerate() {
            if i > 0 && i % ((1 << smallest) - 2) as usize == 0 {
                codes.push(clear);
            }
            codes.push(u32::from(*index));
        }
        codes.push(end);
        let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
        for code in codes {
            bits |= code << count;
            count += width;
            while count >= 8 {
                out.push(bits as u8);
                bits >>= 8;
                count -= 8;
            }
        }
        out.push(bits as u8);
        out
    }

    /// A GIF of 4 x 8 pixels, whose picture is 3 x 8 pixels one to the right.
    fn gif(interlaced: bool, transparent: Option<u8>, own_colours: bool) -> Vec<u8> {
        let colours: [u8; 24] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 9, 9, 8, 8, 8, 7, 7, 7, 6, 6, 6];
        let mut out = b"GIF89a".to_vec();
        out.extend([4, 0, 8, 0, if own_colours { 0 } else { 0x82 }, 0, 0]);
        if !own_colours {
            out.extend(colours);
        }
        out.extend([0x21, 0xFE, 5, b'h', b'e', b'l', b'l', b'o', 0]);
        out.extend([0x21, 0xF9, 4, u8::from(transparent.is_some()), 0, 0, transparent.unwrap_or(0), 0]);
        out.extend([0x2C, 1, 0, 0, 0, 3, 0, 8, 0, (u8::from(interlaced) << 6) | if own_colours { 0x82 } else { 0 }]);
        if own_colours {
            out.extend(colours);
        }
        let indexes: Vec<u8> = lines(8, interlaced).into_iter().flat_map(|y| [y as u8 % 4, (y as u8 + 1) % 4, 4]).collect();
        let data = packed(&indexes, 3);
        out.push(3);
        for piece in data.chunks(7) {
            out.push(piece.len() as u8);
            out.extend(piece);
        }
        out.extend([0, 0x3B]);
        out
    }

    #[test]
    fn every_kind_of_picture_becomes_a_png() {
        for format in [image::ImageFormat::Bmp, image::ImageFormat::Tiff, image::ImageFormat::Png] {
            let png = to_png(&encoded(format)).unwrap();
            assert_eq!(crate::model::png_dimensions(&png), Some((5, 9)), "{format:?}");
            assert_eq!(pixels(&png), picture(), "{format:?}");
        }
        let jpeg = to_png(&encoded(image::ImageFormat::Jpeg)).unwrap();
        assert_eq!(crate::model::png_dimensions(&jpeg), Some((5, 9)), "a JPEG is never quite what it was");
        let mut icon = Vec::new();
        DynamicImage::ImageRgba8(picture()).write_to(&mut std::io::Cursor::new(&mut icon), image::ImageFormat::Ico).unwrap();
        assert_eq!(pixels(&to_png(&icon).unwrap()), picture());
        let png = encoded(image::ImageFormat::Png);
        assert_eq!(to_png(&png).unwrap(), png, "byte for byte");
        for no_picture in [&b""[..], b"text", b"GIF", b"%PDF-1.7", &png[..40]] {
            assert!(to_png(no_picture).is_err());
        }
    }

    #[test]
    fn the_first_picture_of_a_gif_is_read() {
        let colour = |index: u8| Rgba([[0, 0, 0, 255], [255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [9, 9, 9, 255]][usize::from(index)]);
        for interlaced in [false, true] {
            for own_colours in [false, true] {
                let read = pixels(&to_png(&gif(interlaced, None, own_colours)).unwrap());
                assert_eq!(read.dimensions(), (4, 8));
                for y in 0..8u32 {
                    assert_eq!(read.get_pixel(0, y).0[3], 0, "the picture begins one to the right");
                    assert_eq!(*read.get_pixel(1, y), colour(y as u8 % 4), "line {y}, interlaced: {interlaced}");
                    assert_eq!(*read.get_pixel(2, y), colour((y as u8 + 1) % 4));
                    assert_eq!(*read.get_pixel(3, y), colour(4));
                }
            }
        }
        let read = pixels(&to_png(&gif(false, Some(4), false)).unwrap());
        assert!((0..8).all(|y| read.get_pixel(3, y).0[3] == 0 && read.get_pixel(1, y).0[3] == 255), "a colour can stand for nothing");
    }

    #[test]
    fn a_repeated_word_is_read_before_it_is_in_the_table() {
        // Ten pixels of one colour: 1, 6, 7, 8 and the end, each code the one that is being made.
        let codes: [(u32, u32); 6] = [(4, 3), (1, 3), (6, 3), (7, 3), (8, 4), (5, 4)];
        let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
        for (code, width) in codes {
            bits |= code << count;
            count += width;
            while count >= 8 {
                out.push(bits as u8);
                bits >>= 8;
                count -= 8;
            }
        }
        out.push(bits as u8);
        assert_eq!(unpack(&out, 2, 10), Some(vec![1; 10]));
        assert_eq!(unpack(&out, 2, 4), Some(vec![1; 4]), "no more than there is room for");
        assert_eq!(unpack(&out[..1], 2, 10), Some(vec![1]), "as many as there are");
    }

    #[test]
    fn a_gif_that_is_cut_short_or_damaged_does_no_harm() {
        let whole = gif(true, Some(2), true);
        for length in 0..whole.len() {
            let _ = to_png(&whole[..length]);
        }
        // Every byte wrong in turn, in a few ways.
        for at in 0..whole.len() {
            for wrong in [0, 1, 0x7F, 0xFF, whole[at] ^ 0x40] {
                let mut damaged = whole.clone();
                damaged[at] = wrong;
                let _ = to_png(&damaged);
            }
        }
        let mut huge = whole.clone();
        huge[6..10].copy_from_slice(&[0xFF; 4]);
        assert!(to_png(&huge).is_err(), "65535 x 65535 pixels");
    }

    #[test]
    fn a_text_names_a_picture_when_it_is_the_path_of_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a picture.bmp");
        std::fs::write(&path, encoded(image::ImageFormat::Bmp)).unwrap();
        let text = path.display().to_string();
        assert_eq!(pixels(&named_by(&text).unwrap()), picture());
        assert!(named_by(&format!(" \t{text}\r\n")).is_some(), "Ditto trims it");
        std::fs::write(dir.path().join("note.txt"), "text").unwrap();
        let other = |name: &str| named_by(&dir.path().join(name).display().to_string());
        assert_eq!(other("note.txt"), None);
        assert_eq!(other("not there.png"), None);
        assert_eq!(named_by(&dir.path().display().to_string()), None, "a folder");
        for no_path in ["", "  ", "just text", "\"quoted\"", &format!("{text}\n{text}"), "a\0b"] {
            assert_eq!(named_by(no_path), None);
        }
    }
}
