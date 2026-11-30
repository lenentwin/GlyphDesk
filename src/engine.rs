use crate::glyphs::{CELL_ASPECT, GridMasks, MaskStyle};
use std::cell::RefCell;
use std::f32::consts::TAU;

pub const DEMO_DURATION: f64 = 8.0;
pub const TOP_COLUMNS: (usize, usize) = (32, 420);
pub const GLOW_COLUMNS: (usize, usize) = (24, 320);
const BACKDROP: u32 = rgb(7, 9, 13);
const PHOSPHOR: u32 = rgb(212, 243, 164);
const GLOW: u32 = rgb(146, 106, 255);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopLayer {
    Ascii,
    Video,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowShape {
    Squares,
    Dots,
    Crosses,
    Glyphs(GlyphPreset),
}

impl GlowShape {
    pub fn code(self) -> usize {
        match self {
            Self::Squares => 0,
            Self::Dots => 1,
            Self::Crosses => 2,
            Self::Glyphs(GlyphPreset::Strokes) => 6,
            Self::Glyphs(GlyphPreset::Blocks) => 5,
            Self::Glyphs(preset) => 3 + preset as usize,
        }
    }

    pub fn from_code(code: usize) -> Option<Self> {
        if code < 3 { return Some([Self::Squares, Self::Dots, Self::Crosses][code]); }
        let index = match code {
            5 => GlyphPreset::Blocks as usize,
            6 => GlyphPreset::Strokes as usize,
            _ => code - 3,
        };
        GlyphPreset::ALL.get(index).copied().map(Self::Glyphs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphPreset {
    Terminal,
    Binary,
    Strokes,
    Blocks,
    Detailed,
    Matrix,
    Punctuation,
    Math,
    Braille,
    Halftone,
    Latin,
}

impl GlyphPreset {
    pub const ALL: [Self; 11] = [
        Self::Terminal, Self::Binary, Self::Strokes, Self::Blocks, Self::Detailed, Self::Matrix,
        Self::Punctuation, Self::Math, Self::Braille, Self::Halftone, Self::Latin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Terminal => "Терминал",
            Self::Binary => "Двоичный 01",
            Self::Strokes => "Штрихи",
            Self::Blocks => "Блоки",
            Self::Detailed => "Детальный",
            Self::Matrix => "Матрица",
            Self::Punctuation => "Пунктуация",
            Self::Math => "Математика",
            Self::Braille => "Брайль",
            Self::Halftone => "Полутон",
            Self::Latin => "Латиница",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resolution {
    Hd,
    #[default]
    FullHd,
    Qhd,
    Uhd,
    Custom(u16, u16),
}

impl Resolution {
    pub const ALL: [Self; 4] = [Self::Hd, Self::FullHd, Self::Qhd, Self::Uhd];

    pub fn custom(width: u16, height: u16) -> Option<Self> {
        ((2..=4096).contains(&width) && (2..=4096).contains(&height))
            .then_some(Self::Custom(width, height))
    }

    pub fn edge(self) -> usize {
        match self {
            Self::Hd => 1280,
            Self::FullHd => 1920,
            Self::Qhd => 2560,
            Self::Uhd => 3840,
            Self::Custom(width, height) => usize::from(width.max(height)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hd => "720p",
            Self::FullHd => "1080p",
            Self::Qhd => "1440p",
            Self::Uhd => "4K",
            Self::Custom(..) => "Своё разрешение…",
        }
    }

    pub fn caption(self) -> String {
        match self {
            Self::Custom(width, height) => format!("{width}×{height}"),
            preset => preset.label().into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    pub top: TopLayer,
    pub columns: usize,
    pub colored: bool,
    pub preset: GlyphPreset,
    pub top_color: u32,
    pub top_opacity: u8,
    pub glow: bool,
    pub shape: GlowShape,
    pub glow_columns: usize,
    pub glow_color: u32,
    pub glow_opacity: u8,
    pub resolution: Resolution,
    pub crop_custom: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            top: TopLayer::Ascii,
            columns: 144,
            colored: false,
            preset: GlyphPreset::Detailed,
            top_color: PHOSPHOR,
            top_opacity: 96,
            glow: true,
            shape: GlowShape::Dots,
            glow_columns: 89,
            glow_color: GLOW,
            glow_opacity: 42,
            resolution: Resolution::default(),
            crop_custom: true,
        }
    }
}

#[derive(Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Frame {
    pub fn blank(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![0; width * height] }
    }

    pub fn bytes(&self) -> &[u8] {
        // A BGRA pixel is a little-endian u32 on Windows.
        unsafe { std::slice::from_raw_parts(self.pixels.as_ptr().cast(), self.pixels.len() * 4) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.pixels.as_mut_ptr().cast(), self.pixels.len() * 4) }
    }
}

pub const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    0xff000000 | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32
}

fn luma(red: u32, green: u32, blue: u32) -> u32 {
    (54 * red + 183 * green + 19 * blue) >> 8
}

fn blend(base: u32, over: u32, alpha: u32) -> u32 {
    let inverse = 255 - alpha;
    let red_blue = (((base & 0x00ff00ff) * inverse + (over & 0x00ff00ff) * alpha) >> 8)
        & 0x00ff00ff;
    let green = (((base & 0x0000ff00) * inverse + (over & 0x0000ff00) * alpha) >> 8)
        & 0x0000ff00;
    0xff000000 | red_blue | green
}

pub struct Renderer {
    masks: RefCell<[Option<GridMasks>; 2]>,
}

impl Renderer {
    pub fn new() -> Self { Self { masks: RefCell::new([None, None]) } }

    pub fn compose(&self, top: &Frame, under: Option<&Frame>, layers: Layers, size: (usize, usize)) -> Frame {
        let (width, height) = size;
        let mut result = Frame { width, height, pixels: vec![BACKDROP; width * height] };
        let crop = layers.crop_custom && matches!(layers.resolution, Resolution::Custom(..));
        if layers.glow && layers.glow_opacity > 0 {
            self.draw_grid(&mut result, under.unwrap_or(top), layers, true, crop);
        }
        if layers.top_opacity > 0 {
            match layers.top {
                TopLayer::Video => composite_video(&mut result, top, layers.top_opacity, crop),
                TopLayer::Ascii => self.draw_grid(&mut result, top, layers, false, crop),
            }
        }
        result
    }

    fn draw_grid(&self, result: &mut Frame, source: &Frame, layers: Layers, glow: bool, crop: bool) {
        let (input, output) = framing(result, source, crop);
        let (width, height) = output;
        let origin_x = (result.width - width) / 2;
        let origin_y = (result.height - height) / 2;
        let source_x = (source.width - input.0) / 2;
        let source_y = (source.height - input.1) / 2;
        let density = if glow { layers.glow_columns } else { layers.columns };
        let columns = density.clamp(1, width.min(input.0));
        let rows = ((height as f32 * columns as f32 * CELL_ASPECT / width as f32).round() as usize)
            .clamp(1, height.min(input.1));
        let x_input = edges(input.0, columns);
        let y_input = edges(input.1, rows);
        let mut cells = Vec::with_capacity(columns * rows);
        for yr in y_input.windows(2) {
            for xr in x_input.windows(2) {
                cells.push(sample(source, source_x + xr[0], source_y + yr[0], source_x + xr[1], source_y + yr[1]));
            }
        }
        let x_edges = edges(width, columns);
        let y_edges = edges(height, rows);
        let style = if glow { MaskStyle::Glow(layers.shape) } else { MaskStyle::Text(layers.preset) };
        let mut cache = self.masks.borrow_mut();
        let masks = GridMasks::get(&mut cache[usize::from(glow)], style, width / columns, height / rows);
        for (row, yr) in y_edges.windows(2).enumerate() {
            let tile_height = yr[1] - yr[0];
            for (column, xr) in x_edges.windows(2).enumerate() {
                let (brightness, color) = cells[row * columns + column];
                let tile_width = xr[1] - xr[0];
                let ramp = masks.tile(tile_width, tile_height);
                let level = (brightness as usize * (ramp.len() - 1) + 127) / 255;
                if level == 0 && ramp.len() > 1 { continue; }
                let (ink, opacity) = if glow {
                    let left = cells[row * columns + column.saturating_sub(1)].0;
                    let right = cells[row * columns + (column + 1).min(columns - 1)].0;
                    let above = cells[row.saturating_sub(1) * columns + column].0;
                    let below = cells[(row + 1).min(rows - 1) * columns + column].0;
                    let light = (4 * brightness + left + right + above + below) / 8;
                    let lifted = 255 - (255 - light).pow(2) / 255;
                    (layers.glow_color, lifted * u32::from(layers.glow_opacity) / 100)
                } else {
                    (if layers.colored { color } else { layers.top_color },
                        (132 + brightness * 123 / 255) * u32::from(layers.top_opacity) / 100)
                };
                if opacity == 0 { continue; }
                for (dy, line) in ramp[level].chunks_exact(tile_width).enumerate() {
                    let start = (yr[0] + dy + origin_y) * result.width + origin_x + xr[0];
                    let pixels = &mut result.pixels[start..start + tile_width];
                    for (pixel, &coverage) in pixels.iter_mut().zip(line) {
                        let alpha = (opacity * u32::from(coverage) + 127) / 255;
                        if alpha != 0 { *pixel = blend(*pixel, ink, alpha); }
                    }
                }
            }
        }
    }
}

fn composite_video(result: &mut Frame, source: &Frame, opacity: u8, crop: bool) {
    let overlay = |base: &mut u32, pixel: u32| {
        let alpha = (pixel >> 24) * u32::from(opacity) / 100;
        if alpha != 0 { *base = blend(*base, pixel, alpha); }
    };
    if (result.width, result.height) == (source.width, source.height) {
        for (base, &pixel) in result.pixels.iter_mut().zip(&source.pixels) { overlay(base, pixel); }
        return;
    }
    let sample_at = |index: usize, from: usize, to: usize| {
        let center = ((2 * index + 1) * from * 128 / to).saturating_sub(128);
        let first = (center / 256).min(from - 1);
        (first, (first + 1).min(from - 1), (center % 256) as u32)
    };
    let (input, (width, height)) = framing(result, source, crop);
    let source_x = (source.width - input.0) / 2;
    let source_y = (source.height - input.1) / 2;
    let left_margin = (result.width - width) / 2;
    let top_margin = (result.height - height) / 2;
    let columns: Vec<_> = (0..width).map(|x| sample_at(x, input.0, width)).collect();
    for (y, row) in result.pixels.chunks_exact_mut(result.width).skip(top_margin).take(height).enumerate() {
        let (top, bottom, dy) = sample_at(y, input.1, height);
        let row_a = &source.pixels[(top + source_y) * source.width + source_x..][..input.0];
        let row_b = &source.pixels[(bottom + source_y) * source.width + source_x..][..input.0];
        for (base, &(left, right, dx)) in row[left_margin..left_margin + width].iter_mut().zip(&columns) {
            let a = interpolate(row_a[left], row_a[right], dx);
            let b = interpolate(row_b[left], row_b[right], dx);
            overlay(base, interpolate(a, b, dy));
        }
    }
}

fn fitted_size(canvas: &Frame, source: &Frame) -> (usize, usize) {
    let scale = (canvas.width as f64 / source.width as f64).min(canvas.height as f64 / source.height as f64);
    (((source.width as f64 * scale).round() as usize).clamp(1, canvas.width),
     ((source.height as f64 * scale).round() as usize).clamp(1, canvas.height))
}

fn framing(canvas: &Frame, source: &Frame, crop: bool) -> ((usize, usize), (usize, usize)) {
    if crop {
        (fitted_size(source, canvas), (canvas.width, canvas.height))
    } else {
        ((source.width, source.height), fitted_size(canvas, source))
    }
}

#[cfg(test)]
#[test]
fn custom_canvas_crops_the_center_by_default_and_can_fit_with_margins() {
    let green = rgb(0, 255, 0);
    let red = rgb(255, 0, 0);
    let source = Frame { width: 8, height: 4, pixels: [red, red, green, green, green, green, red, red].repeat(4) };
    let layers = Layers { top: TopLayer::Video, glow: false, top_opacity: 100,
        resolution: Resolution::Custom(4, 4), ..Layers::default() };
    let renderer = Renderer::new();
    let cropped = renderer.compose(&source, None, layers, (4, 4));
    assert!(cropped.pixels.iter().all(|&pixel| pixel == blend(BACKDROP, green, 255)));
    let fitted = renderer.compose(&source, None, Layers { crop_custom: false, ..layers }, (4, 4));
    assert_eq!(&fitted.pixels[..4], &[BACKDROP; 4]);
    assert_eq!(&fitted.pixels[12..], &[BACKDROP; 4]);
}

fn interpolate(a: u32, b: u32, weight: u32) -> u32 {
    const CHANNELS: u32 = 0x00ff00ff;
    let mix = |a, b| {
        let a = (a & CHANNELS) * (256 - weight);
        let b = (b & CHANNELS) * weight;
        ((a + b) >> 8) & CHANNELS
    };
    mix(a, b) | (mix(a >> 8, b >> 8) << 8)
}


fn edges(pixels: usize, cells: usize) -> Vec<usize> {
    (0..=cells).map(|index| index * pixels / cells).collect()
}

fn sample(frame: &Frame, left: usize, top: usize, right: usize, bottom: usize) -> (u32, u32) {
    let mut sum = [0u64; 3];
    let count = ((right - left) * (bottom - top)) as u64;
    for y in top..bottom {
        for &pixel in &frame.pixels[y * frame.width + left..y * frame.width + right] {
            let alpha = u64::from(pixel >> 24);
            sum[0] += u64::from((pixel >> 16) & 255) * alpha;
            sum[1] += u64::from((pixel >> 8) & 255) * alpha;
            sum[2] += u64::from(pixel & 255) * alpha;
        }
    }
    let [red, green, blue] = sum.map(|value| (value / (255 * count)) as u32);
    let brightness = luma(red, green, blue);
    let tone = if brightness < 12 {
        0
    } else {
        (((brightness - 12) as f32 / 243.0).powf(0.78) * 255.0) as u32
    };
    let lift = |channel: u32| (channel + (255 - channel) / 4) as u8;
    (tone, rgb(lift(red), lift(green), lift(blue)))
}

pub fn demo_frame(width: usize, height: usize, seconds: f64) -> Frame {
    let mut frame = Frame::blank(width, height);
    let phase = (seconds / DEMO_DURATION) as f32 * TAU;
    let angle = -0.32 + 0.06 * phase.sin();
    let (sine, cosine) = angle.sin_cos();
    let inverse_height = 1.0 / height as f32;
    let lit_x = -0.48 + 0.12 * phase.cos();
    let lit_y = -0.54;
    for y in 0..height {
        let py = (y as f32 - height as f32 / 2.0) * inverse_height;
        for x in 0..width {
            let px = (x as f32 - width as f32 / 2.0) * inverse_height;
            let distance_squared = px * px + py * py;
            let spin_x = px * cosine - py * sine;
            let spin_y = px * sine + py * cosine;
            let ring = (spin_x.powi(2) + (spin_y / 0.35).powi(2)).sqrt();
            let hash = (x as u32).wrapping_mul(0x343fd) ^ (y as u32).wrapping_mul(0x119de1f3);
            let star = if hash.wrapping_mul(0x27d4eb2d) >> 23 == 19 { 0.34 } else { 0.0 };
            let sky = 0.022 + (0.17 - distance_squared).max(0.0) * 0.24 + star;
            let mut color = [sky * 0.61, sky * 0.72, sky * 1.25];
            let inside = distance_squared < 0.252 * 0.252;
            if inside {
                let radius = 0.252;
                let nx = px / radius;
                let ny = py / radius;
                let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                let illumination = (nx * lit_x + ny * lit_y + nz * 0.65).max(0.0);
                let bands = (ny * 44.0 + (nx * 3.1 + phase.sin()).sin() * 1.8).sin();
                let grain = ((hash >> 14) & 15) as f32 / 15.0;
                let cloud = (ny * 96.0 + nx * 2.4 + phase.cos() * 2.0).sin();
                let value = 0.07 + illumination * (0.76 + bands * 0.11 + cloud * 0.07 + grain * 0.09);
                color = [value * 0.81, value, value * 0.69 + 0.065];
            }
            if (0.323..0.693).contains(&ring) && (!inside || spin_y > 0.0) {
                let edge = ((ring - 0.323).min(0.693 - ring) * 45.0).clamp(0.0, 1.0);
                let bands = (ring * 173.0).sin() * 0.24
                    + (ring * 79.0 + 0.7).sin() * 0.22
                    + (ring * 311.0).cos() * 0.10;
                let side = (0.78 - spin_x * 0.47 + 0.09 * phase.sin()).clamp(0.0, 1.0);
                let value = ((0.47 + bands) * side * edge).clamp(0.0, 1.0);
                color = [value * 0.91, value * 0.74 + 0.03, value * 1.24 + 0.04];
            }
            let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0) as u8;
            frame.pixels[y * width + x] = rgb(channel(color[0]), channel(color[1]), channel(color[2]));
        }
    }
    frame
}
