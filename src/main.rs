#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Glyph Desk targets Windows x64.");

mod desktop;
mod engine;
mod glyphs;
mod lock_screen;
mod media;
mod startup;
mod state;
mod ui;
mod win;

use crate::desktop::Overlay;
use crate::engine::{Frame, GLOW_COLUMNS, GlowShape, GlyphPreset, Layers, Renderer, Resolution, TOP_COLUMNS, TopLayer, demo_frame};
use crate::media::{Cancel, Export, Format, Frames, Playback, PlaybackEvent, Scene, Source, Tools};
use crate::state::{CloseBehavior, Composition, Import, Preferences, Session, Store};
use crate::ui::{Action, ExportScope, Fonts, Hit, Lane, Slider, View};
use crate::win::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const WINDOW: &str = "GlyphDesk.Editor.1.4";
const SHOW_EDITOR: u32 = 0x8002;
const TIMER: usize = 1;
const PREVIEW_EDGE: usize = 1280;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

struct Operation {
    id: u64,
    cancel: Cancel,
}

impl Drop for Operation {
    fn drop(&mut self) { self.cancel.stop(); }
}

enum Reply {
    Open(u64, Lane, media::Result<Import>),
    Progress(u64, f64),
    Saved(u64, media::Result<PathBuf>),
    StaticWallpaper(u64, media::Result<PathBuf>),
    LockScreen(u64, media::Result<LockFrame>),
}

struct LockFrame {
    path: PathBuf,
    applied: media::Result<()>,
}

struct Track {
    scene: Scene,
    layers: Layers,
    player: Playback,
}

impl Track {
    fn new(scene: Scene, layers: Layers, tools: Option<Tools>) -> Self {
        let player = Playback::start(scene.clone(), tools, layers.resolution.edge(), 0.0, Some(layers));
        Self { scene, layers, player }
    }

    fn restart(&mut self, tools: Option<Tools>) {
        self.player = Playback::start(self.scene.clone(), tools, self.layers.resolution.edge(), 0.0, Some(self.layers));
    }
}

struct PendingLive {
    track: Track,
    frame: Option<Arc<Frame>>,
    retry_until: Option<Instant>,
    attach_at: Instant,
}

impl PendingLive {
    fn new(composition: Composition, tools: Option<Tools>, restore: bool) -> Self {
        let now = Instant::now();
        Self {
            track: Track::new(composition.scene, composition.layers, tools),
            frame: None,
            retry_until: restore.then_some(now + Duration::from_secs(20)),
            attach_at: now,
        }
    }
}

struct Live {
    track: Track,
    overlay: Overlay,
    next_frame: Instant,
    last_check: Instant,
    paused: bool,
}

impl Live {
    fn tick(&mut self, now: Instant, tools: Option<Tools>, pause_fullscreen: bool) -> media::Result<()> {
        if now.duration_since(self.last_check) >= Duration::from_millis(650) {
            self.last_check = now;
            self.paused = pause_fullscreen && desktop::fullscreen_in_foreground();
            if !self.overlay.is_alive() {
                self.overlay = Overlay::new()?;
            }
        }
        if pause_fullscreen && self.paused || now < self.next_frame {
            return Ok(());
        }
        match self.track.player.events.try_recv() {
            Ok(PlaybackEvent::Frame(_, frames)) => {
                self.overlay.present(frames.front);
                self.next_frame = deadline(self.next_frame, now, self.track.scene.clock().playback_fps());
            }
            Ok(PlaybackEvent::End) => self.track.restart(tools),
            Ok(PlaybackEvent::Error(error)) => return Err(error),
            Err(TryRecvError::Empty) => (),
            Err(TryRecvError::Disconnected) => return Err("Проигрыватель обоев остановился.".into()),
        }
        Ok(())
    }
}

struct App {
    window: HWND,
    store: Store,
    save_at: Option<Instant>,
    prune_imports: bool,
    saved_wallpaper: Option<Composition>,
    startup: bool,
    preferences: Preferences,
    settings_open: bool,
    tray_retry: Option<Instant>,
    tools: Option<Tools>,
    source: Source,
    glow_source: Option<Source>,
    layers: Layers,
    lane: Lane,
    colors: [u32; 16],
    format: Format,
    scope: ExportScope,
    raw: Option<Frames>,
    composite: Option<Frame>,
    renderer: Renderer,
    original: bool,
    position: f64,
    playing: bool,
    waiting_frame: bool,
    player: Option<Playback>,
    next_frame: Instant,
    reading: Option<Operation>,
    exporting: Option<Operation>,
    lock_job: Option<Operation>,
    static_wall: Option<Operation>,
    pending_wall: Option<PendingLive>,
    live: Option<Live>,
    static_path: Option<PathBuf>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    job_id: u64,
    status: String,
    detail: Option<String>,
    progress: Option<f64>,
    fonts: Fonts,
    hits: Vec<Hit>,
    hovered: Option<Action>,
    focused: Option<Action>,
    capture: Option<Slider>,
    seek_to: Option<f64>,
    tray: bool,
    taskbar_created: u32,
}

