use crate::engine::{GlowShape, GlyphPreset};
use crate::win::{CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, HANDLE, HDC, Point, SelectObject, wide};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;

const WIDTH: usize = 32;
const HEIGHT: usize = 56;
const FONT_HEIGHT: i32 = 47;
const BASELINE: i32 = 44;
pub const CELL_ASPECT: f32 = WIDTH as f32 / HEIGHT as f32;

type Mask = Vec<u8>;
type Ramp = Vec<Mask>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MaskStyle {
    Text(GlyphPreset),
    Glow(GlowShape),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GridKey {
    style: MaskStyle,
    width: usize,
    height: usize,
}

pub struct GridMasks {
    key: GridKey,
    sizes: [Ramp; 4],
}

impl GridMasks {
    pub fn get(slot: &mut Option<Self>, style: MaskStyle, width: usize, height: usize) -> &Self {
        let key = GridKey { style, width, height };
        if slot.as_ref().is_none_or(|masks| masks.key != key) {
            let ramp = atlas().ramp(style);
            let sizes = std::array::from_fn(|i| {
                ramp.iter().map(|mask| resize(mask, width + (i & 1), height + (i >> 1))).collect()
            });
            *slot = Some(Self { key, sizes });
        }
        slot.as_ref().unwrap()
    }

    pub fn tile(&self, width: usize, height: usize) -> &[Mask] {
        let index = (height - self.key.height) * 2 + (width - self.key.width);
        &self.sizes[index]
    }
}

struct Atlas {
    text: [Ramp; GlyphPreset::ALL.len()],
    glow: [Ramp; GlyphPreset::ALL.len()],
    shapes: [Ramp; 3],
}

impl Atlas {
    fn new() -> Self {
        let fonts = Fonts::new();
        let mut rasterized = HashMap::new();
        let text = GlyphPreset::ALL.map(|preset| {
            let symbols = match preset {
                GlyphPreset::Terminal => " .,:;-~+*#%@",
                GlyphPreset::Binary => " .11100100",
                GlyphPreset::Strokes => " ._-\\/|+=x#",
                GlyphPreset::Blocks => " ░▒▓█",
                GlyphPreset::Detailed => " .,':;iIl!~+?][avxzYXQO0#MW&8%B@$",
                GlyphPreset::Matrix => " .:17xkN32Z4ME8#%$",
                GlyphPreset::Punctuation => " .,':;^!~<>?+*&%@",
                GlyphPreset::Math => " .·:−+×=÷≠±∞∑≡#",
                GlyphPreset::Latin => " .rvxcaeonumwQDHGMB",
                GlyphPreset::Braille => return braille_ramp(),
                GlyphPreset::Halftone => return (0..=10).map(|i| {
                    if i == 0 { vec![0; WIDTH * HEIGHT] } else { dot(0.12 + i as f32 * 0.037) }
                }).collect(),
            };
            symbols.chars().map(|symbol| {
                rasterized.entry(symbol).or_insert_with(|| fonts.mask(symbol)).clone()
            }).collect()
        });
        let glow = std::array::from_fn(|index| text[index].iter().map(|mask| soften(mask)).collect());
        let shapes = [GlowShape::Squares, GlowShape::Dots, GlowShape::Crosses].map(|shape| {
            vec![mask_from(|x, y| {
                let (x, y) = (x.abs(), y.abs());
                let reach = x.max(y);
                let distance = match shape {
                    GlowShape::Squares => (reach - 0.27).abs() - 0.025,
                    GlowShape::Dots => x.hypot(y) - 0.13,
                    GlowShape::Crosses => (x.min(y) - 0.035).max(reach - 0.27),
                    GlowShape::Glyphs(_) => unreachable!(),
                };
                let core = (0.5 - distance * 58.0).clamp(0.0, 1.0);
                let halo = (1.0 - distance.max(0.0) / 0.16).clamp(0.0, 1.0).powi(3);
                (178.0 * core + 77.0 * halo) as u8
            })]
        });
        Self { text, glow, shapes }
    }

    fn ramp(&self, style: MaskStyle) -> &[Mask] {
        match style {
            MaskStyle::Text(preset) => &self.text[preset as usize],
            MaskStyle::Glow(GlowShape::Glyphs(preset)) => &self.glow[preset as usize],
            MaskStyle::Glow(shape) => &self.shapes[shape.code()],
        }
    }
}

fn atlas() -> &'static Atlas {
    static ATLAS: OnceLock<Atlas> = OnceLock::new();
    ATLAS.get_or_init(Atlas::new)
}

