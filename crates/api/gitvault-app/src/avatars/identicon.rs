//! Legacy's identicon, pixel for pixel
//! (`packages/profiles/app/models/identicon.rb`, `Identicon#generate_image`).
//!
//! - The seed is `User#identicon_id`: the MD5 hex digest of the decimal
//!   account id (`packages/users/app/models/user.rb:1317-1325`; the SHA-256
//!   variant is FIPS mode only, which is not modelled).
//! - A 420x420 canvas, background `rgb(240, 240, 240)`; a 5x5 grid of
//!   70-pixel cells with a 35-pixel margin, mirrored about the middle
//!   column. Hex digit `i` (0..15) of the seed decides cell `i`, filled
//!   when even: digits 0-4 are the middle column top to bottom, 5-9 the
//!   columns next to it, 10-14 the outer columns. ChunkyPNG's `rect`
//!   includes both corners, so a filled cell is 71 pixels wide: neighbours
//!   share their edge pixels, and the right and bottom margins are 34
//!   pixels.
//! - The foreground is `Color::HSL.new(hue, 65 - sat, 75 - lum)` with hue
//!   from digits 25-27 (0..360), saturation and luminance offsets from
//!   digits 28-29 and 30-31 (0..20 each), converted as the `color` gem 1.8
//!   does (`Color::HSL#to_rgb`) and rounded to 8 bits.
//!
//! [`render`] draws the canvas at any size by nearest-neighbour sampling, so
//! size 420 is exactly legacy's image. The PNG is 8-bit RGB, as legacy's
//! `to_blob(:fast_rgb)`.

use std::io::Write;

/// `Identicon::PIXEL_SIZE`.
const PIXEL: u32 = 70;
/// `Identicon::SPRITE_SIZE`.
const SPRITE: u32 = 5;
/// Legacy's canvas size.
pub const NATIVE_SIZE: u32 = 420;
const MARGIN: u32 = PIXEL / 2;
const BACKGROUND: [u8; 3] = [240, 240, 240];

/// `User#identicon_id`: the MD5 hex digest of the decimal id.
pub fn identicon_id(account_id: u64) -> String {
    md5_hex(account_id.to_string().as_bytes())
}

/// The digit at `i` of a hex seed (`hash[i].to_i(16)`; a non-hex digit is 0).
fn digit(seed: &[u8], i: usize) -> u32 {
    seed.get(i).and_then(|c| (*c as char).to_digit(16)).unwrap_or(0)
}

/// `hash[start, len].to_i(16)`.
fn digits(seed: &[u8], start: usize, len: usize) -> u32 {
    (start..start + len).fold(0, |acc, i| acc * 16 + digit(seed, i))
}

/// Processing's `map` (`Identicon.map`).
fn map(value: f64, v_min: f64, v_max: f64, d_min: f64, d_max: f64) -> f64 {
    (value - v_min) * (d_max - d_min) / (v_max - v_min) + d_min
}

const EPSILON: f64 = 1e-5;

fn near_zero(v: f64) -> bool {
    v.abs() <= EPSILON
}

fn near_zero_or_less(v: f64) -> bool {
    v < 0.0 || near_zero(v)
}

fn near_one_or_more(v: f64) -> bool {
    v > 1.0 || near_zero(v - 1.0)
}

/// `Color.normalize`.
fn normalize(v: f64) -> f64 {
    if near_zero_or_less(v) {
        0.0
    } else if near_one_or_more(v) {
        1.0
    } else {
        v
    }
}

/// `Color::HSL.new(h, s, l).to_rgb` (degrees and percentages in), as 8-bit
/// channels (`(rgb.r * 255).round`).
pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let (h, s, l) = (normalize(h / 360.0), normalize(s / 100.0), normalize(l / 100.0));
    let fractions = if near_zero_or_less(l) {
        [0.0; 3]
    } else if near_one_or_more(l) {
        [1.0; 3]
    } else if near_zero(s) {
        [l; 3]
    } else {
        let t2 = if near_zero_or_less(l - 0.5) { l * (1.0 + s) } else { l + s - l * s };
        let t1 = 2.0 * l - t2;
        [h + 1.0 / 3.0, h, h - 1.0 / 3.0].map(|mut v| {
            if near_zero_or_less(v) {
                v += 1.0;
            }
            if near_one_or_more(v) {
                v -= 1.0;
            }
            if near_zero_or_less(6.0 * v - 1.0) {
                t1 + (t2 - t1) * v * 6.0
            } else if near_zero_or_less(2.0 * v - 1.0) {
                t2
            } else if near_zero_or_less(3.0 * v - 2.0) {
                t1 + (t2 - t1) * (2.0 / 3.0 - v) * 6.0
            } else {
                t1
            }
        })
    };
    fractions.map(|f| (normalize(f) * 255.0).round() as u8)
}

