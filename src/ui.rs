use crate::desktop::{contain, draw_frame, fill};
use crate::engine::{Frame, GLOW_COLUMNS, GlowShape, Layers, TOP_COLUMNS, TopLayer, rgb};
use crate::media::{Format, Source};
use crate::state::Preferences;
use crate::win::*;
use std::collections::HashMap;
use std::ptr::null_mut;

const BG: u32 = bgr(13, 15, 20);
const PANEL: u32 = bgr(22, 25, 32);
const RAISED: u32 = bgr(33, 38, 47);
const EDGE: u32 = bgr(45, 52, 64);
const STAGE: u32 = bgr(7, 9, 13);
const TEXT: u32 = bgr(244, 245, 236);
const MUTED: u32 = bgr(164, 174, 190);
const ACCENT: u32 = bgr(207, 243, 161);
const ACCENT_HOVER: u32 = bgr(223, 253, 183);
const ACCENT_INK: u32 = bgr(26, 39, 17);
const VIOLET: u32 = bgr(190, 165, 255);
const ERROR: u32 = bgr(255, 157, 157);

pub const fn bgr(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Seek,
    Opacity,
    Density,
    Glow,
    GlowDensity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Top,
    Glow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportScope {
    Composite,
    Top,
    Glow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    OpenGlow,
    RemoveGlow,
    Lane(Lane),
    ViewOriginal(bool),
    Play,
    Layer(TopLayer),
    Color(bool),
    PickColor(Lane),
    SetColor(Lane, u32),
    GlyphMenu,
    GlowGlyphMenu,
    ResolutionMenu,
    ToggleGlow,
    Shape(GlowShape),
    Adjust(Slider),
    Format(Format),
    Scope,
    Export,
    Wallpaper,
    WallpaperMenu,
    StopWallpaper,
    Settings(bool),
    ToggleStartup,
    ToggleEditorOnLogin,
    ToggleRestoreWallpaper,
    TogglePauseFullscreen,
    CloseBehaviorMenu,
    OpenLockSettings,
    OpenLockFrames,
    Cancel,
    Reset,
    ErrorDetails,
}

#[derive(Clone, Copy)]
pub struct Hit {
    pub rect: Rect,
    pub action: Action,
}

pub struct View<'a> {
    pub source: &'a Source,
    pub glow_source: Option<&'a Source>,
    pub timeline: &'a Source,
    pub lane: Lane,
    pub layers: Layers,
    pub frame: Option<&'a Frame>,
    pub original: bool,
    pub playing: bool,
    pub time: f64,
    pub format: Format,
    pub scope: ExportScope,
    pub hovered: Option<Action>,
    pub focused: Option<Action>,
    pub busy: bool,
    pub reading: bool,
    pub wall_on: bool,
    pub wall_saved: bool,
    pub wall_pending: bool,
    pub lock_pending: bool,
    pub startup: bool,
    pub preferences: Preferences,
    pub settings_open: bool,
    pub status: &'a str,
    pub error: bool,
    pub progress: Option<f64>,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Face {
    Normal,
    Medium,
    Bold,
    Mono,
}

#[derive(Default)]
pub struct Fonts(HashMap<(Face, i32), HANDLE>);

impl Fonts {
    fn get(&mut self, face: Face, size: i32) -> HANDLE {
        *self.0.entry((face, size)).or_insert_with(|| {
            let name = wide(if face == Face::Mono { "Consolas" } else { "Segoe UI" });
            let weight = match face {
                Face::Normal | Face::Mono => 400,
                Face::Medium => 600,
                Face::Bold => 700,
            };
            unsafe { CreateFontW(-size, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, name.as_ptr()) }
        })
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for &font in self.0.values() {
            unsafe { DeleteObject(font); }
        }
    }
}

struct Canvas<'a> {
    dc: HDC,
    scale: f64,
    fonts: &'a mut Fonts,
}