impl App {
    fn new(window: HWND, store: Store, at_login: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let (session, load_error) = match store.load() {
            Ok(session) => {
                store.prune_imports(&session);
                (session, None)
            }
            Err(error) => (Session::default(), Some(error)),
        };
        let preferences = session.preferences;
        let start_hidden = at_login && !preferences.show_editor_on_login;
        let Composition { scene: Scene { front: source, glow: glow_source }, layers } = session.editor;
        let tools = Tools::find().ok();
        let pending_wall = session.wallpaper.as_ref().filter(|_| preferences.restore_wallpaper)
            .map(|composition| PendingLive::new(composition.clone(), tools.clone(), true));
        let renderer = Renderer::new();
        let raw = (!start_hidden && source.path.is_none() && glow_source.is_none()).then(|| {
            let (width, height) = source.size(PREVIEW_EDGE);
            Frames { front: Arc::new(demo_frame(width, height, 0.0)), glow: None }
        });
        let size = source.output_size(layers.resolution, PREVIEW_EDGE);
        let composite = raw.as_ref().map(|frames| renderer.compose(&frames.front, None, layers, size));
        let playing = !media::timeline(&source, glow_source.as_ref()).still;
        let mut app = Self {
            window, store, save_at: None, prune_imports: false, saved_wallpaper: session.wallpaper,
            startup: startup::configured(), preferences, settings_open: false, tray_retry: start_hidden.then_some(Instant::now()),
            tools, source, glow_source, layers, lane: session.lane, colors: session.colors,
            format: session.format, scope: session.scope, raw, composite, renderer, original: session.original,
            position: 0.0, playing, waiting_frame: false, player: None, next_frame: Instant::now(),
            reading: None, exporting: None, lock_job: None, static_wall: None, pending_wall, live: None, static_path: None,
            tx, rx, job_id: 0, status: String::new(), detail: None, progress: None, fonts: Fonts::default(),
            hits: Vec::new(), hovered: None, focused: None, capture: None, seek_to: None, tray: false,
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        };
        if app.pending_wall.is_some() { app.set_status("Восстанавливаю обои…"); }
        if let Some(error) = load_error { app.error("Не удалось загрузить настройки", error); }
        if !start_hidden { app.play_from(0.0); }
        app
    }

    fn session(&self) -> Session {
        Session {
            editor: Composition { scene: self.scene(), layers: self.layers },
            wallpaper: self.saved_wallpaper.clone(),
            lane: self.lane,
            format: self.format,
            scope: self.scope,
            colors: self.colors,
            original: self.original,
            preferences: self.preferences,
        }
    }

    fn queue_save(&mut self, prune_imports: bool) {
        self.prune_imports |= prune_imports;
        self.save_at = Some(Instant::now() + Duration::from_millis(300));
    }

    fn flush_session(&mut self) {
        if self.save_at.is_none() { return; }
        match self.store.save(&self.session()) {
            Ok(()) => self.save_at = None,
            Err(error) => {
                self.save_at = Some(Instant::now() + Duration::from_secs(5));
                self.error("Не удалось сохранить настройки", error);
            }
        }
    }

    fn operation(&mut self) -> Operation {
        self.job_id += 1;
        Operation { id: self.job_id, cancel: Cancel::default() }
    }

    fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.detail = None;
        self.progress = None;
    }

    fn error(&mut self, heading: &str, reason: String) {
        self.set_status(heading);
        self.detail = Some(reason);
    }

    fn media_tools(&mut self) -> media::Result<Tools> {
        if self.tools.is_none() { self.tools = Some(Tools::find()?); }
        Ok(self.tools.as_ref().unwrap().clone())
    }

    fn scene(&self) -> Scene {
        Scene { front: self.source.clone(), glow: self.glow_source.clone() }
    }

    fn clock(&self) -> &Source {
        media::timeline(&self.source, self.glow_source.as_ref())
    }

    fn open(&mut self, path: PathBuf, lane: Lane) {
        if self.render_busy() { return; }
        let tools = match self.media_tools() {
            Ok(tools) => tools,
            Err(error) => { self.error("Нужен FFmpeg", error); return; }
        };
        let path = match std::path::absolute(path) {
            Ok(path) => path,
            Err(error) => { self.error("Не удалось открыть файл", error.to_string()); return; }
        };
        let operation = self.operation();
        let (id, cancel) = (operation.id, operation.cancel.clone());
        let tx = self.tx.clone();
        let imports = self.store.imports();
        self.settings_open = false;
        self.reading = Some(operation);
        self.set_status(if lane == Lane::Top { "Сохраняю файл…" } else { "Сохраняю второй слой…" });
        thread::spawn(move || {
            let _ = tx.send(Reply::Open(id, lane, Import::read(&imports, path, &tools, &cancel)));
        });
    }

    fn play_from(&mut self, time: f64) {
        let limit = self.clock().duration.map_or(f64::MAX, |end| {
            (end - 1.0 / self.clock().playback_fps() - 0.001).max(0.0)
        });
        self.position = time.clamp(0.0, limit);
        self.waiting_frame = true;
        self.next_frame = Instant::now();
        self.player = Some(Playback::start(self.scene(), self.tools.clone(),
            PREVIEW_EDGE, self.position, None));
    }

    fn recompose(&mut self) {
        let size = self.source.output_size(self.layers.resolution, PREVIEW_EDGE);
        self.composite = self.raw.as_ref()
            .map(|frames| self.renderer.compose(&frames.front, frames.glow.as_deref(), self.layers, size));
    }

    fn assign_color(&mut self, lane: Lane, color: u32) {
        match lane {
            Lane::Top => { self.layers.top_color = color; self.layers.colored = false; }
            Lane::Glow => self.layers.glow_color = color,
        }
        self.original = false;
        self.recompose();
    }

    fn choose<T: Copy + Eq, const N: usize>(&self, action: Action, options: [T; N],
        selected: Option<T>, label: impl Fn(T) -> &'static str) -> Option<T>
    {
        let items = options.map(|option| (label(option), selected == Some(option)));
        let anchor = self.hits.iter().find(|hit| hit.action == action).map(|hit| hit.rect);
        popup_choice(self.window, anchor, &items).map(|index| options[index])
    }

    fn export(&mut self) {
        if self.render_busy() || self.reading.is_some() { return; }
        let tools = match self.media_tools() {
            Ok(tools) => tools,
            Err(error) => { self.error("Нужен FFmpeg", error); return; }
        };
        let mut scene = self.scene();
        let mut layers = self.layers;
        let suffix = match self.scope {
            ExportScope::Composite => "mix",
            ExportScope::Top => {
                scene.glow = None;
                layers.glow = false;
                "ascii"
            }
            ExportScope::Glow => {
                if let Some(glow) = scene.glow.take() { scene.front = glow; }
                layers.glow = true;
                layers.top_opacity = 0;
                "glow"
            }
        };
        let label = scene.front.display_path().and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy()).unwrap_or_else(|| "saturn".into());
        let extension = self.format.extension();
        let suggested = format!("{label}-{suffix}.{extension}");
        let path = match choose_file(self.window, Some((&suggested, extension))) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => { self.error("Не удалось выбрать файл", error); return; }
        };
        let actual = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase());
        if actual.as_deref() != Some(extension) && !(self.format == Format::Jpeg && actual.as_deref() == Some("jpeg")) {
            self.error("Расширение файла", format!("Для выбранного формата используйте расширение .{extension}."));
            return;
        }
        if self.store.is_import_path(&path) || std::iter::once(&self.source).chain(self.glow_source.as_ref())
            .any(|source| source.is_input(&path))
        {
            self.error("Выберите другое имя", "Сохраните результат в новый файл.".into());
            return;
        }
        let operation = self.operation();
        let (id, cancel) = (operation.id, operation.cancel.clone());
        let format = self.format;
        let timeline = scene.clock();
        let position = frame_position(timeline, self.position);
        let duration = timeline.duration.filter(|_| format.animated());
        let tx = self.tx.clone();
        self.exporting = Some(operation);
        self.set_status("Экспортирую…");
        thread::spawn(move || {
            let export = Export { scene: &scene, tools: &tools, layers, format, path: &path, position };
            let result = export.run(&cancel, |seconds| {
                if let Some(duration) = duration {
                    let _ = tx.send(Reply::Progress(id, (seconds / duration).clamp(0.0, 0.99)));
                }
            });
            let _ = tx.send(Reply::Saved(id, result.map(|_| path)));
        });
    }

    fn wallpaper(&mut self) {
        if self.reading.is_some() || self.render_busy() || self.wall_pending() { return; }
        self.set_status("Готовлю обои…");
        if !self.clock().still {
            let composition = Composition { scene: self.scene(), layers: self.layers };
            self.pending_wall = Some(PendingLive::new(composition, self.tools.clone(), false));
            return;
        }
        let scene = self.scene();
        let layers = self.layers;
        let tools = self.tools.clone();
        let operation = self.operation();
        let (id, cancel) = (operation.id, operation.cancel.clone());
        let tx = self.tx.clone();
        self.static_wall = Some(operation);
        thread::spawn(move || {
            let result = media::create_wallpaper(&scene, tools.as_ref(), layers, &cancel);
            if let Err(error) = tx.send(Reply::StaticWallpaper(id, result)) {
                if let Reply::StaticWallpaper(_, Ok(path)) = error.0 { let _ = std::fs::remove_file(path); }
            }
        });
    }

    fn apply_lock_screen(&mut self) {
        if self.reading.is_some() || self.render_busy() || self.wall_pending() { return; }
        let tools = match self.media_tools() {
            Ok(tools) => tools,
            Err(error) => { self.error("Нужен FFmpeg", error); return; }
        };
        let scene = self.scene();
        let layers = self.layers;
        let position = frame_position(scene.clock(), self.position);
        let folder = self.store.lock_screen_frames();
        let operation = self.operation();
        let (id, cancel) = (operation.id, operation.cancel.clone());
        let tx = self.tx.clone();
        self.lock_job = Some(operation);
        self.set_status("Готовлю кадр…");
        thread::spawn(move || {
            let result = lock_screen::prepare_frame(&folder, &scene, layers, &tools, position, &cancel).map(|path| {
                let applied = lock_screen::set_image(&path, &cancel);
                LockFrame { path, applied }
            });
            let _ = tx.send(Reply::LockScreen(id, result));
        });
    }

    fn stop_wallpaper(&mut self) {
        self.pending_wall = None;
        self.static_wall = None;
        self.live = None;
        if self.tray && self.preferences.close_behavior != CloseBehavior::AlwaysTray {
            desktop::remove_tray(self.window);
            self.tray = false;
            if unsafe { IsWindowVisible(self.window) == 0 } { self.show(); }
        }
    }

    fn remember_wallpaper(&mut self, wallpaper: Option<Composition>) {
        self.saved_wallpaper = wallpaper;
        self.queue_save(true);
        self.flush_session();
    }

    fn wall_pending(&self) -> bool { self.static_wall.is_some() || self.pending_wall.is_some() }

    fn render_busy(&self) -> bool { self.exporting.is_some() || self.lock_job.is_some() }

    fn show(&mut self) {
        self.tray_retry = None;
        if self.player.is_none() && (self.playing || self.raw.is_none()) {
            self.play_from(self.position);
        }
        unsafe {
            ShowWindow(self.window, 9); // SW_RESTORE
            SetForegroundWindow(self.window);
        }
    }

    fn close(&mut self) {
        self.flush_session();
        if self.preferences.close_behavior.keeps_running(self.live.is_some() || self.pending_wall.is_some()) {
            if !self.tray { self.tray = desktop::add_tray(self.window); }
            self.player = None;
            self.waiting_frame = false;
            unsafe { ShowWindow(self.window, if self.tray { 0 } else { 6 }); }
        } else {
            unsafe { DestroyWindow(self.window); }
        }
    }

    fn toggle_startup(&mut self) {
        let enabled = !startup::configured();
        match startup::set_enabled(enabled) {
            Ok(()) => {
                self.startup = enabled;
                self.set_status(if enabled { "Автозапуск включён" } else { "Автозапуск выключен" });
            }
            Err(error) => self.error("Не удалось изменить автозапуск", error),
        }
    }

    fn action(&mut self, action: Action) {
        let before = (self.layers, self.lane, self.format, self.scope, self.colors, self.original);
        let preferences = self.preferences;
        match action {
            Action::Open | Action::OpenGlow => match choose_file(self.window, None) {
                Ok(Some(path)) => self.open(path, if action == Action::Open { Lane::Top } else { Lane::Glow }),
                Ok(None) => (),
                Err(error) => self.error("Не удалось выбрать файл", error),
            },
            Action::RemoveGlow => {
                self.glow_source = None;
                self.playing = !self.clock().still;
                self.format = if self.clock().still { Format::Png } else { Format::Mp4 };
                self.play_from(self.position);
                self.queue_save(true);
            }
            Action::Lane(lane) => self.lane = lane,
            Action::ViewOriginal(value) => self.original = value,
            Action::Play if !self.clock().still => {
                self.playing = !self.playing;
                if self.playing && self.player.is_none() { self.play_from(self.position); }
                self.next_frame = Instant::now();
            }
            Action::Layer(top) => {
                self.layers.top = top;
                if top == TopLayer::Video && self.layers.top_opacity >= 95 { self.layers.top_opacity = 78; }
                self.original = false;
                self.recompose();
            }
            Action::Color(value) => { self.layers.colored = value; self.original = false; self.recompose(); }
            Action::SetColor(lane, color) => self.assign_color(lane, color),
            Action::PickColor(lane) => {
                let current = if lane == Lane::Top { self.layers.top_color } else { self.layers.glow_color };
                match choose_color(self.window, current, &mut self.colors) {
                    Ok(Some(color)) => self.assign_color(lane, color),
                    Ok(None) => (),
                    Err(error) => self.error("Ошибка палитры", error),
                }
            }
            Action::GlyphMenu => {
                if let Some(preset) = self.choose(action, GlyphPreset::ALL, Some(self.layers.preset), GlyphPreset::label) {
                    self.layers.preset = preset;
                    self.original = false;
                    self.recompose();
                }
            }
            Action::GlowGlyphMenu => {
                let selected = match self.layers.shape { GlowShape::Glyphs(preset) => Some(preset), _ => None };
                if let Some(preset) = self.choose(action, GlyphPreset::ALL, selected, GlyphPreset::label) {
                    self.layers.shape = GlowShape::Glyphs(preset);
                    self.original = false;
                    self.recompose();
                }
            }
            Action::ResolutionMenu => {
                let [hd, full_hd, qhd, uhd] = Resolution::ALL.map(Some);
                let custom = matches!(self.layers.resolution, Resolution::Custom(..));
                let selected = if custom { None } else { Some(self.layers.resolution) };
                let options = [hd, full_hd, qhd, uhd, None];
                let changed = match self.choose(action, options, Some(selected), |choice| {
                    choice.map_or("Своё разрешение…", Resolution::label)
                }) {
                    Some(Some(preset)) => Some((preset, self.layers.crop_custom)),
                    Some(None) => {
                        let initial = self.source.output_size(self.layers.resolution, self.layers.resolution.edge());
                        match choose_resolution(self.window, initial, self.layers.crop_custom) {
                            Ok(resolution) => resolution,
                            Err(error) => { self.error("Не удалось открыть окно разрешения", error); None }
                        }
                    }
                    None => None,
                };
                if let Some((resolution, crop)) = changed {
                    self.layers.resolution = resolution;
                    self.layers.crop_custom = crop;
                    self.recompose();
                }
            }
            Action::ToggleGlow => { self.layers.glow = !self.layers.glow; self.original = false; self.recompose(); }
            Action::Shape(shape) => { self.layers.shape = shape; self.original = false; self.recompose(); }
            Action::Format(format) => self.format = format,
            Action::Scope => {
                let options = [ExportScope::Composite, ExportScope::Top, ExportScope::Glow];
                if let Some(scope) = self.choose(action, options, Some(self.scope), |scope| match scope {
                    ExportScope::Composite => "Композиция целиком",
                    ExportScope::Top => "Только верхний слой",
                    ExportScope::Glow => "Только слой свечения",
                }) {
                    self.scope = scope;
                }
            }
            Action::Export => self.export(),
            Action::Wallpaper => self.wallpaper(),
            Action::WallpaperMenu => {
                match self.choose(action, [false, true], None, |lock| {
                    if lock { "Экран блокировки · текущий кадр" } else { "Рабочий стол" }
                }) {
                    Some(true) => self.apply_lock_screen(),
                    Some(false) => self.wallpaper(),
                    None => (),
                }
            }
            Action::Settings(open) => {
                self.settings_open = open;
                self.hovered = None;
                self.focused = None;
                if open { self.startup = startup::configured(); }
            }
            Action::ToggleStartup => self.toggle_startup(),
            Action::ToggleEditorOnLogin => self.preferences.show_editor_on_login = !self.preferences.show_editor_on_login,
            Action::ToggleRestoreWallpaper => {
                self.preferences.restore_wallpaper = !self.preferences.restore_wallpaper;
                if !self.preferences.restore_wallpaper
                    && self.pending_wall.as_ref().is_some_and(|pending| pending.retry_until.is_some())
                {
                    self.pending_wall = None;
                    self.set_status("Восстановление обоев выключено");
                }
            }
            Action::TogglePauseFullscreen => self.preferences.pause_fullscreen = !self.preferences.pause_fullscreen,
            Action::CloseBehaviorMenu => {
                if let Some(close) = self.choose(action, CloseBehavior::ALL,
                    Some(self.preferences.close_behavior), CloseBehavior::label)
                {
                    self.preferences.close_behavior = close;
                }
            }
            Action::OpenLockSettings => {
                if let Err(error) = open_shell(self.window, Path::new("ms-settings:lockscreen")) {
                    self.error("Не удалось открыть параметры", error);
                }
            }
            Action::OpenLockFrames => {
                let folder = self.store.lock_screen_frames();
                if !folder.is_dir() {
                    self.set_status("Сначала подготовь кадр для экрана блокировки");
                } else if let Err(error) = open_shell(self.window, &folder) {
                    self.error("Не удалось открыть папку кадров", error);
                }
            }
            Action::StopWallpaper => {
                self.stop_wallpaper();
                self.set_status("Живые обои остановлены");
                self.remember_wallpaper(None);
            }
            Action::Cancel => {
                self.exporting = None;
                self.set_status("Экспорт отменён");
            }
            Action::Reset => { self.layers = Layers::default(); self.original = false; self.recompose(); }
            Action::ErrorDetails => {
                if let Some(detail) = self.detail.as_ref() { message(self.window, &self.status, detail, 0x10); }
            }
            _ => (),
        }
        if preferences != self.preferences
            || before != (self.layers, self.lane, self.format, self.scope, self.colors, self.original)
        {
            self.queue_save(false);
        }
    }

    fn adjust(&mut self, slider: Slider, normal: f64) {
        let normal = normal.clamp(0.0, 1.0);
        if slider == Slider::Seek {
            if let Some(duration) = self.clock().duration {
                if self.capture == Some(Slider::Seek) { self.seek_to = Some(duration * normal); }
                else { self.play_from(duration * normal); }
            }
            return;
        }
        match slider {
            Slider::Opacity => self.layers.top_opacity = (normal * 100.0).round() as u8,
            Slider::Density => self.layers.columns = columns_at(normal, TOP_COLUMNS),
            Slider::GlowDensity => self.layers.glow_columns = columns_at(normal, GLOW_COLUMNS),
            Slider::Glow => self.layers.glow_opacity = (normal * 100.0).round() as u8,
            Slider::Seek => (),
        }
        self.original = false;
        self.recompose();
        self.queue_save(false);
    }

    fn adjust_at(&mut self, slider: Slider, point: Point) {
        if let Some(hit) = self.hits.iter().find(|hit| hit.action == Action::Adjust(slider)) {
            let padding = f64::from(unsafe { GetDpiForWindow(self.window) }.max(96)) / 96.0 * 7.0;
            let normal = (f64::from(point.x - hit.rect.left) - padding) / (f64::from(hit.rect.width()) - 2.0 * padding);
            self.adjust(slider, normal);
        }
    }

    fn adjust_key(&mut self, slider: Slider, delta: f64) {
        let (normal, step) = match slider {
            Slider::Opacity => (f64::from(self.layers.top_opacity) / 100.0, 0.03),
            Slider::Density => (ui::column_position(self.layers.columns, TOP_COLUMNS), 0.018),
            Slider::GlowDensity => (ui::column_position(self.layers.glow_columns, GLOW_COLUMNS), 0.024),
            Slider::Glow => (f64::from(self.layers.glow_opacity) / 100.0, 0.03),
            Slider::Seek => self.clock().duration.map_or((0.0, 0.0), |d| (self.position / d, 1.0 / d)),
        };
        self.adjust(slider, normal + step * delta);
    }

    fn hit(&self, point: Point) -> Option<Action> {
        self.hits.iter().find(|hit| hit.rect.contains(point)).map(|hit| hit.action)
    }

    fn keyboard(&mut self, key: usize) {
        let held = |key| unsafe { GetKeyState(key) < 0 };
        match key {
            0x4f if held(0x11) => self.action(Action::Open),
            0x45 if held(0x11) && !self.settings_open => self.action(Action::Export),
            0x1b if self.settings_open => self.action(Action::Settings(false)),
            0x1b if self.exporting.is_some() => self.action(Action::Cancel),
            0x1b if self.wall_pending() => {
                self.pending_wall = None;
                self.static_wall = None;
                self.set_status("Установка отменена");
            }
            0x09 if !self.hits.is_empty() => {
                let n = self.hits.len();
                let index = self.focused.and_then(|action| self.hits.iter().position(|hit| hit.action == action));
                let next = if held(0x10) { index.map_or(n - 1, |i| (i + n - 1) % n) }
                    else { index.map_or(0, |i| (i + 1) % n) };
                self.focused = Some(self.hits[next].action);
            }
            0x25 | 0x27 => {
                if let Some(Action::Adjust(slider)) = self.focused {
                    self.adjust_key(slider, if key == 0x25 { -1.0 } else { 1.0 });
                }
            }
            0x0d | 0x20 => {
                let action = self.focused.filter(|action| self.hits.iter().any(|hit| hit.action == *action));
                if let Some(action) = action { self.action(action); }
                else if key == 0x20 && !self.settings_open { self.action(Action::Play); }
            }
            _ => (),
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let mut repaint = false;
        if self.tray_retry.is_some_and(|retry| now >= retry) {
            self.tray = desktop::add_tray(self.window);
            self.tray_retry = (!self.tray).then_some(now + Duration::from_secs(1));
        }
        while let Ok(reply) = self.rx.try_recv() {
            self.reply(reply);
            repaint = true;
        }
        let visible = unsafe { IsWindowVisible(self.window) != 0 && IsIconic(self.window) == 0 };
        if visible && !self.settings_open && self.capture != Some(Slider::Seek) && (self.playing || self.waiting_frame)
            && now >= self.next_frame
        {
            repaint |= self.advance_preview(now);
        }
        repaint |= self.advance_wallpaper(now);
        if let Some(live) = self.live.as_mut() {
            if let Err(error) = live.tick(now, self.tools.clone(), self.preferences.pause_fullscreen) {
                self.stop_wallpaper();
                self.error("Живые обои остановились", error);
                repaint = true;
            }
        }
        if self.save_at.is_some_and(|save| now >= save) {
            self.flush_session();
            repaint = true;
        }
        if self.prune_imports && self.save_at.is_none() && !self.wall_pending()
            && self.reading.is_none() && !self.render_busy()
        {
            self.store.prune_imports(&self.session());
            self.prune_imports = false;
        }
        if repaint && visible { self.invalidate(); }
    }

    fn advance_wallpaper(&mut self, now: Instant) -> bool {
        let Some(pending) = self.pending_wall.as_mut() else { return false; };
        if pending.frame.is_none() {
            let frame = match pending.track.player.events.try_recv() {
                Ok(PlaybackEvent::Frame(_, frames)) => Ok(frames.front),
                Ok(PlaybackEvent::Error(error)) => Err(error),
                Ok(PlaybackEvent::End) | Err(TryRecvError::Disconnected) => Err("Из источника не получен кадр.".into()),
                Err(TryRecvError::Empty) => return false,
            };
            match frame {
                Ok(frame) => pending.frame = Some(frame),
                Err(error) => {
                    self.pending_wall = None;
                    self.error("Не удалось включить обои", error);
                    return true;
                }
            }
        }
        if now < pending.attach_at { return false; }
        let overlay = if self.live.as_ref().is_some_and(|live| live.overlay.is_alive()) {
            Ok(self.live.take().unwrap().overlay)
        } else {
            Overlay::new()
        };
        match overlay {
            Ok(overlay) => {
                let pending = self.pending_wall.take().unwrap();
                let track = pending.track;
                let wallpaper = Composition { scene: track.scene.clone(), layers: track.layers };
                overlay.present(pending.frame.unwrap());
                let next_frame = deadline(now, now, track.scene.clock().playback_fps());
                self.live = Some(Live { track, overlay, next_frame, last_check: now, paused: false });
                self.set_status("Живые обои включены");
                if pending.retry_until.is_none() { self.remember_wallpaper(Some(wallpaper)); }
                true
            }
            Err(_) if pending.retry_until.is_some_and(|until| now < until) => {
                // Explorer may not have created the desktop layer when Windows starts the app.
                pending.attach_at = now + Duration::from_secs(1);
                false
            }
            Err(error) => {
                self.pending_wall = None;
                self.error("Не удалось включить обои", error);
                true
            }
        }
    }

    fn advance_preview(&mut self, now: Instant) -> bool {
        let Some(player) = self.player.as_ref() else { return false; };
        match player.events.try_recv() {
            Ok(PlaybackEvent::Frame(time, frames)) => {
                self.position = time;
                self.raw = Some(frames);
                self.recompose();
                self.waiting_frame = false;
                self.next_frame = deadline(self.next_frame, now, self.clock().playback_fps());
                if self.clock().still { self.player = None; }
                true
            }
            Ok(PlaybackEvent::End) => { self.play_from(0.0); true }
            Ok(PlaybackEvent::Error(error)) => {
                self.player = None;
                self.playing = false;
                self.waiting_frame = false;
                self.error("Файл не декодирован", error);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.player = None;
                self.waiting_frame = false;
                self.playing = false;
                true
            }
        }
    }

    fn commit_import(&mut self, lane: Lane, import: Import) -> media::Result<()> {
        let mut session = self.session();
        match lane {
            Lane::Top => session.editor.scene.front = import.source.clone(),
            Lane::Glow => {
                session.editor.scene.glow = Some(import.source.clone());
                session.editor.layers.glow = true;
            }
        }
        let playing = !session.editor.scene.clock().still;
        session.format = if playing { Format::Mp4 } else { Format::Png };
        session.original = false;
        self.store.save(&session)?;
        import.retain();
        self.save_at = None;
        self.prune_imports = true;
        self.source = session.editor.scene.front;
        self.glow_source = session.editor.scene.glow;
        self.layers = session.editor.layers;
        self.format = session.format;
        self.original = session.original;
        self.playing = playing;
        self.raw = None;
        self.composite = None;
        let time = if lane == Lane::Top { 0.0 } else { self.position };
        self.play_from(time);
        Ok(())
    }

    fn reply(&mut self, reply: Reply) {
        match reply {
            Reply::Open(id, lane, result) if latest(&self.reading, id) => {
                self.reading = None;
                match result.and_then(|import| self.commit_import(lane, import)) {
                    Ok(()) => self.set_status("Источник сохранён"),
                    Err(error) => self.error("Не удалось импортировать файл", error),
                }
            }
            Reply::Progress(id, progress) if latest(&self.exporting, id) => {
                self.status = format!("Экспорт  {:>2}%", (progress * 100.0) as u32);
                self.progress = Some(progress);
            }
            Reply::Saved(id, result) if latest(&self.exporting, id) => {
                self.exporting = None;
                match result {
                    Ok(path) => self.set_status(format!("Сохранено · {}", path.file_name()
                        .map(|name| name.to_string_lossy()).unwrap_or_default())),
                    Err(error) => self.error("Ошибка экспорта", error),
                }
            }
            Reply::StaticWallpaper(id, result) if latest(&self.static_wall, id) => {
                self.static_wall = None;
                match result {
                    Ok(path) => match desktop::set_still_wallpaper(&path) {
                        Ok(()) => {
                            self.stop_wallpaper();
                            if let Some(previous) = self.static_path.replace(path) { let _ = std::fs::remove_file(previous); }
                            self.set_status("Обои установлены");
                            self.remember_wallpaper(None);
                        }
                        Err(error) => {
                            let _ = std::fs::remove_file(path);
                            self.error("Не удалось установить обои", error);
                        }
                    },
                    Err(error) => self.error("Ошибка подготовки обоев", error),
                }
            }
            Reply::StaticWallpaper(_, Ok(path)) => { let _ = std::fs::remove_file(path); }
            Reply::LockScreen(id, result) if latest(&self.lock_job, id) => {
                self.lock_job = None;
                match result {
                    Ok(frame) => match frame.applied {
                        Ok(()) => self.set_status("Экран блокировки обновлён"),
                        Err(error) => self.error("Кадр сохранён", format!(
                            "{error}\n\nВ Glyph Desk открой «Настройки» → «Параметры Windows». Выбери «Фото» и укажи этот файл.\n\n{}",
                            frame.path.display())),
                    },
                    Err(error) => self.error("Не удалось сохранить кадр", error),
                }
            }
            _ => (),
        }
    }

    fn invalidate(&self) { unsafe { InvalidateRect(self.window, null(), 0); } }

    fn paint(&mut self, dc: HDC) {
        let frame = if self.original {
            self.raw.as_ref().map(|frames| {
                if self.lane == Lane::Glow { frames.glow.as_deref().unwrap_or(&frames.front) }
                else { &frames.front }
            })
        } else { self.composite.as_ref() };
        let view = View {
            source: &self.source, glow_source: self.glow_source.as_ref(),
            timeline: media::timeline(&self.source, self.glow_source.as_ref()),
            lane: self.lane, layers: self.layers, frame, original: self.original, playing: self.playing,
            time: self.seek_to.unwrap_or(self.position), format: self.format, scope: self.scope,
            hovered: self.hovered, focused: self.focused,
            busy: self.render_busy(), reading: self.reading.is_some(),
            wall_on: self.live.is_some(), wall_saved: self.saved_wallpaper.is_some(),
            wall_pending: self.wall_pending(), lock_pending: self.lock_job.is_some(),
            startup: self.startup, preferences: self.preferences, settings_open: self.settings_open,
            status: &self.status, error: self.detail.is_some(), progress: self.progress,
        };
        self.hits = ui::paint(self.window, dc, &mut self.fonts, &view);
    }
}