/// `Identicon#generate_color`: the sprite colour.
pub fn sprite_color(seed: &str) -> [u8; 3] {
    let s = seed.as_bytes();
    let hue = map(digits(s, 25, 3) as f64, 0.0, 4095.0, 0.0, 360.0);
    let sat = map(digits(s, 28, 2) as f64, 0.0, 255.0, 0.0, 20.0);
    let lum = map(digits(s, 30, 2) as f64, 0.0, 255.0, 0.0, 20.0);
    hsl_to_rgb(hue, 65.0 - sat, 75.0 - lum)
}

/// Which of the 5x5 cells are filled, `[row][column]`.
pub fn cells(seed: &str) -> [[bool; 5]; 5] {
    let s = seed.as_bytes();
    let mut grid = [[false; 5]; 5];
    let half = (SPRITE as usize - 1) / 2;
    let mut i = 0;
    for col in (0..=half).rev() {
        for row in grid.iter_mut() {
            if digit(s, i).is_multiple_of(2) {
                row[col] = true;
                row[2 * half - col] = true;
            }
            i += 1;
        }
    }
    grid
}

/// Whether legacy's 420x420 canvas pixel `(x, y)` is foreground.
fn filled(grid: &[[bool; 5]; 5], x: u32, y: u32) -> bool {
    // Cell c covers [c*70 + 35, c*70 + 105], both ends included.
    let covering = |p: u32| -> [Option<usize>; 2] {
        let mut out = [None, None];
        if p < MARGIN {
            return out;
        }
        let q = p - MARGIN;
        let c = (q / PIXEL) as usize;
        if c < SPRITE as usize {
            out[0] = Some(c);
        }
        if q.is_multiple_of(PIXEL) && c >= 1 && c - 1 < SPRITE as usize {
            out[1] = Some(c - 1);
        }
        out
    };
    let (cols, rows) = (covering(x), covering(y));
    rows.iter().flatten().any(|r| cols.iter().flatten().any(|c| grid[*r][*c]))
}

/// RGB pixels of the identicon for `seed`, `size` x `size`.
pub fn render(seed: &str, size: u32) -> Vec<u8> {
    let grid = cells(seed);
    let fg = sprite_color(seed);
    let size = size.max(1);
    // Source canvas coordinate of each output row/column (nearest neighbour).
    let src: Vec<u32> = (0..size).map(|p| ((2 * p as u64 + 1) * NATIVE_SIZE as u64 / (2 * size as u64)) as u32).collect();
    let mut out = Vec::with_capacity((size * size * 3) as usize);
    for &y in &src {
        for &x in &src {
            out.extend_from_slice(if filled(&grid, x, y) { &fg } else { &BACKGROUND });
        }
    }
    out
}

/// The identicon for `seed` as an 8-bit RGB PNG, `size` x `size`.
pub fn png(seed: &str, size: u32) -> Vec<u8> {
    let size = size.max(1);
    let pixels = render(seed, size);
    let row = (size * 3) as usize;
    let mut raw = Vec::with_capacity(pixels.len() + size as usize);
    for line in pixels.chunks(row) {
        raw.push(0); // filter: none
        raw.extend_from_slice(line);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).expect("in-memory write");
    let idat = z.finish().expect("in-memory write");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, truecolour, deflate, adaptive, no interlace
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finalize().to_be_bytes());
}