impl Canvas<'_> {
    fn unit(&self, coordinate: i32) -> i32 { (f64::from(coordinate) * self.scale).round() as i32 }

    fn map(&self, rect: Rect) -> Rect {
        Rect {
            left: self.unit(rect.left), top: self.unit(rect.top),
            right: self.unit(rect.right), bottom: self.unit(rect.bottom),
        }
    }

    fn fill(&self, rect: Rect, color: u32) { fill(self.dc, self.map(rect), color); }

    fn box_at(&self, rect: Rect, color: u32, border: u32, radius: i32) {
        let rect = self.map(rect);
        let diameter = self.unit(radius * 2);
        unsafe {
            let brush = CreateSolidBrush(color);
            let pen = CreatePen(0, self.unit(1).max(1), border);
            let old_brush = SelectObject(self.dc, brush);
            let old_pen = SelectObject(self.dc, pen);
            RoundRect(self.dc, rect.left, rect.top, rect.right, rect.bottom, diameter, diameter);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_brush);
            DeleteObject(pen);
            DeleteObject(brush);
        }
    }

    fn dot(&self, rect: Rect, color: u32) {
        let rect = self.map(rect);
        unsafe {
            let brush = CreateSolidBrush(color);
            let old_brush = SelectObject(self.dc, brush);
            let old_pen = SelectObject(self.dc, GetStockObject(8));
            Ellipse(self.dc, rect.left, rect.top, rect.right, rect.bottom);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_brush);
            DeleteObject(brush);
        }
    }

    fn line(&self, x1: i32, y1: i32, x2: i32, y2: i32, color: u32) {
        unsafe {
            let pen = CreatePen(0, self.unit(1).max(1), color);
            let old = SelectObject(self.dc, pen);
            MoveToEx(self.dc, self.unit(x1), self.unit(y1), null_mut());
            LineTo(self.dc, self.unit(x2), self.unit(y2));
            SelectObject(self.dc, old);
            DeleteObject(pen);
        }
    }

    fn text(&mut self, text: &str, rect: Rect, size: i32, face: Face, color: u32, align: u32) {
        self.draw_text(text, rect, size, face, color, 0x8024 | align);
    }

    fn draw_text(&mut self, text: &str, rect: Rect, size: i32, face: Face, color: u32, flags: u32) {
        let mut rect = self.map(rect);
        let text = wide(text);
        let size = self.unit(size).max(7);
        let font = self.fonts.get(face, size);
        unsafe {
            let old = SelectObject(self.dc, font);
            SetBkMode(self.dc, 1);
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, text.as_ptr(), -1, &mut rect, flags | 0x800);
            SelectObject(self.dc, old);
        }
    }
}

struct Editor<'a, 'b> {
    canvas: Canvas<'a>,
    state: &'b View<'b>,
    hits: Vec<Hit>,
}

#[derive(Clone, Copy)]
enum Button {
    Primary,
    Secondary,
    Selected,
    Segment,
    Link,
}

impl Editor<'_, '_> {
    fn button(&mut self, area: Rect, title: &str, action: Action, style: Button, enabled: bool) {
        let hover = enabled && self.state.hovered == Some(action);
        let focus = enabled && self.state.focused == Some(action);
        let (background, border, ink) = if !enabled {
            (PANEL, EDGE, MUTED)
        } else {
            match style {
                Button::Primary => (if hover { ACCENT_HOVER } else { ACCENT }, ACCENT, ACCENT_INK),
                Button::Secondary => (if hover { bgr(54, 61, 73) } else { RAISED }, EDGE, TEXT),
                Button::Selected => (bgr(51, 61, 51), bgr(88, 106, 76), ACCENT),
                Button::Segment => (if hover { RAISED } else { BG }, if hover { EDGE } else { BG }, MUTED),
                Button::Link => (if hover { RAISED } else { BG }, BG, MUTED),
            }
        };
        self.canvas.box_at(area, background, if focus { VIOLET } else { border }, 8);
        self.canvas.text(title, area, 13, Face::Medium, ink, 1);
        self.hit(area, action, enabled);
    }

    fn hit(&mut self, area: Rect, action: Action, enabled: bool) {
        if enabled { self.hits.push(Hit { rect: self.canvas.map(area), action }); }
    }

    fn segments(&mut self, rect: Rect, items: &[(&str, Action, bool)], enabled: bool) {
        self.canvas.box_at(rect, BG, EDGE, 10);
        let inner = Rect::new(rect.left + 4, rect.top + 4, rect.width() - 8, rect.height() - 8);
        for (i, &(title, action, selected)) in items.iter().enumerate() {
            let left = inner.left + inner.width() * i as i32 / items.len() as i32;
            let right = inner.left + inner.width() * (i + 1) as i32 / items.len() as i32;
            let style = if selected { Button::Selected } else { Button::Segment };
            self.button(Rect::new(left, inner.top, right - left, inner.height()), title, action, style, enabled);
        }
    }

