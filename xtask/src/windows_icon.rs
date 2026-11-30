//! `cargo xtask windows-icon`: makes `crates/reroute-app/packaging/icon.ico`, the Windows
//! icon, from `crates/reroute-app/assets/mark.svg`: the plate edge to edge, as Windows draws
//! app icons (the macOS artwork keeps Apple's margins and a shadow, which look like padding
//! in the taskbar). Each size is drawn from the paths themselves, not scaled down from a
//! big one. Run it again when the logo changes.
//!
//! No dependencies, like the rest of xtask. It reads the subset of SVG that mark.svg uses
//! (a viewBox, and paths of absolute M, L, H, V, C and Z commands filled with `#rrggbb`),
//! fills them with its own anti-aliased scanline rasterizer, and writes the .ico itself:
//! 32-bit bitmaps up to 128 px and a PNG at 256 px, as Windows' own icons are.

use std::fs;
use std::path::Path;

/// The sizes Windows asks for, from the 16 px of a list view to the 256 px of large icons.
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
/// Sub-scanlines per pixel: 16 levels of vertical coverage. Horizontal coverage is exact.
const SUBSAMPLES: u32 = 16;
/// Straight lines per cubic Bézier: smooth to well under a pixel at 256 px.
const CURVE_STEPS: u32 = 32;

pub fn make(root: &Path) {
    let svg_path = root.join("crates/reroute-app/assets/mark.svg");
    let ico_path = root.join("crates/reroute-app/packaging/icon.ico");
    let svg = fs::read_to_string(&svg_path)
        .unwrap_or_else(|e| crate::fail(&format!("Cannot read {}: {e}", svg_path.display())));
    let art =
        Art::parse(&svg).unwrap_or_else(|e| crate::fail(&format!("{}: {e}", svg_path.display())));
    let images: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&size| {
            let pixels = art.render(size);
            if size >= 256 {
                png(&pixels, size)
            } else {
                dib(&pixels, size)
            }
        })
        .collect();
    fs::write(&ico_path, ico(&images))
        .unwrap_or_else(|e| crate::fail(&format!("Cannot write {}: {e}", ico_path.display())));
    let sizes: Vec<String> = SIZES.iter().map(u32::to_string).collect();
    println!(
        "Wrote {} ({} px)",
        crate::relative(root, &ico_path),
        sizes.join(", ")
    );
}

// ------------------------------------------------------------------------- the SVG

type Point = (f64, f64);

/// One filled path: its colour and its closed outlines, as polygons in viewBox units.
struct Shape {
    color: [f32; 3],
    contours: Vec<Vec<Point>>,
}

struct Art {
    /// x, y, width and height of the viewBox: what the icon's square shows.
    view: [f64; 4],
    shapes: Vec<Shape>,
}

impl Art {
    fn parse(svg: &str) -> Result<Self, String> {
        let svg = strip_comments(svg);
        let root = tag_after(&svg, "<svg").ok_or("no <svg> element")?;
        let view_box = attribute(root, "viewBox").ok_or("the <svg> element has no viewBox")?;
        let numbers: Vec<f64> = view_box
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .map(|part| {
                part.parse()
                    .map_err(|_| format!("bad viewBox `{view_box}`"))
            })
            .collect::<Result<_, _>>()?;
        let view: [f64; 4] = numbers
            .try_into()
            .map_err(|_| format!("bad viewBox `{view_box}`"))?;

        let mut shapes = Vec::new();
        let mut rest = svg.as_str();
        while let Some(tag) = tag_after(rest, "<path") {
            let d = attribute(tag, "d").ok_or("a <path> has no d")?;
            let fill = attribute(tag, "fill").ok_or("a <path> has no fill")?;
            shapes.push(Shape {
                color: hex_color(fill)?,
                contours: contours(d)?,
            });
            rest = &rest[rest.find("<path").unwrap_or(0) + tag.len()..];
        }
        if shapes.is_empty() {
            return Err("no <path> to draw".into());
        }
        Ok(Art { view, shapes })
    }