/// MD5 (RFC 1321) as lowercase hex. Only for the identicon seed, which
/// legacy derives with MD5; not used for anything secret.
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32).collect();
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    let mut h: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in msg.chunks(64) {
        let m: Vec<u32> = block.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        h = [h[0].wrapping_add(a), h[1].wrapping_add(b), h[2].wrapping_add(c), h[3].wrapping_add(d)];
    }
    h.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_rfc_1321() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(
            md5_hex(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
        assert_eq!(identicon_id(1), "c4ca4238a0b923820dcc509a6f75849b");
    }

    #[test]
    fn hsl_conversion_matches_the_color_gem() {
        assert_eq!(hsl_to_rgb(0.0, 100.0, 50.0), [255, 0, 0]);
        assert_eq!(hsl_to_rgb(120.0, 100.0, 50.0), [0, 255, 0]);
        assert_eq!(hsl_to_rgb(240.0, 100.0, 50.0), [0, 0, 255]);
        assert_eq!(hsl_to_rgb(0.0, 0.0, 75.0), [191, 191, 191]);
        // l > 50%: t2 = l + s - l*s.
        assert_eq!(hsl_to_rgb(210.0, 65.0, 75.0), [150, 191, 233]);
    }

    /// Id 1: seed c4ca4238a0b923820dcc509a6f75849b.
    #[test]
    fn grid_and_colour_follow_the_seed() {
        let seed = identicon_id(1);
        // Digits 0-4 "c4ca4" (middle column): 12, 4, 12, 10, 4 are all even.
        // Digits 5-9 "238a0": 2 even, 3 odd, 8 even, 10 even, 0 even.
        // Digits 10-14 "b9238": 11 odd, 9 odd, 2 even, 3 odd, 8 even.
        let g = cells(&seed);
        let rows: Vec<String> = g.iter().map(|r| r.iter().map(|c| if *c { '#' } else { '.' }).collect()).collect();
        assert_eq!(rows, [".###.", "..#..", "#####", ".###.", "#####"]);
        // Digits 25-27 "f75" (3957), 28-29 "84" (132), 30-31 "9b" (155).
        let expected = hsl_to_rgb(3957.0 * 360.0 / 4095.0, 65.0 - 132.0 * 20.0 / 255.0, 75.0 - 155.0 * 20.0 / 255.0);
        assert_eq!(sprite_color(&seed), expected);
    }

    #[test]
    fn native_size_reproduces_the_legacy_canvas() {
        let seed = identicon_id(1);
        let px = render(&seed, NATIVE_SIZE);
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * NATIVE_SIZE + x) * 3) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        let fg = sprite_color(&seed);
        // Margin.
        assert_eq!(at(0, 0), BACKGROUND);
        assert_eq!(at(34, 200), BACKGROUND);
        // Row 2 is all filled, x = 35 to 385 (column 4's inclusive edge).
        assert_eq!(at(35, 175), fg);
        assert_eq!(at(385, 175), fg);
        assert_eq!(at(386, 175), BACKGROUND);
        assert_eq!(at(200, 385), fg);
        assert_eq!(at(200, 386), BACKGROUND);
        // Row 0, column 0 is empty, column 1 filled: x = 105 is the
        // inclusive right edge of column 0's rect *and* column 1's start.
        assert_eq!(at(104, 35), BACKGROUND);
        assert_eq!(at(105, 35), fg);
        // Row 1 only has the middle column: [175, 245].
        assert_eq!(at(174, 140), BACKGROUND);
        assert_eq!(at(175, 140), fg);
        assert_eq!(at(245, 140), fg);
        assert_eq!(at(246, 140), BACKGROUND);
        // y = 105 is the shared edge of rows 0 and 1: filled where either is.
        assert_eq!(at(140, 105), fg);
        assert_eq!(at(60, 105), BACKGROUND);
    }

    #[test]
    fn png_is_well_formed_and_deterministic() {
        let seed = identicon_id(42);
        let a = png(&seed, 64);
        assert_eq!(&a[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&a[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(a[16..20].try_into().unwrap()), 64);
        assert_eq!(u32::from_be_bytes(a[20..24].try_into().unwrap()), 64);
        assert_eq!(&a[a.len() - 8..a.len() - 4], b"IEND");
        assert_eq!(a, png(&seed, 64));
        assert_ne!(a, png(&identicon_id(43), 64));
        // The decoded pixels are the rendered ones.
        let start = 8 + 25 + 8;
        let len = u32::from_be_bytes(a[33..37].try_into().unwrap()) as usize;
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&a[start..start + len]), &mut raw).unwrap();
        let px: Vec<u8> = raw.chunks(64 * 3 + 1).flat_map(|r| r[1..].to_vec()).collect();
        assert_eq!(px, render(&seed, 64));
    }
}