fn latest(operation: &Option<Operation>, id: u64) -> bool {
    operation.as_ref().is_some_and(|op| op.id == id)
}

fn columns_at(position: f64, (minimum, maximum): (usize, usize)) -> usize {
    minimum + (position * (maximum - minimum) as f64).round() as usize
}

fn frame_position(source: &Source, position: f64) -> f64 {
    if source.still { return 0.0; }
    source.duration.map_or(position, |duration| {
        (position % duration).min((duration - 1.0 / source.playback_fps() - 0.001).max(0.0))
    })
}

fn deadline(previous: Instant, now: Instant, fps: f64) -> Instant {
    let interval = Duration::from_secs_f64(1.0 / fps);
    if now.saturating_duration_since(previous) > interval * 2 { now + interval } else { previous + interval }
}

unsafe extern "system" fn editor_proc(window: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        0x0002 => {
            desktop::remove_tray(window);
            unsafe { KillTimer(window, TIMER); PostQuitMessage(0); }
            return 0;
        }
        0x000f => {
            let mut paint = Paint::default();
            let dc = unsafe { BeginPaint(window, &mut paint) };
            APP.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut() {
                    if let Some(app) = slot.as_mut() { app.paint(dc); }
                }
            });
            unsafe { EndPaint(window, &paint) };
            return 0;
        }
        0x0014 => return 1,
        0x0011 => { // WM_QUERYENDSESSION
            APP.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut() {
                    if let Some(app) = slot.as_mut() { app.flush_session(); }
                }
            });
            return 1;
        }
        0x0024 => {
            let dpi = f64::from(unsafe { GetDpiForWindow(window) }.max(96)) / 96.0;
            let work = primary_monitor().work;
            let track = unsafe { &mut *(lparam as *mut MinMax) };
            track.minimum_track_size = Point {
                x: (900.0 * dpi).min(f64::from(work.width())) as i32,
                y: (654.0 * dpi).min(f64::from(work.height())) as i32,
            };
            return 0;
        }
        0x02e0 => {
            let bounds = unsafe { *(lparam as *const Rect) };
            unsafe {
                SetWindowPos(window, 0, bounds.left, bounds.top, bounds.width(), bounds.height(), 0x0014);
                InvalidateRect(window, null(), 0);
            }
            return 0;
        }
        _ => (),
    }

    let handled = APP.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else { return false; };
        let Some(app) = slot.as_mut() else { return false; };
        match msg {
            SHOW_EDITOR => app.show(),
            desktop::TRAY_MESSAGE => match lparam as u32 {
                0x0202 | 0x0203 => app.show(),
                0x0205 => match desktop::tray_menu(window) {
                    1 => app.show(),
                    2 => app.action(Action::StopWallpaper),
                    3 => {
                        app.flush_session();
                        unsafe { DestroyWindow(window); }
                    }
                    _ => (),
                },
                _ => (),
            },
            0x0113 if wparam == TIMER => { app.tick(); return true; }
            0x0010 => app.close(),
            0x0005 => (),
            0x007e => { if let Some(live) = &app.live { let _ = live.overlay.position(); } }
            0x0100 => app.keyboard(wparam),
            0x0200 => {
                let point = lowest_point(lparam);
                if let Some(slider) = app.capture { app.adjust_at(slider, point); }
                let next = app.hit(point);
                if app.hovered == next && app.capture.is_none() { return true; }
                app.hovered = next;
                let mut leave = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32,
                    flags: 2, window, hover_time: 0 };
                unsafe { TrackMouseEvent(&mut leave); }
            }
            0x0201 => {
                let point = lowest_point(lparam);
                app.focused = app.hit(point);
                match app.focused {
                    Some(Action::Adjust(slider)) => {
                        app.capture = Some(slider);
                        unsafe { SetCapture(window); }
                        app.adjust_at(slider, point);
                    }
                    Some(action) => app.action(action),
                    None => (),
                }
            }
            0x0202 => {
                if let Some(slider) = app.capture.take() {
                    if slider == Slider::Seek {
                        if let Some(time) = app.seek_to.take() { app.play_from(time); }
                    }
                    unsafe { ReleaseCapture(); }
                }
            }
            0x0215 => { app.capture = None; app.seek_to = None; }
            0x02a3 => app.hovered = None,
            0x0020 if lparam as u16 == 1 && app.hovered.is_some() => {
                unsafe { SetCursor(LoadCursorW(0, 32649 as *const u16)); }
                return true;
            }
            0x0233 => {
                if let Some(file) = dropped_file(wparam as isize) { app.open(file, app.lane); }
            }
            _ if msg == app.taskbar_created && msg != 0 => {
                if app.tray || app.tray_retry.is_some() { app.tray_retry = Some(Instant::now()); }
            }
            _ => return false,
        }
        app.invalidate();
        true
    });
    if handled { 0 } else { unsafe { DefWindowProcW(window, msg, wparam, lparam) } }
}