    fn slider(&mut self, rect: Rect, label: &str, value: &str, normalized: f64, slider: Slider, enabled: bool) {
        self.canvas.text(label, Rect::new(rect.left, rect.top, rect.width() - 58, 20),
            13, Face::Normal, MUTED, 0);
        self.canvas.text(value, Rect::new(rect.right - 58, rect.top, 58, 20),
            13, Face::Mono, TEXT, 2);
        self.track(Rect::new(rect.left, rect.top + 21, rect.width(), 25), normalized, slider, enabled);
    }

    fn track(&mut self, rect: Rect, normalized: f64, slider: Slider, enabled: bool) {
        let selected = self.state.focused == Some(Action::Adjust(slider));
        let middle = rect.top + rect.height() / 2;
        let level = rect.left + 7 + (normalized.clamp(0.0, 1.0) * f64::from(rect.width() - 14)).round() as i32;
        let ink = if matches!(slider, Slider::Glow | Slider::GlowDensity) { VIOLET } else { ACCENT };
        self.canvas.box_at(Rect::new(rect.left, middle - 2, rect.width(), 5), EDGE, EDGE, 2);
        if enabled {
            self.canvas.box_at(Rect::new(rect.left, middle - 2, (level - rect.left).max(4), 5), ink, ink, 2);
            self.canvas.dot(Rect::new(level - 6, middle - 6, 12, 12), if selected { TEXT } else { ink });
        }
        self.hit(rect, Action::Adjust(slider), enabled);
    }

    fn header(&mut self, width: i32) {
        let mark = Rect::new(24, 18, 43, 43);
        self.canvas.box_at(mark, ACCENT, ACCENT, 12);
        self.canvas.line(36, 31, 42, 39, ACCENT_INK);
        self.canvas.line(42, 39, 36, 47, ACCENT_INK);
        self.canvas.line(47, 46, 55, 46, ACCENT_INK);
        self.canvas.text("Glyph Desk", Rect::new(80, 13, 280, 34), 25, Face::Bold, TEXT, 0);
        self.canvas.text("ASCII-конвертер и живые обои", Rect::new(81, 47, 330, 18), 12, Face::Normal, MUTED, 0);
        self.button(Rect::new(width - 459, 22, 121, 35), &format!("ASCII {}  ▾", self.state.layers.resolution.label()),
            Action::ResolutionMenu, Button::Secondary, true);
        self.button(Rect::new(width - 329, 22, 132, 35), "Настройки", Action::Settings(true), Button::Secondary, true);
        self.button(Rect::new(width - 188, 22, 164, 35), "＋   Открыть файл", Action::Open, Button::Secondary, !self.state.busy);
    }

