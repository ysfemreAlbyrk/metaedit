//! Repo asset generator — run from the workspace root:
//!
//!   cargo run -p metaedit-gui --example gen_assets -- assets/
//!
//! Writes: icon.png (256px), icon.ico (PNG-in-ICO), banner.png (social
//! preview) and sample.png (a demo image carrying real PNG metadata,
//! used for screenshots). Everything is generated in pure Rust — no
//! image dependencies — so the assets stay reproducible.

use std::fs;
use std::path::Path;

// ---------------------------------------------------------------------------
// palette — mirrors theme:: in src/main.rs so assets match the app
// ---------------------------------------------------------------------------
const BG_DEEP: [u8; 3] = [11, 14, 20];
const BG_PANEL: [u8; 3] = [16, 21, 30];
const EDGE: [u8; 3] = [38, 47, 64];
const TEXT: [u8; 3] = [223, 230, 239];
const TEXT_DIM: [u8; 3] = [126, 140, 158];
const ACCENT: [u8; 3] = [63, 213, 186]; // teal
const ACCENT_WARM: [u8; 3] = [238, 179, 99];
const VIOLET: [u8; 3] = [169, 148, 230];

// ---------------------------------------------------------------------------
// minimal PNG encoder (RGBA8 + optional tEXt chunks)
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, e) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// zlib stream made of *stored* (uncompressed) deflate blocks — simple and
/// perfectly valid; the GUI decodes it via its normal loader.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01]; // zlib header: deflate, fastest
    for (i, blk) in data.chunks(65535).enumerate() {
        let last = i * 65535 + blk.len() == data.len();
        out.push(if last { 1 } else { 0 });
        let len = blk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(blk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn png_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let mut crc = crc32(ty);
    crc = crc32_continue(crc, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_continue(seed: u32, data: &[u8]) -> u32 {
    // incremental: un-finish, absorb, re-finish
    let mut table = [0u32; 256];
    for (i, e) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    let mut c = seed ^ 0xFFFF_FFFF;
    for &b in data {
        c = table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn png_encode(w: u32, h: u32, rgba: &[u8], texts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    png_chunk(&mut out, b"IHDR", &ihdr);
    for (k, v) in texts {
        let mut d = k.as_bytes().to_vec();
        d.push(0);
        d.extend_from_slice(v.as_bytes());
        png_chunk(&mut out, b"tEXt", &d);
    }
    // scanlines: filter byte 0 + RGBA rows
    let stride = w as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    png_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// Windows .ico — a single PNG payload is valid since Vista.
fn ico_encode(png: &[u8], size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]); // reserved, type=icon
    out.extend_from_slice(&1u16.to_le_bytes()); // count
    out.push(size.min(255) as u8); // width (0 == 256)
    out.push(size.min(255) as u8); // height
    out.extend_from_slice(&[0, 0]); // colors, reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // offset
    out.extend_from_slice(png);
    out
}

// ---------------------------------------------------------------------------
// drawing helpers — RGBA canvas
// ---------------------------------------------------------------------------

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize, c: [u8; 3]) -> Self {
        let mut px = vec![0u8; w * h * 4];
        for i in 0..w * h {
            px[i * 4..i * 4 + 3].copy_from_slice(&c);
            px[i * 4 + 3] = 255;
        }
        Self { w, h, px }
    }

    fn blend(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = ((y as usize) * self.w + x as usize) * 4;
        for ch in 0..3 {
            let s = self.px[i + ch] as f32;
            self.px[i + ch] = (s + (c[ch] as f32 - s) * a) as u8;
        }
        self.px[i + 3] = 255;
    }

    /// The app mark: rounded box, teal diamond ring, dark core — same SDF
    /// math as `app_icon()` in main.rs, scaled by `s` (px per unit).
    fn draw_mark(&mut self, cx: f32, cy: f32, s: f32, glow: bool) {
        let r = (34.0 * s) as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let (fx, fy) = (dx as f32 / s, dy as f32 / s);
                let (qx, qy) = (fx.abs() - 18.0, fy.abs() - 18.0);
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 14.0;
                if glow && d > 0.0 {
                    let g = (1.0 - d / 10.0).max(0.0);
                    if g > 0.0 {
                        self.blend(cx as i32 + dx, cy as i32 + dy, ACCENT, g * g * 0.18);
                    }
                    continue;
                }
                if d > 0.0 {
                    continue;
                }
                let edge = (-d / 1.2).min(1.0); // 1px-ish AA
                let m = fx.abs() + fy.abs();
                let col = if m <= 9.0 {
                    BG_DEEP
                } else if m <= 22.0 {
                    ACCENT
                } else {
                    BG_PANEL
                };
                // soft the ring edges too
                let ra = if m > 9.0 && m <= 22.0 {
                    ((m - 9.0).min(22.0 - m) / 1.2).min(1.0)
                } else {
                    1.0
                };
                self.blend(cx as i32 + dx, cy as i32 + dy, col, edge * ra);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// tiny 5x7 bitmap font (only what the banner needs)
// ---------------------------------------------------------------------------
fn glyph(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x06],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        _ => [0; 7],
    }
}

fn draw_text(cv: &mut Canvas, text: &str, x0: i32, y0: i32, scale: i32, color: [u8; 3]) -> i32 {
    let mut cx = x0;
    for ch in text.chars() {
        let g = glyph(ch.to_ascii_uppercase());
        for (row, &bits) in g.iter().enumerate() {
            for bit in 0..5 {
                if bits & (0x10 >> bit) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            cv.blend(
                                cx + bit * scale + sx,
                                y0 + row as i32 * scale + sy,
                                color,
                                1.0,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * scale; // 5px glyph + 1px gap
    }
    cx - x0 - scale // width drawn
}

// ---------------------------------------------------------------------------
// assets
// ---------------------------------------------------------------------------

fn make_icon(size: usize) -> Vec<u8> {
    let mut cv = Canvas::new(size, size, [0, 0, 0]); // transparent
    for i in 0..size * size {
        cv.px[i * 4 + 3] = 0;
    }
    let c = size as f32 / 2.0;
    cv.draw_mark(c, c, size as f32 / 64.0, false);
    cv.px
}

fn make_banner() -> Vec<u8> {
    let (w, h) = (1280usize, 640usize);
    let mut cv = Canvas::new(w, h, BG_DEEP);
    // subtle vertical lift + faint grid
    for y in 0..h {
        let t = y as f32 / h as f32;
        let lift = [((BG_DEEP[0] as f32 + 10.0 * t) as u8).min(255), 0, 0];
        for x in 0..w {
            let i = (y * w + x) * 4;
            cv.px[i] = (cv.px[i] as f32 * (1.0 - t) + lift[0] as f32 * t) as u8;
            cv.px[i + 1] = (cv.px[i + 1] as f32 * (1.0 - t) + (BG_DEEP[1] as f32 + 12.0 * t)) as u8;
            cv.px[i + 2] = (cv.px[i + 2] as f32 * (1.0 - t) + (BG_DEEP[2] as f32 + 16.0 * t)) as u8;
        }
    }
    for gx in (0..w).step_by(80) {
        for y in 0..h {
            cv.blend(gx as i32, y as i32, EDGE, 0.35);
        }
    }
    for gy in (0..h).step_by(80) {
        for x in 0..w {
            cv.blend(x as i32, gy as i32, EDGE, 0.35);
        }
    }
    // big mark with glow, left of center
    cv.draw_mark(300.0, 320.0, 3.6, true);
    // wordmark — pixel font, "META" teal + "EDIT" light
    let mut x = 480i32;
    let y = 210i32;
    x += draw_text(&mut cv, "META", x, y, 16, ACCENT);
    draw_text(&mut cv, "EDIT", x, y, 16, TEXT);
    draw_text(&mut cv, "UNIVERSAL METADATA EDITOR", 484, 360, 5, TEXT_DIM);
    // field chips — the namespaces
    let chips: &[(&str, [u8; 3])] = &[
        ("EXIF", ACCENT),
        ("PNG", VIOLET),
        ("PDF", ACCENT_WARM),
        ("XMP", [240, 160, 190]),
        ("FILE", [150, 175, 140]),
        ("FS", [140, 170, 210]),
    ];
    let mut cx = 484i32;
    for (name, col) in chips {
        let tw = name.len() as i32 * 6 * 4 - 4;
        // chip box
        for yy in -6..(7 * 4 + 6) {
            for xx in -8..(tw + 8) {
                let on_edge = yy == -6 || yy == 7 * 4 + 5 || xx == -8 || xx == tw + 7;
                if on_edge {
                    cv.blend(cx + xx, 460 + yy, *col, 0.9);
                } else {
                    cv.blend(cx + xx, 460 + yy, BG_PANEL, 0.85);
                }
            }
        }
        draw_text(&mut cv, name, cx, 460, 4, *col);
        cx += tw + 56;
    }
    cv.px
}

fn make_sample() -> Vec<u8> {
    let (w, h) = (640usize, 400usize);
    let mut cv = Canvas::new(w, h, [18, 24, 34]);
    // diagonal teal→violet gradient wash
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
            let i = (y * w + x) * 4;
            for ch in 0..3 {
                let a = [34, 60, 80][ch] as f32;
                let b = [60, 40, 90][ch] as f32;
                cv.px[i + ch] = (a + (b - a) * t) as u8;
            }
        }
    }
    cv.draw_mark(320.0, 170.0, 2.4, true);
    let tw = "SAMPLE".len() as i32 * 6 * 6 - 6;
    draw_text(&mut cv, "SAMPLE", 320 - tw / 2, 300, 6, TEXT);
    cv.px
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "assets".to_string());
    fs::create_dir_all(&dir).unwrap();
    let dir = Path::new(&dir);

    let icon_px = make_icon(256);
    let icon_png = png_encode(256, 256, &icon_px, &[]);
    fs::write(dir.join("icon.png"), &icon_png).unwrap();
    fs::write(dir.join("icon.ico"), ico_encode(&icon_png, 256)).unwrap();

    fs::write(
        dir.join("banner.png"),
        png_encode(1280, 640, &make_banner(), &[]),
    )
    .unwrap();

    let sample_px = make_sample();
    fs::write(
        dir.join("sample.png"),
        png_encode(
            640,
            400,
            &sample_px,
            &[
                ("Title", "metaedit sample render"),
                ("Author", "Yusuf Emre Albayrak"),
                ("Description", "Generated test image carrying real PNG tEXt metadata"),
                ("Software", "metaedit"),
                ("Comment", "feel free to edit every field you see"),
            ],
        ),
    )
    .unwrap();

    println!("assets written to {}", dir.display());
}