    /// The icon at `size` px square: RGBA, rows from the top, alpha not premultiplied.
    fn render(&self, size: u32) -> Vec<u8> {
        let [vx, vy, vw, vh] = self.view;
        let (sx, sy) = (f64::from(size) / vw, f64::from(size) / vh);
        // Premultiplied while the shapes are laid one over another, in the file's order.
        let mut canvas = vec![[0f32; 4]; (size * size) as usize];
        for shape in &self.shapes {
            let contours: Vec<Vec<Point>> = shape
                .contours
                .iter()
                .map(|c| {
                    c.iter()
                        .map(|&(x, y)| ((x - vx) * sx, (y - vy) * sy))
                        .collect()
                })
                .collect();
            for (pixel, cover) in canvas.iter_mut().zip(coverage(&contours, size)) {
                let a = cover.min(1.0);
                for (channel, &value) in pixel.iter_mut().zip(&shape.color) {
                    *channel = value * a + *channel * (1.0 - a);
                }
                pixel[3] = a + pixel[3] * (1.0 - a);
            }
        }
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        canvas
            .iter()
            .flat_map(|&[r, g, b, a]| {
                if a <= 0.0 {
                    [0, 0, 0, 0]
                } else {
                    [byte(r / a), byte(g / a), byte(b / a), byte(a)]
                }
            })
            .collect()
    }
}

fn strip_comments(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        rest = rest[start..]
            .find("-->")
            .map_or("", |end| &rest[start + end + 3..]);
    }
    out.push_str(rest);
    out
}

/// The first `<name ...>` tag in `text`, up to its `>`.
fn tag_after<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let start = text.find(name)?;
    let end = text[start..].find('>')?;
    Some(&text[start..=start + end])
}

/// The value of `name="..."` in a tag; the name must follow white space, so `d` is not
/// found inside another attribute's name.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let mut from = 0;
    while let Some(found) = tag[from..].find(&needle) {
        let at = from + found;
        if tag[..at].ends_with(char::is_whitespace) {
            let value = &tag[at + needle.len()..];
            return value.find('"').map(|end| &value[..end]);
        }
        from = at + needle.len();
    }
    None
}

fn hex_color(fill: &str) -> Result<[f32; 3], String> {
    let hex = fill
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .ok_or_else(|| format!("fill `{fill}` is not #rrggbb"))?;
    let channel = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .map(|v| f32::from(v) / 255.0)
            .map_err(|_| format!("fill `{fill}` is not #rrggbb"))
    };
    Ok([channel(0)?, channel(2)?, channel(4)?])
}

/// A path's `d` as closed polygons: curves become straight lines.
fn contours(d: &str) -> Result<Vec<Vec<Point>>, String> {
    let tokens = tokens(d)?;
    let mut numbers = Numbers {
        tokens: &tokens,
        at: 0,
    };
    let mut all = Vec::new();
    let mut contour: Vec<Point> = Vec::new();
    let (mut current, mut start) = ((0.0, 0.0), (0.0, 0.0));
    let mut command = None;
    while numbers.at < tokens.len() {
        if let Token::Command(c) = tokens[numbers.at] {
            numbers.at += 1;
            if c == 'Z' {
                if contour.len() > 2 {
                    all.push(std::mem::take(&mut contour));
                }
                contour.clear();
                current = start;
                command = None;
            } else {
                command = Some(c);
            }
            continue;
        }
        match command {
            Some('M') => {
                if contour.len() > 2 {
                    all.push(std::mem::take(&mut contour));
                }
                current = numbers.point()?;
                start = current;
                contour = vec![current];
                // Pairs after a moveto are linetos.
                command = Some('L');
            }
            Some('L') => current = numbers.point()?,
            Some('H') => current.0 = numbers.next()?,
            Some('V') => current.1 = numbers.next()?,
            Some('C') => {
                let (c1, c2, end) = (numbers.point()?, numbers.point()?, numbers.point()?);
                let from = current;
                for step in 1..CURVE_STEPS {
                    contour.push(cubic(
                        from,
                        c1,
                        c2,
                        end,
                        f64::from(step) / f64::from(CURVE_STEPS),
                    ));
                }
                current = end;
            }
            _ => return Err("a path starts with numbers, not a moveto".into()),
        }
        contour.push(current);
    }
    if contour.len() > 2 {
        all.push(contour);
    }
    Ok(all)
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Command(char),
    Number(f64),
}