    fn settings(&mut self, width: i32) {
        let panel_width = (width - 80).min(800);
        let left = (width - panel_width) / 2;
        let right = left + panel_width;
        let top = 88;
        self.canvas.text("Настройки Glyph Desk", Rect::new(left, 20, 465, 47), 27, Face::Bold, TEXT, 0);
        self.button(Rect::new(right - 138, 26, 138, 35), "‹   К редактору", Action::Settings(false), Button::Secondary, true);
        self.canvas.box_at(Rect::new(left, top, panel_width, 291), PANEL, EDGE, 15);
        let prefs = self.state.preferences;
        let switches = [
            ("Автозапуск Windows", self.state.startup, Action::ToggleStartup),
            ("Открывать редактор при автозапуске", prefs.show_editor_on_login, Action::ToggleEditorOnLogin),
            ("Восстанавливать живые обои при запуске", prefs.restore_wallpaper, Action::ToggleRestoreWallpaper),
            ("Пауза обоев в полноэкранном режиме", prefs.pause_fullscreen, Action::TogglePauseFullscreen),
        ];
        for (index, (label, enabled, action)) in switches.into_iter().enumerate() {
            let y = top + 7 + index as i32 * 55;
            self.canvas.text(label, Rect::new(left + 24, y, panel_width - 152, 54), 14, Face::Medium, TEXT, 0);
            let (title, style) = if enabled { ("Вкл", Button::Selected) } else { ("Выкл", Button::Secondary) };
            self.button(Rect::new(right - 96, y + 11, 72, 32), title, action, style, true);
            self.canvas.line(left + 24, y + 54, right - 24, y + 54, EDGE);
        }
        let y = top + 227;
        self.canvas.text("При закрытии окна", Rect::new(left + 24, y, panel_width - 278, 54), 14, Face::Medium, TEXT, 0);
        self.button(Rect::new(right - 253, y + 11, 229, 32), &format!("{}  ▾", prefs.close_behavior.label()),
            Action::CloseBehaviorMenu, Button::Secondary, true);

        let y = top + 313;
        self.canvas.box_at(Rect::new(left, y, panel_width, 91), PANEL, EDGE, 15);
        self.canvas.text("Экран блокировки", Rect::new(left + 24, y + 14, 340, 29), 16, Face::Bold, TEXT, 0);
        self.canvas.text("Использует текущий кадр композиции", Rect::new(left + 24, y + 44, panel_width - 370, 27),
            12, Face::Normal, MUTED, 0);
        self.button(Rect::new(right - 332, y + 29, 133, 33), "Папка кадров", Action::OpenLockFrames, Button::Secondary, true);
        self.button(Rect::new(right - 187, y + 29, 163, 33), "Параметры Windows", Action::OpenLockSettings, Button::Secondary, true);
        if !self.state.status.is_empty() {
            let area = Rect::new(left + 2, y + 108, panel_width - 4, 32);
            self.canvas.text(self.state.status, area, 13, Face::Normal, if self.state.error { ERROR } else { MUTED }, 0);
            self.hit(area, Action::ErrorDetails, self.state.error);
        }
    }

    fn preview(&mut self, rect: Rect) {
        let x = rect.left + 14;
        let w = rect.width() - 28;
        self.canvas.box_at(rect, PANEL, EDGE, 16);
        self.canvas.text("Предпросмотр", Rect::new(x + 2, rect.top + 8, 230, 39), 17, Face::Medium, TEXT, 0);
        self.segments(Rect::new(rect.right - 205, rect.top + 12, 191, 33), &[
            ("Результат", Action::ViewOriginal(false), !self.state.original),
            ("Оригинал", Action::ViewOriginal(true), self.state.original),
        ], true);

        let stage = Rect::new(x, rect.top + 55, w, rect.height() - 142);
        self.canvas.box_at(stage, STAGE, EDGE, 11);
        if let Some(frame) = self.state.frame {
            let inset = Rect::new(stage.left + 7, stage.top + 7, stage.width() - 14, stage.height() - 14);
            let content = contain(inset, frame.width, frame.height);
            draw_frame(self.canvas.dc, self.canvas.map(content), frame);
        } else {
            self.canvas.text(if self.state.error { "Кадр недоступен" } else { "Читаю кадры…" },
                stage, 15, Face::Medium, MUTED, 1);
        }

        let control_y = stage.bottom + 11;
        self.button(Rect::new(x, control_y, 37, 32), if self.state.playing { "Ⅱ" } else { "▶" },
            Action::Play, Button::Secondary, !self.state.timeline.still && !self.state.reading);
        let duration = self.state.timeline.duration;
        let progress = duration.map_or(0.0, |d| self.state.time / d);
        self.track(Rect::new(x + 49, control_y + 3, w - 174, 26), progress,
            Slider::Seek, duration.is_some() && !self.state.reading);
        let time = if self.state.timeline.still {
            "Изображение".to_owned()
        } else {
            let duration = duration.map_or_else(|| "—".into(), clock);
            format!("{} / {duration}", clock(self.state.time))
        };
        self.canvas.text(&time, Rect::new(rect.right - 137, control_y, 121, 32), 12, Face::Mono, MUTED, 2);

        let y = rect.bottom - 36;
        self.canvas.fill(Rect::new(x, y, w, 1), EDGE);
        let source = if self.state.original && self.state.lane == Lane::Glow {
            self.state.glow_source.unwrap_or(self.state.source)
        } else { self.state.source };
        let demo = if self.state.source.path.is_none() && self.state.glow_source.is_none() {
            "Перетащите видео или фото в окно"
        } else { "" };
        let title = if let Some(glow) = self.state.glow_source.filter(|_| !self.state.original) {
            format!("{}  +  {}", source.title(), glow.title())
        } else { source.title() };
        let meta = format!("{}  ·  {}×{}", source.codec, source.width, source.height);
        let info_width = if demo.is_empty() { 180 } else { 246 };
        self.canvas.text(&title, Rect::new(x + 1, y + 3, w - info_width - 9, 29), 12, Face::Medium, TEXT, 0);
        self.canvas.text(if demo.is_empty() { &meta } else { demo }, Rect::new(rect.right - 15 - info_width, y + 3, info_width, 29),
            12, Face::Normal, MUTED, 2);
    }