fn mask_from(mut alpha: impl FnMut(f32, f32) -> u8) -> Mask {
    (0..WIDTH * HEIGHT).map(|i| {
        let x = ((i % WIDTH) as f32 + 0.5) / WIDTH as f32 - 0.5;
        let y = ((i / WIDTH) as f32 + 0.5 - HEIGHT as f32 / 2.0) / WIDTH as f32;
        alpha(x, y)
    }).collect()
}

fn dot(radius: f32) -> Mask {
    mask_from(|x, y| ((0.5 + (radius - x.hypot(y)) * WIDTH as f32).clamp(0.0, 1.0) * 255.0) as u8)
}

fn braille_ramp() -> Ramp {
    let positions = [(-0.22f32, -0.54f32), (0.22, 0.54), (0.22, -0.18), (-0.22, 0.18),
        (-0.22, -0.18), (0.22, 0.18), (0.22, -0.54), (-0.22, 0.54)];
    (0..=positions.len()).map(|amount| mask_from(|x, y| {
        let coverage = positions[..amount].iter().map(|&(px, py)| {
            (0.5 + (0.093 - (x - px).hypot(y - py)) * WIDTH as f32).clamp(0.0, 1.0)
        }).fold(0.0, f32::max);
        (coverage * 255.0) as u8
    })).collect()
}

fn soften(mask: &[u8]) -> Mask {
    let mut glow = vec![0; mask.len()];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let offset = y * WIDTH + x;
            let mut halo = 0u32;
            for yy in y.saturating_sub(3)..=(y + 3).min(HEIGHT - 1) {
                for xx in x.saturating_sub(3)..=(x + 3).min(WIDTH - 1) {
                    halo += u32::from(mask[yy * WIDTH + xx]);
                }
            }
            glow[offset] = ((8 * u32::from(mask[offset]) + halo * 4 / 49) / 12) as u8;
        }
    }
    glow
}

fn resize(mask: &[u8], width: usize, height: usize) -> Mask {
    let mut horizontal = vec![0; width * HEIGHT];
    for (source, target) in mask.chunks_exact(WIDTH).zip(horizontal.chunks_exact_mut(width)) {
        for (x, pixel) in target.iter_mut().enumerate() {
            *pixel = resample(WIDTH, width, x, |i| source[i]);
        }
    }
    let mut output = vec![0; width * height];
    for (y, row) in output.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = resample(HEIGHT, height, y, |i| horizontal[i * width + x]);
        }
    }
    output
}

fn resample(from: usize, to: usize, index: usize, sample: impl Fn(usize) -> u8) -> u8 {
    if to >= from {
        let center = ((index * 2 + 1) * from * 128 / to).saturating_sub(128);
        let left = (center / 256).min(from - 1);
        let right = (left + 1).min(from - 1);
        let mix = center % 256;
        return ((usize::from(sample(left)) * (256 - mix) + usize::from(sample(right)) * mix + 128) / 256) as u8;
    }
    let start = index * from;
    let end = start + from;
    let sum: usize = (start / to..=(end - 1) / to).map(|input| {
        let overlap = end.min((input + 1) * to) - start.max(input * to);
        usize::from(sample(input)) * overlap
    }).sum();
    ((sum + from / 2) / from) as u8
}