fn tokens(d: &str) -> Result<Vec<Token>, String> {
    let bytes = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() || c == ',' {
            i += 1;
        } else if c.is_ascii_alphabetic() {
            if !"MLHVCZ".contains(c) {
                return Err(format!(
                    "path command `{c}` is not one this task draws (M, L, H, V, C and Z, absolute)"
                ));
            }
            out.push(Token::Command(c));
            i += 1;
        } else {
            // -1.5e-3, and the SVG shorthands: "1-2" and "0.5.5" are two numbers each.
            let start = i;
            if matches!(bytes[i], b'-' | b'+') {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                let mut j = i + 1;
                if j < bytes.len() && matches!(bytes[j], b'-' | b'+') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j].is_ascii_digit() {
                    i = j;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let number = d[start..i]
                .parse()
                .map_err(|_| format!("unexpected `{c}` in a path"))?;
            out.push(Token::Number(number));
        }
    }
    Ok(out)
}

struct Numbers<'a> {
    tokens: &'a [Token],
    at: usize,
}

impl Numbers<'_> {
    fn next(&mut self) -> Result<f64, String> {
        match self.tokens.get(self.at) {
            Some(Token::Number(n)) => {
                self.at += 1;
                Ok(*n)
            }
            _ => Err("a path command is short of numbers".into()),
        }
    }

    fn point(&mut self) -> Result<Point, String> {
        Ok((self.next()?, self.next()?))
    }
}

// ------------------------------------------------------------------- the rasterizer

/// How much of each pixel the polygons cover (0 to 1), with the non-zero rule SVG fills
/// by: rows of `size` from the top.
fn coverage(contours: &[Vec<Point>], size: u32) -> Vec<f32> {
    let n = size as usize;
    // Every edge, the closing one of each polygon included.
    let edges: Vec<(Point, Point)> = contours
        .iter()
        .flat_map(|c| {
            c.iter()
                .zip(c.iter().cycle().skip(1))
                .map(|(&a, &b)| (a, b))
        })
        .filter(|(a, b)| a.1 != b.1)
        .collect();
    let mut cover = vec![0f32; n * n];
    let mut row = vec![0f64; n];
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for (py, out) in cover.chunks_mut(n).enumerate() {
        row.fill(0.0);
        for sub in 0..SUBSAMPLES {
            let y = py as f64 + (f64::from(sub) + 0.5) / f64::from(SUBSAMPLES);
            crossings.clear();
            for &((x0, y0), (x1, y1)) in &edges {
                if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
                    let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
                    crossings.push((x, if y1 > y0 { 1 } else { -1 }));
                }
            }
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossings.windows(2) {
                winding += pair[0].1;
                if winding != 0 {
                    add_span(&mut row, pair[0].0, pair[1].0);
                }
            }
        }
        for (pixel, &covered) in out.iter_mut().zip(&row) {
            *pixel = (covered / f64::from(SUBSAMPLES)) as f32;
        }
    }
    cover
}

/// Adds the part of each pixel that `x0..x1` covers on one sub-scanline.
fn add_span(row: &mut [f64], x0: f64, x1: f64) {
    let width = row.len() as f64;
    let (x0, x1) = (x0.clamp(0.0, width), x1.clamp(0.0, width));
    if x1 <= x0 {
        return;
    }
    let (first, last) = (x0.floor() as usize, x1.floor() as usize);
    if first == last {
        row[first] += x1 - x0;
        return;
    }
    row[first] += (first + 1) as f64 - x0;
    for pixel in &mut row[first + 1..last] {
        *pixel += 1.0;
    }
    if let Some(pixel) = row.get_mut(last) {
        *pixel += x1 - last as f64;
    }
}

// ------------------------------------------------------------------------ the files