    fn layers(&mut self, rect: Rect) {
        let x = rect.left + 14;
        let w = rect.width() - 28;
        self.canvas.text("Слои", Rect::new(rect.left, rect.top - 3, 200, 32), 17, Face::Medium, TEXT, 0);
        self.button(Rect::new(rect.right - 84, rect.top - 1, 82, 27), "Сбросить", Action::Reset, Button::Link, true);
        self.segments(Rect::new(rect.left, rect.top + 33, rect.width(), 39), &[
            ("A   Верхний", Action::Lane(Lane::Top), self.state.lane == Lane::Top),
            ("✧   Свечение", Action::Lane(Lane::Glow), self.state.lane == Lane::Glow),
        ], true);
        let y = rect.top + 82;
        self.canvas.box_at(Rect::new(rect.left, y, rect.width(), rect.bottom - y), PANEL, EDGE, 15);
        match self.state.lane {
            Lane::Top => self.upper_layer(x, y, w),
            Lane::Glow => self.glow_layer(x, y, w),
        }
    }

    fn upper_layer(&mut self, x: i32, y: i32, w: i32) {
        let layers = self.state.layers;
        let ascii = layers.top == TopLayer::Ascii;
        self.canvas.text(&self.state.source.title(), Rect::new(x, y + 9, w, 24),
            13, Face::Medium, TEXT, 0);
        self.segments(Rect::new(x, y + 40, w, 34), &[
            ("ASCII", Action::Layer(TopLayer::Ascii), layers.top == TopLayer::Ascii),
            ("Видео", Action::Layer(TopLayer::Video), layers.top == TopLayer::Video),
        ], true);

        self.canvas.text("Пресет символов", Rect::new(x, y + 79, w, 19), 12, Face::Medium, MUTED, 0);
        self.button(Rect::new(x, y + 101, w, 32), &format!("{}  ▾", layers.preset.label()),
            Action::GlyphMenu, Button::Selected, ascii);

        self.canvas.text("Цвет ASCII", Rect::new(x, y + 149, 110, 24), 12, Face::Medium, MUTED, 0);
        self.button(Rect::new(x + w - 132, y + 149, 132, 24), "Цвет источника", Action::Color(!layers.colored),
            if layers.colored { Button::Selected } else { Button::Secondary }, ascii);
        self.palette(Rect::new(x, y + 180, w, 27), Lane::Top, layers.top_color, ascii, !layers.colored);

        self.slider(Rect::new(x, y + 221, w, 42), "Символов в строке", &layers.columns.to_string(),
            column_position(layers.columns, TOP_COLUMNS), Slider::Density, ascii);
        self.slider(Rect::new(x, y + 269, w, 42), "Непрозрачность", &format!("{}%", layers.top_opacity),
            f64::from(layers.top_opacity) / 100.0, Slider::Opacity, true);
    }