#[repr(C)]
#[derive(Default)]
struct GlyphMetrics {
    width: u32,
    height: u32,
    origin: Point,
    advance_x: i16,
    advance_y: i16,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetGlyphIndicesW(dc: HDC, text: *const u16, count: i32, glyphs: *mut u16, flags: u32) -> u32;
    fn GetGlyphOutlineW(dc: HDC, glyph: u32, format: u32, metrics: *mut GlyphMetrics,
        byte_count: u32, bitmap: *mut c_void, transform: *const [u32; 4]) -> u32;
}

struct Fonts {
    dc: HDC,
    fonts: [HANDLE; 2],
}

impl Fonts {
    fn new() -> Self {
        let dc = unsafe { CreateCompatibleDC(0) };
        let fonts = ["Consolas", "Segoe UI Symbol"].map(|face| unsafe {
            CreateFontW(-FONT_HEIGHT, 0, 0, 0, 500, 0, 0, 0, 1, 7, 0, 4, 0, wide(face).as_ptr())
        });
        Self { dc, fonts }
    }

    fn mask(&self, symbol: char) -> Mask {
        if symbol == ' ' { return vec![0; WIDTH * HEIGHT]; }
        for &font in &self.fonts {
            if self.dc == 0 || font == 0 { continue; }
            let previous = unsafe { SelectObject(self.dc, font) };
            let result = read_outline(self.dc, symbol as u16);
            unsafe { SelectObject(self.dc, previous); }
            if let Some(mask) = result { return mask; }
        }
        // Missing font data must never display the Windows replacement square.
        dot(0.14)
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        if self.dc != 0 { unsafe { DeleteDC(self.dc); } }
        for &font in &self.fonts {
            if font != 0 { unsafe { DeleteObject(font); } }
        }
    }
}

fn read_outline(dc: HDC, symbol: u16) -> Option<Mask> {
    const GRAYSCALE_GLYPH_INDEX: u32 = 6 | 0x80;
    const IDENTITY: [u32; 4] = [0x1_0000, 0, 0, 0x1_0000];
    let mut index = 0xffff;
    let count = unsafe { GetGlyphIndicesW(dc, &symbol, 1, &mut index, 1) };
    if count != 1 || index == 0xffff { return None; }
    let mut metrics = GlyphMetrics::default();
    let count = unsafe { GetGlyphOutlineW(dc, u32::from(index), GRAYSCALE_GLYPH_INDEX,
        &mut metrics, 0, null_mut(), &IDENTITY) };
    if count == 0 || count > 64 * 1024 { return None; }
    let mut bitmap = vec![0u8; count as usize];
    let read = unsafe { GetGlyphOutlineW(dc, u32::from(index), GRAYSCALE_GLYPH_INDEX,
        &mut metrics, count, bitmap.as_mut_ptr().cast(), &IDENTITY) };
    if read == u32::MAX { return None; }

    let mut mask = vec![0; WIDTH * HEIGHT];
    let stride = (metrics.width as usize + 3) & !3;
    if stride == 0 || stride * metrics.height as usize > bitmap.len() { return None; }
    let x = (WIDTH as i32 - i32::from(metrics.advance_x)) / 2 + metrics.origin.x;
    let y = BASELINE - metrics.origin.y;
    for (row, line) in bitmap.chunks_exact(stride).take(metrics.height as usize).enumerate() {
        let yy = y + row as i32;
        if !(0..HEIGHT as i32).contains(&yy) { continue; }
        for (column, coverage) in line.iter().take(metrics.width as usize).enumerate() {
            let xx = x + column as i32;
            if (0..WIDTH as i32).contains(&xx) {
                mask[yy as usize * WIDTH + xx as usize] = (u16::from((*coverage).min(64)) * 255 / 64) as u8;
            }
        }
    }
    Some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_font_cells_keep_grayscale_strokes() {
        let fonts = Fonts::new();
        let lower = fonts.mask('a');
        let upper = fonts.mask('W');
        assert_ne!(lower, upper);
        let scaled = resize(&upper, 5, 9);
        assert!(scaled.iter().any(|&alpha| (1..=254).contains(&alpha)));
        assert!(scaled.iter().any(|&alpha| alpha >= 90));
    }
}