/// An .ico holding the images in the order of `SIZES`.
fn ico(images: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // an icon, not a cursor
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (&size, image) in SIZES.iter().zip(images) {
        // 256 is written as 0: the field is a byte.
        let side = if size >= 256 { 0 } else { size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(image.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += image.len();
    }
    for image in images {
        out.extend_from_slice(image);
    }
    out
}

/// A 32-bit bitmap as an .ico stores it: a BITMAPINFOHEADER of twice the height, the
/// pixels bottom-up in BGRA, then a 1-bit mask, set where the pixel is clear.
fn dib(rgba: &[u8], size: u32) -> Vec<u8> {
    let n = size as usize;
    let mask_stride = n.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + n * n * 4 + mask_stride * n);
    for field in [40, size, size * 2] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    let image_size = (n * n * 4 + mask_stride * n) as u32;
    for field in [0, image_size, 0, 0, 0, 0] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    for row in rgba.chunks(n * 4).rev() {
        for pixel in row.chunks(4) {
            out.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    for row in rgba.chunks(n * 4).rev() {
        let mut mask = vec![0u8; mask_stride];
        for (x, pixel) in row.chunks(4).enumerate() {
            if pixel[3] == 0 {
                mask[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&mask);
    }
    out
}

/// An RGBA PNG.
fn png(rgba: &[u8], size: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + size as usize);
    for row in rgba.chunks(size as usize * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut header = Vec::new();
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA, deflate, no filter set, no interlace
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&deflate(data));
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// One deflate block with the fixed Huffman codes and LZ77 matches: enough for an icon,
/// whose rows are long runs of the same few colours.
fn deflate(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32_768;
    const MAX_MATCH: usize = 258;
    const MAX_CHAIN: usize = 64;
    const NONE: usize = usize::MAX;
    let hash = |i: usize| {
        ((usize::from(data[i]) << 10) ^ (usize::from(data[i + 1]) << 5) ^ usize::from(data[i + 2]))
            & 0x7FFF
    };
    // The latest position of each 3-byte hash, and before it, the one with the same hash.
    let mut head = vec![NONE; 0x8000];
    let mut previous = vec![NONE; data.len()];
    let insert = |at: usize, head: &mut [usize], previous: &mut [usize]| {
        if at + 3 <= data.len() {
            let h = hash(at);
            previous[at] = head[h];
            head[h] = at;
        }
    };

    let mut bits = Bits::default();
    bits.put(1, 1); // the last block
    bits.put(1, 2); // fixed Huffman codes
    let mut i = 0;
    while i < data.len() {
        let (mut best_length, mut best_distance) = (0, 0);
        if i + 3 <= data.len() {
            let longest = MAX_MATCH.min(data.len() - i);
            let mut candidate = head[hash(i)];
            let mut chain = 0;
            while candidate != NONE && i - candidate <= WINDOW && chain < MAX_CHAIN {
                let length = (0..longest)
                    .take_while(|&k| data[candidate + k] == data[i + k])
                    .count();
                if length > best_length {
                    (best_length, best_distance) = (length, i - candidate);
                    if length == longest {
                        break;
                    }
                }
                candidate = previous[candidate];
                chain += 1;
            }
        }
        if best_length >= 3 {
            let code = LENGTH_BASE
                .iter()
                .rposition(|&base| base <= best_length)
                .unwrap_or(0);
            bits.symbol(257 + code as u32);
            bits.put((best_length - LENGTH_BASE[code]) as u32, LENGTH_EXTRA[code]);
            let code = DISTANCE_BASE
                .iter()
                .rposition(|&base| base <= best_distance)
                .unwrap_or(0);
            bits.huffman(code as u32, 5);
            bits.put(
                (best_distance - DISTANCE_BASE[code]) as u32,
                DISTANCE_EXTRA[code],
            );
            for at in i..i + best_length {
                insert(at, &mut head, &mut previous);
            }
            i += best_length;
        } else {
            bits.symbol(u32::from(data[i]));
            insert(i, &mut head, &mut previous);
            i += 1;
        }
    }
    bits.symbol(256); // the end of the block
    bits.finish()
}

/// Deflate's bit stream: values go in from the least significant bit, Huffman codes from
/// the most significant.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.pending |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.out.push(self.pending as u8);
            self.pending >>= 8;
            self.count -= 8;
        }
    }

    fn huffman(&mut self, code: u32, length: u32) {
        let reversed = code.reverse_bits() >> (32 - length);
        self.put(reversed, length);
    }

    /// A literal, length or end-of-block symbol in the fixed code.
    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.huffman(0x30 + symbol, 8),
            144..=255 => self.huffman(0x190 + symbol - 144, 9),
            256..=279 => self.huffman(symbol - 256, 7),
            _ => self.huffman(0xC0 + symbol - 280, 8),
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.out.push(self.pending as u8);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_numbers_follow_the_svg_shorthands() {
        assert_eq!(
            tokens("M1-2.5.5e1,3Z").unwrap(),
            [
                Token::Command('M'),
                Token::Number(1.0),
                Token::Number(-2.5),
                Token::Number(5.0),
                Token::Number(3.0),
                Token::Command('Z'),
            ]
        );
        assert!(tokens("m1 2").is_err());
    }

    #[test]
    fn a_square_fills_whole_pixels_and_a_half_pixel_edge_half() {
        let square = Art::parse(
            "<svg viewBox=\"0 0 4 4\"><path d=\"M0 0H2.5V4H0Z\" fill=\"#FF0000\"/></svg>",
        )
        .unwrap();
        let pixels = square.render(4);
        let alpha: Vec<u8> = pixels.chunks(4).map(|p| p[3]).take(4).collect();
        assert_eq!(alpha, [255, 255, 128, 0]);
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn the_mark_parses_into_its_three_shapes() {
        let svg = include_str!("../../crates/reroute-app/assets/mark.svg");
        let art = Art::parse(svg).unwrap();
        assert_eq!(art.view, [100.0, 100.0, 824.0, 824.0]);
        assert_eq!(art.shapes.len(), 3);
        // The last path holds the four small arrowheads of the route.
        assert_eq!(art.shapes[2].contours.len(), 4);
    }

    #[test]
    fn deflate_round_trips_and_compresses_runs() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i / 300) as u8).collect();
        let packed = zlib(&data);
        assert_eq!(&packed[..2], &[0x78, 0x01]);
        assert!(packed.len() < data.len() / 10);
        assert_eq!(inflate_fixed(&packed[2..packed.len() - 4]), data);
    }

    /// A reader for the one kind of block `deflate` writes, to check it.
    fn inflate_fixed(bytes: &[u8]) -> Vec<u8> {
        let mut at = 0usize;
        let mut bit = |count: u32| {
            let mut value = 0u32;
            for k in 0..count {
                let b = (bytes[at / 8] >> (at % 8)) & 1;
                value |= u32::from(b) << k;
                at += 1;
            }
            value
        };
        assert_eq!(bit(1), 1);
        assert_eq!(bit(2), 1);
        let mut out: Vec<u8> = Vec::new();
        loop {
            // Read a fixed-code symbol MSB first: 7 bits, then maybe 8 or 9.
            let mut code = 0u32;
            for _ in 0..7 {
                code = (code << 1) | bit(1);
            }
            let symbol = if code <= 0x17 {
                code + 256
            } else {
                code = (code << 1) | bit(1);
                if (0x30..=0xBF).contains(&code) {
                    code - 0x30
                } else if (0xC0..=0xC7).contains(&code) {
                    code - 0xC0 + 280
                } else {
                    code = (code << 1) | bit(1);
                    code - 0x190 + 144
                }
            };
            match symbol {
                0..=255 => out.push(symbol as u8),
                256 => return out,
                _ => {
                    let i = (symbol - 257) as usize;
                    let length = LENGTH_BASE[i] + bit(LENGTH_EXTRA[i]) as usize;
                    let mut d = 0u32;
                    for _ in 0..5 {
                        d = (d << 1) | bit(1);
                    }
                    let d = d as usize;
                    let distance = DISTANCE_BASE[d] + bit(DISTANCE_EXTRA[d]) as usize;
                    for _ in 0..length {
                        out.push(out[out.len() - distance]);
                    }
                }
            }
        }
    }
}