    fn glow_layer(&mut self, x: i32, y: i32, w: i32) {
        let layers = self.state.layers;
        let title = self.state.glow_source.map_or_else(|| "Источник верхнего слоя".into(), Source::title);
        self.canvas.text(&title, Rect::new(x, y + 9, w - 65, 28), 13, Face::Medium, TEXT, 0);
        self.button(Rect::new(x + w - 54, y + 10, 54, 26), if layers.glow { "Вкл" } else { "Выкл" },
            Action::ToggleGlow, if layers.glow { Button::Selected } else { Button::Secondary }, true);

        let own_source = self.state.glow_source.is_some();
        self.button(Rect::new(x, y + 43, if own_source { w - 72 } else { w }, 31),
            if own_source { "Заменить второй файл…" } else { "＋   Второй файл…" },
            Action::OpenGlow, Button::Secondary, !self.state.busy);
        if own_source {
            self.button(Rect::new(x + w - 65, y + 43, 65, 31), "Убрать", Action::RemoveGlow,
                Button::Secondary, !self.state.busy && !self.state.reading);
        }

        self.canvas.text("Символы свечения", Rect::new(x, y + 80, w, 20), 12, Face::Medium, MUTED, 0);
        self.segments(Rect::new(x, y + 101, w, 30), &[
            ("Квадраты", Action::Shape(GlowShape::Squares), layers.shape == GlowShape::Squares),
            ("Точки", Action::Shape(GlowShape::Dots), layers.shape == GlowShape::Dots),
            ("Кресты", Action::Shape(GlowShape::Crosses), layers.shape == GlowShape::Crosses),
        ], layers.glow);
        let (title, style) = match layers.shape {
            GlowShape::Glyphs(preset) => (format!("{}  ▾", preset.label()), Button::Selected),
            _ => ("Символы ASCII  ▾".into(), Button::Secondary),
        };
        self.button(Rect::new(x, y + 135, w, 30), &title, Action::GlowGlyphMenu, style, layers.glow);
        self.canvas.text("Цвет свечения", Rect::new(x, y + 174, w, 24), 12, Face::Medium, MUTED, 0);
        self.palette(Rect::new(x, y + 205, w, 27), Lane::Glow, layers.glow_color, layers.glow, true);
        self.slider(Rect::new(x, y + 246, w, 42), "Плотность свечения", &layers.glow_columns.to_string(),
            column_position(layers.glow_columns, GLOW_COLUMNS), Slider::GlowDensity, layers.glow);
        self.slider(Rect::new(x, y + 294, w, 42), "Интенсивность", &format!("{}%", layers.glow_opacity),
            f64::from(layers.glow_opacity) / 100.0, Slider::Glow, layers.glow);
    }

    fn palette(&mut self, area: Rect, lane: Lane, current: u32, enabled: bool, selected: bool) {
        let colors = [
            rgb(212, 243, 164), rgb(129, 214, 255), rgb(247, 164, 201),
            rgb(255, 194, 116), rgb(146, 106, 255),
        ];
        for (i, color) in colors.into_iter().enumerate() {
            let action = Action::SetColor(lane, color);
            let rect = Rect::new(area.left + i as i32 * 32, area.top + 2, 25, 25);
            let ink = bgr((color >> 16) as u8, (color >> 8) as u8, color as u8);
            let active = enabled && (selected && color == current
                || self.state.focused == Some(action) || self.state.hovered == Some(action));
            self.canvas.box_at(rect, if enabled { ink } else { RAISED }, if active { TEXT } else { EDGE }, 7);
            self.hit(rect, action, enabled);
        }
        let label = format!("#{:06X}  …", current & 0x00ffffff);
        self.button(Rect::new(area.right - 104, area.top, 104, area.height()), &label,
            Action::PickColor(lane), Button::Secondary, enabled);
    }