fn main() {
    let argument = std::env::args_os().nth(1);
    let at_login = argument.as_deref().is_some_and(|arg| arg == startup::FLAG);
    let class = wide(WINDOW);
    unsafe { SetProcessDpiAwarenessContext(-4); }
    let existing = unsafe { FindWindowW(class.as_ptr(), null()) };
    if existing != 0 {
        if !at_login { unsafe { PostMessageW(existing, SHOW_EDITOR, 0, 0); } }
        return;
    }
    let store = match media::data_directory().and_then(|root| Store::open(root).map_err(|error| {
        if error.raw_os_error() == Some(32) {
            "Glyph Desk уже запущен. Закрой прежнюю версию через «Выход» в трее.".into()
        } else {
            format!("Не удалось открыть папку данных. {error}")
        }
    })) {
        Ok(store) => store,
        Err(error) => {
            if !at_login { message(0, "Glyph Desk", &error, 0x10); }
            return;
        }
    };
    if register_window(WINDOW, editor_proc) == 0 {
        message(0, "Glyph Desk", "Не удалось зарегистрировать окно приложения.", 0x10);
        return;
    }
    let work = primary_monitor().work;
    let scale = f64::from(unsafe { GetDpiForSystem() }.max(96)) / 96.0;
    let width = ((1170.0 * scale) as i32).min(work.width() - 16);
    let height = ((815.0 * scale) as i32).min(work.height() - 16);
    let title = wide("Glyph Desk");
    let window = unsafe {
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0x00cf0000,
            work.left + (work.width() - width) / 2, work.top + (work.height() - height) / 2,
            width, height, 0, 0, GetModuleHandleW(null()), null_mut())
    };
    if window == 0 {
        message(0, "Glyph Desk", "Не удалось открыть окно приложения.", 0x10);
        return;
    }
    let show_editor = APP.with(|slot| {
        let mut app = App::new(window, store, at_login);
        if !at_login {
            if let Some(file) = argument { app.open(PathBuf::from(file), Lane::Top); }
        }
        let visible = app.tray_retry.is_none();
        *slot.borrow_mut() = Some(app);
        visible
    });
    unsafe {
        let dark = 1i32;
        let banner = ui::bgr(13, 15, 20);
        DwmSetWindowAttribute(window, 20, (&dark as *const i32).cast(), 4);
        DwmSetWindowAttribute(window, 35, (&banner as *const u32).cast(), 4);
        DragAcceptFiles(window, 1);
        SetTimer(window, TIMER, 15, 0);
        if show_editor {
            ShowWindow(window, 4);
            UpdateWindow(window);
        }
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    APP.with(|slot| drop(slot.borrow_mut().take()));
}