    fn footer(&mut self, width: i32, height: i32) {
        let top = height - 86;
        let y = top + 12;
        self.canvas.box_at(Rect::new(24, top, width - 48, 65), PANEL, EDGE, 15);
        self.canvas.text("Формат", Rect::new(39, y, 56, 38), 12, Face::Medium, MUTED, 0);
        let items = Format::ALL.map(|format| match format {
            Format::Mp4 => ("MP4", Action::Format(format), self.state.format == format),
            Format::Gif => ("GIF", Action::Format(format), self.state.format == format),
            Format::Png => ("PNG", Action::Format(format), self.state.format == format),
            Format::Jpeg => ("JPG", Action::Format(format), self.state.format == format),
        });
        self.segments(Rect::new(99, y + 2, 205, 34), &items, !self.state.busy);
        let scope = match self.state.scope {
            ExportScope::Composite => "Вместе  ▾",
            ExportScope::Top => "Верх  ▾",
            ExportScope::Glow => "Свечение  ▾",
        };
        self.button(Rect::new(314, y + 2, 98, 34), scope, Action::Scope, Button::Secondary, !self.state.busy);
        let right = width - 38;
        let wall_title = if self.state.wall_pending { "Готовлю обои…" } else if self.state.wall_on {
            "Обновить обои"
        } else {
            "На рабочий стол"
        };
        let can_apply = !self.state.busy && !self.state.reading && !self.state.wall_pending;
        self.button(Rect::new(right - 171, y, 135, 40), wall_title, Action::Wallpaper, Button::Primary, can_apply);
        self.button(Rect::new(right - 32, y, 32, 40), "▾", Action::WallpaperMenu, Button::Secondary, can_apply);
        let mut x = right - 180;
        if self.state.wall_on || self.state.wall_saved || self.state.wall_pending {
            self.button(Rect::new(x - 55, y, 55, 40), "Стоп", Action::StopWallpaper, Button::Secondary, true);
            x -= 64;
        }
        let (action, title) = if self.state.busy && !self.state.lock_pending { (Action::Cancel, "Отменить") }
            else { (Action::Export, "Экспорт…") };
        self.button(Rect::new(x - 126, y, 126, 40), title, action, Button::Secondary, !self.state.reading && !self.state.lock_pending);

        let next = x - 140;
        let available = next - 425;
        if available > 45 && !self.state.status.is_empty() {
            let color = if self.state.error { ERROR } else { MUTED };
            self.canvas.text(self.state.status, Rect::new(426, y - 1, available, 36), 12, Face::Normal, color, 0);
            self.hit(Rect::new(426, y, available, 37), Action::ErrorDetails, self.state.error);
            if let Some(value) = self.state.progress {
                let w = (f64::from(available) * value.clamp(0.0, 1.0)).round() as i32;
                self.canvas.fill(Rect::new(426, y + 37, available, 2), EDGE);
                self.canvas.fill(Rect::new(426, y + 37, w, 2), ACCENT);
            }
        }
    }
}

pub fn column_position(columns: usize, (minimum, maximum): (usize, usize)) -> f64 {
    columns.saturating_sub(minimum) as f64 / (maximum - minimum) as f64
}

fn clock(time: f64) -> String {
    let seconds = time.max(0.0) as u64;
    if seconds >= 3600 {
        format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60) % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub fn paint(window: HWND, dc: HDC, fonts: &mut Fonts, state: &View<'_>) -> Vec<Hit> {
    let mut pixels = Rect::default();
    unsafe { GetClientRect(window, &mut pixels) };
    if pixels.width() == 0 || pixels.height() == 0 { return Vec::new(); }
    let scale = (f64::from(unsafe { GetDpiForWindow(window) }.max(96)) / 96.0)
        .min(f64::from(pixels.width()) / 900.0).min(f64::from(pixels.height()) / 620.0);
    let width = (f64::from(pixels.width()) / scale).floor() as i32;
    let height = (f64::from(pixels.height()) / scale).floor() as i32;
    let buffer = unsafe { CreateCompatibleDC(dc) };
    let bitmap = unsafe { CreateCompatibleBitmap(dc, pixels.width(), pixels.height()) };
    let old = unsafe { SelectObject(buffer, bitmap) };
    let buffered = buffer != 0 && bitmap != 0 && old != 0;
    let target = if buffered { buffer } else { dc };
    fill(target, pixels, BG);
    let mut editor = Editor { canvas: Canvas { dc: target, scale, fonts }, state, hits: Vec::new() };
    if state.settings_open {
        editor.settings(width);
    } else {
        editor.header(width);
        let margin = 24;
        let side = (width / 3).clamp(285, 340);
        let top = 81;
        let work = height - top - 101;
        editor.preview(Rect::new(margin, top, width - side - 2 * margin - 18, work));
        editor.layers(Rect::new(width - side - margin, top, side, work));
        editor.footer(width, height);
    }
    if buffered {
        unsafe {
            BitBlt(dc, 0, 0, pixels.width(), pixels.height(), buffer, 0, 0, 0x00cc0020);
            SelectObject(buffer, old);
        }
    }
    unsafe {
        if bitmap != 0 { DeleteObject(bitmap); }
        if buffer != 0 { DeleteDC(buffer); }
    }
    editor.hits
}
